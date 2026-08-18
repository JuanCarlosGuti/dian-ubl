//! Rules that only have teeth against a document somebody else produced.
//!
//! An invoice built by this crate computes its own totals and its own CUFE, so
//! it satisfies every rule here by construction. A foreign document does not:
//! its declared totals and its declared digest are claims, and this module is
//! where they are checked against a recomputation.

use super::rules::{CUFE_PATH, LEGAL_MONETARY_TOTAL_PATH, error};
use super::{TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS, ValidationCode, ValidationReport};
use crate::cufe::{Cufe, TechnicalKey, compute_cufe};
use crate::model::{Totals, TotalsError};
use crate::money::Money;
use crate::xml::{DeclaredTaxSubtotal, ParsedInvoice, read_invoice};

/// Parses `xml` and runs the semantic rules plus the `E-TOTAL-*`/`E-CUFE-*` ones.
pub(super) fn validate_document(xml: &str, key: Option<&TechnicalKey>) -> ValidationReport {
    let parsed = match read_invoice(xml) {
        Ok(parsed) => parsed,
        Err(report) => return report,
    };

    let mut report = super::validate_invoice(&parsed.invoice);
    match parsed.invoice.totals() {
        Ok(totals) => {
            check_totals(&parsed, &totals, &mut report);
            check_cufe(&parsed, &totals, key, &mut report);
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
            format!("{LEGAL_MONETARY_TOTAL_PATH}/LineExtensionAmount"),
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
            format!("{LEGAL_MONETARY_TOTAL_PATH}/TaxInclusiveAmount"),
            ValidationCode::TaxInclusiveMismatch,
            format!(
                "tax inclusive amount `{declared_tax_inclusive}` differs from tax exclusive \
                 `{declared_tax_exclusive}` plus tax total `{declared_tax_total}`"
            ),
        )),
    }

    if declared_payable != declared_tax_inclusive {
        report.push(error(
            format!("{LEGAL_MONETARY_TOTAL_PATH}/PayableAmount"),
            ValidationCode::PayableAmountMismatch,
            format!(
                "payable amount `{declared_payable}` differs from tax inclusive amount \
                 `{declared_tax_inclusive}`"
            ),
        ));
    }

    check_tax_subtotals(&parsed.declared_tax_subtotals, declared_tax_total, report);
}

/// `E-TOTAL-004` on each subtotal and `E-TOTAL-005` on their sum.
fn check_tax_subtotals(
    subtotals: &[DeclaredTaxSubtotal],
    declared_tax_total: Money,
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
                format!("/Invoice/TaxTotal/TaxSubtotal[{}]/TaxAmount", index + 1),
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
            "/Invoice/TaxTotal/TaxAmount",
            ValidationCode::TaxTotalMismatch,
            format!(
                "tax total `{declared_tax_total}` differs from the sum of its subtotals `{sum}`"
            ),
        ));
    }
}

/// `E-CUFE-002` always, `E-CUFE-001` only when the technical key is available.
fn check_cufe(
    parsed: &ParsedInvoice,
    computed: &Totals,
    key: Option<&TechnicalKey>,
    report: &mut ValidationReport,
) {
    let declared = match Cufe::parse(&parsed.declared_cufe) {
        Ok(declared) => declared,
        Err(e) => {
            report.push(error(
                CUFE_PATH,
                ValidationCode::MalformedCufe,
                format!("the CUFE is malformed: {e}"),
            ));
            return;
        }
    };

    // Without the technical key the digest simply cannot be recomputed. Saying
    // "valid" would be a lie, so the CLI documents the difference instead.
    let Some(key) = key else { return };
    let Ok(recomputed) = compute_cufe(&parsed.invoice, computed, key) else {
        return;
    };
    if recomputed != declared {
        report.push(error(
            CUFE_PATH,
            ValidationCode::CufeMismatch,
            format!(
                "the CUFE in the document does not match the one recomputed from its contents \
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
