//! Shared helpers for the integration test suite.
//!
//! Everything here is test *scaffolding*: fixture loading, small constructors so
//! that a test can say what it is about instead of drowning in struct literals,
//! and a line-oriented diff so a golden mismatch is debuggable.
//!
//! No helper implements domain logic. When a helper needs an amount it goes
//! through the public API (`Money::parse`, `Quantity::parse`, ...) exactly like
//! production code would, so a broken parser shows up as a broken helper rather
//! than being papered over.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use dian_ubl::cufe::TechnicalKey;
use dian_ubl::model::{
    Address, Environment, IdentificationKind, Invoice, InvoiceLine, LineTax, Party,
    PartyIdentification, PaymentMeans,
};
use dian_ubl::money::{Money, Quantity, TaxRate};
use time::macros::{date, offset, time};

/// Synthetic technical key frozen by the contract. It is **not** a DIAN
/// credential: it exists only so the CUFE reference vectors are reproducible.
pub const TEST_TECHNICAL_KEY: &str = "TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY";

/// Synthetic software PIN, frozen by the contract. It is **not** a DIAN
/// credential either.
///
/// Vive aquí y no dentro de un solo archivo de tests a propósito: cuando estaba
/// suelto en `credit_note.rs`, escribir un test del CUDE en otro archivo exigía
/// acordarse de que el PIN existía, y la suite de HTTP se olvidó — por eso un
/// fixture con el CUDE equivocado pasó desapercibido.
pub const TEST_SOFTWARE_PIN: &str = "TEST-SOFTWARE-PIN-NOT-A-REAL-DIAN-PIN";

/// CUDE de `tests/fixtures/credit_note_type20.xml`, congelado por el contrato.
pub const CREDIT_NOTE_20_CUDE: &str = "9441bee7331ebfae98cbb6fcc8927520a4f04e13661a2908fe440fe5e253cf5bf2ed28822d0cd12b6895a8de6b9816c6";

/// CUDE de `tests/fixtures/credit_note_type22.xml`, congelado por el contrato.
pub const CREDIT_NOTE_22_CUDE: &str = "39c17adb51a549ac41e2902c9557aa647dc09dd8c795803a808e468e14507a634adf14c6299cd1d1a54c8b2eab38ce37";

/// CUFE of `tests/fixtures/minimal.json`, frozen by the contract.
pub const MINIMAL_CUFE: &str = "d97baa5964b9036a95c62200dd7fae455e8ae0839aa8a5536521e2546b594dae9323e33158472d312cf7eeb95f3dfc1c";

/// CUFE of `tests/fixtures/mixed_rates.json`, frozen by the contract.
pub const MIXED_RATES_CUFE: &str = "7fdeb555cd6000d415845267a636c94d87727ee9f4ec90238649025edbc0b6f99bc010c88b8e768cfb208d079fbbf334";

// ---------------------------------------------------------------------------
// Paths and file access
// ---------------------------------------------------------------------------

/// Root of the crate, resolved at compile time so tests do not depend on cwd.
#[must_use]
pub fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[must_use]
pub fn fixture_path(name: &str) -> PathBuf {
    crate_root().join("tests").join("fixtures").join(name)
}

#[must_use]
pub fn golden_path(name: &str) -> PathBuf {
    crate_root().join("tests").join("golden").join(name)
}

#[must_use]
pub fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read `{}`: {e}", path.display()))
}

/// Reads a JSON fixture by file name, e.g. `read_fixture("minimal.json")`.
#[must_use]
pub fn read_fixture(name: &str) -> String {
    read_text(&fixture_path(name))
}

/// Reads a golden file by file name, e.g. `read_golden("minimal.xml")`.
#[must_use]
pub fn read_golden(name: &str) -> String {
    read_text(&golden_path(name))
}

/// Parses a fixture into an [`Invoice`], failing loudly with the fixture name.
#[must_use]
pub fn invoice_from_fixture(name: &str) -> Invoice {
    dian_ubl::input::from_json(&read_fixture(name))
        .unwrap_or_else(|e| panic!("fixture `{name}` must deserialise into an Invoice, got: {e}"))
}

// ---------------------------------------------------------------------------
// Small constructors
// ---------------------------------------------------------------------------

/// `Money::parse`, with the offending literal in the panic message.
#[must_use]
pub fn money(literal: &str) -> Money {
    Money::parse(literal).unwrap_or_else(|e| panic!("`{literal}` must parse as Money, got: {e}"))
}

/// `Quantity::parse`, with the offending literal in the panic message.
#[must_use]
pub fn qty(literal: &str) -> Quantity {
    Quantity::parse(literal)
        .unwrap_or_else(|e| panic!("`{literal}` must parse as Quantity, got: {e}"))
}

/// `TaxRate::parse`, with the offending literal in the panic message.
#[must_use]
pub fn rate(literal: &str) -> TaxRate {
    TaxRate::parse(literal)
        .unwrap_or_else(|e| panic!("`{literal}` must parse as TaxRate, got: {e}"))
}

/// The frozen synthetic technical key as a [`TechnicalKey`].
#[must_use]
pub fn technical_key() -> TechnicalKey {
    TechnicalKey::new(TEST_TECHNICAL_KEY).unwrap_or_else(|e| {
        panic!("the frozen test key must be accepted by TechnicalKey::new: {e}")
    })
}

#[must_use]
pub fn bogota_address() -> Address {
    Address {
        line: "CALLE 100 # 7-33 OFICINA 401".to_owned(),
        city_code: "11001".to_owned(),
        city_name: "Bogota D.C.".to_owned(),
        department_code: "11".to_owned(),
        department_name: "Bogota D.C.".to_owned(),
        country_code: "CO".to_owned(),
    }
}

