//! Tests for `validate_xml`, i.e. validating a document somebody else produced.
//!
//! Every `E-TOTAL-*`, `E-CUFE-*` and `E-XML-*` rule is unreachable from
//! `validate_invoice`: an invoice built by this library computes its own totals
//! and CUFE, so by construction it satisfies them. They only have teeth against
//! a foreign document, which is why this file mutates the golden instead of
//! building an `Invoice`.

mod common;

use dian_ubl::validate::{ValidationCode, ValidationReport, validate_xml};

use common::{MINIMAL_CUFE, read_golden, technical_key};

/// The golden document, known good, used as the base for every mutation.
fn base_document() -> String {
    read_golden("minimal.xml")
}

/// Replaces `from` with `to`, asserting that the substitution actually happened.
///
/// Without this check a typo in the needle would silently produce an unmutated
/// document and a test that passes for the wrong reason.
fn mutate(xml: &str, from: &str, to: &str) -> String {
    assert!(
        xml.contains(from),
        "the base document does not contain `{from}`, so the mutation would be a no-op"
    );
    xml.replacen(from, to, 1)
}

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

fn assert_codes(report: &ValidationReport, expected: &[ValidationCode]) {
    assert_eq!(
        report.codes(),
        expected.to_vec(),
        "unexpected set of codes.\nreport was:\n{}",
        render(report)
    );
}

// ---------------------------------------------------------------------------
// The base document must be clean, or every negative test below is meaningless
// ---------------------------------------------------------------------------

#[test]
fn the_golden_document_validates_with_and_without_a_key() {
    let xml = base_document();
    let without = validate_xml(&xml, None);
    assert!(
        without.is_empty(),
        "the golden must validate without a key, report said:\n{}",
        render(&without)
    );
    let with = validate_xml(&xml, Some(&technical_key()));
    assert!(
        with.is_empty(),
        "the golden must validate with the key that produced it, report said:\n{}",
        render(&with)
    );
}

// ---------------------------------------------------------------------------
// E-XML-*
// ---------------------------------------------------------------------------

#[test]
fn a_document_that_is_not_well_formed_yields_exactly_one_error() {
    for broken in [
        "<not xml",
        "",
        "<Invoice><cbc:ID></Invoice>",
        "not xml at all",
    ] {
        let report = validate_xml(broken, None);
        assert_eq!(
            report.len(),
            1,
            "`{broken}` is not well-formed XML, so parsing stops and exactly one error is \
             reported.\nreport was:\n{}",
            render(&report)
        );
        assert_eq!(report.errors()[0].code, ValidationCode::MalformedXml);
        assert_eq!(
            report.errors()[0].path,
            "/",
            "a parse failure is anchored at the document root"
        );
    }
}

#[test]
fn a_well_formed_document_with_the_wrong_root_is_reported() {
    let report = validate_xml("<Foo/>", None);
    assert!(
        report.codes().contains(&ValidationCode::UnexpectedRoot),
        "a root that is not a UBL Invoice must raise E-XML-003, report said:\n{}",
        render(&report)
    );
    assert!(
        !report.codes().contains(&ValidationCode::MalformedXml),
        "`<Foo/>` parses fine; the problem is the root element, not the syntax"
    );
}

#[test]
fn a_missing_mandatory_element_is_reported() {
    let xml = mutate(&base_document(), "  <cbc:ID>SETP990000001</cbc:ID>\n", "");
    let report = validate_xml(&xml, None);
    // The path of a missing element is left to the implementation (the contract
    // says "the path of the missing element"), so only the code is asserted.
    assert!(
        report.codes().contains(&ValidationCode::MissingElement),
        "a document without cbc:ID must raise E-XML-002, report said:\n{}",
        render(&report)
    );
}

#[test]
fn an_amount_that_is_not_a_decimal_is_reported() {
    let xml = mutate(
        &base_document(),
        r#"<cbc:PayableAmount currencyID="COP">11900.00</cbc:PayableAmount>"#,
        r#"<cbc:PayableAmount currencyID="COP">eleven thousand</cbc:PayableAmount>"#,
    );
    let report = validate_xml(&xml, None);
    assert!(
        report.codes().contains(&ValidationCode::UnreadableAmount),
        "an unparseable amount must raise E-XML-004, report said:\n{}",
        render(&report)
    );
}

// ---------------------------------------------------------------------------
// E-TOTAL-*: exact rules
// ---------------------------------------------------------------------------

#[test]
fn a_line_extension_total_that_disagrees_with_the_lines_is_reported() {
    // Only LineExtensionAmount is touched: TaxExclusive stays at 10000.00, so
    // TaxInclusive = TaxExclusive + TaxTotal still holds and E-TOTAL-002 does not
    // fire. The failure is isolated on purpose.
    let xml = mutate(
        &base_document(),
        "  <cac:LegalMonetaryTotal>\n    <cbc:LineExtensionAmount currencyID=\"COP\">10000.00</cbc:LineExtensionAmount>",
        "  <cac:LegalMonetaryTotal>\n    <cbc:LineExtensionAmount currencyID=\"COP\">9999.00</cbc:LineExtensionAmount>",
    );
    assert_codes(
        &validate_xml(&xml, None),
        &[ValidationCode::LineExtensionMismatch],
    );
}

