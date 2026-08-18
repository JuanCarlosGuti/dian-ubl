//! Domain-model tests: identification codes, line arithmetic and totals.
//!
//! The totals section is the heart of the file. The rule under test is decision
//! 2: round twice per line, then sum exactly. A subtotal's tax is the sum of its
//! lines' taxes, never `round(grouped_base * rate)`.

mod common;

use dian_ubl::model::{Environment, IdentificationKind, LineTax, PartyIdentification, TotalsError};
use dian_ubl::money::Money;
use dian_ubl::nit::Nit;

use common::{excluded_line, invoice_from_fixture, iva_line, money, qty, rate, valid_invoice};

// ---------------------------------------------------------------------------
// IdentificationKind
// ---------------------------------------------------------------------------

/// The frozen DIAN document-type table.
const KIND_CODES: [(IdentificationKind, &str); 9] = [
    (IdentificationKind::CivilRegistry, "11"),
    (IdentificationKind::IdentityCard, "12"),
    (IdentificationKind::CitizenId, "13"),
    (IdentificationKind::ForeignerCard, "21"),
    (IdentificationKind::ForeignerId, "22"),
    (IdentificationKind::Nit, "31"),
    (IdentificationKind::Passport, "41"),
    (IdentificationKind::ForeignDocument, "42"),
    (IdentificationKind::Nuip, "91"),
];

#[test]
fn identification_kind_codes_round_trip() {
    for (kind, code) in KIND_CODES {
        assert_eq!(kind.code(), code, "{kind:?} must map to DIAN code `{code}`");
        assert_eq!(
            IdentificationKind::from_code(code),
            Some(kind),
            "`{code}` must map back to {kind:?}"
        );
    }
}

#[test]
fn identification_kind_rejects_unknown_codes() {
    for unknown in ["", "00", "31 ", "310", "99", "nit"] {
        assert_eq!(
            IdentificationKind::from_code(unknown),
            None,
            "`{unknown}` is not a DIAN document-type code"
        );
    }
}

#[test]
fn identification_kind_serialises_in_snake_case() {
    let expected = [
        (IdentificationKind::CivilRegistry, "\"civil_registry\""),
        (IdentificationKind::CitizenId, "\"citizen_id\""),
        (IdentificationKind::Nit, "\"nit\""),
        (IdentificationKind::ForeignDocument, "\"foreign_document\""),
        (IdentificationKind::Nuip, "\"nuip\""),
    ];
    for (kind, json) in expected {
        assert_eq!(
            serde_json::to_string(&kind).expect("the enum must serialise"),
            json,
            "{kind:?} must serialise as {json}"
        );
        let back: IdentificationKind =
            serde_json::from_str(json).expect("the snake_case form must deserialise");
        assert_eq!(back, kind);
    }
}

// ---------------------------------------------------------------------------
// PartyIdentification
// ---------------------------------------------------------------------------

#[test]
fn party_identification_constructors_fill_the_expected_shape() {
    let nit = Nit::parse("900373115-3").expect("the reference NIT must parse");
    let from_nit = PartyIdentification::nit(&nit);
    assert_eq!(from_nit.kind, IdentificationKind::Nit);
    assert_eq!(
        from_nit.number, "900373115",
        "the number never carries the check digit"
    );
    assert_eq!(from_nit.check_digit, Some(3));

    let cedula = PartyIdentification::citizen_id("1020304050");
    assert_eq!(cedula.kind, IdentificationKind::CitizenId);
    assert_eq!(cedula.number, "1020304050");
    assert_eq!(cedula.check_digit, None, "only NITs carry a check digit");

    let anonymous = PartyIdentification::final_consumer();
    assert_eq!(anonymous.kind, IdentificationKind::CitizenId);
    assert_eq!(
        anonymous.number, "222222222222",
        "DIAN's `consumidor final` placeholder is twelve 2s"
    );
    assert_eq!(anonymous.check_digit, None);
}

