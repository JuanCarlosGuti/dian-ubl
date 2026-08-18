//! The JSON input format consumed by `dian-ubl build`.
//!
//! The schema mirrors the domain model one-to-one and is strict:
//! `#[serde(deny_unknown_fields)]` everywhere, so a typo is an error and not a
//! silently dropped field.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;
use time::parsing::Parsed;
use time::{Date, Time, UtcOffset};

use crate::model::{Environment, Invoice, InvoiceLine, Party, PaymentMeans};

/// `issue_date`, e.g. `2026-03-15`.
const DATE_FORMAT: &[BorrowedFormatItem<'_>] = format_description!("[year]-[month]-[day]");
/// `issue_time`, e.g. `10:30:00-05:00`. The offset is mandatory.
const TIME_FORMAT: &[BorrowedFormatItem<'_>] =
    format_description!("[hour]:[minute]:[second][offset_hour sign:mandatory]:[offset_minute]");

/// Why a JSON document could not be turned into an [`Invoice`].
#[derive(Debug, Error)]
pub enum InputError {
    /// The bytes are not valid JSON, or a field has the wrong shape.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// A field is syntactically fine but cannot be converted, e.g. a bad date.
    #[error("field `{field}` is invalid: {reason}")]
    Field {
        /// Dotted JSON path of the offending field, e.g. `lines.0.quantity`.
        field: String,
        /// Human-readable explanation.
        reason: String,
    },
    /// The file could not be read.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Top-level JSON document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvoiceInput {
    /// Optional; absent or `null` means "no prefix".
    #[serde(default)]
    pub series: Option<String>,
    /// Consecutive number, digits only.
    pub number: String,
    /// `YYYY-MM-DD`.
    pub issue_date: String,
    /// `HH:MM:SS±HH:MM`, e.g. `10:30:00-05:00`.
    pub issue_time: String,
    /// `"production"` or `"test"`.
    pub environment: Environment,
    /// Defaults to `"COP"` when absent.
    #[serde(default)]
    pub currency: Option<String>,
    /// Issuer.
    pub supplier: Party,
    /// Acquirer.
    pub customer: Party,
    /// Payment terms.
    pub payment_means: PaymentMeans,
    /// At least one line.
    pub lines: Vec<InvoiceLine>,
    /// Free-text notes; defaults to empty.
    #[serde(default)]
    pub notes: Vec<String>,
}

impl InvoiceInput {
    /// Converts to the domain model, parsing dates, times and the offset.
    pub fn into_invoice(self) -> Result<Invoice, InputError> {
        let issue_date = parse_date(&self.issue_date)?;
        let (issue_time, issue_offset) = parse_time_with_offset(&self.issue_time)?;
        Ok(Invoice {
            // An absent prefix is an empty series, never a literal `null`.
            series: self.series.unwrap_or_default(),
            number: self.number,
            issue_date,
            issue_time,
            issue_offset,
            environment: self.environment,
            currency: self
                .currency
                .unwrap_or_else(|| crate::DEFAULT_CURRENCY.to_owned()),
            supplier: self.supplier,
            customer: self.customer,
            payment_means: self.payment_means,
            lines: self.lines,
            notes: self.notes,
        })
    }

    /// Projects an [`Invoice`] back onto the JSON schema.
    fn from_invoice(invoice: &Invoice) -> Result<InvoiceInput, InputError> {
        Ok(InvoiceInput {
            series: if invoice.series.is_empty() {
                None
            } else {
                Some(invoice.series.clone())
            },
            number: invoice.number.clone(),
            issue_date: render_date(invoice.issue_date)?,
            issue_time: render_time_with_offset(invoice.issue_time, invoice.issue_offset)?,
            environment: invoice.environment,
            currency: Some(invoice.currency.clone()),
            supplier: invoice.supplier.clone(),
            customer: invoice.customer.clone(),
            payment_means: invoice.payment_means.clone(),
            lines: invoice.lines.clone(),
            notes: invoice.notes.clone(),
        })
    }
}

fn field_error(field: &str, reason: impl std::fmt::Display) -> InputError {
    InputError::Field {
        field: field.to_owned(),
        reason: reason.to_string(),
    }
}

fn parse_date(raw: &str) -> Result<Date, InputError> {
    Date::parse(raw, DATE_FORMAT).map_err(|e| field_error("issue_date", e))
}

/// Parses `HH:MM:SS±HH:MM` into its local time and its offset.
///
/// The offset is mandatory: a wall-clock time without one is ambiguous, and the
/// CUFE hashes the rendered timestamp offset included.
fn parse_time_with_offset(raw: &str) -> Result<(Time, UtcOffset), InputError> {
    let mut parsed = Parsed::new();
    let remainder = parsed
        .parse_items(raw.as_bytes(), TIME_FORMAT)
        .map_err(|e| field_error("issue_time", e))?;
    if !remainder.is_empty() {
        return Err(field_error(
            "issue_time",
            format!("unexpected trailing characters in `{raw}`"),
        ));
    }
    let time = Time::try_from(parsed).map_err(|e| field_error("issue_time", e))?;
    let offset = UtcOffset::try_from(parsed).map_err(|e| field_error("issue_time", e))?;
    Ok((time, offset))
}

fn render_date(date: Date) -> Result<String, InputError> {
    date.format(DATE_FORMAT)
        .map_err(|e| field_error("issue_date", e))
}

fn render_time_with_offset(time: Time, offset: UtcOffset) -> Result<String, InputError> {
    // A `Time` on its own cannot render an offset, so both halves are attached to
    // a placeholder date whose only job is to make the value formattable. The
    // date never reaches the output: `TIME_FORMAT` has no date components.
    let placeholder_date =
        Date::from_ordinal_date(2000, 1).map_err(|e| field_error("issue_time", e))?;
    time::OffsetDateTime::new_in_offset(placeholder_date, time, offset)
        .format(TIME_FORMAT)
        .map_err(|e| field_error("issue_time", e))
}

/// Parses a JSON document into an [`Invoice`]. Performs *syntactic* checks only;
/// semantic rules live in [`crate::validate`].
pub fn from_json(json: &str) -> Result<Invoice, InputError> {
    let input: InvoiceInput = serde_json::from_str(json)?;
    input.into_invoice()
}

/// Renders an [`Invoice`] back to the same JSON schema. Round-trip stable:
/// `from_json(&to_json(&inv)?)? == inv`.
pub fn to_json(invoice: &Invoice) -> Result<String, InputError> {
    let input = InvoiceInput::from_invoice(invoice)?;
    Ok(serde_json::to_string(&input)?)
}
