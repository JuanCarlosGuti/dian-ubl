//! Tests for the strict JSON input format.
//!
//! The two things that matter here are the round-trip invariant and the
//! strictness: a mistyped field name must be an error, because a silently
//! dropped `unit_pirce` is a wrong invoice that nobody notices until DIAN says
//! no.

mod common;

use dian_ubl::input::{self, InputError, InvoiceInput};
use dian_ubl::model::Environment;
use time::macros::{date, offset, time};

use common::{invoice_from_fixture, money, qty, read_fixture, valid_invoice};

#[test]
fn the_minimal_fixture_maps_onto_the_expected_domain_object() {
    let invoice = invoice_from_fixture("minimal.json");
    assert_eq!(invoice.series, "SETP");
    assert_eq!(invoice.number, "990000001");
    assert_eq!(invoice.issue_date, date!(2026 - 03 - 15));
    assert_eq!(invoice.issue_time, time!(10:30:00));
    assert_eq!(invoice.issue_offset, offset!(-05:00));
    assert_eq!(invoice.environment, Environment::Test);
    assert_eq!(invoice.currency, "COP");
    assert_eq!(invoice.supplier.identification.number, "900373115");
    assert_eq!(invoice.supplier.identification.check_digit, Some(3));
    assert_eq!(invoice.supplier.trade_name.as_deref(), Some("Andina"));
    assert_eq!(invoice.customer.trade_name, None);
    assert_eq!(invoice.payment_means.code, "1");
    assert_eq!(invoice.payment_means.due_date, None);
    assert!(invoice.notes.is_empty());
    assert_eq!(invoice.lines.len(), 1);
    assert_eq!(invoice.lines[0].quantity, qty("10"));
    assert_eq!(invoice.lines[0].unit_price, money("1000.00"));
    assert_eq!(invoice.lines[0].item_code.as_deref(), Some("SRV-001"));
    assert_eq!(
        invoice,
        valid_invoice(),
        "the fixture and the hand-built invoice must describe the same document"
    );
}

#[test]
fn the_mixed_rates_fixture_keeps_its_notes_and_due_date() {
    let invoice = invoice_from_fixture("mixed_rates.json");
    assert_eq!(
        invoice.notes,
        vec![
            "Pago a 30 dias.".to_owned(),
            "Orden de compra OC-4471.".to_owned()
        ],
        "notes keep their order; they are emitted as cbc:Note in the same order"
    );
    assert_eq!(invoice.payment_means.code, "2");
    assert_eq!(invoice.payment_means.due_date, Some(date!(2026 - 04 - 14)));
    assert_eq!(invoice.lines.len(), 3);
    assert_eq!(invoice.lines[2].unit_code, "KGM");
    assert_eq!(invoice.lines[2].item_code, None);
}

