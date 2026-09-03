//! Which UBL document this is.
//!
//! DIAN reuses one shape for several documents: an invoice and a credit note
//! carry the same parties, the same monetary totals and the same tax structure,
//! and differ in the root element, the name of the line element, the name of the
//! quantity element, and how the unique code is computed (CUFE vs CUDE).
//!
//! Modelling that as an enum rather than as two parallel readers is what keeps
//! the invoice path byte-identical while the credit-note path reuses every rule
//! that is genuinely shared.

use std::fmt;

/// UBL 2.1 Invoice namespace.
pub const NS_INVOICE: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
/// UBL 2.1 CreditNote namespace.
pub const NS_CREDIT_NOTE: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";

/// The kind of document being read or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum DocumentKind {
    /// `Invoice`: factura electrónica de venta. Its unique code is the CUFE.
    Invoice,
    /// `CreditNote`: nota crédito. Its unique code is the CUDE.
    CreditNote,
}

impl DocumentKind {
    /// The one recognised from a root element name and namespace, if any.
    #[must_use]
    pub fn from_root(name: &str, namespace: Option<&str>) -> Option<DocumentKind> {
        match (name, namespace) {
            ("Invoice", Some(NS_INVOICE)) => Some(DocumentKind::Invoice),
            ("CreditNote", Some(NS_CREDIT_NOTE)) => Some(DocumentKind::CreditNote),
            _ => None,
        }
    }

    /// Local name of the root element.
    #[must_use]
    pub fn root_element(self) -> &'static str {
        match self {
            DocumentKind::Invoice => "Invoice",
            DocumentKind::CreditNote => "CreditNote",
        }
    }

    /// Namespace the root element must be bound to.
    #[must_use]
    pub fn namespace(self) -> &'static str {
        match self {
            DocumentKind::Invoice => NS_INVOICE,
            DocumentKind::CreditNote => NS_CREDIT_NOTE,
        }
    }

    /// Local name of the repeated line element.
    #[must_use]
    pub fn line_element(self) -> &'static str {
        match self {
            DocumentKind::Invoice => "InvoiceLine",
            DocumentKind::CreditNote => "CreditNoteLine",
        }
    }

    /// Local name of the quantity element inside a line.
    #[must_use]
    pub fn quantity_element(self) -> &'static str {
        match self {
            DocumentKind::Invoice => "InvoicedQuantity",
            DocumentKind::CreditNote => "CreditedQuantity",
        }
    }

    /// Prefix every reported path starts with, e.g. `/Invoice`.
    #[must_use]
    pub fn path_prefix(self) -> &'static str {
        match self {
            DocumentKind::Invoice => "/Invoice",
            DocumentKind::CreditNote => "/CreditNote",
        }
    }

    /// Name of the unique code this document carries, as DIAN calls it.
    #[must_use]
    pub fn unique_code_name(self) -> &'static str {
        match self {
            DocumentKind::Invoice => "CUFE",
            DocumentKind::CreditNote => "CUDE",
        }
    }
}

impl fmt::Display for DocumentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.root_element())
    }
}

/// `cbc:CreditNoteTypeCode` values DIAN defines for a credit note.
///
/// Confirmed in four independent sources against the Anexo Técnico 1.9. An older
/// schema used `91`; documents carrying it are from a superseded version and are
/// reported rather than silently accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CreditNoteType {
    /// `20` — references an electronic invoice; `cac:BillingReference` required.
    WithReference,
    /// `22` — no invoice reference; `cac:InvoicePeriod` required instead.
    WithoutReference,
}

impl CreditNoteType {
    /// Parses the value of `cbc:CreditNoteTypeCode`.
    #[must_use]
    pub fn from_code(code: &str) -> Option<CreditNoteType> {
        match code.trim() {
            "20" => Some(CreditNoteType::WithReference),
            "22" => Some(CreditNoteType::WithoutReference),
            _ => None,
        }
    }

    /// The code as it appears in the document.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            CreditNoteType::WithReference => "20",
            CreditNoteType::WithoutReference => "22",
        }
    }
}