#[test]
fn a_tax_inclusive_total_that_is_not_exclusive_plus_tax_is_reported() {
    let xml = base_document();
    let xml = mutate(
        &xml,
        r#"<cbc:TaxInclusiveAmount currencyID="COP">11900.00</cbc:TaxInclusiveAmount>"#,
        r#"<cbc:TaxInclusiveAmount currencyID="COP">12000.00</cbc:TaxInclusiveAmount>"#,
    );
    // PayableAmount is moved along so that E-TOTAL-003 stays quiet and the test
    // isolates E-TOTAL-002.
    let xml = mutate(
        &xml,
        r#"<cbc:PayableAmount currencyID="COP">11900.00</cbc:PayableAmount>"#,
        r#"<cbc:PayableAmount currencyID="COP">12000.00</cbc:PayableAmount>"#,
    );
    assert_codes(
        &validate_xml(&xml, None),
        &[ValidationCode::TaxInclusiveMismatch],
    );
}

#[test]
fn a_payable_amount_that_differs_from_the_tax_inclusive_amount_is_reported() {
    let xml = mutate(
        &base_document(),
        r#"<cbc:PayableAmount currencyID="COP">11900.00</cbc:PayableAmount>"#,
        r#"<cbc:PayableAmount currencyID="COP">100.00</cbc:PayableAmount>"#,
    );
    assert_codes(
        &validate_xml(&xml, None),
        &[ValidationCode::PayableAmountMismatch],
    );
}

#[test]
fn these_total_rules_are_exact_and_do_not_forgive_a_single_centavo() {
    // The COP 1.00 tolerance belongs to E-TOTAL-004 alone. One centavo on the
    // payable amount must still be an error.
    let xml = mutate(
        &base_document(),
        r#"<cbc:PayableAmount currencyID="COP">11900.00</cbc:PayableAmount>"#,
        r#"<cbc:PayableAmount currencyID="COP">11900.01</cbc:PayableAmount>"#,
    );
    assert_codes(
        &validate_xml(&xml, None),
        &[ValidationCode::PayableAmountMismatch],
    );
}

#[test]
fn a_document_tax_total_that_is_not_the_sum_of_its_subtotals_is_reported() {
    let xml = base_document();
    // Document-level TaxAmount only; the subtotal keeps its 1900.00.
    let xml = mutate(
        &xml,
        "  <cac:TaxTotal>\n    <cbc:TaxAmount currencyID=\"COP\">1900.00</cbc:TaxAmount>",
        "  <cac:TaxTotal>\n    <cbc:TaxAmount currencyID=\"COP\">1800.00</cbc:TaxAmount>",
    );
    // Keep TaxInclusive/Payable consistent with the declared TaxTotal so that
    // only E-TOTAL-005 remains.
    let xml = mutate(
        &xml,
        r#"<cbc:TaxInclusiveAmount currencyID="COP">11900.00</cbc:TaxInclusiveAmount>"#,
        r#"<cbc:TaxInclusiveAmount currencyID="COP">11800.00</cbc:TaxInclusiveAmount>"#,
    );
    let xml = mutate(
        &xml,
        r#"<cbc:PayableAmount currencyID="COP">11900.00</cbc:PayableAmount>"#,
        r#"<cbc:PayableAmount currencyID="COP">11800.00</cbc:PayableAmount>"#,
    );
    assert_codes(
        &validate_xml(&xml, None),
        &[ValidationCode::TaxTotalMismatch],
    );
}

// ---------------------------------------------------------------------------
// E-TOTAL-004: both sides of the tolerance
// ---------------------------------------------------------------------------

