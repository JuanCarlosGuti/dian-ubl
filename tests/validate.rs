//! Tests for the accumulating validator and its report type.
//!
//! The single most important property here is that the validator does not stop
//! at the first problem. A test that only asserts `!report.is_empty()` cannot
//! tell "found one error" from "found all eleven", so every assertion below is
//! on the complete, ordered list of `(path, code)` pairs.

mod common;

use dian_ubl::model::{IdentificationKind, LineTax};
use dian_ubl::money::Money;
use dian_ubl::validate::{
    MAX_ISSUE_YEAR, MIN_ISSUE_YEAR, SUPPORTED_IVA_RATES, TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS,
    ValidInvoice, ValidationCode, ValidationError, ValidationReport, validate_invoice,
};
use time::macros::{date, offset};

use common::{
    MINIMAL_CUFE, invoice_from_fixture, iva_line, money, qty, rate, technical_key, valid_invoice,
};

const SUPPLIER_COMPANY_ID: &str = "/Invoice/AccountingSupplierParty/Party/PartyTaxScheme/CompanyID";
const CUSTOMER_COMPANY_ID: &str = "/Invoice/AccountingCustomerParty/Party/PartyTaxScheme/CompanyID";
const SUPPLIER_NAME: &str =
    "/Invoice/AccountingSupplierParty/Party/PartyTaxScheme/RegistrationName";
const CUSTOMER_NAME: &str =
    "/Invoice/AccountingCustomerParty/Party/PartyTaxScheme/RegistrationName";
const SUPPLIER_COUNTRY: &str =
    "/Invoice/AccountingSupplierParty/Party/PhysicalLocation/Address/Country/IdentificationCode";
const SUPPLIER_CITY: &str = "/Invoice/AccountingSupplierParty/Party/PhysicalLocation/Address/ID";
const SUPPLIER_DEPARTMENT: &str =
    "/Invoice/AccountingSupplierParty/Party/PhysicalLocation/Address/CountrySubentityCode";
const SUPPLIER_EMAIL: &str = "/Invoice/AccountingSupplierParty/Party/Contact/ElectronicMail";

/// The `(path, code)` pairs of a report, in report order.
fn pairs(report: &ValidationReport) -> Vec<(String, ValidationCode)> {
    report
        .errors()
        .iter()
        .map(|e| (e.path.clone(), e.code))
        .collect()
}

