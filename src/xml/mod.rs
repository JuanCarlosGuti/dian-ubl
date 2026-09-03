//! UBL 2.1 serialisation and parsing.
//!
//! The writer is byte-deterministic: same input, same bytes. See `DECISIONES.md`
//! decision 5 for the exact formatting contract that golden files rely on.

mod reader;
mod writer;

pub use reader::{
    BillingReference, CreditNoteFields, DeclaredTaxSubtotal, ParsedInvoice, read_document,
    read_invoice,
};
pub use writer::{XmlError, write_invoice};

/// UBL 2.1 Invoice namespace.
pub const NS_INVOICE: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
/// UBL common aggregate components namespace (`cac`).
pub const NS_CAC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
/// UBL common basic components namespace (`cbc`).
pub const NS_CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";
/// UBL extension components namespace (`ext`).
pub const NS_EXT: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2";

/// `cbc:UBLVersionID` emitted by the writer.
pub const UBL_VERSION_ID: &str = "UBL 2.1";
/// `cbc:CustomizationID` for a "factura de venta nacional".
pub const CUSTOMIZATION_ID: &str = "10";
/// `cbc:ProfileID` required by DIAN.
pub const PROFILE_ID: &str = "DIAN 2.1: Factura Electronica de Venta";
/// `cbc:InvoiceTypeCode` for a sales invoice.
pub const INVOICE_TYPE_CODE: &str = "01";
