//! `dian-ubl` builds and validates Colombian electronic invoices (UBL 2.1 / DIAN).
//!
//! The crate is organised around one gate: an [`Invoice`] is plain
//! data that anyone can build, and [`ValidInvoice`] is the
//! only thing the XML writer accepts. Everything monetary goes through [`Money`],
//! which is backed by a scaled integer; floating point is never used for money.
//!
//! See `README.md` (Spanish) for the user-facing guide and `DECISIONES.md` for the
//! design rationale.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod cufe;
#[cfg(feature = "http-server")]
pub mod http;
pub mod input;
pub mod model;
pub mod money;
pub mod nit;
pub mod validate;
pub mod xml;

pub use cufe::{Cufe, SoftwarePin, TechnicalKey};
pub use model::{CreditNoteType, DocumentKind, Invoice, InvoiceLine, Party, Totals};
pub use money::{Money, Quantity, TaxRate};
pub use nit::Nit;
pub use validate::{ValidInvoice, ValidationCode, ValidationError, ValidationReport};

/// Currency code emitted in `cbc:DocumentCurrencyCode`. Only `COP` is supported in v1.
pub const DEFAULT_CURRENCY: &str = "COP";

/// UTC offset of `America/Bogota`, in seconds. Colombia has no DST, so this is constant.
pub const BOGOTA_UTC_OFFSET_SECONDS: i32 = -5 * 3600;
