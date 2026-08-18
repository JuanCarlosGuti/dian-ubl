//! The semantic rules, one function per family.
//!
//! Every function *appends* to a report and returns nothing: no rule may decide
//! that the validation is over. That is what makes the "report all problems at
//! once" contract structural rather than a matter of discipline.

use time::{Date, UtcOffset};

use super::report::{ValidationError, ValidationReport};
use super::{MAX_ISSUE_YEAR, MIN_ISSUE_YEAR, ValidationCode};
use crate::model::{IdentificationKind, Invoice, InvoiceLine, LineTax, Party};
use crate::money::Money;
use crate::nit::{self, MAX_NIT_DIGITS, NitError};

/// Which side of the invoice a party sits on. Decides both the UBL path and
/// whether the "issuer must be a NIT" rule applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PartyRole {
    Supplier,
    Customer,
}

impl PartyRole {
    /// UBL path of the `cac:Party` element of this role.
    fn party_path(self) -> &'static str {
        match self {
            PartyRole::Supplier => "/Invoice/AccountingSupplierParty/Party",
            PartyRole::Customer => "/Invoice/AccountingCustomerParty/Party",
        }
    }
}

/// The `cbc:UUID` path, shared by both CUFE rules.
pub(super) const CUFE_PATH: &str = "/Invoice/UUID";
/// Where an aggregation failure is reported.
pub(super) const LEGAL_MONETARY_TOTAL_PATH: &str = "/Invoice/LegalMonetaryTotal";

/// Convenience constructor so a rule reads as one line.
pub(super) fn error(
    path: impl Into<String>,
    code: ValidationCode,
    message: impl Into<String>,
) -> ValidationError {
    ValidationError {
        path: path.into(),
        code,
        message: message.into(),
    }
}

/// `cbc:ID`: the series prefix and the consecutive number.
pub(super) fn check_document_id(invoice: &Invoice, report: &mut ValidationReport) {
    const PATH: &str = "/Invoice/ID";

    if invoice.number.is_empty() || !invoice.number.bytes().all(|b| b.is_ascii_digit()) {
        report.push(error(
            PATH,
            ValidationCode::InvalidNumber,
            format!(
                "invoice number `{}` must contain digits only",
                invoice.number
            ),
        ));
    }

    let series = &invoice.series;
    let well_formed_series = series.len() <= 4
        && series
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if !well_formed_series {
        report.push(error(
            PATH,
            ValidationCode::InvalidSeries,
            format!("series `{series}` must be at most 4 characters of `[A-Z0-9]`"),
        ));
    }
}

/// Currency, issue date and issue offset.
pub(super) fn check_document_fields(invoice: &Invoice, report: &mut ValidationReport) {
    if invoice.currency != crate::DEFAULT_CURRENCY {
        report.push(error(
            "/Invoice/DocumentCurrencyCode",
            ValidationCode::UnsupportedCurrency,
            format!(
                "unsupported currency `{}`, only `{}` is allowed",
                invoice.currency,
                crate::DEFAULT_CURRENCY
            ),
        ));
    }

    if !issue_date_in_range(invoice.issue_date) {
        report.push(error(
            "/Invoice/IssueDate",
            ValidationCode::IssueDateOutOfRange,
            format!(
                "issue date `{}` is outside [{MIN_ISSUE_YEAR}-01-01, {MAX_ISSUE_YEAR}-12-31]",
                invoice.issue_date
            ),
        ));
    }

    let bogota = UtcOffset::from_whole_seconds(crate::BOGOTA_UTC_OFFSET_SECONDS);
    if Ok(invoice.issue_offset) != bogota {
        report.push(error(
            "/Invoice/IssueTime",
            ValidationCode::InvalidTimeOffset,
            format!(
                "issue time offset `{}` must be `-05:00`, the only offset Colombia uses",
                invoice.issue_offset
            ),
        ));
    }
}

fn issue_date_in_range(date: Date) -> bool {
    (MIN_ISSUE_YEAR..=MAX_ISSUE_YEAR).contains(&date.year())
}

