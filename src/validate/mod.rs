//! Accumulating validator.
//!
//! Every entry point in this module collects **all** the problems it can find and
//! returns them together. Nothing short-circuits on the first error, except when
//! the XML itself cannot be parsed.

mod codes;
mod credit_note_rules;
mod report;
mod rules;
mod xml_rules;

pub use codes::ValidationCode;
pub use report::{ValidationError, ValidationReport};

use crate::cufe::{Cufe, CufeError, SoftwarePin, TechnicalKey, compute_cufe};
use crate::model::{Invoice, Totals, TotalsError};
use rules::PartyRole;

/// Absolute tolerance, in centavos, allowed when re-deriving a tax amount from a
/// base and a rate on a document produced by someone else. DIAN grants COP 1.
pub const TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS: i64 = 100;

/// Earliest issue date accepted (start of DIAN electronic invoicing).
pub const MIN_ISSUE_YEAR: i32 = 2019;
/// Latest issue date accepted.
pub const MAX_ISSUE_YEAR: i32 = 2099;

/// IVA rates accepted by v1, as percentages.
pub const SUPPORTED_IVA_RATES: [&str; 3] = ["0", "5", "19"];

/// Runs every semantic rule over an invoice. Never short-circuits.
#[must_use]
pub fn validate_invoice(invoice: &Invoice) -> ValidationReport {
    let mut report = ValidationReport::new();

    rules::check_document_id(invoice, &mut report);
    rules::check_document_fields(invoice, &mut report);
    rules::check_payment_means(invoice, &mut report);
    rules::check_party(&invoice.supplier, PartyRole::Supplier, &mut report);
    rules::check_party(&invoice.customer, PartyRole::Customer, &mut report);
    rules::check_lines(invoice, &mut report);

    // Aggregating is arithmetic, not a rule, but an overflow has to surface
    // somewhere: `E-TOTAL-006` is where. The empty-invoice case is already
    // covered by `E-LINE-001`, so it is not reported twice.
    if let Err(TotalsError::Overflow { line_index }) = invoice.totals() {
        report.push(rules::error(
            rules::LEGAL_MONETARY_TOTAL_PATH,
            ValidationCode::MonetaryOverflow,
            format!(
                "aggregating line {} overflowed the monetary range",
                line_index + 1
            ),
        ));
    }

    report
}

/// Parses and validates an existing UBL document.
///
/// When `key` is `Some`, the CUFE carried in the document is recomputed and
/// compared. When it is `None`, the CUFE is only checked for shape.
#[must_use]
pub fn validate_xml(xml: &str, key: Option<&TechnicalKey>) -> ValidationReport {
    xml_rules::validate_document(xml, key, None)
}

/// Same as [`validate_xml`], plus the software PIN needed to recompute the CUDE
/// of a `CreditNote`.
///
/// Two secrets rather than one because DIAN uses two: the CUFE of an invoice is
/// built from the technical key, the CUDE of a credit note from the PIN of the
/// registered software. Passing only the key still validates a credit note
/// completely except for its CUDE, which is then checked for shape alone.
#[must_use]
pub fn validate_xml_with(
    xml: &str,
    key: Option<&TechnicalKey>,
    pin: Option<&SoftwarePin>,
) -> ValidationReport {
    xml_rules::validate_document(xml, key, pin)
}

/// An [`Invoice`] that passed [`validate_invoice`], with its totals and CUFE
/// computed once. This is the only input the XML writer accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidInvoice {
    invoice: Invoice,
    totals: Totals,
    cufe: Cufe,
}

impl ValidInvoice {
    /// Validates, aggregates totals and computes the CUFE in one step.
    pub fn new(invoice: Invoice, key: &TechnicalKey) -> Result<ValidInvoice, ValidationReport> {
        let mut report = validate_invoice(&invoice);
        if !report.is_empty() {
            return Err(report);
        }

        // A validated invoice cannot fail either of the two steps below. They are
        // still handled as errors rather than unwrapped: a rule that stops
        // guarding one of them must degrade into a report, never into a panic.
        let totals = match invoice.totals() {
            Ok(totals) => totals,
            Err(e) => {
                report.push(rules::error(
                    rules::LEGAL_MONETARY_TOTAL_PATH,
                    ValidationCode::MonetaryOverflow,
                    format!("the totals could not be aggregated: {e}"),
                ));
                return Err(report);
            }
        };

        let cufe = match compute_cufe(&invoice, &totals, key) {
            Ok(cufe) => cufe,
            Err(e) => {
                let code = match e {
                    CufeError::SupplierMustBeNit => ValidationCode::SupplierMustBeNit,
                    _ => ValidationCode::MonetaryOverflow,
                };
                report.push(rules::error(
                    rules::CUFE_PATH,
                    code,
                    format!("the CUFE could not be computed: {e}"),
                ));
                return Err(report);
            }
        };

        Ok(ValidInvoice {
            invoice,
            totals,
            cufe,
        })
    }

    /// The underlying invoice.
    #[must_use]
    pub fn invoice(&self) -> &Invoice {
        &self.invoice
    }

    /// Totals aggregated at construction time.
    #[must_use]
    pub fn totals(&self) -> &Totals {
        &self.totals
    }

    /// CUFE computed at construction time.
    #[must_use]
    pub fn cufe(&self) -> &Cufe {
        &self.cufe
    }

    /// Discards the validation evidence and returns the plain invoice.
    #[must_use]
    pub fn into_invoice(self) -> Invoice {
        self.invoice
    }
}
