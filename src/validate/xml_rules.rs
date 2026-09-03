//! Rules that only have teeth against a document somebody else produced.
//!
//! An invoice built by this crate computes its own totals and its own CUFE, so
//! it satisfies every rule here by construction. A foreign document does not:
//! its declared totals and its declared digest are claims, and this module is
//! where they are checked against a recomputation.

use super::rules::error;
use super::{TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS, ValidationCode, ValidationReport};
use crate::cufe::{Cufe, SoftwarePin, TechnicalKey, compute_cude, compute_cufe};
use crate::model::{DocumentKind, Totals, TotalsError};
use crate::money::Money;
use crate::xml::{DeclaredTaxSubtotal, ParsedInvoice, read_document};

/// Parses `xml` and runs the semantic rules plus the `E-TOTAL-*`, `E-CUFE-*` and
/// `E-CN-*` ones.
///
/// Accepts both an `Invoice` and a `CreditNote`; the document decides which rules
/// apply. A credit note runs every shared rule plus its own, and its unique code
/// is recomputed from the software PIN rather than the technical key.
pub(super) fn validate_document(
    xml: &str,
    key: Option<&TechnicalKey>,
    pin: Option<&SoftwarePin>,
) -> ValidationReport {
    let parsed = match read_document(xml) {
        Ok(parsed) => parsed,
        Err(report) => return report,
    };

    let mut report = super::validate_invoice(&parsed.invoice);
    if let Some(fields) = parsed.credit_note.as_ref() {
        super::credit_note_rules::validate(fields, &mut report);
    }
    match parsed.invoice.totals() {
        Ok(totals) => {
            check_totals(&parsed, &totals, &mut report);
            check_unique_code(&parsed, &totals, key, pin, &mut report);
        }
        // `E-LINE-001` (no lines) and `E-TOTAL-006` (overflow) were already
        // reported by the semantic pass; without totals there is nothing left to
        // compare the declared values against.
        Err(TotalsError::NoLines | TotalsError::Overflow { .. }) => {}
    }
    report
}

/// `E-TOTAL-001` … `E-TOTAL-005`.
fn check_totals(parsed: &ParsedInvoice, computed: &Totals, report: &mut ValidationReport) {
    // Paths carry the document's own root, so a finding on a credit note reads
    // `/CreditNote/...` and not a prefix that document does not have.
    let monetary_total_path = format!("{}/LegalMonetaryTotal", parsed.kind.path_prefix());
    let legal_monetary_total_path = monetary_total_path.as_str();
    let Some(declared_line_extension) = amount(&parsed.declared_line_extension_amount) else {
        return;
    };
    let Some(declared_tax_exclusive) = amount(&parsed.declared_tax_exclusive_amount) else {
        return;
    };
    let Some(declared_tax_inclusive) = amount(&parsed.declared_tax_inclusive_amount) else {
        return;
    };
    let Some(declared_payable) = amount(&parsed.declared_payable_amount) else {
        return;
    };
    let Some(declared_tax_total) = amount(&parsed.declared_tax_total) else {
        return;
    };

    if declared_line_extension != computed.line_extension_amount {
        report.push(error(
            format!("{legal_monetary_total_path}/LineExtensionAmount"),
            ValidationCode::LineExtensionMismatch,
            format!(
                "line extension amount `{declared_line_extension}` differs from the sum of the \
                 lines `{}`",
                computed.line_extension_amount
            ),
        ));
    }

    match declared_tax_exclusive.checked_add(declared_tax_total) {
        Some(expected_inclusive) if expected_inclusive == declared_tax_inclusive => {}
        _ => report.push(error(
            format!("{legal_monetary_total_path}/TaxInclusiveAmount"),
            ValidationCode::TaxInclusiveMismatch,
            format!(
                "tax inclusive amount `{declared_tax_inclusive}` differs from tax exclusive \
                 `{declared_tax_exclusive}` plus tax total `{declared_tax_total}`"
            ),
        )),
    }

    if declared_payable != declared_tax_inclusive {
        report.push(error(
            format!("{legal_monetary_total_path}/PayableAmount"),
            ValidationCode::PayableAmountMismatch,
            format!(
                "payable amount `{declared_payable}` differs from tax inclusive amount \
                 `{declared_tax_inclusive}`"
            ),
        ));
    }

    check_tax_subtotals(
        &parsed.declared_tax_subtotals,
        declared_tax_total,
        parsed.kind.path_prefix(),
        report,
    );
}

