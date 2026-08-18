//! CUFE tests: the input string first, the digest second.
//!
//! Order matters here. If `cufe_input_string` is right and the digest is wrong,
//! the bug is in the hashing; if the input string is wrong, no amount of staring
//! at SHA-384 will help. Every vector below therefore asserts on the string
//! before it asserts on the hash.

mod common;

use dian_ubl::cufe::{
    CUFE_LENGTH, Cufe, CufeError, TAX_CODE_ICA, TAX_CODE_INC, TAX_CODE_IVA, TECHNICAL_KEY_ENV,
    TechnicalKey, TechnicalKeyError, compute_cufe, cufe_input_string,
};
use dian_ubl::model::{Environment, IdentificationKind};
use dian_ubl::money::Money;

use common::{
    MINIMAL_CUFE, MIXED_RATES_CUFE, TEST_TECHNICAL_KEY, invoice_from_fixture, technical_key,
};

const MINIMAL_INPUT: &str = "SETP9900000012026-03-1510:30:00-05:0010000.00011900.00040.00030.0011900.00900373115800197268TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY2";

const MIXED_RATES_INPUT: &str = "SETP9900000022026-03-1510:30:00-05:00243209.850119000.00040.00030.00262209.85900373115800197268TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY2";

#[test]
fn tax_slot_codes_are_the_dian_ones() {
    assert_eq!(TAX_CODE_IVA, "01");
    assert_eq!(TAX_CODE_INC, "04");
    assert_eq!(TAX_CODE_ICA, "03");
    assert_eq!(CUFE_LENGTH, 96, "SHA-384 in hex is 96 characters");
    assert_eq!(TECHNICAL_KEY_ENV, "DIAN_TECHNICAL_KEY");
}

// ---------------------------------------------------------------------------
// Reference vectors
// ---------------------------------------------------------------------------

#[test]
fn minimal_fixture_produces_the_frozen_input_string_and_cufe() {
    let invoice = invoice_from_fixture("minimal.json");
    let totals = invoice.totals().expect("the fixture aggregates cleanly");
    let key = technical_key();

    let input = cufe_input_string(&invoice, &totals, &key).expect("the supplier is a NIT");
    assert_eq!(
        input, MINIMAL_INPUT,
        "the CUFE input string of minimal.json is frozen by the contract"
    );

    let cufe = compute_cufe(&invoice, &totals, &key).expect("the supplier is a NIT");
    assert_eq!(cufe.as_str(), MINIMAL_CUFE, "SHA-384 of the string above");
}

#[test]
fn mixed_rates_fixture_produces_the_frozen_input_string_and_cufe() {
    let invoice = invoice_from_fixture("mixed_rates.json");
    let totals = invoice.totals().expect("the fixture aggregates cleanly");
    let key = technical_key();

    let input = cufe_input_string(&invoice, &totals, &key).expect("the supplier is a NIT");
    assert_eq!(
        input, MIXED_RATES_INPUT,
        "the CUFE input string of mixed_rates.json is frozen by the contract"
    );

    let cufe = compute_cufe(&invoice, &totals, &key).expect("the supplier is a NIT");
    assert_eq!(cufe.as_str(), MIXED_RATES_CUFE);
}

#[test]
fn the_customer_number_carries_no_check_digit() {
    // The customer of minimal.json is the NIT 800197268-4. The CUFE field NumAdq
    // must be `800197268` and never `8001972684`; the same holds for NitOFE.
    let invoice = invoice_from_fixture("minimal.json");
    let totals = invoice.totals().expect("aggregation must succeed");
    let input = cufe_input_string(&invoice, &totals, &technical_key()).expect("supplier is a NIT");

    assert!(
        input.contains("900373115800197268"),
        "NitOFE and NumAdq must appear back to back without check digits, got: {input}"
    );
    assert!(
        !input.contains("9003731153"),
        "the supplier check digit must not leak into NitOFE: {input}"
    );
    assert!(
        !input.contains("8001972684"),
        "the customer check digit must not leak into NumAdq: {input}"
    );
}

