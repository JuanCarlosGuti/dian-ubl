//! End-to-end tests of the `dian-ubl` binary.
//!
//! Exit codes and the stdout/stderr split are part of the contract: `stdout`
//! carries the useful result (XML or report), `stderr` carries diagnostics, and
//! the exit code says what happened. A pipeline that shells out to this tool
//! depends on all three.
//!
//! The technical key is never passed on the command line — there is no
//! `--technical-key <VALUE>` flag — so every test either sets the environment
//! variable for the child process or points at a file.

mod common;

use std::path::Path;

use assert_cmd::Command;

use common::{TEST_TECHNICAL_KEY, fixture_path, golden_path, read_golden};

/// Exit code for a document that failed validation.
const EXIT_INVALID: i32 = 1;
/// Exit code clap produces for a command-line usage error.
const EXIT_USAGE: i32 = 2;
/// Exit code for I/O or parse failures.
const EXIT_IO: i32 = 3;
/// Exit code for a missing or malformed technical key.
const EXIT_NO_KEY: i32 = 4;

const TECHNICAL_KEY_ENV: &str = "DIAN_TECHNICAL_KEY";

/// The binary with a deliberately empty environment as far as the key goes.
fn dian_ubl() -> Command {
    let mut cmd = Command::cargo_bin("dian-ubl").expect("the binary target must be built");
    cmd.env_remove(TECHNICAL_KEY_ENV);
    cmd
}

/// The binary with the frozen synthetic key in its environment.
fn dian_ubl_with_key() -> Command {
    let mut cmd = dian_ubl();
    cmd.env(TECHNICAL_KEY_ENV, TEST_TECHNICAL_KEY);
    cmd
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn describe(&self) -> String {
        format!(
            "exit code {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            self.code, self.stdout, self.stderr
        )
    }
}