#[test]
fn as_nit_only_succeeds_for_a_consistent_nit() {
    let good = PartyIdentification {
        kind: IdentificationKind::Nit,
        number: "900373115".to_owned(),
        check_digit: Some(3),
    };
    assert_eq!(
        good.as_nit(),
        Some(Nit::parse("900373115-3").expect("reference NIT")),
        "a consistent NIT identification must yield the parsed NIT"
    );

    let wrong_digit = PartyIdentification {
        check_digit: Some(9),
        ..good.clone()
    };
    assert_eq!(
        wrong_digit.as_nit(),
        None,
        "a check digit that does not match must not produce a Nit"
    );

    let no_digit = PartyIdentification {
        check_digit: None,
        ..good.clone()
    };
    assert_eq!(
        no_digit.as_nit(),
        None,
        "a NIT without a declared check digit cannot be verified"
    );

    let not_a_nit = PartyIdentification {
        kind: IdentificationKind::CitizenId,
        ..good
    };
    assert_eq!(
        not_a_nit.as_nit(),
        None,
        "a cedula is not a NIT even if the digits would check out"
    );
}

#[test]
fn party_identification_rejects_unknown_fields() {
    let json = r#"{"kind":"nit","number":"900373115","check_digit":3,"dv":3}"#;
    serde_json::from_str::<PartyIdentification>(json)
        .expect_err("deny_unknown_fields must reject the extra `dv` key");
}

#[test]
fn check_digit_defaults_to_none_when_absent() {
    let json = r#"{"kind":"citizen_id","number":"1020304050"}"#;
    let parsed: PartyIdentification =
        serde_json::from_str(json).expect("check_digit is #[serde(default)]");
    assert_eq!(parsed.check_digit, None);
}

// ---------------------------------------------------------------------------
// Environment
// ---------------------------------------------------------------------------

#[test]
fn environment_codes_round_trip() {
    assert_eq!(Environment::Production.code(), "1");
    assert_eq!(Environment::Test.code(), "2");
    assert_eq!(
        Environment::from_code("1"),
        Some(Environment::Production),
        "`1` is the production ProfileExecutionID"
    );
    assert_eq!(Environment::from_code("2"), Some(Environment::Test));
    for unknown in ["", "0", "3", "test", " 1"] {
        assert_eq!(
            Environment::from_code(unknown),
            None,
            "`{unknown}` is not a ProfileExecutionID"
        );
    }
    assert_eq!(
        serde_json::to_string(&Environment::Test).expect("must serialise"),
        "\"test\""
    );
    assert_eq!(
        serde_json::to_string(&Environment::Production).expect("must serialise"),
        "\"production\""
    );
}

// ---------------------------------------------------------------------------
// LineTax
// ---------------------------------------------------------------------------