/// `E-TOTAL-004` on each subtotal and `E-TOTAL-005` on their sum.
fn check_tax_subtotals(
    subtotals: &[DeclaredTaxSubtotal],
    declared_tax_total: Money,
    prefix: &str,
    report: &mut ValidationReport,
) {
    for (index, subtotal) in subtotals.iter().enumerate() {
        let Some(recomputed) = subtotal.taxable_amount.checked_mul_rate(subtotal.rate) else {
            continue;
        };
        let drift = subtotal
            .tax_amount
            .checked_sub(recomputed)
            .and_then(Money::checked_abs);
        let outside_tolerance =
            drift.is_none_or(|d| d.minor_units() > TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS);
        if outside_tolerance {
            report.push(error(
                format!("{prefix}/TaxTotal/TaxSubtotal[{}]/TaxAmount", index + 1),
                ValidationCode::TaxSubtotalMismatch,
                format!(
                    "tax amount `{}` differs from `{recomputed}` ({} % of `{}`) by more than the \
                     allowed COP {}",
                    subtotal.tax_amount,
                    subtotal.rate,
                    subtotal.taxable_amount,
                    Money::from_minor_units(TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS)
                ),
            ));
        }
    }

    let Some(sum) = Money::try_sum(subtotals.iter().map(|s| s.tax_amount)) else {
        return;
    };
    if sum != declared_tax_total {
        report.push(error(
            format!("{prefix}/TaxTotal/TaxAmount"),
            ValidationCode::TaxTotalMismatch,
            format!(
                "tax total `{declared_tax_total}` differs from the sum of its subtotals `{sum}`"
            ),
        ));
    }
}

/// `E-CUFE-002` always, `E-CUFE-001` only when the matching secret is available.
///
/// Which secret matters: an invoice's CUFE is built from the technical key, a
/// credit note's CUDE from the software PIN. Using one for the other yields a
/// digest that is well-formed and wrong, which no shape check would catch — so
/// each document only ever gets its own.
fn check_unique_code(
    parsed: &ParsedInvoice,
    computed: &Totals,
    key: Option<&TechnicalKey>,
    pin: Option<&SoftwarePin>,
    report: &mut ValidationReport,
) {
    let code_path = format!("{}/UUID", parsed.kind.path_prefix());
    let code_path = code_path.as_str();
    let declared = match Cufe::parse(&parsed.declared_cufe) {
        Ok(declared) => declared,
        Err(e) => {
            report.push(error(
                code_path,
                ValidationCode::MalformedCufe,
                format!("the {} is malformed: {e}", parsed.kind.unique_code_name()),
            ));
            return;
        }
    };

    // Without the matching secret the digest simply cannot be recomputed. Saying
    // "valid" would be a lie, so the CLI documents the difference instead.
    let recomputed = match parsed.kind {
        DocumentKind::Invoice => {
            let Some(key) = key else { return };
            compute_cufe(&parsed.invoice, computed, key)
        }
        DocumentKind::CreditNote => {
            let Some(pin) = pin else { return };
            compute_cude(&parsed.invoice, computed, pin)
        }
    };
    let Ok(recomputed) = recomputed else { return };
    if recomputed != declared {
        let name = parsed.kind.unique_code_name();
        report.push(error(
            code_path,
            ValidationCode::CufeMismatch,
            format!(
                "the {name} in the document does not match the one recomputed from its contents \
                 (`{recomputed}`)"
            ),
        ));
    }
}

/// Re-reads a declared amount. `read_invoice` already refused the document if any
/// of them was unreadable, so `None` here means the rule simply has nothing to
/// compare and stays quiet.
fn amount(declared: &str) -> Option<Money> {
    Money::parse(declared).ok()
}
