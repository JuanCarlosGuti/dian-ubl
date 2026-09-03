use std::fmt;

/// Stable machine-readable identifier of a validation rule.
///
/// The string form is part of the public contract: it appears in the CLI output
/// and in golden files, and must not change without a major version bump.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ValidationCode {
    // -- document identity --------------------------------------------------
    /// `E-ID-001` invoice number is empty or contains non-digits.
    InvalidNumber,
    /// `E-ID-002` series is longer than 4 characters or not `[A-Z0-9]`.
    InvalidSeries,
    // -- parties ------------------------------------------------------------
    /// `E-NIT-001` identification number contains characters other than digits.
    NitNotNumeric,
    /// `E-NIT-002` declared check digit does not match the computed one.
    NitCheckDigitMismatch,
    /// `E-NIT-003` NIT has more than 15 digits.
    NitTooLong,
    /// `E-PARTY-001` registration name is empty or blank.
    PartyNameEmpty,
    /// `E-PARTY-002` supplier is identified by something other than a NIT.
    SupplierMustBeNit,
    /// `E-PARTY-003` country code is not two uppercase letters.
    InvalidCountryCode,
    /// `E-PARTY-004` DANE city or department code has the wrong length.
    InvalidDaneCode,
    /// `E-PARTY-005` e-mail does not contain a single `@` between non-empty parts.
    InvalidEmail,
    // -- lines --------------------------------------------------------------
    /// `E-LINE-001` the invoice carries no lines.
    NoLines,
    /// `E-LINE-002` quantity is zero or negative.
    NonPositiveQuantity,
    /// `E-LINE-003` unit price is negative.
    NegativeUnitPrice,
    /// `E-LINE-004` description is empty or blank.
    EmptyDescription,
    /// `E-LINE-005` allowance is negative.
    NegativeAllowance,
    /// `E-LINE-006` allowance exceeds the gross line amount.
    AllowanceExceedsLine,
    /// `E-LINE-007` IVA rate is not one of 0, 5 or 19.
    UnsupportedIvaRate,
    /// `E-LINE-008` unit code is empty.
    EmptyUnitCode,
    // -- totals -------------------------------------------------------------
    /// `E-TOTAL-001` `LineExtensionAmount` differs from the sum of the lines.
    LineExtensionMismatch,
    /// `E-TOTAL-002` `TaxInclusiveAmount != TaxExclusiveAmount + TaxTotal`.
    TaxInclusiveMismatch,
    /// `E-TOTAL-003` `PayableAmount != TaxInclusiveAmount`.
    PayableAmountMismatch,
    /// `E-TOTAL-004` a subtotal's tax amount is off by more than the tolerance.
    TaxSubtotalMismatch,
    /// `E-TOTAL-005` `TaxTotal` differs from the sum of its subtotals.
    TaxTotalMismatch,
    /// `E-TOTAL-006` the aggregation overflowed the monetary range.
    MonetaryOverflow,
    // -- document-level -----------------------------------------------------
    /// `E-DOC-001` currency other than `COP`.
    UnsupportedCurrency,
    /// `E-DOC-002` issue date outside `[2019-01-01, 2099-12-31]`.
    IssueDateOutOfRange,
    /// `E-DOC-003` issue time offset is not `-05:00`.
    InvalidTimeOffset,
    /// `E-DOC-004` credit payment (`code == "2"`) without a due date.
    MissingDueDate,
    // -- CUFE ---------------------------------------------------------------
    /// `E-CUFE-001` the CUFE in the document does not match the recomputed one.
    CufeMismatch,
    /// `E-CUFE-002` the CUFE is not 96 lowercase hex characters.
    MalformedCufe,
    // -- XML ----------------------------------------------------------------
    /// `E-XML-001` the document is not well-formed XML.
    MalformedXml,
    /// `E-XML-002` a required element or attribute is missing.
    MissingElement,
    /// `E-XML-003` the root element is not `Invoice` in the UBL 2.1 namespace.
    UnexpectedRoot,
    /// `E-XML-004` a numeric element could not be read as an exact decimal.
    UnreadableAmount,
    // -- nota crédito -------------------------------------------------------
    /// `E-CN-001` `cbc:CreditNoteTypeCode` is absent or is not `20` / `22`.
    InvalidCreditNoteType,
    /// `E-CN-002` a type `20` note carries no `cac:BillingReference`.
    MissingBillingReference,
    /// `E-CN-003` a type `22` note carries a `cac:BillingReference`.
    UnexpectedBillingReference,
    /// `E-CN-004` a type `22` note carries no `cac:InvoicePeriod`.
    MissingInvoicePeriod,
    /// `E-CN-005` the referenced `cbc:UUID` is not a well-formed CUFE.
    MalformedReferencedCufe,
    /// `E-CN-006` `cbc:ResponseCode` is not one of the six DIAN concepts.
    InvalidDiscrepancyCode,
    /// `E-CN-007` concept `2` (anulación) on a note that references no invoice.
    AnnulmentWithoutReference,
}

