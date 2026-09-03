//! `dian-ubl` command line interface.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use dian_ubl::cufe::{SoftwarePin, TechnicalKey, cufe_input_string};
use dian_ubl::validate::{ValidInvoice, ValidationReport, validate_xml_with};
use dian_ubl::{input, nit, xml};

/// Exit code returned when the input is semantically invalid.
pub const EXIT_INVALID: u8 = 1;
/// Exit code returned on I/O or parse failures.
pub const EXIT_IO: u8 = 3;
/// Exit code returned when the technical key is missing or malformed.
pub const EXIT_NO_KEY: u8 = 4;

/// The argument that means "standard input" or "standard output".
const STDIO: &str = "-";

#[derive(Debug, Parser)]
#[command(
    name = "dian-ubl",
    version,
    about = "Build and validate Colombian DIAN UBL 2.1 electronic invoices"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Build a UBL 2.1 invoice from a JSON description.
    Build(BuildArgs),
    /// Validate an existing UBL 2.1 invoice document.
    Validate(ValidateArgs),
    /// Recompute the unique code (CUFE or CUDE) of an existing document.
    ///
    /// Exists so that building a test document does not require reading it out of
    /// a validation error message. `validate` tells you a code is wrong; this
    /// tells you what it should be.
    Code(CodeArgs),
    /// NIT check-digit helpers.
    #[command(subcommand)]
    Nit(NitCommand),
}

#[derive(Debug, Args)]
struct CodeArgs {
    /// UBL XML file, or `-` for stdin.
    #[arg(short, long)]
    input: PathBuf,
    /// Read the DIAN technical key from this file instead of the environment.
    #[arg(long)]
    technical_key_file: Option<PathBuf>,
    /// Read the software PIN from this file instead of the environment.
    #[arg(long)]
    software_pin_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct BuildArgs {
    /// JSON input file, or `-` for stdin.
    #[arg(short, long)]
    input: PathBuf,
    /// Destination file, or `-` for stdout (default).
    #[arg(short, long, default_value = "-")]
    output: PathBuf,
    /// Read the DIAN technical key from this file instead of the environment.
    #[arg(long)]
    technical_key_file: Option<PathBuf>,
    /// Print the CUFE input string to stderr for debugging. Reveals the key.
    #[arg(long)]
    explain_cufe: bool,
}

#[derive(Debug, Args)]
struct ValidateArgs {
    /// UBL XML file to validate, or `-` for stdin.
    #[arg(short, long)]
    input: PathBuf,
    /// Report format.
    #[arg(long, value_enum, default_value_t = ReportFormat::Text)]
    format: ReportFormat,
    /// Read the DIAN technical key from this file instead of the environment.
    #[arg(long)]
    technical_key_file: Option<PathBuf>,
    /// Read the software PIN from this file instead of the environment.
    ///
    /// The PIN is what recomputes a credit note's CUDE, the way the technical key
    /// recomputes an invoice's CUFE. They are different secrets.
    #[arg(long)]
    software_pin_file: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum ReportFormat {
    Text,
    Json,
}

#[derive(Debug, Subcommand)]
enum NitCommand {
    /// Print the check digit for a NIT base.
    CheckDigit { nit: String },
    /// Verify a NIT that already carries its check digit.
    Verify { nit: String },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let outcome = match cli.command {
        Command::Build(args) => build(&args),
        Command::Validate(args) => validate(&args),
        Command::Code(args) => code(&args),
        Command::Nit(command) => nit_command(&command),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            if !failure.message.is_empty() {
                eprintln!("{}", failure.message);
            }
            ExitCode::from(failure.code)
        }
    }
}

/// A command that could not finish, with the exit code it maps to.
struct Failure {
    code: u8,
    message: String,
}

impl Failure {
    fn new(code: u8, message: impl Into<String>) -> Failure {
        Failure {
            code,
            message: message.into(),
        }
    }