#[test]
fn an_empty_series_leaves_only_the_number_in_numfac() {
    let mut invoice = invoice_from_fixture("minimal.json");
    invoice.series = String::new();
    let totals = invoice.totals().expect("aggregation must succeed");
    let input = cufe_input_string(&invoice, &totals, &technical_key()).expect("supplier is a NIT");
    assert!(
        input.starts_with("9900000012026-03-15"),
        "with no series NumFac is the bare number, no separator and no padding, got: {input}"
    );
}

#[test]
fn the_unused_tax_slots_are_literal_zeros() {
    let invoice = invoice_from_fixture("minimal.json");
    let totals = invoice.totals().expect("aggregation must succeed");
    let input = cufe_input_string(&invoice, &totals, &technical_key()).expect("supplier is a NIT");
    assert!(
        input.contains("011900.00040.00030.00"),
        "the IVA slot is followed by `04` + `0.00` (INC) and `03` + `0.00` (ICA), got: {input}"
    );
}

// ---------------------------------------------------------------------------
// Sensitivity
// ---------------------------------------------------------------------------

#[test]
fn one_centavo_changes_the_cufe() {
    let base = invoice_from_fixture("minimal.json");
    let key = technical_key();
    let base_cufe = compute_cufe(
        &base,
        &base.totals().expect("aggregation must succeed"),
        &key,
    )
    .expect("supplier is a NIT");

    let mut nudged = base.clone();
    nudged.lines[0].unit_price = nudged.lines[0]
        .unit_price
        .checked_add(Money::from_minor_units(1))
        .expect("no overflow");
    let nudged_cufe = compute_cufe(
        &nudged,
        &nudged.totals().expect("aggregation must succeed"),
        &key,
    )
    .expect("supplier is a NIT");

    assert_ne!(
        base_cufe, nudged_cufe,
        "raising the unit price by one centavo must change the CUFE"
    );
}

#[test]
fn the_environment_changes_the_cufe() {
    let mut invoice = invoice_from_fixture("minimal.json");
    let key = technical_key();
    let totals = invoice.totals().expect("aggregation must succeed");
    let test_cufe = compute_cufe(&invoice, &totals, &key).expect("supplier is a NIT");

    invoice.environment = Environment::Production;
    let production_input = cufe_input_string(&invoice, &totals, &key).expect("supplier is a NIT");
    assert!(
        production_input.ends_with('1'),
        "TipoAmbiente is the last field and is `1` in production, got: {production_input}"
    );
    let production_cufe = compute_cufe(&invoice, &totals, &key).expect("supplier is a NIT");
    assert_ne!(
        test_cufe, production_cufe,
        "the same invoice in production and in the test set must have different CUFEs"
    );
}

#[test]
fn a_different_key_changes_the_cufe() {
    let invoice = invoice_from_fixture("minimal.json");
    let totals = invoice.totals().expect("aggregation must succeed");
    let other = TechnicalKey::new("ANOTHER-SYNTHETIC-KEY").expect("a plain ASCII key is valid");
    let with_other = compute_cufe(&invoice, &totals, &other).expect("supplier is a NIT");
    assert_ne!(
        with_other.as_str(),
        MINIMAL_CUFE,
        "the technical key participates in the digest"
    );
}

#[test]
fn a_non_nit_supplier_cannot_produce_a_cufe() {
    let mut invoice = invoice_from_fixture("minimal.json");
    invoice.supplier.identification.kind = IdentificationKind::CitizenId;
    invoice.supplier.identification.check_digit = None;
    let totals = invoice.totals().expect("aggregation must succeed");

    // The check is on the supplier, not on the key: it must fire with a
    // perfectly good key in hand, which is what makes it a domain rule rather
    // than a side effect of key handling.
    assert_eq!(
        cufe_input_string(&invoice, &totals, &technical_key()),
        Err(CufeError::SupplierMustBeNit),
        "NitOFE is undefined when the issuer is not identified by a NIT"
    );
    assert_eq!(
        compute_cufe(&invoice, &totals, &technical_key()),
        Err(CufeError::SupplierMustBeNit)
    );
}

// ---------------------------------------------------------------------------
// Cufe::parse
// ---------------------------------------------------------------------------