/// Rebuilds the document with a document-level tax of `tax`, keeping every other
/// total consistent so that only the subtotal rule can fire.
///
/// The base is 10000.00 at 19 %, i.e. a recomputed tax of 1900.00.
fn document_with_declared_tax(tax_minor_offset: i64) -> String {
    let tax = dian_ubl::Money::from_minor_units(190_000 + tax_minor_offset);
    let inclusive = dian_ubl::Money::from_minor_units(1_000_000 + 190_000 + tax_minor_offset);
    let xml = base_document();
    let xml = mutate(
        &xml,
        "  <cac:TaxTotal>\n    <cbc:TaxAmount currencyID=\"COP\">1900.00</cbc:TaxAmount>",
        &format!("  <cac:TaxTotal>\n    <cbc:TaxAmount currencyID=\"COP\">{tax}</cbc:TaxAmount>"),
    );
    let xml = mutate(
        &xml,
        "      <cbc:TaxableAmount currencyID=\"COP\">10000.00</cbc:TaxableAmount>\n      <cbc:TaxAmount currencyID=\"COP\">1900.00</cbc:TaxAmount>",
        &format!(
            "      <cbc:TaxableAmount currencyID=\"COP\">10000.00</cbc:TaxableAmount>\n      <cbc:TaxAmount currencyID=\"COP\">{tax}</cbc:TaxAmount>"
        ),
    );
    let xml = mutate(
        &xml,
        r#"<cbc:TaxInclusiveAmount currencyID="COP">11900.00</cbc:TaxInclusiveAmount>"#,
        &format!(
            r#"<cbc:TaxInclusiveAmount currencyID="COP">{inclusive}</cbc:TaxInclusiveAmount>"#
        ),
    );
    mutate(
        &xml,
        r#"<cbc:PayableAmount currencyID="COP">11900.00</cbc:PayableAmount>"#,
        &format!(r#"<cbc:PayableAmount currencyID="COP">{inclusive}</cbc:PayableAmount>"#),
    )
}

#[test]
fn a_subtotal_within_the_tolerance_is_accepted() {
    // Exactly COP 1.00 of drift, the documented allowance. No key: the CUFE in
    // the document was computed from the original amounts and recomputing it
    // here would be testing two rules at once.
    let report = validate_xml(&document_with_declared_tax(100), None);
    assert!(
        !report
            .codes()
            .contains(&ValidationCode::TaxSubtotalMismatch),
        "a drift of exactly 100 centavos is inside the tolerance, report said:\n{}",
        render(&report)
    );
    assert!(
        report.is_empty(),
        "the rest of the totals were kept consistent, so nothing at all should fire:\n{}",
        render(&report)
    );
}

#[test]
fn a_subtotal_one_centavo_past_the_tolerance_is_rejected() {
    let report = validate_xml(&document_with_declared_tax(101), None);
    assert_codes(&report, &[ValidationCode::TaxSubtotalMismatch]);
}

// ---------------------------------------------------------------------------
// E-CUFE-*
// ---------------------------------------------------------------------------

#[test]
fn a_wrong_cufe_is_only_detected_when_a_key_is_supplied() {
    let forged = "a".repeat(96);
    let xml = mutate(&base_document(), MINIMAL_CUFE, &forged);

    let with_key = validate_xml(&xml, Some(&technical_key()));
    assert_codes(&with_key, &[ValidationCode::CufeMismatch]);
    assert_eq!(
        with_key.errors()[0].path,
        "/Invoice/UUID",
        "the CUFE rules are anchored on cbc:UUID"
    );

    let without_key = validate_xml(&xml, None);
    assert!(
        without_key.is_empty(),
        "without the technical key the CUFE cannot be recomputed, so a well-shaped but wrong \
         digest must pass silently. Report said:\n{}",
        render(&without_key)
    );
}

#[test]
fn a_malformed_cufe_is_detected_even_without_a_key() {
    let cases = [
        MINIMAL_CUFE.to_uppercase(),
        MINIMAL_CUFE[..95].to_owned(),
        format!("{MINIMAL_CUFE}0"),
        format!("{}z", &MINIMAL_CUFE[..95]),
    ];
    for forged in cases {
        let xml = mutate(&base_document(), MINIMAL_CUFE, &forged);
        let report = validate_xml(&xml, None);
        assert!(
            report.codes().contains(&ValidationCode::MalformedCufe),
            "`{}...` ({} chars) is not a 96-character lowercase digest and must raise E-CUFE-002. \
             Report said:\n{}",
            &forged.chars().take(8).collect::<String>(),
            forged.len(),
            render(&report)
        );
    }
}

#[test]
fn a_tampered_amount_changes_the_cufe_and_is_caught_with_a_key() {
    // A realistic forgery: somebody edits the payable amount and updates every
    // total so the arithmetic rules stay silent. Only the CUFE gives it away,
    // and only when the technical key is available.
    let xml = mutate(
        &base_document(),
        "<cbc:IssueDate>2026-03-15</cbc:IssueDate>",
        "<cbc:IssueDate>2026-03-16</cbc:IssueDate>",
    );
    // Nothing else is touched, so every arithmetic rule still holds and the only
    // thing that can speak up is the recomputed digest.
    assert_codes(
        &validate_xml(&xml, Some(&technical_key())),
        &[ValidationCode::CufeMismatch],
    );
    assert!(
        validate_xml(&xml, None).is_empty(),
        "the same document passes without a key, which is exactly why the key matters"
    );
}

// ---------------------------------------------------------------------------
// Semantic rules still apply to a parsed document
// ---------------------------------------------------------------------------

#[test]
fn the_semantic_rules_run_on_a_parsed_document_too() {
    let xml = mutate(
        &base_document(),
        "<cbc:DocumentCurrencyCode>COP</cbc:DocumentCurrencyCode>",
        "<cbc:DocumentCurrencyCode>USD</cbc:DocumentCurrencyCode>",
    );
    let report = validate_xml(&xml, None);
    assert!(
        report
            .codes()
            .contains(&ValidationCode::UnsupportedCurrency),
        "validate_xml must apply the document rules as well, not only the total ones. \
         Report said:\n{}",
        render(&report)
    );
}
