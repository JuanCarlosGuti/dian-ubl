use serde::{Deserialize, Serialize};
use time::{Date, Time, UtcOffset};

use super::{InvoiceLine, Party, Totals, TotalsError};

// `time` only ships a string representation of `Date` behind an extra feature,
// and its shape would then be `time`'s decision rather than ours. The JSON
// contract says `YYYY-MM-DD`, so the format is spelled out here.
time::serde::format_description!(json_date, Date, "[year]-[month]-[day]");

/// DIAN `ProfileExecutionID`: production is `1`, the test set is `2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    /// Live DIAN environment, `ProfileExecutionID` `1`.
    Production,
    /// Habilitacion / test set, `ProfileExecutionID` `2`.
    Test,
}

impl Environment {
    /// `"1"` for production, `"2"` for test. Used verbatim in the CUFE input.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Environment::Production => "1",
            Environment::Test => "2",
        }
    }

    /// Parses `"1"` or `"2"`; anything else yields `None`.
    pub fn from_code(code: &str) -> Option<Environment> {
        match code {
            "1" => Some(Environment::Production),
            "2" => Some(Environment::Test),
            _ => None,
        }
    }
}

/// `cac:PaymentMeans`. Codes follow UBL code list `UN/ECE 4461` as DIAN restricts it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaymentMeans {
    /// `1` = contado, `2` = credito.
    pub code: String,
    /// Payment method code, e.g. `10` (efectivo), `42` (consignacion), `47` (transferencia).
    pub method_code: String,
    /// Required when `code == "2"`.
    #[serde(default, with = "json_date::option")]
    pub due_date: Option<Date>,
}

/// A DIAN electronic sales invoice, as plain data. Nothing here is validated;
/// use [`crate::validate::ValidInvoice::new`] to obtain the checked form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoice {
    /// Authorised prefix, e.g. `SETP`. Empty string when the range has no prefix.
    pub series: String,
    /// Consecutive number, digits only.
    pub number: String,
    /// `cbc:IssueDate`.
    pub issue_date: Date,
    /// Local wall-clock time written in `cbc:IssueTime`.
    pub issue_time: Time,
    /// Offset written in `cbc:IssueTime`; must be `-05:00` in v1.
    pub issue_offset: UtcOffset,
    /// Target DIAN environment.
    pub environment: Environment,
    /// ISO 4217 code; only `COP` in v1.
    pub currency: String,
    /// Issuer of the invoice.
    pub supplier: Party,
    /// Acquirer of the goods or services.
    pub customer: Party,
    /// Payment terms.
    pub payment_means: PaymentMeans,
    /// At least one line is required for a valid invoice.
    pub lines: Vec<InvoiceLine>,
    /// Free-text `cbc:Note` elements, emitted in order.
    pub notes: Vec<String>,
}

impl Invoice {
    /// `series` immediately followed by `number`, with no separator.
    /// This is `cbc:ID` and the `NumFac` field of the CUFE input.
    #[must_use]
    pub fn document_id(&self) -> String {
        format!("{}{}", self.series, self.number)
    }

    /// Aggregates the line amounts. Independent of validation: it can succeed on
    /// a semantically invalid invoice and fail only on empty input or overflow.
    pub fn totals(&self) -> Result<Totals, TotalsError> {
        Totals::aggregate(&self.lines)
    }
}
