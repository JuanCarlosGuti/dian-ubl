//! Golden-file and formatting tests for the UBL writer and reader.
//!
//! The comparison is byte for byte on purpose. Normalising whitespace or going
//! through a DOM would compare "the same document" while silently allowing the
//! indentation, the element order or the trailing newline to drift — and those
//! are precisely the guarantees the golden exists to protect.
//!
//! `UPDATE_GOLDEN=1 cargo test --test xml_golden` regenerates the files. Without
//! that variable any difference is a failure.

mod common;

use std::path::Path;

use dian_ubl::validate::{ValidInvoice, ValidationCode};
use dian_ubl::xml::{
    CUSTOMIZATION_ID, INVOICE_TYPE_CODE, NS_CAC, NS_CBC, NS_EXT, NS_INVOICE, PROFILE_ID,
    UBL_VERSION_ID, read_invoice, write_invoice,
};

use common::{
    MINIMAL_CUFE, assert_text_eq, golden_path, invoice_from_fixture, read_text, technical_key,
};

/// Builds the XML for a fixture through the only supported route.
fn build_xml(fixture: &str) -> String {
    let invoice = invoice_from_fixture(fixture);
    let valid = ValidInvoice::new(invoice, &technical_key())
        .unwrap_or_else(|report| panic!("`{fixture}` must be valid, report said:\n{report}"));
    write_invoice(&valid).unwrap_or_else(|e| panic!("`{fixture}` must serialise, got: {e}"))
}

/// Compares against a golden file, or rewrites it when `UPDATE_GOLDEN` is set.
///
/// Regenerating without reading the diff defeats the purpose of the file, which
/// is why the escape hatch is an environment variable and not the default.
fn compare_or_update(path: &Path, actual: &str) {
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(path, actual)
            .unwrap_or_else(|e| panic!("cannot rewrite `{}`: {e}", path.display()));
        return;
    }
    let expected = read_text(path);
    assert_text_eq(&format!("golden `{}`", path.display()), &expected, actual);
}

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