fn finish(mut cmd: Command) -> Run {
    let output = cmd.output().expect("the binary must be runnable");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn path_arg(path: &Path) -> String {
    path.to_str()
        .expect("test paths are valid UTF-8")
        .to_owned()
}

// ---------------------------------------------------------------------------
// build
// ---------------------------------------------------------------------------

#[test]
fn build_writes_the_document_to_stdout_and_says_nothing_else() {
    let mut cmd = dian_ubl_with_key();
    cmd.args(["build", "--input", &path_arg(&fixture_path("minimal.json"))]);
    let run = finish(cmd);

    assert_eq!(
        run.code,
        Some(0),
        "a valid invoice builds: {}",
        run.describe()
    );
    assert!(
        run.stdout.starts_with(r#"<?xml version="1.0""#),
        "stdout must be the XML document: {}",
        run.describe()
    );
    assert_eq!(
        run.stderr,
        "",
        "a successful build is silent on stderr: {}",
        run.describe()
    );
    assert_eq!(
        run.stdout,
        read_golden("minimal.xml"),
        "the CLI and the library must emit the very same bytes"
    );
}

#[test]
fn build_writes_to_a_file_when_asked() {
    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let out = dir.path().join("factura.xml");
    let mut cmd = dian_ubl_with_key();
    cmd.args([
        "build",
        "-i",
        &path_arg(&fixture_path("minimal.json")),
        "-o",
        &path_arg(&out),
    ]);
    let run = finish(cmd);

    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert_eq!(
        run.stdout,
        "",
        "with --output pointing at a file nothing goes to stdout: {}",
        run.describe()
    );
    let written = std::fs::read_to_string(&out).expect("the output file must exist");
    assert_eq!(written, read_golden("minimal.xml"));
}

#[test]
fn build_reads_stdin_and_writes_stdout_when_both_are_dashes() {
    let mut cmd = dian_ubl_with_key();
    cmd.args(["build", "--input", "-", "--output", "-"]);
    cmd.write_stdin(
        std::fs::read_to_string(fixture_path("minimal.json"))
            .expect("the fixture must be readable"),
    );
    let run = finish(cmd);

    assert_eq!(
        run.code,
        Some(0),
        "the full pipe must work: {}",
        run.describe()
    );
    assert_eq!(run.stdout, read_golden("minimal.xml"));
}

#[test]
fn build_refuses_to_emit_anything_for_an_invalid_invoice() {
    let mut cmd = dian_ubl_with_key();
    cmd.args([
        "build",
        "--input",
        &path_arg(&fixture_path("invalid_many_errors.json")),
    ]);
    let run = finish(cmd);

    assert_eq!(
        run.code,
        Some(EXIT_INVALID),
        "validation failures exit 1: {}",
        run.describe()
    );
    assert_eq!(
        run.stdout,
        "",
        "no partial XML may reach stdout, or a caller could pipe half a document: {}",
        run.describe()
    );
    assert!(
        run.stderr.contains("11 error(s) found"),
        "the summary line must state the count: {}",
        run.describe()
    );
    let report_lines: Vec<&str> = run
        .stderr
        .lines()
        .filter(|l| l.starts_with("/Invoice"))
        .collect();
    assert_eq!(
        report_lines.len(),
        11,
        "all eleven errors must be listed, one per line: {}",
        run.describe()
    );
    assert!(
        report_lines
            .iter()
            .all(|l| l.contains("] ") && l.contains(": [")),
        "each line follows `path: [code] message`: {}",
        run.describe()
    );
    assert_eq!(
        run.stderr.lines().last(),
        Some("11 error(s) found"),
        "the count is the last thing printed: {}",
        run.describe()
    );
}

#[test]
fn build_without_a_technical_key_exits_four() {
    let mut cmd = dian_ubl();
    cmd.args(["build", "--input", &path_arg(&fixture_path("minimal.json"))]);
    let run = finish(cmd);
    assert_eq!(
        run.code,
        Some(EXIT_NO_KEY),
        "no key in the environment and no --technical-key-file: {}",
        run.describe()
    );
    assert_eq!(
        run.stdout,
        "",
        "nothing useful can be produced: {}",
        run.describe()
    );
    assert!(
        !run.stderr.is_empty(),
        "the user must be told what is missing: {}",
        run.describe()
    );
}

#[test]
fn build_accepts_the_key_from_a_file() {
    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let key_file = dir.path().join("technical.key");
    std::fs::write(&key_file, format!("{TEST_TECHNICAL_KEY}\n"))
        .expect("the key file must be written");

    let mut cmd = dian_ubl();
    cmd.args([
        "build",
        "--input",
        &path_arg(&fixture_path("minimal.json")),
        "--technical-key-file",
        &path_arg(&key_file),
    ]);
    let run = finish(cmd);

    assert_eq!(
        run.code,
        Some(0),
        "--technical-key-file must be enough on its own: {}",
        run.describe()
    );
    assert_eq!(run.stdout, read_golden("minimal.xml"));
}

#[test]
fn the_key_file_wins_over_the_environment() {
    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let key_file = dir.path().join("technical.key");
    std::fs::write(&key_file, "A-DIFFERENT-SYNTHETIC-KEY").expect("the key file must be written");

    let mut cmd = dian_ubl_with_key();
    cmd.args([
        "build",
        "--input",
        &path_arg(&fixture_path("minimal.json")),
        "--technical-key-file",
        &path_arg(&key_file),
    ]);
    let run = finish(cmd);

    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert_ne!(
        run.stdout,
        read_golden("minimal.xml"),
        "the file key must take precedence, which changes the CUFE and therefore the bytes"
    );
}

#[test]
fn build_with_a_missing_input_file_exits_three() {
    let mut cmd = dian_ubl_with_key();
    cmd.args(["build", "--input", "/definitely/not/here.json"]);
    let run = finish(cmd);
    assert_eq!(
        run.code,
        Some(EXIT_IO),
        "an unreadable input is an I/O failure, not a validation one: {}",
        run.describe()
    );
    assert_eq!(run.stdout, "", "{}", run.describe());
}

#[test]
fn build_with_unparseable_json_exits_three() {
    let mut cmd = dian_ubl_with_key();
    cmd.args(["build", "--input", "-"]);
    cmd.write_stdin("{ this is not json ");
    let run = finish(cmd);
    assert_eq!(
        run.code,
        Some(EXIT_IO),
        "a parse failure is code 3, distinct from a validation failure: {}",
        run.describe()
    );
}

#[test]
fn explain_cufe_prints_the_input_string_on_stderr() {
    let mut cmd = dian_ubl_with_key();
    cmd.args([
        "build",
        "--input",
        &path_arg(&fixture_path("minimal.json")),
        "--explain-cufe",
    ]);
    let run = finish(cmd);

    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert!(
        run.stdout.starts_with(r#"<?xml version="1.0""#),
        "the document is still produced: {}",
        run.describe()
    );
    assert!(
        run.stderr.contains(
            "SETP9900000012026-03-1510:30:00-05:0010000.00011900.00040.00030.0011900.00900373115800197268"
        ),
        "the debugging flag must print the exact string that was hashed: {}",
        run.describe()
    );
    assert!(
        run.stderr.contains(TEST_TECHNICAL_KEY),
        "the flag documents that it reveals the key; this test records that it really does"
    );
}

// ---------------------------------------------------------------------------
// validate
// ---------------------------------------------------------------------------

#[test]
fn validate_text_is_silent_on_a_valid_document() {
    let mut cmd = dian_ubl_with_key();
    cmd.args([
        "validate",
        "--input",
        &path_arg(&golden_path("minimal.xml")),
        "--format",
        "text",
    ]);
    let run = finish(cmd);
    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert_eq!(
        run.stdout,
        "",
        "there is nothing to say about a valid document: {}",
        run.describe()
    );
}

#[test]
fn validate_text_prints_the_report_on_stdout_for_an_invalid_document() {
    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let broken = dir.path().join("broken.xml");
    let xml = read_golden("minimal.xml").replace(
        r#"<cbc:PayableAmount currencyID="COP">11900.00</cbc:PayableAmount>"#,
        r#"<cbc:PayableAmount currencyID="COP">100.00</cbc:PayableAmount>"#,
    );
    std::fs::write(&broken, xml).expect("the broken document must be written");

    let mut cmd = dian_ubl();
    cmd.args([
        "validate",
        "--input",
        &path_arg(&broken),
        "--format",
        "text",
    ]);
    let run = finish(cmd);

    assert_eq!(
        run.code,
        Some(EXIT_INVALID),
        "an invalid document exits 1: {}",
        run.describe()
    );
    assert!(
        run.stdout.contains("E-TOTAL-003"),
        "the report is the useful output of `validate`, so it goes to stdout: {}",
        run.describe()
    );
    assert!(
        run.stdout.contains("1 error(s) found"),
        "the count line uses the same wording as `build`: {}",
        run.describe()
    );
}

#[test]
fn validate_json_always_prints_a_report_and_reflects_validity_in_the_exit_code() {
    let mut cmd = dian_ubl_with_key();
    cmd.args([
        "validate",
        "--input",
        &path_arg(&golden_path("minimal.xml")),
        "--format",
        "json",
    ]);
    let run = finish(cmd);

    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert!(
        run.stdout.ends_with('\n'),
        "the JSON line is newline-terminated so it can be piped: {}",
        run.describe()
    );
    assert!(
        run.stdout.contains(r#""valid":true"#) && run.stdout.contains(r#""error_count":0"#),
        "a valid document still produces a full JSON report: {}",
        run.describe()
    );
    let parsed: serde_json::Value =
        serde_json::from_str(run.stdout.trim_end()).expect("the output must be valid JSON");
    assert_eq!(parsed["valid"], serde_json::Value::Bool(true));
    assert_eq!(parsed["error_count"], serde_json::json!(0));
}

#[test]
fn validate_json_on_a_broken_document_exits_one_and_still_prints_json() {
    let mut cmd = dian_ubl();
    cmd.args(["validate", "--input", "-", "--format", "json"]);
    cmd.write_stdin("<not xml");
    let run = finish(cmd);

    assert_eq!(
        run.code,
        Some(EXIT_INVALID),
        "an invalid document exits 1 even in JSON mode: {}",
        run.describe()
    );
    assert!(
        run.stdout.contains(r#""valid":false"#),
        "the JSON report is printed regardless of validity: {}",
        run.describe()
    );
    assert!(
        run.stdout.contains(r#""code":"E-XML-001""#),
        "a malformed document is reported as E-XML-001: {}",
        run.describe()
    );
}

// ---------------------------------------------------------------------------
// nit
// ---------------------------------------------------------------------------

#[test]
fn nit_check_digit_prints_one_digit() {
    let mut cmd = dian_ubl();
    cmd.args(["nit", "check-digit", "900373115"]);
    let run = finish(cmd);
    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert_eq!(
        run.stdout,
        "3\n",
        "the output is meant to be captured in a shell variable: {}",
        run.describe()
    );
    assert_eq!(run.stderr, "", "{}", run.describe());
}

#[test]
fn nit_verify_accepts_a_formatted_nit() {
    let mut cmd = dian_ubl();
    cmd.args(["nit", "verify", "900.373.115-3"]);
    let run = finish(cmd);
    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert_eq!(run.stdout, "ok\n", "{}", run.describe());
}

#[test]
fn nit_verify_reports_a_mismatch_on_stderr_and_exits_one() {
    let mut cmd = dian_ubl();
    cmd.args(["nit", "verify", "900373115-9"]);
    let run = finish(cmd);
    assert_eq!(
        run.code,
        Some(EXIT_INVALID),
        "a wrong check digit is a validation failure: {}",
        run.describe()
    );
    assert_eq!(
        run.stdout,
        "",
        "an error message must not be mistaken for a result on stdout: {}",
        run.describe()
    );
    assert_eq!(
        run.stderr,
        "check digit mismatch: expected 3, found 9\n",
        "the message is the Display of NitError::CheckDigitMismatch: {}",
        run.describe()
    );
}

// ---------------------------------------------------------------------------
// Usage errors (produced by clap, not by our code)
// ---------------------------------------------------------------------------

#[test]
fn no_subcommand_is_a_usage_error() {
    let run = finish(dian_ubl());
    assert_eq!(
        run.code,
        Some(EXIT_USAGE),
        "clap exits 2 when the command line does not parse: {}",
        run.describe()
    );
}

#[test]
fn build_without_an_input_is_a_usage_error() {
    let mut cmd = dian_ubl_with_key();
    cmd.arg("build");
    let run = finish(cmd);
    assert_eq!(
        run.code,
        Some(EXIT_USAGE),
        "--input is mandatory: {}",
        run.describe()
    );
    assert!(
        run.stderr.contains("--input"),
        "clap must name the missing argument: {}",
        run.describe()
    );
}

#[test]
fn there_is_no_flag_that_takes_the_key_as_a_value() {
    // Decision 6: a secret passed on the command line ends up in the shell
    // history and in `ps`. This test is what stops somebody from "helpfully"
    // adding the flag back.
    let mut cmd = dian_ubl();
    cmd.args([
        "build",
        "--input",
        &path_arg(&fixture_path("minimal.json")),
        "--technical-key",
        TEST_TECHNICAL_KEY,
    ]);
    let run = finish(cmd);
    assert_eq!(
        run.code,
        Some(EXIT_USAGE),
        "`--technical-key <VALUE>` must not exist: {}",
        run.describe()
    );
}

#[test]
fn an_unknown_report_format_is_a_usage_error() {
    let mut cmd = dian_ubl();
    cmd.args([
        "validate",
        "--input",
        &path_arg(&golden_path("minimal.xml")),
        "--format",
        "yaml",
    ]);
    let run = finish(cmd);
    assert_eq!(run.code, Some(EXIT_USAGE), "{}", run.describe());
}

#[test]
fn the_help_text_warns_that_explain_cufe_reveals_the_key() {
    let mut cmd = dian_ubl();
    cmd.args(["build", "--help"]);
    let run = finish(cmd);
    assert_eq!(run.code, Some(0), "{}", run.describe());
    assert!(
        run.stdout.to_lowercase().contains("reveal"),
        "the flag that prints a secret must say so in its help text: {}",
        run.describe()
    );
}

// ---------------------------------------------------------------------------
// El PIN del software: que la CLI y el servicio HTTP no se contradigan
// ---------------------------------------------------------------------------
//
// Antes de que `validate` leyera `DIAN_SOFTWARE_PIN`, las dos puertas a la misma
// librería daban respuestas distintas sobre el mismo documento: el servicio HTTP
// reportaba `E-CUFE-001` sobre una nota crédito con el CUDE equivocado y la CLI
// la daba por válida. Estos tests fijan que digan lo mismo.

const SOFTWARE_PIN_ENV: &str = "DIAN_SOFTWARE_PIN";

/// El comando `validate` con los dos secretos puestos.
fn validate_con_pin(archivo: &Path) -> assert_cmd::Command {
    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    cmd.env(TECHNICAL_KEY_ENV, TEST_TECHNICAL_KEY)
        .env(SOFTWARE_PIN_ENV, common::TEST_SOFTWARE_PIN)
        .arg("validate")
        .arg("--input")
        .arg(archivo)
        .arg("--format")
        .arg("json");
    cmd
}

#[test]
fn validate_acepta_una_nota_credito_con_su_cude_correcto() {
    validate_con_pin(&fixture_path("credit_note_type20.xml"))
        .assert()
        .success();
    validate_con_pin(&fixture_path("credit_note_type22.xml"))
        .assert()
        .success();
}

#[test]
fn validate_rechaza_una_nota_credito_con_el_cude_equivocado() {
    let roto = tempfile::NamedTempFile::new().expect("archivo temporal");
    let xml = common::read_fixture("credit_note_type20.xml")
        .replace(common::CREDIT_NOTE_20_CUDE, &"0".repeat(96));
    std::fs::write(roto.path(), xml).expect("se escribe el temporal");

    let salida = validate_con_pin(roto.path())
        .assert()
        .code(EXIT_INVALID)
        .get_output()
        .stdout
        .clone();
    let texto = String::from_utf8(salida).expect("la salida es UTF-8");
    assert!(texto.contains("E-CUFE-001"), "salida: {texto}");
    assert!(
        texto.contains("CUDE"),
        "el mensaje debe hablar de CUDE, no de CUFE: {texto}"
    );
}

#[test]
fn sin_pin_validate_no_puede_juzgar_el_cude() {
    // Sin el secreto no hay con qué recalcular: la CLI solo revisa la forma. Es la
    // misma postura que ya tenía con la clave técnica, y `GET /salud` la declara
    // del lado del servicio.
    let roto = tempfile::NamedTempFile::new().expect("archivo temporal");
    let xml = common::read_fixture("credit_note_type20.xml")
        .replace(common::CREDIT_NOTE_20_CUDE, &"0".repeat(96));
    std::fs::write(roto.path(), xml).expect("se escribe el temporal");

    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    cmd.env(TECHNICAL_KEY_ENV, TEST_TECHNICAL_KEY)
        .env_remove(SOFTWARE_PIN_ENV)
        .arg("validate")
        .arg("--input")
        .arg(roto.path())
        .arg("--format")
        .arg("json")
        .assert()
        .success();
}

#[test]
fn el_pin_no_se_pasa_por_la_linea_de_comandos() {
    // Misma regla que la clave técnica: no existe `--software-pin <VALOR>`, porque
    // quedaría en el historial del shell y en la lista de procesos.
    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    cmd.arg("validate")
        .arg("--input")
        .arg(golden_path("minimal.xml"))
        .arg("--software-pin")
        .arg(common::TEST_SOFTWARE_PIN)
        .assert()
        .code(EXIT_USAGE);
}

#[test]
fn el_pin_se_puede_leer_de_un_archivo() {
    let archivo = tempfile::NamedTempFile::new().expect("archivo temporal");
    std::fs::write(archivo.path(), format!("{}\n", common::TEST_SOFTWARE_PIN))
        .expect("se escribe el PIN");

    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    cmd.env(TECHNICAL_KEY_ENV, TEST_TECHNICAL_KEY)
        .env_remove(SOFTWARE_PIN_ENV)
        .arg("validate")
        .arg("--input")
        .arg(fixture_path("credit_note_type20.xml"))
        .arg("--software-pin-file")
        .arg(archivo.path())
        .arg("--format")
        .arg("json")
        .assert()
        .success();
}

// ---------------------------------------------------------------------------
// `code`: el código que un documento debería llevar
// ---------------------------------------------------------------------------

#[test]
fn code_imprime_el_cufe_de_una_factura() {
    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    let salida = cmd
        .env(TECHNICAL_KEY_ENV, TEST_TECHNICAL_KEY)
        .arg("code")
        .arg("--input")
        .arg(golden_path("minimal.xml"))
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(
        String::from_utf8(salida).expect("UTF-8").trim(),
        common::MINIMAL_CUFE
    );
}

#[test]
fn code_imprime_el_cude_de_una_nota_credito() {
    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    let salida = cmd
        .env(SOFTWARE_PIN_ENV, common::TEST_SOFTWARE_PIN)
        .arg("code")
        .arg("--input")
        .arg(fixture_path("credit_note_type20.xml"))
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(
        String::from_utf8(salida).expect("UTF-8").trim(),
        common::CREDIT_NOTE_20_CUDE
    );
}

#[test]
fn code_sobre_una_nota_credito_sin_pin_dice_que_falta_el_pin() {
    // El mensaje nombra el secreto que falta. Pedir "la clave" cuando lo que hace
    // falta es el PIN manda a alguien a poner el secreto equivocado, que produce
    // un código bien formado y erróneo.
    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    let salida = cmd
        .env_remove(SOFTWARE_PIN_ENV)
        .env(TECHNICAL_KEY_ENV, TEST_TECHNICAL_KEY)
        .arg("code")
        .arg("--input")
        .arg(fixture_path("credit_note_type20.xml"))
        .assert()
        .code(EXIT_NO_KEY)
        .get_output()
        .stderr
        .clone();
    let texto = String::from_utf8(salida).expect("UTF-8");
    assert!(texto.contains("software PIN"), "stderr: {texto}");
}

#[test]
fn code_no_imprime_el_secreto() {
    let mut cmd = Command::cargo_bin("dian-ubl").expect("el binario se construye");
    let run = cmd
        .env(SOFTWARE_PIN_ENV, common::TEST_SOFTWARE_PIN)
        .arg("code")
        .arg("--input")
        .arg(fixture_path("credit_note_type20.xml"))
        .assert()
        .success();
    let salida = run.get_output();
    let todo = format!(
        "{}{}",
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    );
    assert!(!todo.contains(common::TEST_SOFTWARE_PIN), "salida: {todo}");
}