impl ValidationCode {
    /// The stable string form, e.g. `"E-LINE-002"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ValidationCode::InvalidNumber => "E-ID-001",
            ValidationCode::InvalidSeries => "E-ID-002",
            ValidationCode::NitNotNumeric => "E-NIT-001",
            ValidationCode::NitCheckDigitMismatch => "E-NIT-002",
            ValidationCode::NitTooLong => "E-NIT-003",
            ValidationCode::PartyNameEmpty => "E-PARTY-001",
            ValidationCode::SupplierMustBeNit => "E-PARTY-002",
            ValidationCode::InvalidCountryCode => "E-PARTY-003",
            ValidationCode::InvalidDaneCode => "E-PARTY-004",
            ValidationCode::InvalidEmail => "E-PARTY-005",
            ValidationCode::NoLines => "E-LINE-001",
            ValidationCode::NonPositiveQuantity => "E-LINE-002",
            ValidationCode::NegativeUnitPrice => "E-LINE-003",
            ValidationCode::EmptyDescription => "E-LINE-004",
            ValidationCode::NegativeAllowance => "E-LINE-005",
            ValidationCode::AllowanceExceedsLine => "E-LINE-006",
            ValidationCode::UnsupportedIvaRate => "E-LINE-007",
            ValidationCode::EmptyUnitCode => "E-LINE-008",
            ValidationCode::LineExtensionMismatch => "E-TOTAL-001",
            ValidationCode::TaxInclusiveMismatch => "E-TOTAL-002",
            ValidationCode::PayableAmountMismatch => "E-TOTAL-003",
            ValidationCode::TaxSubtotalMismatch => "E-TOTAL-004",
            ValidationCode::TaxTotalMismatch => "E-TOTAL-005",
            ValidationCode::MonetaryOverflow => "E-TOTAL-006",
            ValidationCode::UnsupportedCurrency => "E-DOC-001",
            ValidationCode::IssueDateOutOfRange => "E-DOC-002",
            ValidationCode::InvalidTimeOffset => "E-DOC-003",
            ValidationCode::MissingDueDate => "E-DOC-004",
            ValidationCode::CufeMismatch => "E-CUFE-001",
            ValidationCode::MalformedCufe => "E-CUFE-002",
            ValidationCode::MalformedXml => "E-XML-001",
            ValidationCode::MissingElement => "E-XML-002",
            ValidationCode::UnexpectedRoot => "E-XML-003",
            ValidationCode::UnreadableAmount => "E-XML-004",
            ValidationCode::InvalidCreditNoteType => "E-CN-001",
            ValidationCode::MissingBillingReference => "E-CN-002",
            ValidationCode::UnexpectedBillingReference => "E-CN-003",
            ValidationCode::MissingInvoicePeriod => "E-CN-004",
            ValidationCode::MalformedReferencedCufe => "E-CN-005",
            ValidationCode::InvalidDiscrepancyCode => "E-CN-006",
            ValidationCode::AnnulmentWithoutReference => "E-CN-007",
        }
    }
}

impl fmt::Display for ValidationCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
