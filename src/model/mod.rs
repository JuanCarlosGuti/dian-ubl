//! Typed domain model of a DIAN electronic invoice.

mod document;
mod invoice;
mod line;
mod party;
mod totals;

pub use document::{CreditNoteType, DocumentKind, NS_CREDIT_NOTE, NS_INVOICE};
pub use invoice::{Environment, Invoice, PaymentMeans};
pub use line::{InvoiceLine, LineAmounts, LineTax};
pub use party::{Address, IdentificationKind, Party, PartyIdentification};
pub use totals::{TaxSubtotal, Totals, TotalsError};