/// `cac:PaymentMeans`: credit terms need a due date.
pub(super) fn check_payment_means(invoice: &Invoice, report: &mut ValidationReport) {
    const CREDIT_CODE: &str = "2";
    if invoice.payment_means.code == CREDIT_CODE && invoice.payment_means.due_date.is_none() {
        report.push(error(
            "/Invoice/PaymentMeans/PaymentDueDate",
            ValidationCode::MissingDueDate,
            "credit payment terms (`2`) require a payment due date",
        ));
    }
}

/// Every rule that applies to a `cac:AccountingSupplierParty` / `...CustomerParty`.
pub(super) fn check_party(party: &Party, role: PartyRole, report: &mut ValidationReport) {
    let base = role.party_path();
    let company_id_path = format!("{base}/PartyTaxScheme/CompanyID");
    let identification = &party.identification;

    if role == PartyRole::Supplier && identification.kind != IdentificationKind::Nit {
        report.push(error(
            &company_id_path,
            ValidationCode::SupplierMustBeNit,
            format!(
                "the issuer must be identified by a NIT, found document type `{}`",
                identification.kind.code()
            ),
        ));
    }

    let numeric = !identification.number.is_empty()
        && identification.number.bytes().all(|b| b.is_ascii_digit());
    if !numeric {
        report.push(error(
            &company_id_path,
            ValidationCode::NitNotNumeric,
            format!(
                "identification number `{}` must contain digits only",
                identification.number
            ),
        ));
    }

    if identification.kind == IdentificationKind::Nit && numeric {
        check_nit_digits(
            &identification.number,
            identification.check_digit,
            &company_id_path,
            report,
        );
    }

    if party.name.trim().is_empty() {
        report.push(error(
            format!("{base}/PartyTaxScheme/RegistrationName"),
            ValidationCode::PartyNameEmpty,
            "registration name must not be empty",
        ));
    }

    check_address(party, base, report);

    if let Some(email) = &party.email
        && !is_plausible_email(email)
    {
        report.push(error(
            format!("{base}/Contact/ElectronicMail"),
            ValidationCode::InvalidEmail,
            format!("e-mail `{email}` must contain a single `@` between non-empty parts"),
        ));
    }
}

/// Length and check digit of a NIT whose digits are already known to be numeric.
fn check_nit_digits(
    number: &str,
    declared: Option<u8>,
    company_id_path: &str,
    report: &mut ValidationReport,
) {
    match nit::check_digit(number) {
        Ok(expected) => {
            if declared != Some(expected) {
                let found = declared.map_or_else(|| "none".to_owned(), |d| d.to_string());
                report.push(error(
                    company_id_path,
                    ValidationCode::NitCheckDigitMismatch,
                    format!("check digit of NIT `{number}` must be `{expected}`, found `{found}`"),
                ));
            }
        }
        Err(NitError::TooLong { found, .. }) => report.push(error(
            company_id_path,
            ValidationCode::NitTooLong,
            format!("NIT `{number}` has {found} digits, at most {MAX_NIT_DIGITS} are allowed"),
        )),
        // Non-numeric and empty inputs were already reported as `E-NIT-001`; the
        // check digit is simply not computable, so nothing more is said here.
        Err(_) => {}
    }
}

/// DANE codes and the ISO country code of a party address.
fn check_address(party: &Party, base: &str, report: &mut ValidationReport) {
    let address = &party.address;

    let country = &address.country_code;
    let well_formed_country = country.len() == 2 && country.bytes().all(|b| b.is_ascii_uppercase());
    if !well_formed_country {
        report.push(error(
            format!("{base}/PhysicalLocation/Address/Country/IdentificationCode"),
            ValidationCode::InvalidCountryCode,
            format!("country code `{country}` must be two uppercase letters (ISO 3166-1 alpha-2)"),
        ));
    }

    for (code, expected_len, path) in [
        (
            &address.city_code,
            5,
            format!("{base}/PhysicalLocation/Address/ID"),
        ),
        (
            &address.department_code,
            2,
            format!("{base}/PhysicalLocation/Address/CountrySubentityCode"),
        ),
    ] {
        let well_formed = code.len() == expected_len && code.bytes().all(|b| b.is_ascii_digit());
        if !well_formed {
            report.push(error(
                path,
                ValidationCode::InvalidDaneCode,
                format!("DANE code `{code}` must be {expected_len} digits"),
            ));
        }
    }
}