#[test]
fn cufe_parse_accepts_exactly_96_lowercase_hex_characters() {
    let parsed = Cufe::parse(MINIMAL_CUFE).expect("the frozen CUFE must parse");
    assert_eq!(parsed.as_str(), MINIMAL_CUFE);
    assert_eq!(
        parsed.to_string(),
        MINIMAL_CUFE,
        "Display must be exactly as_str()"
    );
}

#[test]
fn cufe_parse_rejects_uppercase() {
    let shouted = MINIMAL_CUFE.to_uppercase();
    match Cufe::parse(&shouted) {
        Err(CufeError::NotAHexDigest(v)) => assert_eq!(v, shouted),
        other => panic!(
            "uppercase hex must be rejected so the CUFE has one canonical form, got {other:?}"
        ),
    }
}

#[test]
fn cufe_parse_rejects_wrong_lengths_and_non_hex() {
    let short = &MINIMAL_CUFE[..95];
    let long = format!("{MINIMAL_CUFE}a");
    let non_hex = format!("{}z", &MINIMAL_CUFE[..95]);
    for candidate in [short, long.as_str(), non_hex.as_str(), ""] {
        assert!(
            matches!(Cufe::parse(candidate), Err(CufeError::NotAHexDigest(_))),
            "`{}...` ({} chars) must be rejected as a digest",
            &candidate.chars().take(8).collect::<String>(),
            candidate.len()
        );
    }
}

// ---------------------------------------------------------------------------
// TechnicalKey: validation
// ---------------------------------------------------------------------------

#[test]
fn technical_key_accepts_the_frozen_synthetic_key() {
    let key = TechnicalKey::new(TEST_TECHNICAL_KEY).expect("plain ASCII, no whitespace");
    assert_eq!(key.expose(), TEST_TECHNICAL_KEY);
}

#[test]
fn technical_key_rejects_empty_whitespace_and_over_long_input() {
    assert_eq!(TechnicalKey::new(""), Err(TechnicalKeyError::Empty));
    for whitespaced in ["abc def", "a\n", "\tabc", "abc ", " abc"] {
        assert_eq!(
            TechnicalKey::new(whitespaced),
            Err(TechnicalKeyError::InvalidCharacters),
            "`{whitespaced:?}` contains whitespace; TechnicalKey::new does NOT trim"
        );
    }
    assert_eq!(
        TechnicalKey::new("a\u{0007}b"),
        Err(TechnicalKeyError::InvalidCharacters),
        "ASCII control characters are rejected too"
    );
    TechnicalKey::new("x".repeat(TechnicalKey::MAX_LENGTH))
        .expect("exactly MAX_LENGTH characters must be accepted");
    assert_eq!(
        TechnicalKey::new("x".repeat(TechnicalKey::MAX_LENGTH + 1)),
        Err(TechnicalKeyError::TooLong { max: 200 }),
        "one character over the limit must be refused"
    );
}

// ---------------------------------------------------------------------------
// TechnicalKey: it must not leak
// ---------------------------------------------------------------------------

/// A struct that merely *contains* a key and derives `Debug`. This is exactly
/// how a secret escapes in real code: nobody prints the key, they print the
/// struct that holds it.
#[derive(Debug)]
struct Envelope {
    label: &'static str,
    key: TechnicalKey,
}

#[test]
fn debug_and_display_redact_the_key() {
    let key = technical_key();
    let debug = format!("{key:?}");
    let display = format!("{key}");

    assert_eq!(debug, "TechnicalKey(<redacted>)");
    assert_eq!(display, "TechnicalKey(<redacted>)");
    assert!(
        !debug.contains(TEST_TECHNICAL_KEY),
        "Debug leaked the key: {debug}"
    );
    assert!(
        !display.contains(TEST_TECHNICAL_KEY),
        "Display leaked the key: {display}"
    );
    // A fragment check as well, in case only part of the key were shown.
    assert!(
        !debug.contains("NOT-A-REAL"),
        "Debug leaked a fragment of the key: {debug}"
    );
}