#[test]
fn an_absent_series_becomes_an_empty_string() {
    let json = read_fixture("minimal.json").replace(r#""series": "SETP","#, "");
    let invoice = input::from_json(&json).expect("series is optional");
    assert_eq!(
        invoice.series, "",
        "no prefix is represented as an empty series, never as a literal `null`"
    );

    let json = read_fixture("minimal.json").replace(r#""series": "SETP""#, r#""series": null"#);
    let invoice = input::from_json(&json).expect("an explicit null is the same as absent");
    assert_eq!(invoice.series, "");
}

#[test]
fn an_absent_currency_defaults_to_cop() {
    let json = read_fixture("minimal.json").replace(r#""currency": "COP","#, "");
    let invoice = input::from_json(&json).expect("currency is optional");
    assert_eq!(
        invoice.currency,
        dian_ubl::DEFAULT_CURRENCY,
        "an absent currency means COP"
    );
}

#[test]
fn optional_line_fields_have_defaults() {
    let json = read_fixture("minimal.json")
        .replace(r#""item_code": "SRV-001","#, "")
        .replace(r#""allowance": "0.00","#, "");
    let invoice = input::from_json(&json).expect("item_code and allowance are optional");
    assert_eq!(invoice.lines[0].item_code, None);
    assert_eq!(
        invoice.lines[0].allowance,
        dian_ubl::Money::ZERO,
        "an absent allowance defaults to 0.00, not to an error"
    );
}

#[test]
fn absent_notes_default_to_an_empty_list() {
    let json = read_fixture("minimal.json").replace(r#""notes": [],"#, "");
    let invoice = input::from_json(&json).expect("notes are optional");
    assert!(invoice.notes.is_empty());
}

#[test]
fn unknown_fields_are_rejected_everywhere() {
    // The typo that motivated `deny_unknown_fields` in the first place.
    let typo = read_fixture("minimal.json").replace(r#""unit_price""#, r#""unit_pirce""#);
    let err = input::from_json(&typo).expect_err("a mistyped field name must be an error");
    assert!(
        matches!(err, InputError::Json(_)),
        "a rejected field is a JSON-shape problem, got: {err:?}"
    );

    let extra_top_level =
        read_fixture("minimal.json").replace(r#""notes": [],"#, r#""notes": [], "total": "0","#);
    assert!(
        matches!(input::from_json(&extra_top_level), Err(InputError::Json(_))),
        "an unknown top-level field must be rejected too"
    );

    let extra_party = read_fixture("minimal.json").replace(
        r#""name": "COMERCIALIZADORA ANDINA SAS","#,
        r#""name": "COMERCIALIZADORA ANDINA SAS", "nickname": "Andi","#,
    );
    assert!(
        matches!(input::from_json(&extra_party), Err(InputError::Json(_))),
        "an unknown field inside Party must be rejected too"
    );
}

#[test]
fn a_malformed_date_names_the_offending_field() {
    let json = read_fixture("minimal.json").replace(r#""2026-03-15""#, r#""15/03/2026""#);
    match input::from_json(&json) {
        Err(InputError::Field { field, reason }) => {
            assert_eq!(
                field, "issue_date",
                "the error must point at the field the user has to fix"
            );
            assert!(!reason.is_empty(), "the reason must say something useful");
        }
        other => panic!("a non-ISO date must be InputError::Field, got {other:?}"),
    }
}

#[test]
fn a_malformed_time_names_the_offending_field() {
    for bad in ["10:30:00", "25:00:00-05:00", "10:30-05:00", ""] {
        let json =
            read_fixture("minimal.json").replace(r#""10:30:00-05:00""#, &format!("\"{bad}\""));
        match input::from_json(&json) {
            Err(InputError::Field { field, .. }) => assert_eq!(
                field, "issue_time",
                "`{bad}` is not a valid `HH:MM:SS+-HH:MM` value"
            ),
            other => panic!("`{bad}` must be InputError::Field, got {other:?}"),
        }
    }
}

#[test]
fn an_amount_with_too_many_decimals_is_rejected_at_parse_time() {
    let json = read_fixture("minimal.json").replace(r#""1000.00""#, r#""1000.001""#);
    assert!(
        input::from_json(&json).is_err(),
        "three decimals on a monetary amount must fail rather than be truncated"
    );
}

#[test]
fn round_trip_through_to_json_preserves_the_invoice() {
    for fixture in [
        "minimal.json",
        "mixed_rates.json",
        "invalid_many_errors.json",
    ] {
        let original = invoice_from_fixture(fixture);
        let rendered =
            input::to_json(&original).unwrap_or_else(|e| panic!("`{fixture}` must render: {e}"));
        let back = input::from_json(&rendered).unwrap_or_else(|e| {
            panic!("`{fixture}` must round-trip, got: {e}\nJSON was:\n{rendered}")
        });
        assert_eq!(
            back, original,
            "from_json(to_json(x)) must equal x for `{fixture}`"
        );
    }
}

#[test]
fn round_trip_survives_an_empty_series_and_an_absent_currency() {
    // The two fields whose JSON shape differs from the domain shape: `""` maps
    // to `null`, and the default currency has to survive the trip.
    let mut invoice = valid_invoice();
    invoice.series = String::new();
    let rendered = input::to_json(&invoice).expect("rendering must succeed");
    let back = input::from_json(&rendered).expect("the rendered form must parse back");
    assert_eq!(back, invoice, "JSON was:\n{rendered}");
}

#[test]
fn amounts_are_rendered_as_strings_in_the_output_json() {
    let rendered = input::to_json(&valid_invoice()).expect("rendering must succeed");
    assert!(
        rendered.contains("\"1000.00\""),
        "monetary amounts must be quoted so they never pass through an f64:\n{rendered}"
    );
    assert!(
        !rendered.contains(": 1000.00") && !rendered.contains(":1000.00"),
        "an unquoted numeric amount would defeat the whole point:\n{rendered}"
    );
}

#[test]
fn invoice_input_can_be_converted_on_its_own() {
    // `InvoiceInput` is public, so the two-step route must work as well as the
    // one-step `from_json`.
    let raw: InvoiceInput =
        serde_json::from_str(&read_fixture("minimal.json")).expect("the fixture must deserialise");
    assert_eq!(raw.series.as_deref(), Some("SETP"));
    assert_eq!(raw.issue_time, "10:30:00-05:00");
    let invoice = raw.into_invoice().expect("the conversion must succeed");
    assert_eq!(invoice, valid_invoice());
}