/// One `@` between two non-empty parts. Deliberately not RFC 5322: a stricter
/// rule would reject addresses that DIAN itself accepts.
fn is_plausible_email(email: &str) -> bool {
    match email.split_once('@') {
        Some((local, domain)) => !local.is_empty() && !domain.is_empty() && !domain.contains('@'),
        None => false,
    }
}

/// Every `cac:InvoiceLine` rule, plus the "an invoice has lines" rule.
pub(super) fn check_lines(invoice: &Invoice, report: &mut ValidationReport) {
    if invoice.lines.is_empty() {
        report.push(error(
            "/Invoice",
            ValidationCode::NoLines,
            "an invoice must carry at least one line",
        ));
        return;
    }

    for (index, line) in invoice.lines.iter().enumerate() {
        // UBL numbers lines from 1, and so does `cbc:ID`; see decision 7.
        check_line(line, index + 1, report);
    }
}

fn check_line(line: &InvoiceLine, number: usize, report: &mut ValidationReport) {
    let base = format!("/Invoice/InvoiceLine[{number}]");

    if !line.quantity.is_positive() {
        report.push(error(
            format!("{base}/InvoicedQuantity"),
            ValidationCode::NonPositiveQuantity,
            format!(
                "quantity must be strictly positive, got `{}`",
                line.quantity
            ),
        ));
    }

    if line.unit_code.trim().is_empty() {
        report.push(error(
            format!("{base}/InvoicedQuantity@unitCode"),
            ValidationCode::EmptyUnitCode,
            "unit code must not be empty",
        ));
    }

    if line.description.trim().is_empty() {
        report.push(error(
            format!("{base}/Item/Description"),
            ValidationCode::EmptyDescription,
            "item description must not be empty",
        ));
    }

    if line.unit_price.is_negative() {
        report.push(error(
            format!("{base}/Price/PriceAmount"),
            ValidationCode::NegativeUnitPrice,
            format!("unit price `{}` must not be negative", line.unit_price),
        ));
    }

    check_line_allowance(line, &base, report);

    if let LineTax::Iva { rate } = line.tax
        && !rate.is_supported_iva_rate()
    {
        report.push(error(
            format!("{base}/TaxTotal/TaxSubtotal/TaxCategory/Percent"),
            ValidationCode::UnsupportedIvaRate,
            format!(
                "IVA rate `{rate}` is not one of {}",
                super::SUPPORTED_IVA_RATES.join(", ")
            ),
        ));
    }
}

fn check_line_allowance(line: &InvoiceLine, base: &str, report: &mut ValidationReport) {
    let path = format!("{base}/AllowanceCharge/Amount");

    if line.allowance.is_negative() {
        report.push(error(
            path,
            ValidationCode::NegativeAllowance,
            format!("line allowance `{}` must not be negative", line.allowance),
        ));
        // With a negative allowance the "exceeds the line" comparison is
        // meaningless: a negative discount on a negative gross is trivially
        // "larger". One cause, one error.
        return;
    }

    let gross = line
        .unit_price
        .checked_mul_quantity(line.quantity)
        .unwrap_or(Money::MAX);
    // A negative gross means the price or the quantity is already wrong and has
    // its own error. Comparing a discount against it would add a second,
    // derived complaint about a cause that is already reported.
    if gross.is_negative() {
        return;
    }
    if line.allowance > gross {
        report.push(error(
            path,
            ValidationCode::AllowanceExceedsLine,
            format!(
                "line allowance `{}` exceeds the gross line amount `{gross}`",
                line.allowance
            ),
        ));
    }
}