#[test]
fn line_tax_serialises_with_an_internal_kind_tag() {
    let iva = LineTax::Iva { rate: rate("19") };
    assert_eq!(
        serde_json::to_string(&iva).expect("must serialise"),
        r#"{"kind":"iva","rate":"19.00"}"#,
        "the tag is `kind` and the rate travels as a TaxRate string"
    );
    assert_eq!(
        serde_json::to_string(&LineTax::Excluded).expect("must serialise"),
        r#"{"kind":"excluded"}"#,
        "an excluded line carries no rate at all"
    );

    let parsed: LineTax =
        serde_json::from_str(r#"{"kind":"iva","rate":"19"}"#).expect("the input form must parse");
    assert_eq!(parsed, iva, "`19` and `19.00` denote the same rate");
}

#[test]
fn excluded_behaves_as_zero_percent_for_arithmetic_but_is_flagged() {
    assert_eq!(
        LineTax::Excluded.rate(),
        rate("0"),
        "arithmetically an excluded line is taxed at 0 %"
    );
    assert!(LineTax::Excluded.is_excluded());
    assert!(
        !LineTax::Iva { rate: rate("0") }.is_excluded(),
        "`exento` (0 % IVA) is NOT `excluido`; they differ in the XML and in the subtotals"
    );
    assert_eq!(LineTax::Iva { rate: rate("5") }.rate(), rate("5"));
}

// ---------------------------------------------------------------------------
// InvoiceLine::amounts
// ---------------------------------------------------------------------------

#[test]
fn line_amounts_follow_the_two_rounding_points() {
    let line = iva_line("Servicio", "10", "1000.00", "19");
    let amounts = line.amounts().expect("this line cannot overflow");
    assert_eq!(amounts.gross_amount, money("10000.00"));
    assert_eq!(amounts.allowance_amount, Money::ZERO);
    assert_eq!(amounts.taxable_amount, money("10000.00"));
    assert_eq!(amounts.tax_amount, money("1900.00"));
}

#[test]
fn the_allowance_is_subtracted_exactly_with_no_intermediate_rounding() {
    let mut line = iva_line("Licencia", "100", "1500.00", "19");
    line.allowance = money("50000.00");
    let amounts = line.amounts().expect("this line cannot overflow");
    assert_eq!(
        amounts.gross_amount,
        money("150000.00"),
        "gross is round_half_up(unit_price * quantity)"
    );
    assert_eq!(amounts.allowance_amount, money("50000.00"));
    assert_eq!(
        amounts.taxable_amount,
        money("100000.00"),
        "taxable = gross - allowance, exact"
    );
    assert_eq!(
        amounts.tax_amount,
        money("19000.00"),
        "the tax applies to the discounted base, not to the gross"
    );
}

#[test]
fn an_excluded_line_carries_no_tax() {
    let line = excluded_line("Transporte", "3.5", "12345.67");
    let amounts = line.amounts().expect("this line cannot overflow");
    assert_eq!(
        amounts.gross_amount,
        money("43209.85"),
        "3.5 x 12345.67 = 43209.845, half-up to 43209.85"
    );
    assert_eq!(amounts.taxable_amount, money("43209.85"));
    assert_eq!(
        amounts.tax_amount,
        Money::ZERO,
        "an excluded line never produces tax"
    );
}

#[test]
fn line_amounts_report_overflow_as_none() {
    let mut line = iva_line("Overflow", "2", "1.00", "19");
    line.unit_price = Money::MAX;
    line.quantity = qty("2");
    assert_eq!(
        line.amounts(),
        None,
        "MAX x 2 cannot be represented and must be reported as None, not wrapped"
    );
}

// ---------------------------------------------------------------------------
// Invoice::document_id
// ---------------------------------------------------------------------------

#[test]
fn document_id_concatenates_series_and_number_without_a_separator() {
    let mut invoice = valid_invoice();
    assert_eq!(invoice.document_id(), "SETP990000001");

    invoice.series = String::new();
    assert_eq!(
        invoice.document_id(),
        "990000001",
        "an empty series contributes nothing, not even a separator"
    );
}

// ---------------------------------------------------------------------------
// Invoice::totals
// ---------------------------------------------------------------------------

#[test]
fn totals_of_the_minimal_fixture_match_the_frozen_vector() {
    let invoice = invoice_from_fixture("minimal.json");
    let totals = invoice
        .totals()
        .expect("the minimal fixture aggregates cleanly");

    assert_eq!(totals.line_extension_amount, money("10000.00"));
    assert_eq!(totals.tax_exclusive_amount, money("10000.00"));
    assert_eq!(totals.tax_total, money("1900.00"));
    assert_eq!(totals.tax_inclusive_amount, money("11900.00"));
    assert_eq!(totals.payable_amount, money("11900.00"));
    assert_eq!(totals.allowance_total_amount, money("0.00"));
    assert_eq!(totals.excluded_amount, money("0.00"));
    assert_eq!(totals.subtotals.len(), 1, "one rate, one subtotal");
    assert_eq!(totals.subtotals[0].rate, rate("19"));
    assert_eq!(totals.subtotals[0].taxable_amount, money("10000.00"));
    assert_eq!(totals.subtotals[0].tax_amount, money("1900.00"));
}

#[test]
fn totals_of_the_mixed_rates_fixture_match_the_frozen_vector() {
    let invoice = invoice_from_fixture("mixed_rates.json");
    let totals = invoice
        .totals()
        .expect("the mixed fixture aggregates cleanly");

    assert_eq!(
        totals.line_extension_amount,
        money("243209.85"),
        "line extension includes the excluded line's base"
    );
    assert_eq!(totals.allowance_total_amount, money("50000.00"));
    assert_eq!(totals.excluded_amount, money("43209.85"));
    assert_eq!(totals.tax_total, money("19000.00"));
    assert_eq!(totals.tax_exclusive_amount, money("243209.85"));
    assert_eq!(totals.tax_inclusive_amount, money("262209.85"));
    assert_eq!(totals.payable_amount, money("262209.85"));

    assert_eq!(
        totals.subtotals.len(),
        2,
        "two IVA rates are present (0 % and 19 %); the excluded line is not a subtotal"
    );
    assert_eq!(
        totals.subtotals[0].rate,
        rate("0"),
        "subtotals are sorted by ascending rate"
    );
    assert_eq!(totals.subtotals[0].taxable_amount, money("100000.00"));
    assert_eq!(totals.subtotals[0].tax_amount, money("0.00"));
    assert_eq!(totals.subtotals[1].rate, rate("19"));
    assert_eq!(totals.subtotals[1].taxable_amount, money("100000.00"));
    assert_eq!(totals.subtotals[1].tax_amount, money("19000.00"));
}

#[test]
fn excluded_bases_are_counted_once_not_twice() {
    // The classic bug: adding the excluded base both to `excluded_amount` and to
    // a subtotal, so the parts no longer add up to the whole.
    let invoice = invoice_from_fixture("mixed_rates.json");
    let totals = invoice.totals().expect("aggregation must succeed");
    let subtotal_bases = Money::try_sum(totals.subtotals.iter().map(|s| s.taxable_amount))
        .expect("the fixture cannot overflow");
    assert_eq!(
        subtotal_bases
            .checked_add(totals.excluded_amount)
            .expect("no overflow"),
        totals.line_extension_amount,
        "sum(subtotal bases) + excluded must reconstruct line_extension_amount exactly"
    );
}

#[test]
fn several_lines_sharing_a_rate_collapse_into_one_subtotal() {
    let mut invoice = valid_invoice();
    invoice.lines = vec![
        iva_line("A", "1", "100.00", "19"),
        iva_line("B", "1", "200.00", "19"),
        iva_line("C", "1", "300.00", "19"),
    ];
    let totals = invoice.totals().expect("aggregation must succeed");
    assert_eq!(
        totals.subtotals.len(),
        1,
        "three lines at 19 % must produce exactly one subtotal, not three"
    );
    assert_eq!(totals.subtotals[0].taxable_amount, money("600.00"));
    assert_eq!(totals.subtotals[0].tax_amount, money("114.00"));
}

#[test]
fn an_invoice_of_only_excluded_lines_has_no_subtotals_and_no_tax() {
    let mut invoice = valid_invoice();
    invoice.lines = vec![
        excluded_line("Transporte", "1", "1000.00"),
        excluded_line("Servicio medico", "2", "500.00"),
    ];
    let totals = invoice.totals().expect("aggregation must succeed");
    assert!(
        totals.subtotals.is_empty(),
        "no line is taxed, so there is no subtotal to emit"
    );
    assert_eq!(totals.tax_total, Money::ZERO);
    assert_eq!(totals.excluded_amount, money("2000.00"));
    assert_eq!(totals.line_extension_amount, money("2000.00"));
    assert_eq!(
        totals.tax_inclusive_amount, totals.tax_exclusive_amount,
        "with no tax the inclusive and exclusive amounts coincide"
    );
    assert_eq!(totals.payable_amount, money("2000.00"));
}

#[test]
fn totals_on_an_invoice_without_lines_is_an_error_not_an_empty_total() {
    let mut invoice = valid_invoice();
    invoice.lines.clear();
    assert_eq!(
        invoice.totals(),
        Err(TotalsError::NoLines),
        "an invoice with no lines has no totals; the validator reports E-LINE-001 separately"
    );
}

#[test]
fn totals_report_overflow_with_the_zero_based_index_of_the_offending_line() {
    let mut invoice = valid_invoice();
    let mut huge = iva_line("Huge", "1", "1.00", "0");
    huge.unit_price = Money::MAX;
    invoice.lines = vec![huge.clone(), huge];

    // Interpretation: `line_index` is the index of the line whose contribution
    // overflowed the running accumulator. The first line fits on its own, so the
    // accumulator can only blow up while folding in the second one, index 1.
    assert_eq!(
        invoice.totals(),
        Err(TotalsError::Overflow { line_index: 1 }),
        "the overflow must be attributed to the line that broke the accumulator, 0-based"
    );
}