#[test]
fn ubl_constants_are_the_dian_ones() {
    assert_eq!(
        NS_INVOICE,
        "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    );
    assert_eq!(
        NS_CAC,
        "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2"
    );
    assert_eq!(
        NS_CBC,
        "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2"
    );
    assert_eq!(
        NS_EXT,
        "urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2"
    );
    assert_eq!(UBL_VERSION_ID, "UBL 2.1");
    assert_eq!(CUSTOMIZATION_ID, "10");
    assert_eq!(PROFILE_ID, "DIAN 2.1: Factura Electronica de Venta");
    assert_eq!(INVOICE_TYPE_CODE, "01");
}

// ---------------------------------------------------------------------------
// Golden files
// ---------------------------------------------------------------------------

#[test]
fn minimal_fixture_matches_its_golden_byte_for_byte() {
    compare_or_update(&golden_path("minimal.xml"), &build_xml("minimal.json"));
}

#[test]
fn mixed_rates_fixture_matches_its_golden_byte_for_byte() {
    // This golden covers everything minimal.xml cannot: a line-level
    // cac:AllowanceCharge, a 0 % subtotal, an `excluido` line with no
    // cac:TaxTotal at all, several cbc:Note elements and a cbc:PaymentDueDate.
    compare_or_update(
        &golden_path("mixed_rates.xml"),
        &build_xml("mixed_rates.json"),
    );
}

#[test]
fn the_golden_mechanism_refuses_to_pass_on_a_difference() {
    // Guards the comparison itself. A golden test that quietly rewrites the file
    // or tolerates a mismatch is decoration; this asserts it does neither.
    assert!(
        std::env::var_os("UPDATE_GOLDEN").is_none(),
        "the normal test run must not set UPDATE_GOLDEN, or every golden becomes a no-op"
    );

    let dir = tempfile::tempdir().expect("a temporary directory must be available");
    let scratch = dir.path().join("scratch.xml");
    std::fs::write(&scratch, "<Invoice/>\n").expect("the scratch golden must be written");

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let outcome = std::panic::catch_unwind(|| compare_or_update(&scratch, "<Other/>\n"));
    std::panic::set_hook(previous);

    assert!(
        outcome.is_err(),
        "compare_or_update must fail when the actual output differs from the golden"
    );
    assert_eq!(
        std::fs::read_to_string(&scratch).expect("the scratch file must still be readable"),
        "<Invoice/>\n",
        "a failing comparison must not silently rewrite the golden"
    );
}

// ---------------------------------------------------------------------------
// Byte-level formatting contract
// ---------------------------------------------------------------------------

#[test]
fn the_document_starts_with_the_exact_xml_declaration() {
    let xml = build_xml("minimal.json");
    let first_line = xml.lines().next().expect("the document is not empty");
    assert_eq!(
        first_line, r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>"#,
        "the declaration is fixed, including standalone=\"no\""
    );
    assert!(
        !xml.starts_with('\u{feff}'),
        "the document must be UTF-8 without a byte-order mark"
    );
}

#[test]
fn line_endings_are_unix_and_there_is_exactly_one_at_the_end() {
    for fixture in ["minimal.json", "mixed_rates.json"] {
        let xml = build_xml(fixture);
        assert!(
            !xml.contains('\r'),
            "`{fixture}` produced a carriage return; line endings must be plain \\n"
        );
        assert!(xml.ends_with('\n'), "`{fixture}` must end with a newline");
        assert!(
            !xml.ends_with("\n\n"),
            "`{fixture}` must end with exactly one newline, not a blank line"
        );
    }
}

#[test]
fn indentation_is_two_spaces_and_never_a_tab() {
    let xml = build_xml("mixed_rates.json");
    for (i, line) in xml.lines().enumerate() {
        assert!(!line.contains('\t'), "line {} uses a tab: {line:?}", i + 1);
        let indent = line.len() - line.trim_start_matches(' ').len();
        assert!(
            indent.is_multiple_of(2),
            "line {} is indented by {indent} spaces, which is not a multiple of 2: {line:?}",
            i + 1
        );
        assert!(
            !line.ends_with(' '),
            "line {} has trailing whitespace: {line:?}",
            i + 1
        );
    }
}

#[test]
fn the_three_namespaces_are_declared_on_the_root_in_a_fixed_order() {
    let xml = build_xml("minimal.json");
    let root = xml.lines().nth(1).expect("the root element is on line 2");
    assert_eq!(
        root,
        format!(r#"<Invoice xmlns="{NS_INVOICE}" xmlns:cac="{NS_CAC}" xmlns:cbc="{NS_CBC}">"#),
        "the root declares exactly three namespaces, on one line, in this order"
    );
    assert!(
        !xml.contains(NS_EXT),
        "v1 emits no ext:UBLExtensions, so the extension namespace must not be declared"
    );
    assert!(
        !xml.contains("UBLExtensions"),
        "XAdES signing is out of scope for v1; no extension container is written"
    );
}

#[test]
fn writing_twice_produces_identical_bytes() {
    let invoice = invoice_from_fixture("mixed_rates.json");
    let valid = ValidInvoice::new(invoice, &technical_key()).expect("the fixture must be valid");
    let first = write_invoice(&valid).expect("serialisation must succeed");
    let second = write_invoice(&valid).expect("serialisation must succeed");
    assert_eq!(
        first, second,
        "the writer must be a pure function of its input; golden files depend on it"
    );
}

// ---------------------------------------------------------------------------
// Structural rules that the golden encodes but that deserve their own name
// ---------------------------------------------------------------------------

#[test]
fn amounts_carry_the_currency_and_two_decimals() {
    let xml = build_xml("mixed_rates.json");
    for element in [
        "cbc:LineExtensionAmount",
        "cbc:TaxExclusiveAmount",
        "cbc:TaxInclusiveAmount",
        "cbc:AllowanceTotalAmount",
        "cbc:PayableAmount",
        "cbc:TaxAmount",
        "cbc:TaxableAmount",
        "cbc:PriceAmount",
    ] {
        let opening = format!("<{element} currencyID=\"COP\">");
        assert!(
            xml.contains(&opening),
            "every {element} must carry currencyID=\"COP\""
        );
    }
    assert!(
        xml.contains("<cbc:PayableAmount currencyID=\"COP\">262209.85</cbc:PayableAmount>"),
        "amounts are written with Money::Display, i.e. exactly two decimals"
    );
}

#[test]
fn quantities_are_normalised_and_carry_their_unit_code() {
    let xml = build_xml("mixed_rates.json");
    assert!(
        xml.contains(r#"<cbc:InvoicedQuantity unitCode="94">100</cbc:InvoicedQuantity>"#),
        "a whole quantity is written as `100`, not `100.000000`"
    );
    assert!(
        xml.contains(r#"<cbc:InvoicedQuantity unitCode="KGM">3.5</cbc:InvoicedQuantity>"#),
        "the unit code travels as an attribute and the value keeps its decimals"
    );
    assert!(
        xml.contains(r#"<cbc:BaseQuantity unitCode="KGM">3.5</cbc:BaseQuantity>"#),
        "cbc:BaseQuantity follows the same rules as cbc:InvoicedQuantity"
    );
}

#[test]
fn percentages_are_written_with_two_decimals() {
    let xml = build_xml("mixed_rates.json");
    assert!(
        xml.contains("<cbc:Percent>19.00</cbc:Percent>"),
        "cbc:Percent uses TaxRate::Display"
    );
    assert!(
        xml.contains("<cbc:Percent>0.00</cbc:Percent>"),
        "an exempt line still declares its 0 % rate"
    );
}

#[test]
fn an_excluded_line_emits_no_tax_total() {
    let xml = build_xml("mixed_rates.json");
    // Line 3 of the fixture is `excluido`. Its block runs from its cbc:ID to the
    // end of the document, and must contain no cac:TaxTotal at all.
    let marker = "    <cbc:ID>3</cbc:ID>\n";
    let start = xml
        .find(marker)
        .expect("the third invoice line must be present");
    let third_line_block = &xml[start..];
    assert!(
        !third_line_block.contains("cac:TaxTotal"),
        "an excluded line must not emit a cac:TaxTotal:\n{third_line_block}"
    );
    assert_eq!(
        xml.matches("<cac:TaxSubtotal>").count(),
        4,
        "two document-level subtotals plus one for each of the two taxed lines"
    );
}

#[test]
fn the_line_allowance_is_emitted_only_when_it_is_positive_and_before_the_tax_total() {
    let with_discount = build_xml("mixed_rates.json");
    assert!(
        with_discount
            .contains("<cbc:AllowanceChargeReason>Descuento comercial</cbc:AllowanceChargeReason>"),
        "a line with a discount must carry a cac:AllowanceCharge"
    );
    assert!(
        with_discount.contains("<cbc:ChargeIndicator>false</cbc:ChargeIndicator>"),
        "a discount is a charge indicator of false"
    );
    assert!(
        with_discount.contains(r#"<cbc:BaseAmount currencyID="COP">150000.00</cbc:BaseAmount>"#),
        "cbc:BaseAmount is the gross amount, before the discount"
    );

    let allowance_at = with_discount
        .find("<cac:AllowanceCharge>")
        .expect("the discount block must exist");
    let line_tax_at = with_discount
        .find("    <cac:TaxTotal>")
        .expect("the first line-level TaxTotal must exist");
    assert!(
        allowance_at < line_tax_at,
        "cac:AllowanceCharge must come before the line's cac:TaxTotal, as UBL sequences it"
    );

    let without_discount = build_xml("minimal.json");
    assert!(
        !without_discount.contains("cac:AllowanceCharge"),
        "a line with a zero discount must not emit an empty cac:AllowanceCharge"
    );
}

#[test]
fn absent_optional_values_are_omitted_entirely() {
    let xml = build_xml("minimal.json");
    // The customer of minimal.json has no trade name, no e-mail and no phone.
    assert_eq!(
        xml.matches("<cac:Contact>").count(),
        1,
        "only the supplier has contact details, so exactly one cac:Contact is written"
    );
    assert_eq!(
        xml.matches("<cac:PartyName>").count(),
        1,
        "only the supplier has a trade name"
    );
    assert!(
        !xml.contains("<cbc:ElectronicMail></cbc:ElectronicMail>"),
        "an absent value is omitted, never written as an empty element"
    );
    assert!(
        !xml.contains("<cbc:PaymentDueDate>"),
        "the minimal fixture is paid cash, so no due date is written"
    );
    assert!(
        !xml.contains("<cbc:Note>"),
        "the minimal fixture has no notes, so no cbc:Note is written"
    );
}

#[test]
fn line_ids_are_one_based_and_the_count_matches() {
    let xml = build_xml("mixed_rates.json");
    assert!(
        xml.contains("<cbc:LineCountNumeric>3</cbc:LineCountNumeric>"),
        "cbc:LineCountNumeric is the number of lines"
    );
    for id in ["1", "2", "3"] {
        assert!(
            xml.contains(&format!("    <cbc:ID>{id}</cbc:ID>")),
            "line ids run from 1, so `{id}` must appear as an InvoiceLine id"
        );
    }
    assert!(
        !xml.contains("    <cbc:ID>0</cbc:ID>"),
        "line ids are 1-based; a `0` means an off-by-one"
    );
}

#[test]
fn the_uuid_carries_the_cufe_and_its_scheme() {
    let xml = build_xml("minimal.json");
    assert!(
        xml.contains(&format!(
            r#"<cbc:UUID schemeID="2" schemeName="CUFE-SHA384">{MINIMAL_CUFE}</cbc:UUID>"#
        )),
        "the CUFE is written in cbc:UUID with its DIAN scheme attributes"
    );
}

#[test]
fn the_company_id_carries_the_check_digit_only_for_a_nit() {
    let nit_document = build_xml("minimal.json");
    assert!(
        nit_document
            .contains(r#"<cbc:CompanyID schemeID="3" schemeName="31">900373115</cbc:CompanyID>"#),
        "for a NIT, schemeID is the check digit and schemeName the document code"
    );
    assert!(
        nit_document.contains("<cbc:AdditionalAccountID>1</cbc:AdditionalAccountID>"),
        "a NIT means AdditionalAccountID 1 (persona juridica)"
    );

    let mut invoice = invoice_from_fixture("minimal.json");
    invoice.customer.identification.kind = dian_ubl::model::IdentificationKind::CitizenId;
    invoice.customer.identification.number = "1020304050".to_owned();
    invoice.customer.identification.check_digit = None;
    let valid = ValidInvoice::new(invoice, &technical_key())
        .expect("a customer identified by cedula is valid");
    let cedula_document = write_invoice(&valid).expect("serialisation must succeed");
    assert!(
        cedula_document.contains(r#"<cbc:CompanyID schemeName="13">1020304050</cbc:CompanyID>"#),
        "without a check digit the schemeID attribute is omitted entirely, not left empty:\n{cedula_document}"
    );
    assert!(
        cedula_document.contains("<cbc:AdditionalAccountID>2</cbc:AdditionalAccountID>"),
        "anything other than a NIT means AdditionalAccountID 2 (persona natural)"
    );
}

#[test]
fn the_document_tax_total_disappears_when_nothing_is_taxed() {
    let mut invoice = invoice_from_fixture("minimal.json");
    invoice.lines[0].tax = dian_ubl::model::LineTax::Excluded;
    let valid = ValidInvoice::new(invoice, &technical_key())
        .expect("an invoice of excluded lines is still valid");
    let xml = write_invoice(&valid).expect("serialisation must succeed");
    assert!(
        !xml.contains("cac:TaxTotal"),
        "with no subtotals there is no document-level cac:TaxTotal to write:\n{xml}"
    );
    assert!(
        xml.contains("<cac:LegalMonetaryTotal>"),
        "the monetary total is still written"
    );
}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

#[test]
fn read_invoice_recovers_the_declared_document_values() {
    let xml = build_xml("minimal.json");
    let parsed = read_invoice(&xml).unwrap_or_else(|report| {
        panic!("the writer's own output must be readable, report said:\n{report}")
    });

    assert_eq!(parsed.declared_cufe, MINIMAL_CUFE);
    assert_eq!(parsed.declared_line_extension_amount, "10000.00");
    assert_eq!(parsed.declared_tax_exclusive_amount, "10000.00");
    assert_eq!(parsed.declared_tax_inclusive_amount, "11900.00");
    assert_eq!(parsed.declared_payable_amount, "11900.00");
    assert_eq!(parsed.declared_tax_total, "1900.00");
    assert_eq!(parsed.invoice.document_id(), "SETP990000001");
    assert_eq!(parsed.invoice.lines.len(), 1);
}

#[test]
fn write_read_write_is_a_fixed_point() {
    // Structural equality of the Invoice is deliberately not asserted: the UBL
    // document does not carry every JSON field back (a missing trade name, for
    // instance, is indistinguishable from an absent element). Re-serialising is
    // the stronger and more honest check.
    for fixture in ["minimal.json", "mixed_rates.json"] {
        let first = build_xml(fixture);
        let parsed = read_invoice(&first).unwrap_or_else(|report| {
            panic!("`{fixture}` output must be readable, report said:\n{report}")
        });
        let revalidated =
            ValidInvoice::new(parsed.invoice, &technical_key()).unwrap_or_else(|report| {
                panic!("the recovered invoice must still validate:\n{report}")
            });
        let second = write_invoice(&revalidated).expect("serialisation must succeed");
        assert_text_eq(&format!("round-tripped `{fixture}`"), &first, &second);
    }
}

#[test]
fn read_invoice_reports_a_malformed_document_instead_of_panicking() {
    let report = read_invoice("<not xml").expect_err("a truncated document cannot be parsed");
    assert_eq!(
        report.len(),
        1,
        "a document that is not well-formed yields exactly one error, nothing else"
    );
    assert_eq!(report.errors()[0].code, ValidationCode::MalformedXml);
    assert_eq!(report.errors()[0].path, "/");
}
