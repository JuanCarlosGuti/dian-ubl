//! Rules that only exist for a `CreditNote`.
//!
//! DIAN defines two kinds of credit note and the difference is not cosmetic: a
//! type `20` note points at an invoice and a type `22` note does not, and each
//! *requires* what the other forbids. Getting that pair wrong is the single most
//! common way a credit note is rejected, and it is invisible to a schema check —
//! both documents are perfectly valid XML.
//!
//! Sources for the code lists are in `DECISIONES.md`, decision 12. Where the
//! research did not reach the DIAN's own text, the rule is absent rather than
//! guessed: this module does **not** validate `CustomizationID` or `ProfileID`,
//! because their exact values for a credit note under Anexo Técnico 1.9 could
//! not be confirmed.

use super::{ValidationCode, ValidationReport, rules::error};
use crate::cufe::Cufe;
use crate::model::CreditNoteType;
use crate::xml::CreditNoteFields;

/// The six correction concepts of `cac:DiscrepancyResponse/cbc:ResponseCode`.
///
/// Confirmed in three independent secondary sources that agree exactly, one of
/// which cites section 13.2.7.4 of the Anexo Técnico 1.9. There is **no** generic
/// "otros" concept: the list ends at six.
const DISCREPANCY_CODES: [(&str, &str); 6] = [
    (
        "1",
        "devolución parcial de los bienes o no aceptación parcial del servicio",
    ),
    ("2", "anulación de factura electrónica"),
    ("3", "rebaja o descuento parcial o total"),
    ("4", "ajuste de precio"),
    ("5", "descuento comercial por pronto pago"),
    ("6", "descuento comercial por volumen de ventas"),
];

/// The concept that only makes sense against a referenced invoice.
const ANNULMENT_CODE: &str = "2";

/// Runs every `E-CN-*` rule against the credit-note-only part of a document.
pub(super) fn validate(fields: &CreditNoteFields, report: &mut ValidationReport) {
    let kind = check_type_code(fields, report);
    check_reference_pairing(fields, kind, report);
    check_referenced_cufe(fields, report);
    check_discrepancy(fields, kind, report);
}

/// `E-CN-001`.
fn check_type_code(
    fields: &CreditNoteFields,
    report: &mut ValidationReport,
) -> Option<CreditNoteType> {
    let Some(code) = fields.type_code.as_deref() else {
        report.push(error(
            "/CreditNote/CreditNoteTypeCode",
            ValidationCode::InvalidCreditNoteType,
            "the credit note carries no `cbc:CreditNoteTypeCode`; DIAN requires `20` \
             (references an invoice) or `22` (does not)",
        ));
        return None;
    };
    match CreditNoteType::from_code(code) {
        Some(kind) => Some(kind),
        None => {
            // `91` was the code of a superseded schema. Naming it turns a
            // puzzling rejection into an obvious "this document is old".
            let hint = if code.trim() == "91" {
                " — `91` belongs to a superseded version of the DIAN schema"
            } else {
                ""
            };
            report.push(error(
                "/CreditNote/CreditNoteTypeCode",
                ValidationCode::InvalidCreditNoteType,
                format!("credit note type `{code}` is not `20` or `22`{hint}"),
            ));
            None
        }
    }
}

/// `E-CN-002`, `E-CN-003` and `E-CN-004`: what each type requires and forbids.
fn check_reference_pairing(
    fields: &CreditNoteFields,
    kind: Option<CreditNoteType>,
    report: &mut ValidationReport,
) {
    // With an unreadable type code there is no rule to apply: reporting both
    // "you need a reference" and "you must not have one" would be noise.
    let Some(kind) = kind else { return };

    match kind {
        CreditNoteType::WithReference => {
            if fields.billing_reference.is_none() {
                report.push(error(
                    "/CreditNote/BillingReference",
                    ValidationCode::MissingBillingReference,
                    "a type `20` credit note must carry \
                     `cac:BillingReference/cac:InvoiceDocumentReference` with the invoice it \
                     affects",
                ));
            }
        }
        CreditNoteType::WithoutReference => {
            if fields.billing_reference.is_some() {
                report.push(error(
                    "/CreditNote/BillingReference",
                    ValidationCode::UnexpectedBillingReference,
                    "a type `22` credit note declares that it references no invoice, yet it \
                     carries a `cac:BillingReference`",
                ));
            }
            if !fields.has_invoice_period {
                report.push(error(
                    "/CreditNote/InvoicePeriod",
                    ValidationCode::MissingInvoicePeriod,
                    "a type `22` credit note must carry `cac:InvoicePeriod` with the period it \
                     affects, since it names no invoice",
                ));
            }
        }
    }
}

/// `E-CN-005`: the referenced `cbc:UUID` carries the CUFE of the invoice.
fn check_referenced_cufe(fields: &CreditNoteFields, report: &mut ValidationReport) {
    let Some(reference) = fields.billing_reference.as_ref() else {
        return;
    };
    if Cufe::parse(&reference.uuid).is_err() {
        report.push(error(
            "/CreditNote/BillingReference/InvoiceDocumentReference/UUID",
            ValidationCode::MalformedReferencedCufe,
            format!(
                "the referenced document's UUID `{}` is not a well-formed CUFE (96 lowercase \
                 hex characters), so the invoice this note affects cannot be identified",
                reference.uuid
            ),
        ));
    }
}

/// `E-CN-006` and `E-CN-007`: the correction concept.
fn check_discrepancy(
    fields: &CreditNoteFields,
    kind: Option<CreditNoteType>,
    report: &mut ValidationReport,
) {
    let Some(code) = fields.discrepancy_code.as_deref() else {
        return;
    };
    let known = DISCREPANCY_CODES.iter().any(|(value, _)| *value == code);
    if !known {
        let list = DISCREPANCY_CODES
            .iter()
            .map(|(value, name)| format!("`{value}` ({name})"))
            .collect::<Vec<_>>()
            .join(", ");
        report.push(error(
            "/CreditNote/DiscrepancyResponse/ResponseCode",
            ValidationCode::InvalidDiscrepancyCode,
            format!("correction concept `{code}` is not one of: {list}"),
        ));
        return;
    }

    if code == ANNULMENT_CODE && kind == Some(CreditNoteType::WithoutReference) {
        report.push(error(
            "/CreditNote/DiscrepancyResponse/ResponseCode",
            ValidationCode::AnnulmentWithoutReference,
            "concept `2` annuls an electronic invoice, so it cannot be used on a type `22` \
             note, which references none",
        ));
    }
}