    /// A failure whose diagnostics were already written by the caller.
    fn silent(code: u8) -> Failure {
        Failure {
            code,
            message: String::new(),
        }
    }
}

fn build(args: &BuildArgs) -> Result<(), Failure> {
    let key = technical_key(args.technical_key_file.as_deref())?;
    let json = read_input(&args.input)?;
    let invoice = input::from_json(&json)
        .map_err(|e| Failure::new(EXIT_IO, format!("invalid input: {e}")))?;

    let valid = match ValidInvoice::new(invoice, &key) {
        Ok(valid) => valid,
        Err(report) => {
            // Not a single byte of XML reaches stdout: a caller that pipes the
            // output must never receive half a document.
            eprintln!("{report}");
            eprintln!("{}", count_line(&report));
            return Err(Failure::silent(EXIT_INVALID));
        }
    };

    if args.explain_cufe {
        match cufe_input_string(valid.invoice(), valid.totals(), &key) {
            Ok(input_string) => eprintln!("{input_string}"),
            Err(e) => eprintln!("the CUFE input string is unavailable: {e}"),
        }
    }

    let document = xml::write_invoice(&valid)
        .map_err(|e| Failure::new(EXIT_IO, format!("cannot serialise the invoice: {e}")))?;
    write_output(&args.output, &document)
}

fn validate(args: &ValidateArgs) -> Result<(), Failure> {
    // Unlike `build`, validating without a key is a supported mode: it just
    // checks the shape of the CUFE instead of recomputing it.
    let key = match args.technical_key_file.as_deref() {
        Some(path) => Some(technical_key_from_file(path)?),
        None => TechnicalKey::from_env().ok(),
    };
    // The PIN is read the same way, and for the same reason: without it a credit
    // note's CUDE can only be checked for shape.
    //
    // Before this existed, `validate` never verified a CUDE at all, so the CLI and
    // the HTTP service disagreed about the same document — the service reported
    // `E-CUFE-001` where the CLI said "valid". Two doors into one library must give
    // one answer.
    let pin = match args.software_pin_file.as_deref() {
        Some(path) => Some(software_pin_from_file(path)?),
        None => SoftwarePin::from_env().ok(),
    };
    let xml = read_input(&args.input)?;
    let report = validate_xml_with(&xml, key.as_ref(), pin.as_ref());

    let mut stdout = std::io::stdout().lock();
    match args.format {
        ReportFormat::Json => writeln!(stdout, "{}", report.to_json())
            .map_err(|e| Failure::new(EXIT_IO, format!("cannot write the report: {e}")))?,
        ReportFormat::Text => {
            if !report.is_empty() {
                writeln!(stdout, "{report}")
                    .and_then(|()| writeln!(stdout, "{}", count_line(&report)))
                    .map_err(|e| Failure::new(EXIT_IO, format!("cannot write the report: {e}")))?;
            }
        }
    }

    if report.is_valid() {
        Ok(())
    } else {
        Err(Failure::silent(EXIT_INVALID))
    }
}

/// Prints the unique code a document *should* carry, given its contents.
///
/// Which secret it needs depends on the document: an `Invoice` needs the
/// technical key, a `CreditNote` the software PIN. Asking for one and supplying
/// the other is an error rather than a silent wrong answer, because a code built
/// from the wrong secret is well-formed and useless.
fn code(args: &CodeArgs) -> Result<(), Failure> {
    let xml = read_input(&args.input)?;
    let parsed = dian_ubl::xml::read_document(&xml).map_err(|report| {
        Failure::new(
            EXIT_INVALID,
            format!("the document cannot be read:\n{report}"),
        )
    })?;
    let totals = parsed
        .invoice
        .totals()
        .map_err(|e| Failure::new(EXIT_INVALID, format!("totals cannot be computed: {e}")))?;

    let code = match parsed.kind {
        dian_ubl::DocumentKind::Invoice => {
            let key = match args.technical_key_file.as_deref() {
                Some(path) => technical_key_from_file(path)?,
                None => TechnicalKey::from_env().map_err(|e| {
                    Failure::new(
                        EXIT_NO_KEY,
                        format!("an Invoice needs the technical key: {e}"),
                    )
                })?,
            };
            dian_ubl::cufe::compute_cufe(&parsed.invoice, &totals, &key)
        }
        dian_ubl::DocumentKind::CreditNote => {
            let pin = match args.software_pin_file.as_deref() {
                Some(path) => software_pin_from_file(path)?,
                None => SoftwarePin::from_env().map_err(|e| {
                    Failure::new(
                        EXIT_NO_KEY,
                        format!("a CreditNote needs the software PIN: {e}"),
                    )
                })?,
            };
            dian_ubl::cufe::compute_cude(&parsed.invoice, &totals, &pin)
        }
        // `DocumentKind` is `#[non_exhaustive]`: a kind added later must fail
        // loudly here rather than be silently handed the wrong secret.
        otro => {
            return Err(Failure::new(
                EXIT_INVALID,
                format!("no unique code is defined for a `{otro}` in this version"),
            ));
        }
    }
    .map_err(|e| Failure::new(EXIT_INVALID, format!("the code cannot be computed: {e}")))?;

    println!("{code}");
    Ok(())
}

fn nit_command(command: &NitCommand) -> Result<(), Failure> {
    match command {
        NitCommand::CheckDigit { nit } => {
            let parsed =
                nit::Nit::parse(nit).map_err(|e| Failure::new(EXIT_INVALID, e.to_string()))?;
            println!("{}", parsed.check_digit());
            Ok(())
        }
        NitCommand::Verify { nit } => {
            nit::Nit::parse(nit).map_err(|e| Failure::new(EXIT_INVALID, e.to_string()))?;
            println!("ok");
            Ok(())
        }
    }
}

/// `"N error(s) found"`, the summary line shared by `build` and `validate`.
fn count_line(report: &ValidationReport) -> String {
    format!("{} error(s) found", report.len())
}

fn technical_key(from_file: Option<&Path>) -> Result<TechnicalKey, Failure> {
    match from_file {
        // An explicit file wins over the environment: it is the more deliberate
        // of the two, and a stale exported variable should not silently win.
        Some(path) => technical_key_from_file(path),
        None => TechnicalKey::from_env().map_err(|e| {
            Failure::new(
                EXIT_NO_KEY,
                format!("{e}; export it or pass --technical-key-file"),
            )
        }),
    }
}

fn technical_key_from_file(path: &Path) -> Result<TechnicalKey, Failure> {
    TechnicalKey::from_file(path).map_err(|e| {
        Failure::new(
            EXIT_NO_KEY,
            format!(
                "cannot read the technical key from `{}`: {e}",
                path.display()
            ),
        )
    })
}

/// Same as [`technical_key_from_file`], for the software PIN.
fn software_pin_from_file(path: &Path) -> Result<SoftwarePin, Failure> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| Failure::new(EXIT_NO_KEY, format!("cannot read {}: {e}", path.display())))?;
    SoftwarePin::new(raw.trim())
        .map_err(|e| Failure::new(EXIT_NO_KEY, format!("the software PIN is not usable: {e}")))
}

fn read_input(path: &Path) -> Result<String, Failure> {
    if path.as_os_str() == STDIO {
        let mut buffer = String::new();
        std::io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|e| Failure::new(EXIT_IO, format!("cannot read stdin: {e}")))?;
        return Ok(buffer);
    }
    std::fs::read_to_string(path)
        .map_err(|e| Failure::new(EXIT_IO, format!("cannot read `{}`: {e}", path.display())))
}

fn write_output(path: &Path, contents: &str) -> Result<(), Failure> {
    if path.as_os_str() == STDIO {
        return std::io::stdout()
            .lock()
            .write_all(contents.as_bytes())
            .map_err(|e| Failure::new(EXIT_IO, format!("cannot write to stdout: {e}")));
    }
    std::fs::write(path, contents)
        .map_err(|e| Failure::new(EXIT_IO, format!("cannot write `{}`: {e}", path.display())))
}