#[must_use]
pub fn barranquilla_address() -> Address {
    Address {
        line: "CARRERA 54 # 72-80".to_owned(),
        city_code: "08001".to_owned(),
        city_name: "Barranquilla".to_owned(),
        department_code: "08".to_owned(),
        department_name: "Atlantico".to_owned(),
        country_code: "CO".to_owned(),
    }
}

/// A party identified by a NIT, mirroring the supplier of `minimal.json`.
#[must_use]
pub fn supplier_party() -> Party {
    Party {
        identification: PartyIdentification {
            kind: IdentificationKind::Nit,
            number: "900373115".to_owned(),
            check_digit: Some(3),
        },
        name: "COMERCIALIZADORA ANDINA SAS".to_owned(),
        trade_name: Some("Andina".to_owned()),
        address: bogota_address(),
        email: Some("facturacion@ejemplo.invalid".to_owned()),
        phone: Some("6011234567".to_owned()),
    }
}

/// The customer of `minimal.json`: also a NIT, but with no contact block.
#[must_use]
pub fn customer_party() -> Party {
    Party {
        identification: PartyIdentification {
            kind: IdentificationKind::Nit,
            number: "800197268".to_owned(),
            check_digit: Some(4),
        },
        name: "DISTRIBUIDORA DEL CARIBE SAS".to_owned(),
        trade_name: None,
        address: barranquilla_address(),
        email: None,
        phone: None,
    }
}

/// A line with the given quantity, unit price and IVA rate, no discount.
#[must_use]
pub fn iva_line(
    description: &str,
    quantity: &str,
    unit_price: &str,
    iva_rate: &str,
) -> InvoiceLine {
    InvoiceLine {
        description: description.to_owned(),
        item_code: None,
        quantity: qty(quantity),
        unit_code: "94".to_owned(),
        unit_price: money(unit_price),
        allowance: money("0.00"),
        tax: LineTax::Iva {
            rate: rate(iva_rate),
        },
    }
}

/// An `excluido` line: outside the IVA base entirely.
#[must_use]
pub fn excluded_line(description: &str, quantity: &str, unit_price: &str) -> InvoiceLine {
    InvoiceLine {
        description: description.to_owned(),
        item_code: None,
        quantity: qty(quantity),
        unit_code: "94".to_owned(),
        unit_price: money(unit_price),
        allowance: money("0.00"),
        tax: LineTax::Excluded,
    }
}

/// The exact invoice described by `tests/fixtures/minimal.json`.
///
/// Building it in Rust rather than reading the fixture lets a test mutate one
/// field and keep everything else known-valid, which is how nearly every
/// validator test is written.
#[must_use]
pub fn valid_invoice() -> Invoice {
    Invoice {
        series: "SETP".to_owned(),
        number: "990000001".to_owned(),
        issue_date: date!(2026 - 03 - 15),
        issue_time: time!(10:30:00),
        issue_offset: offset!(-05:00),
        environment: Environment::Test,
        currency: "COP".to_owned(),
        supplier: supplier_party(),
        customer: customer_party(),
        payment_means: PaymentMeans {
            code: "1".to_owned(),
            method_code: "10".to_owned(),
            due_date: None,
        },
        lines: vec![InvoiceLine {
            description: "Servicio de consultoria".to_owned(),
            item_code: Some("SRV-001".to_owned()),
            quantity: qty("10"),
            unit_code: "94".to_owned(),
            unit_price: money("1000.00"),
            allowance: money("0.00"),
            tax: LineTax::Iva { rate: rate("19") },
        }],
        notes: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Assertions
// ---------------------------------------------------------------------------

/// Compares two texts byte for byte and, on mismatch, prints a line diff.
///
/// Golden comparisons are deliberately textual: normalising whitespace or going
/// through a DOM would destroy the determinism guarantee the golden exists for.
pub fn assert_text_eq(what: &str, expected: &str, actual: &str) {
    if expected == actual {
        return;
    }
    panic!(
        "{what} does not match byte for byte.\n\
         expected {} bytes, got {} bytes\n\
         --- line diff (expected | actual) ---\n{}",
        expected.len(),
        actual.len(),
        line_diff(expected, actual)
    );
}

/// A minimal line-by-line diff. Only the differing lines plus their index are
/// printed, which is what makes a golden failure actionable.
#[must_use]
pub fn line_diff(expected: &str, actual: &str) -> String {
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    let mut out = String::new();
    let max = expected_lines.len().max(actual_lines.len());
    let mut shown = 0usize;
    for i in 0..max {
        let e = expected_lines.get(i).copied();
        let a = actual_lines.get(i).copied();
        if e == a {
            continue;
        }
        shown += 1;
        if shown > 25 {
            out.push_str("  ... (further differences suppressed)\n");
            break;
        }
        let n = i + 1;
        out.push_str(&format!(
            "  line {n}:\n    expected: {e:?}\n    actual:   {a:?}\n"
        ));
    }
    if shown == 0 {
        out.push_str(
            "  lines are equal; the difference is in line endings or the trailing newline\n",
        );
    }
    out
}

/// `true` when `s` looks like `-?\d+\.\d{2}`, the only shape `Money::Display`
/// may ever produce. Hand-rolled so the suite needs no regex dependency.
#[must_use]
pub fn is_money_display_shape(s: &str) -> bool {
    let body = s.strip_prefix('-').unwrap_or(s);
    let Some((int_part, frac_part)) = body.split_once('.') else {
        return false;
    };
    !int_part.is_empty()
        && int_part.bytes().all(|b| b.is_ascii_digit())
        && frac_part.len() == 2
        && frac_part.bytes().all(|b| b.is_ascii_digit())
        && body.matches('.').count() == 1
}