#[test]
fn a_derived_debug_on_a_containing_struct_does_not_leak_either() {
    let envelope = Envelope {
        label: "resolucion",
        key: technical_key(),
    };
    assert_eq!(envelope.label, "resolucion", "the plain field is readable");
    assert_eq!(
        envelope.key.expose(),
        TEST_TECHNICAL_KEY,
        "the key is still reachable on purpose, through expose() and nowhere else"
    );

    let rendered = format!("{envelope:?}");
    assert!(
        rendered.contains("resolucion"),
        "the harmless field is still printed: {rendered}"
    );
    assert!(
        !rendered.contains(TEST_TECHNICAL_KEY),
        "a #[derive(Debug)] struct holding a TechnicalKey must not print it: {rendered}"
    );
    assert!(
        rendered.contains("<redacted>"),
        "the redaction must be visible so nobody wonders where the field went: {rendered}"
    );
}

// ---------------------------------------------------------------------------
// TechnicalKey: file and environment sources
// ---------------------------------------------------------------------------

#[test]
fn from_file_trims_surrounding_whitespace() {
    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let path = dir.path().join("technical.key");
    std::fs::write(&path, format!("  {TEST_TECHNICAL_KEY}\n"))
        .expect("the key file must be written");

    let key = TechnicalKey::from_file(&path).expect("a padded file must still yield the key");
    assert_eq!(
        key.expose(),
        TEST_TECHNICAL_KEY,
        "from_file trims ASCII whitespace, unlike TechnicalKey::new"
    );
}

#[test]
fn from_file_reports_a_missing_file_as_io_error() {
    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let missing = dir.path().join("does-not-exist.key");
    let err = TechnicalKey::from_file(&missing).expect_err("a missing file must be an io::Error");
    assert_eq!(
        err.kind(),
        std::io::ErrorKind::NotFound,
        "the io::Error must say the file is not there"
    );
}

// The `from_env` tests re-execute this very test binary with a controlled
// environment. `std::env::set_var` is `unsafe` in edition 2024 and racy across
// the test threads, and this crate forbids `unsafe_code` in every target, so a
// child process is the only sound way to pin the behaviour down.

fn run_probe(test_name: &str, key_value: Option<&str>) -> std::process::Output {
    let exe = std::env::current_exe().expect("the test binary must know its own path");
    let mut cmd = std::process::Command::new(exe);
    cmd.args([
        test_name,
        "--exact",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ]);
    match key_value {
        Some(v) => cmd.env(TECHNICAL_KEY_ENV, v),
        None => cmd.env_remove(TECHNICAL_KEY_ENV),
    };
    cmd.output()
        .expect("re-executing the test binary must succeed")
}

#[test]
#[ignore = "probe re-executed by from_env_reads_the_variable with a controlled environment"]
fn probe_env_present() {
    let key = TechnicalKey::from_env().expect("DIAN_TECHNICAL_KEY is set for this probe");
    assert_eq!(key.expose(), TEST_TECHNICAL_KEY);
}

#[test]
#[ignore = "probe re-executed by from_env_trims_a_trailing_newline"]
fn probe_env_trailing_newline() {
    let key = TechnicalKey::from_env()
        .expect("a trailing newline must be trimmed, unlike in TechnicalKey::new");
    assert_eq!(key.expose(), TEST_TECHNICAL_KEY);
}

#[test]
#[ignore = "probe re-executed by from_env_reports_a_missing_variable"]
fn probe_env_absent() {
    assert_eq!(
        TechnicalKey::from_env(),
        Err(TechnicalKeyError::MissingEnv(
            "DIAN_TECHNICAL_KEY".to_owned()
        )),
        "an absent variable must name itself in the error"
    );
}

fn assert_probe_passes(test_name: &str, key_value: Option<&str>) {
    let output = run_probe(test_name, key_value);
    assert!(
        output.status.success(),
        "probe `{test_name}` failed.\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("1 passed"),
        "probe `{test_name}` did not actually run; harness said:\n{stdout}"
    );
}

#[test]
fn from_env_reads_the_variable() {
    assert_probe_passes("probe_env_present", Some(TEST_TECHNICAL_KEY));
}

#[test]
fn from_env_trims_a_trailing_newline() {
    assert_probe_passes(
        "probe_env_trailing_newline",
        Some(&format!("{TEST_TECHNICAL_KEY}\n")),
    );
}

#[test]
fn from_env_reports_a_missing_variable() {
    assert_probe_passes("probe_env_absent", None);
}