/// Renders a report for a failure message: without this, a mismatch prints two
/// opaque vectors and tells you nothing about what actually went wrong.
fn render(report: &ValidationReport) -> String {
    if report.is_empty() {
        return "<empty report>".to_owned();
    }
    report
        .errors()
        .iter()
        .map(|e| format!("  {} [{}] {}", e.path, e.code, e.message))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_pairs(report: &ValidationReport, expected: &[(&str, ValidationCode)]) {
    let actual = pairs(report);
    let expected: Vec<(String, ValidationCode)> = expected
        .iter()
        .map(|(p, c)| ((*p).to_owned(), *c))
        .collect();
    assert_eq!(
        actual,
        expected,
        "the report does not carry exactly the expected (path, code) pairs.\nreport was:\n{}",
        render(report)
    );
}

// ---------------------------------------------------------------------------
// ValidationCode: the string form is part of the public contract
// ---------------------------------------------------------------------------

/// Every variant with its frozen string. Adding a code without adding it here is
/// a deliberate speed bump: the string appears in golden files and in the CLI.
const CODE_STRINGS: [(ValidationCode, &str); 34] = [
    (ValidationCode::InvalidNumber, "E-ID-001"),
    (ValidationCode::InvalidSeries, "E-ID-002"),
    (ValidationCode::NitNotNumeric, "E-NIT-001"),
    (ValidationCode::NitCheckDigitMismatch, "E-NIT-002"),
    (ValidationCode::NitTooLong, "E-NIT-003"),
    (ValidationCode::PartyNameEmpty, "E-PARTY-001"),
    (ValidationCode::SupplierMustBeNit, "E-PARTY-002"),
    (ValidationCode::InvalidCountryCode, "E-PARTY-003"),
    (ValidationCode::InvalidDaneCode, "E-PARTY-004"),
    (ValidationCode::InvalidEmail, "E-PARTY-005"),
    (ValidationCode::NoLines, "E-LINE-001"),
    (ValidationCode::NonPositiveQuantity, "E-LINE-002"),
    (ValidationCode::NegativeUnitPrice, "E-LINE-003"),
    (ValidationCode::EmptyDescription, "E-LINE-004"),
    (ValidationCode::NegativeAllowance, "E-LINE-005"),
    (ValidationCode::AllowanceExceedsLine, "E-LINE-006"),
    (ValidationCode::UnsupportedIvaRate, "E-LINE-007"),
    (ValidationCode::EmptyUnitCode, "E-LINE-008"),
    (ValidationCode::LineExtensionMismatch, "E-TOTAL-001"),
    (ValidationCode::TaxInclusiveMismatch, "E-TOTAL-002"),
    (ValidationCode::PayableAmountMismatch, "E-TOTAL-003"),
    (ValidationCode::TaxSubtotalMismatch, "E-TOTAL-004"),
    (ValidationCode::TaxTotalMismatch, "E-TOTAL-005"),
    (ValidationCode::MonetaryOverflow, "E-TOTAL-006"),
    (ValidationCode::UnsupportedCurrency, "E-DOC-001"),
    (ValidationCode::IssueDateOutOfRange, "E-DOC-002"),
    (ValidationCode::InvalidTimeOffset, "E-DOC-003"),
    (ValidationCode::MissingDueDate, "E-DOC-004"),
    (ValidationCode::CufeMismatch, "E-CUFE-001"),
    (ValidationCode::MalformedCufe, "E-CUFE-002"),
    (ValidationCode::MalformedXml, "E-XML-001"),
    (ValidationCode::MissingElement, "E-XML-002"),
    (ValidationCode::UnexpectedRoot, "E-XML-003"),
    (ValidationCode::UnreadableAmount, "E-XML-004"),
];

#[test]
fn every_validation_code_has_its_frozen_string() {
    for (code, text) in CODE_STRINGS {
        assert_eq!(
            code.as_str(),
            text,
            "{code:?} must render as `{text}` in reports and golden files"
        );
        assert_eq!(
            code.to_string(),
            text,
            "Display must be exactly as_str() for {code:?}"
        );
    }
}

#[test]
fn validation_code_strings_are_unique() {
    let mut seen: Vec<&str> = CODE_STRINGS.iter().map(|(_, s)| *s).collect();
    seen.sort_unstable();
    let before = seen.len();
    seen.dedup();
    assert_eq!(
        seen.len(),
        before,
        "two validation codes share a string form, so a report is ambiguous"
    );
}

#[test]
fn validator_constants_match_the_contract() {
    assert_eq!(TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS, 100, "COP 1.00");
    assert_eq!(MIN_ISSUE_YEAR, 2019);
    assert_eq!(MAX_ISSUE_YEAR, 2099);
    assert_eq!(SUPPORTED_IVA_RATES, ["0", "5", "19"]);
}

// ---------------------------------------------------------------------------
// ValidationError / ValidationReport plumbing
// ---------------------------------------------------------------------------

fn error(path: &str, code: ValidationCode, message: &str) -> ValidationError {
    ValidationError {
        path: path.to_owned(),
        code,
        message: message.to_owned(),
    }
}

#[test]
fn validation_error_display_is_path_code_message() {
    let e = error(
        "/Invoice/InvoiceLine[2]/InvoicedQuantity",
        ValidationCode::NonPositiveQuantity,
        "quantity must be strictly positive, got `0`",
    );
    assert_eq!(
        e.to_string(),
        "/Invoice/InvoiceLine[2]/InvoicedQuantity: [E-LINE-002] quantity must be strictly positive, got `0`"
    );
}

#[test]
fn report_orders_by_path_then_code_regardless_of_insertion_order() {
    let a = error("/Invoice/ID", ValidationCode::InvalidNumber, "bad number");
    let b = error("/Invoice/ID", ValidationCode::InvalidSeries, "bad series");
    let c = error(
        "/Invoice/DocumentCurrencyCode",
        ValidationCode::UnsupportedCurrency,
        "bad currency",
    );

    let mut forward = ValidationReport::new();
    forward.push(a.clone());
    forward.push(b.clone());
    forward.push(c.clone());

    let mut backward = ValidationReport::new();
    backward.push(c.clone());
    backward.push(b.clone());
    backward.push(a.clone());

    assert_eq!(
        forward.errors(),
        backward.errors(),
        "the report order must not depend on the order the rules ran in"
    );
    assert_eq!(
        forward.errors(),
        [c, a, b].as_slice(),
        "sorted by path first (`/Invoice/DocumentCurrencyCode` < `/Invoice/ID`), then by code"
    );
}

#[test]
fn report_extend_and_from_iterator_agree_with_push() {
    let a = error("/Invoice/ID", ValidationCode::InvalidNumber, "bad number");
    let b = error(
        "/Invoice/DocumentCurrencyCode",
        ValidationCode::UnsupportedCurrency,
        "bad currency",
    );

    let mut pushed = ValidationReport::new();
    pushed.push(a.clone());
    pushed.push(b.clone());

    let mut extended = ValidationReport::new();
    extended.push(a.clone());
    let mut other = ValidationReport::new();
    other.push(b.clone());
    extended.extend(other);

    let collected: ValidationReport = vec![a.clone(), b.clone()].into_iter().collect();

    assert_eq!(pushed, extended, "extend must behave like repeated pushes");
    assert_eq!(pushed, collected, "FromIterator must behave the same way");
    assert_eq!(pushed.len(), 2);
    assert!(!pushed.is_empty());
    assert!(!pushed.is_valid());
    assert_eq!(
        pushed.codes(),
        vec![
            ValidationCode::UnsupportedCurrency,
            ValidationCode::InvalidNumber
        ],
        "codes() follows the report order, not the insertion order"
    );
    assert_eq!(pushed.clone().into_errors(), vec![b, a]);
}

#[test]
fn an_empty_report_is_valid_and_renders_as_nothing() {
    let empty = ValidationReport::new();
    assert!(empty.is_empty());
    assert!(empty.is_valid());
    assert_eq!(empty.len(), 0);
    assert_eq!(
        empty.to_string(),
        "",
        "an empty report must render as the empty string, not as a blank line"
    );
    assert_eq!(
        ValidationReport::default(),
        empty,
        "Default must be the empty report"
    );
}

#[test]
fn report_display_puts_one_error_per_line_with_no_trailing_newline() {
    let mut report = ValidationReport::new();
    report.push(error(
        "/Invoice/ID",
        ValidationCode::InvalidNumber,
        "invoice number `99A0001` must contain digits only",
    ));
    report.push(error(
        "/Invoice/DocumentCurrencyCode",
        ValidationCode::UnsupportedCurrency,
        "unsupported currency `USD`",
    ));
    let rendered = report.to_string();
    assert_eq!(
        rendered,
        "/Invoice/DocumentCurrencyCode: [E-DOC-001] unsupported currency `USD`\n\
         /Invoice/ID: [E-ID-001] invoice number `99A0001` must contain digits only"
    );
    assert!(
        !rendered.ends_with('\n'),
        "the caller adds the newline; the report must not, or the CLI prints a blank line"
    );
}

#[test]
fn report_to_json_is_a_single_line_with_a_fixed_key_order() {
    // A textual comparison on purpose: the key order (`code`, `path`, `message`)
    // is part of the CLI contract and a serde_json::Value comparison would not
    // see it at all.
    assert_eq!(
        ValidationReport::new().to_json(),
        r#"{"valid":true,"error_count":0,"errors":[]}"#,
        "an empty report is still a complete JSON document"
    );

    let mut report = ValidationReport::new();
    report.push(error(
        "/Invoice/ID",
        ValidationCode::InvalidNumber,
        "invoice number `99A0001` must contain digits only",
    ));
    report.push(error(
        "/Invoice/DocumentCurrencyCode",
        ValidationCode::UnsupportedCurrency,
        "unsupported currency `USD`",
    ));
    assert_eq!(
        report.to_json(),
        concat!(
            r#"{"valid":false,"error_count":2,"errors":["#,
            r#"{"code":"E-DOC-001","path":"/Invoice/DocumentCurrencyCode","message":"unsupported currency `USD`"},"#,
            r#"{"code":"E-ID-001","path":"/Invoice/ID","message":"invoice number `99A0001` must contain digits only"}"#,
            r#"]}"#
        )
    );
    assert!(
        !report.to_json().contains('\n'),
        "to_json must stay on one line so it is greppable"
    );
}

// ---------------------------------------------------------------------------
// validate_invoice: the happy path
// ---------------------------------------------------------------------------

#[test]
fn the_reference_fixtures_are_valid() {
    for fixture in ["minimal.json", "mixed_rates.json"] {
        let invoice = invoice_from_fixture(fixture);
        let report = validate_invoice(&invoice);
        assert!(
            report.is_empty(),
            "`{fixture}` must validate cleanly, but the report said:\n{}",
            render(&report)
        );
    }
}

#[test]
fn the_hand_built_valid_invoice_matches_the_minimal_fixture() {
    // Guards the helper itself: every negative test below mutates this value, so
    // if it drifted away from the fixture the negative tests would be testing
    // something else than they claim.
    assert_eq!(
        valid_invoice(),
        invoice_from_fixture("minimal.json"),
        "tests/common's valid_invoice() must stay in sync with tests/fixtures/minimal.json"
    );
}

// ---------------------------------------------------------------------------
// validate_invoice: the accumulation contract
// ---------------------------------------------------------------------------

#[test]
fn the_invalid_fixture_reports_exactly_eleven_errors_in_a_fixed_order() {
    let invoice = invoice_from_fixture("invalid_many_errors.json");
    let report = validate_invoice(&invoice);
    assert_pairs(
        &report,
        &[
            (CUSTOMER_NAME, ValidationCode::PartyNameEmpty),
            (SUPPLIER_COMPANY_ID, ValidationCode::NitCheckDigitMismatch),
            (
                "/Invoice/DocumentCurrencyCode",
                ValidationCode::UnsupportedCurrency,
            ),
            ("/Invoice/ID", ValidationCode::InvalidNumber),
            ("/Invoice/ID", ValidationCode::InvalidSeries),
            (
                "/Invoice/InvoiceLine[1]/InvoicedQuantity",
                ValidationCode::NonPositiveQuantity,
            ),
            (
                "/Invoice/InvoiceLine[1]/InvoicedQuantity@unitCode",
                ValidationCode::EmptyUnitCode,
            ),
            (
                "/Invoice/InvoiceLine[1]/Item/Description",
                ValidationCode::EmptyDescription,
            ),
            (
                "/Invoice/InvoiceLine[1]/Price/PriceAmount",
                ValidationCode::NegativeUnitPrice,
            ),
            (
                "/Invoice/InvoiceLine[1]/TaxTotal/TaxSubtotal/TaxCategory/Percent",
                ValidationCode::UnsupportedIvaRate,
            ),
            ("/Invoice/IssueDate", ValidationCode::IssueDateOutOfRange),
        ],
    );
    assert_eq!(report.len(), 11, "the fixture is frozen at eleven problems");
}

#[test]
fn one_broken_line_yields_five_errors_not_one() {
    // The no-short-circuit contract, stated as narrowly as possible: line 1 of
    // the invalid fixture is wrong in five independent ways.
    let invoice = invoice_from_fixture("invalid_many_errors.json");
    let report = validate_invoice(&invoice);
    let line_codes: Vec<ValidationCode> = report
        .errors()
        .iter()
        .filter(|e| e.path.starts_with("/Invoice/InvoiceLine[1]"))
        .map(|e| e.code)
        .collect();
    assert_eq!(
        line_codes,
        vec![
            ValidationCode::NonPositiveQuantity,
            ValidationCode::EmptyUnitCode,
            ValidationCode::EmptyDescription,
            ValidationCode::NegativeUnitPrice,
            ValidationCode::UnsupportedIvaRate,
        ],
        "a single line with five problems must produce five errors.\nreport was:\n{}",
        render(&report)
    );
}

#[test]
fn error_messages_quote_the_offending_value() {
    let invoice = invoice_from_fixture("invalid_many_errors.json");
    let report = validate_invoice(&invoice);
    let currency = report
        .errors()
        .iter()
        .find(|e| e.code == ValidationCode::UnsupportedCurrency)
        .expect("the fixture uses USD");
    assert!(
        currency.message.contains("`USD`"),
        "the message must inline the offending value between backticks, got: {}",
        currency.message
    );
    assert!(
        !currency.message.is_empty(),
        "an error without a message is not actionable"
    );
}

#[test]
fn line_indices_are_one_based() {
    // The off-by-one most likely to slip through: three lines, the middle one is
    // broken, and it must be reported as InvoiceLine[2].
    let mut invoice = valid_invoice();
    invoice.lines = vec![
        iva_line("First", "1", "100.00", "19"),
        iva_line("Second", "0", "100.00", "19"),
        iva_line("Third", "1", "100.00", "19"),
    ];
    let report = validate_invoice(&invoice);
    assert_pairs(
        &report,
        &[(
            "/Invoice/InvoiceLine[2]/InvoicedQuantity",
            ValidationCode::NonPositiveQuantity,
        )],
    );
}

// ---------------------------------------------------------------------------
// Document identity
// ---------------------------------------------------------------------------

#[test]
fn invoice_number_must_be_digits_only() {
    for bad in ["", "99A0001", "990-000", "99 0001", "9.9"] {
        let mut invoice = valid_invoice();
        invoice.number = bad.to_owned();
        assert_pairs(
            &validate_invoice(&invoice),
            &[("/Invoice/ID", ValidationCode::InvalidNumber)],
        );
    }
}

#[test]
fn series_must_be_at_most_four_uppercase_alphanumerics() {
    for good in ["", "SETP", "A", "AB12", "0000"] {
        let mut invoice = valid_invoice();
        invoice.series = good.to_owned();
        let report = validate_invoice(&invoice);
        assert!(
            report.is_empty(),
            "series `{good}` must be accepted, report said:\n{}",
            render(&report)
        );
    }
    for bad in ["SETPX", "setp", "SE-P", "SE P", "SET."] {
        let mut invoice = valid_invoice();
        invoice.series = bad.to_owned();
        assert_pairs(
            &validate_invoice(&invoice),
            &[("/Invoice/ID", ValidationCode::InvalidSeries)],
        );
    }
}

// ---------------------------------------------------------------------------
// Parties
// ---------------------------------------------------------------------------

#[test]
fn a_supplier_that_is_not_a_nit_is_reported_once() {
    let mut invoice = valid_invoice();
    invoice.supplier.identification.kind = IdentificationKind::CitizenId;
    invoice.supplier.identification.check_digit = None;
    assert_pairs(
        &validate_invoice(&invoice),
        &[(SUPPLIER_COMPANY_ID, ValidationCode::SupplierMustBeNit)],
    );
}

#[test]
fn a_customer_that_is_not_a_nit_is_perfectly_fine() {
    let mut invoice = valid_invoice();
    invoice.customer.identification.kind = IdentificationKind::CitizenId;
    invoice.customer.identification.number = "1020304050".to_owned();
    invoice.customer.identification.check_digit = None;
    let report = validate_invoice(&invoice);
    assert!(
        report.is_empty(),
        "only the issuer is required to be a NIT, report said:\n{}",
        render(&report)
    );
}

#[test]
fn a_missing_check_digit_on_a_nit_is_a_mismatch() {
    let mut invoice = valid_invoice();
    invoice.supplier.identification.check_digit = None;
    assert_pairs(
        &validate_invoice(&invoice),
        &[(SUPPLIER_COMPANY_ID, ValidationCode::NitCheckDigitMismatch)],
    );
}

#[test]
fn a_wrong_check_digit_is_reported_on_either_party() {
    let mut invoice = valid_invoice();
    invoice.supplier.identification.check_digit = Some(9);
    assert_pairs(
        &validate_invoice(&invoice),
        &[(SUPPLIER_COMPANY_ID, ValidationCode::NitCheckDigitMismatch)],
    );

    let mut invoice = valid_invoice();
    invoice.customer.identification.check_digit = Some(0);
    assert_pairs(
        &validate_invoice(&invoice),
        &[(CUSTOMER_COMPANY_ID, ValidationCode::NitCheckDigitMismatch)],
    );
}

#[test]
fn a_non_numeric_identification_number_is_reported() {
    let mut invoice = valid_invoice();
    invoice.supplier.identification.number = "9003A3115".to_owned();
    let report = validate_invoice(&invoice);
    // Interpretation: with a non-numeric number the check digit cannot be
    // recomputed, so whether E-NIT-002 accompanies E-NIT-001 is left open. What
    // is not open is that E-NIT-001 must be there, on the CompanyID path.
    assert!(
        report
            .errors()
            .iter()
            .any(|e| e.path == SUPPLIER_COMPANY_ID && e.code == ValidationCode::NitNotNumeric),
        "a letter inside the identification number must raise E-NIT-001, report said:\n{}",
        render(&report)
    );
}

#[test]
fn an_over_long_nit_is_reported() {
    let mut invoice = valid_invoice();
    invoice.supplier.identification.number = "1234567890123456".to_owned();
    let report = validate_invoice(&invoice);
    assert!(
        report
            .errors()
            .iter()
            .any(|e| e.path == SUPPLIER_COMPANY_ID && e.code == ValidationCode::NitTooLong),
        "16 digits must raise E-NIT-003, report said:\n{}",
        render(&report)
    );
}

#[test]
fn a_blank_registration_name_is_empty_after_trimming() {
    for blank in ["", "   ", "\t", " \n "] {
        let mut invoice = valid_invoice();
        invoice.supplier.name = blank.to_owned();
        assert_pairs(
            &validate_invoice(&invoice),
            &[(SUPPLIER_NAME, ValidationCode::PartyNameEmpty)],
        );
    }
}

#[test]
fn the_country_code_must_be_two_uppercase_letters() {
    for bad in ["", "C", "COL", "co", "C0", "CO "] {
        let mut invoice = valid_invoice();
        invoice.supplier.address.country_code = bad.to_owned();
        assert_pairs(
            &validate_invoice(&invoice),
            &[(SUPPLIER_COUNTRY, ValidationCode::InvalidCountryCode)],
        );
    }
}

#[test]
fn a_bad_city_and_a_bad_department_code_are_two_separate_errors() {
    let mut invoice = valid_invoice();
    invoice.supplier.address.city_code = "1100".to_owned();
    invoice.supplier.address.department_code = "110".to_owned();
    // Both errors share a code, so the report order is decided by the path:
    // `.../Address/CountrySubentityCode` sorts before `.../Address/ID`. The
    // original expectation listed them the other way round, which contradicts
    // the `(path, code)` ordering the README and every other test rely on.
    assert_pairs(
        &validate_invoice(&invoice),
        &[
            (SUPPLIER_DEPARTMENT, ValidationCode::InvalidDaneCode),
            (SUPPLIER_CITY, ValidationCode::InvalidDaneCode),
        ],
    );
}

#[test]
fn email_validation_accepts_the_simple_shape_and_rejects_the_rest() {
    let mut invoice = valid_invoice();
    invoice.supplier.email = Some("a@b".to_owned());
    let report = validate_invoice(&invoice);
    assert!(
        report.is_empty(),
        "`a@b` has one `@` between non-empty parts and must pass, report said:\n{}",
        render(&report)
    );

    let mut invoice = valid_invoice();
    invoice.supplier.email = None;
    assert!(
        validate_invoice(&invoice).is_empty(),
        "an absent e-mail is not an error"
    );

    for bad in ["a@", "@b", "ab", "a@b@c", "@", ""] {
        let mut invoice = valid_invoice();
        invoice.supplier.email = Some(bad.to_owned());
        assert_pairs(
            &validate_invoice(&invoice),
            &[(SUPPLIER_EMAIL, ValidationCode::InvalidEmail)],
        );
    }
}

// ---------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------

#[test]
fn an_invoice_without_lines_is_reported_on_the_document() {
    let mut invoice = valid_invoice();
    invoice.lines.clear();
    assert_pairs(
        &validate_invoice(&invoice),
        &[("/Invoice", ValidationCode::NoLines)],
    );
}

#[test]
fn a_non_positive_quantity_is_reported() {
    for bad in ["0", "-1", "-0.000001"] {
        let mut invoice = valid_invoice();
        invoice.lines[0].quantity = qty(bad);
        let report = validate_invoice(&invoice);
        assert!(
            report
                .errors()
                .iter()
                .any(|e| e.code == ValidationCode::NonPositiveQuantity
                    && e.path == "/Invoice/InvoiceLine[1]/InvoicedQuantity"),
            "quantity `{bad}` must raise E-LINE-002, report said:\n{}",
            render(&report)
        );
    }
}

#[test]
fn a_negative_unit_price_is_reported_but_a_zero_one_is_not() {
    let mut invoice = valid_invoice();
    invoice.lines[0].unit_price = money("-0.01");
    assert_pairs(
        &validate_invoice(&invoice),
        &[(
            "/Invoice/InvoiceLine[1]/Price/PriceAmount",
            ValidationCode::NegativeUnitPrice,
        )],
    );

    let mut invoice = valid_invoice();
    invoice.lines[0].unit_price = Money::ZERO;
    assert!(
        validate_invoice(&invoice).is_empty(),
        "a zero unit price is unusual but legal; only negative prices are rejected"
    );
}

#[test]
fn a_blank_description_and_a_blank_unit_code_are_reported() {
    let mut invoice = valid_invoice();
    invoice.lines[0].description = "   ".to_owned();
    invoice.lines[0].unit_code = " ".to_owned();
    assert_pairs(
        &validate_invoice(&invoice),
        &[
            (
                "/Invoice/InvoiceLine[1]/InvoicedQuantity@unitCode",
                ValidationCode::EmptyUnitCode,
            ),
            (
                "/Invoice/InvoiceLine[1]/Item/Description",
                ValidationCode::EmptyDescription,
            ),
        ],
    );
}

#[test]
fn an_allowance_larger_than_the_gross_amount_is_reported() {
    let mut invoice = valid_invoice();
    // gross = 10 x 1000.00 = 10000.00
    invoice.lines[0].allowance = money("10000.01");
    assert_pairs(
        &validate_invoice(&invoice),
        &[(
            "/Invoice/InvoiceLine[1]/AllowanceCharge/Amount",
            ValidationCode::AllowanceExceedsLine,
        )],
    );

    let mut invoice = valid_invoice();
    invoice.lines[0].allowance = money("10000.00");
    assert!(
        validate_invoice(&invoice).is_empty(),
        "an allowance equal to the gross amount is allowed; only strictly greater is not"
    );
}

#[test]
fn a_negative_allowance_does_not_also_raise_the_exceeds_rule() {
    // With a negative gross a negative allowance is arithmetically "greater than
    // the line", so without the guard this input would raise both E-LINE-005 and
    // E-LINE-006. The contract says the second one is suppressed.
    let mut invoice = valid_invoice();
    invoice.lines[0].unit_price = money("-100.00");
    invoice.lines[0].quantity = qty("1");
    invoice.lines[0].allowance = money("-50.00");
    let report = validate_invoice(&invoice);
    assert_pairs(
        &report,
        &[
            (
                "/Invoice/InvoiceLine[1]/AllowanceCharge/Amount",
                ValidationCode::NegativeAllowance,
            ),
            (
                "/Invoice/InvoiceLine[1]/Price/PriceAmount",
                ValidationCode::NegativeUnitPrice,
            ),
        ],
    );
    assert!(
        !report
            .codes()
            .contains(&ValidationCode::AllowanceExceedsLine),
        "E-LINE-006 must stay quiet once E-LINE-005 fired, report said:\n{}",
        render(&report)
    );
}

#[test]
fn only_the_supported_iva_rates_are_accepted() {
    for supported in SUPPORTED_IVA_RATES {
        let mut invoice = valid_invoice();
        invoice.lines[0].tax = LineTax::Iva {
            rate: rate(supported),
        };
        let report = validate_invoice(&invoice);
        assert!(
            report.is_empty(),
            "rate `{supported}` is supported, report said:\n{}",
            render(&report)
        );
    }
    for unsupported in ["7", "16", "19.5", "-19", "100"] {
        let mut invoice = valid_invoice();
        invoice.lines[0].tax = LineTax::Iva {
            rate: rate(unsupported),
        };
        assert_pairs(
            &validate_invoice(&invoice),
            &[(
                "/Invoice/InvoiceLine[1]/TaxTotal/TaxSubtotal/TaxCategory/Percent",
                ValidationCode::UnsupportedIvaRate,
            )],
        );
    }
}

#[test]
fn an_excluded_line_never_raises_the_rate_rule() {
    let mut invoice = valid_invoice();
    invoice.lines[0].tax = LineTax::Excluded;
    let report = validate_invoice(&invoice);
    assert!(
        report.is_empty(),
        "an excluded line has no rate to check, report said:\n{}",
        render(&report)
    );
}

// ---------------------------------------------------------------------------
// Document-level rules
// ---------------------------------------------------------------------------

#[test]
fn only_cop_is_accepted() {
    for bad in ["USD", "cop", "", "COP "] {
        let mut invoice = valid_invoice();
        invoice.currency = bad.to_owned();
        assert_pairs(
            &validate_invoice(&invoice),
            &[(
                "/Invoice/DocumentCurrencyCode",
                ValidationCode::UnsupportedCurrency,
            )],
        );
    }
}

#[test]
fn the_issue_date_range_is_checked_at_its_exact_edges_and_ignores_the_clock() {
    let out_of_range = [date!(2018 - 12 - 31), date!(2100 - 01 - 01)];
    for bad in out_of_range {
        let mut invoice = valid_invoice();
        invoice.issue_date = bad;
        assert_pairs(
            &validate_invoice(&invoice),
            &[("/Invoice/IssueDate", ValidationCode::IssueDateOutOfRange)],
        );
    }

    // 2099-01-01 is in the future for any plausible reader of this test and it
    // must still pass: the rule is a fixed range, deliberately not a comparison
    // against the wall clock, so the suite stays deterministic.
    let in_range = [
        date!(2019 - 01 - 01),
        date!(2026 - 03 - 15),
        date!(2099 - 12 - 31),
    ];
    for good in in_range {
        let mut invoice = valid_invoice();
        invoice.issue_date = good;
        let report = validate_invoice(&invoice);
        assert!(
            report.is_empty(),
            "{good} is inside [2019-01-01, 2099-12-31] and must pass, report said:\n{}",
            render(&report)
        );
    }
}

#[test]
fn the_issue_offset_must_be_bogota_time() {
    let mut invoice = valid_invoice();
    invoice.issue_offset = offset!(-05:00);
    assert!(
        validate_invoice(&invoice).is_empty(),
        "-05:00 is the only offset Colombia uses"
    );

    for bad in [offset!(+00:00), offset!(-04:00), offset!(+05:00)] {
        let mut invoice = valid_invoice();
        invoice.issue_offset = bad;
        assert_pairs(
            &validate_invoice(&invoice),
            &[("/Invoice/IssueTime", ValidationCode::InvalidTimeOffset)],
        );
    }
}

#[test]
fn credit_terms_require_a_due_date() {
    let mut invoice = valid_invoice();
    invoice.payment_means.code = "2".to_owned();
    invoice.payment_means.due_date = None;
    assert_pairs(
        &validate_invoice(&invoice),
        &[(
            "/Invoice/PaymentMeans/PaymentDueDate",
            ValidationCode::MissingDueDate,
        )],
    );

    let mut invoice = valid_invoice();
    invoice.payment_means.code = "2".to_owned();
    invoice.payment_means.due_date = Some(date!(2026 - 04 - 14));
    assert!(
        validate_invoice(&invoice).is_empty(),
        "credit terms with a due date are fine"
    );

    let mut invoice = valid_invoice();
    invoice.payment_means.code = "1".to_owned();
    invoice.payment_means.due_date = None;
    assert!(
        validate_invoice(&invoice).is_empty(),
        "cash terms need no due date"
    );
}

#[test]
fn a_monetary_overflow_is_reported_on_the_legal_monetary_total() {
    let mut invoice = valid_invoice();
    let mut huge = iva_line("Huge", "1", "1.00", "0");
    huge.unit_price = Money::MAX;
    invoice.lines = vec![huge.clone(), huge];
    assert_pairs(
        &validate_invoice(&invoice),
        &[(
            "/Invoice/LegalMonetaryTotal",
            ValidationCode::MonetaryOverflow,
        )],
    );
}

// ---------------------------------------------------------------------------
// ValidInvoice
// ---------------------------------------------------------------------------

#[test]
fn valid_invoice_carries_its_totals_and_cufe() {
    let invoice = valid_invoice();
    let valid = ValidInvoice::new(invoice.clone(), &technical_key())
        .expect("the minimal invoice must validate");
    assert_eq!(valid.invoice(), &invoice);
    assert_eq!(valid.totals().payable_amount, money("11900.00"));
    assert_eq!(
        valid.cufe().as_str(),
        MINIMAL_CUFE,
        "the CUFE is computed once, at construction"
    );
    assert_eq!(
        valid.clone().into_invoice(),
        invoice,
        "into_invoice must give the original data back"
    );
}

#[test]
fn valid_invoice_refuses_to_build_from_an_invalid_one() {
    let mut invoice = valid_invoice();
    invoice.number = "99A0001".to_owned();
    let report = ValidInvoice::new(invoice, &technical_key())
        .expect_err("an invalid invoice must not become a ValidInvoice");
    assert_pairs(&report, &[("/Invoice/ID", ValidationCode::InvalidNumber)]);
}

#[test]
fn valid_invoice_does_not_reach_the_cufe_when_the_supplier_is_not_a_nit() {
    // Without the short-circuit this would blow up inside compute_cufe with
    // CufeError::SupplierMustBeNit instead of returning a report. The test
    // asserts the *shape* of the failure, not just that it failed.
    let mut invoice = valid_invoice();
    invoice.supplier.identification.kind = IdentificationKind::Passport;
    invoice.supplier.identification.check_digit = None;
    let report = ValidInvoice::new(invoice, &technical_key())
        .expect_err("a non-NIT issuer cannot produce a valid invoice");
    assert!(
        report.codes().contains(&ValidationCode::SupplierMustBeNit),
        "the failure must be reported as E-PARTY-002, report said:\n{}",
        render(&report)
    );
}

#[test]
fn totals_and_the_validator_disagree_about_empty_lines_on_purpose() {
    // Two different code paths for the same input: Invoice::totals() is
    // arithmetic and returns Err(NoLines); validate_invoice is a rule engine and
    // returns E-LINE-001. Both must be covered or one of them rots.
    let mut invoice = valid_invoice();
    invoice.lines.clear();
    assert!(
        invoice.totals().is_err(),
        "there is nothing to aggregate without lines"
    );
    assert_pairs(
        &validate_invoice(&invoice),
        &[("/Invoice", ValidationCode::NoLines)],
    );
}
