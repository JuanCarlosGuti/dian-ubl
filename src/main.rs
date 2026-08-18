//! `dian-ubl` command line interface.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use dian_ubl::cufe::{TechnicalKey, cufe_input_string};
use dian_ubl::validate::{ValidInvoice, ValidationReport, validate_xml};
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
    /// NIT check-digit helpers.
    #[command(subcommand)]
    Nit(NitCommand),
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
    let xml = read_input(&args.input)?;
    let report = validate_xml(&xml, key.as_ref());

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
