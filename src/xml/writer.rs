use quick_xml::Writer;
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use thiserror::Error;
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;

use super::{CUSTOMIZATION_ID, INVOICE_TYPE_CODE, NS_CAC, NS_CBC, NS_INVOICE};
use super::{PROFILE_ID, UBL_VERSION_ID};
use crate::model::{IdentificationKind, Invoice, InvoiceLine, LineAmounts, Party, Totals};
use crate::money::Money;
use crate::validate::ValidInvoice;

/// Why serialisation failed. A validated invoice can only fail here for
/// mechanical reasons, never for semantic ones.
#[derive(Debug, Error)]
pub enum XmlError {
    /// The XML writer rejected the element stream.
    #[error("XML serialisation failed: {0}")]
    Serialisation(String),
    /// The destination could not be written.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// `cbc:IssueDate`.
const DATE_FORMAT: &[BorrowedFormatItem<'_>] = format_description!("[year]-[month]-[day]");
/// `cbc:IssueTime`, offset included.
const TIME_FORMAT: &[BorrowedFormatItem<'_>] =
    format_description!("[hour]:[minute]:[second][offset_hour sign:mandatory]:[offset_minute]");

/// DIAN tax scheme identifier and name, the only scheme v1 emits.
const TAX_SCHEME_ID: &str = "01";
/// Human-readable name of the tax scheme above.
const TAX_SCHEME_NAME: &str = "IVA";
/// `cbc:UUID@schemeID`: `2` is the CUFE-SHA384 algorithm.
const CUFE_SCHEME_ID: &str = "2";
/// `cbc:UUID@schemeName`.
const CUFE_SCHEME_NAME: &str = "CUFE-SHA384";
/// Reason attached to a line discount. v1 has no per-discount reason field.
const ALLOWANCE_REASON: &str = "Descuento comercial";
/// `cbc:AdditionalAccountID` for a legal entity (a NIT holder).
const ACCOUNT_TYPE_LEGAL_ENTITY: &str = "1";
/// `cbc:AdditionalAccountID` for a natural person.
const ACCOUNT_TYPE_NATURAL_PERSON: &str = "2";

/// Serialises a validated invoice to UBL 2.1.
///
/// Output contract (golden files depend on every point):
/// * UTF-8, no BOM.
/// * First line exactly `<?xml version="1.0" encoding="UTF-8" standalone="no"?>`.
/// * `\n` line endings, two-space indentation, one element per line.
/// * Element order follows the UBL 2.1 sequence; no element is ever omitted
///   when its value is present, and optional empty values are omitted entirely.
/// * Amounts rendered by [`crate::Money`]'s `Display`: two decimals, `.` separator.
/// * Exactly one trailing `\n` at end of file.
pub fn write_invoice(invoice: &ValidInvoice) -> Result<String, XmlError> {
    let mut writer = UblWriter::new();
    writer.document(invoice)?;
    writer.finish()
}

/// Thin wrapper over `quick_xml::Writer` that keeps the element-emitting code
/// readable: the UBL sequence is hard enough to review without plumbing.
struct UblWriter {
    inner: Writer<Vec<u8>>,
}

/// One XML attribute, borrowed from the caller's data.
type Attribute<'a> = (&'a str, &'a str);

impl UblWriter {
    fn new() -> UblWriter {
        UblWriter {
            inner: Writer::new_with_indent(Vec::new(), b' ', 2),
        }
    }

    fn write(&mut self, event: Event<'_>) -> Result<(), XmlError> {
        self.inner
            .write_event(event)
            .map_err(|e| XmlError::Serialisation(e.to_string()))
    }

    /// Opens an element, optionally with attributes.
    fn open(&mut self, name: &str, attributes: &[Attribute<'_>]) -> Result<(), XmlError> {
        let mut start = BytesStart::new(name);
        for (key, value) in attributes {
            start.push_attribute((*key, *value));
        }
        self.write(Event::Start(start))
    }

    fn close(&mut self, name: &str) -> Result<(), XmlError> {
        self.write(Event::End(BytesEnd::new(name)))
    }

    /// Writes `<name attrs>text</name>` on a single line, text escaped.
    fn leaf(
        &mut self,
        name: &str,
        attributes: &[Attribute<'_>],
        text: &str,
    ) -> Result<(), XmlError> {
        self.open(name, attributes)?;
        self.write(Event::Text(BytesText::new(text)))?;
        self.close(name)
    }

    /// A monetary amount: always two decimals and always with its currency.
    fn amount(&mut self, name: &str, amount: Money, currency: &str) -> Result<(), XmlError> {
        self.leaf(name, &[("currencyID", currency)], &amount.to_string())
    }

    fn finish(self) -> Result<String, XmlError> {
        let mut bytes = self.inner.into_inner();
        // Exactly one trailing newline; the writer indents *before* an element,
        // so the document ends right after the closing tag.
        bytes.push(b'\n');
        String::from_utf8(bytes).map_err(|e| XmlError::Serialisation(e.to_string()))
    }

    fn document(&mut self, valid: &ValidInvoice) -> Result<(), XmlError> {
        let invoice = valid.invoice();
        let totals = valid.totals();
        let currency = invoice.currency.as_str();

        self.write(Event::Decl(BytesDecl::new(
            "1.0",
            Some("UTF-8"),
            Some("no"),
        )))?;
        self.open(
            "Invoice",
            &[
                ("xmlns", NS_INVOICE),
                ("xmlns:cac", NS_CAC),
                ("xmlns:cbc", NS_CBC),
            ],
        )?;

        self.leaf("cbc:UBLVersionID", &[], UBL_VERSION_ID)?;
        self.leaf("cbc:CustomizationID", &[], CUSTOMIZATION_ID)?;
        self.leaf("cbc:ProfileID", &[], PROFILE_ID)?;
        self.leaf("cbc:ProfileExecutionID", &[], invoice.environment.code())?;
        self.leaf("cbc:ID", &[], &invoice.document_id())?;
        self.leaf(
            "cbc:UUID",
            &[
                ("schemeID", CUFE_SCHEME_ID),
                ("schemeName", CUFE_SCHEME_NAME),
            ],
            valid.cufe().as_str(),
        )?;
        self.leaf("cbc:IssueDate", &[], &format_issue_date(invoice)?)?;
        self.leaf("cbc:IssueTime", &[], &format_issue_time(invoice)?)?;
        self.leaf("cbc:InvoiceTypeCode", &[], INVOICE_TYPE_CODE)?;
        for note in &invoice.notes {
            self.leaf("cbc:Note", &[], note)?;
        }
        self.leaf("cbc:DocumentCurrencyCode", &[], currency)?;
        self.leaf(
            "cbc:LineCountNumeric",
            &[],
            &invoice.lines.len().to_string(),
        )?;

        self.party_block("cac:AccountingSupplierParty", &invoice.supplier)?;
        self.party_block("cac:AccountingCustomerParty", &invoice.customer)?;
        self.payment_means(invoice)?;
        self.document_tax_total(totals, currency)?;
        self.legal_monetary_total(totals, currency)?;

        for (index, line) in invoice.lines.iter().enumerate() {
            self.invoice_line(line, index + 1, currency)?;
        }

        self.close("Invoice")
    }

    fn party_block(&mut self, element: &str, party: &Party) -> Result<(), XmlError> {
        let identification = &party.identification;
        let is_nit = identification.kind == IdentificationKind::Nit;

        self.open(element, &[])?;
        self.leaf(
            "cbc:AdditionalAccountID",
            &[],
            if is_nit {
                ACCOUNT_TYPE_LEGAL_ENTITY
            } else {
                ACCOUNT_TYPE_NATURAL_PERSON
            },
        )?;
        self.open("cac:Party", &[])?;

        if let Some(trade_name) = &party.trade_name {
            self.open("cac:PartyName", &[])?;
            self.leaf("cbc:Name", &[], trade_name)?;
            self.close("cac:PartyName")?;
        }

        self.open("cac:PhysicalLocation", &[])?;
        self.open("cac:Address", &[])?;
        self.leaf("cbc:ID", &[], &party.address.city_code)?;
        self.leaf("cbc:CityName", &[], &party.address.city_name)?;
        self.leaf("cbc:CountrySubentity", &[], &party.address.department_name)?;
        self.leaf(
            "cbc:CountrySubentityCode",
            &[],
            &party.address.department_code,
        )?;
        self.open("cac:AddressLine", &[])?;
        self.leaf("cbc:Line", &[], &party.address.line)?;
        self.close("cac:AddressLine")?;
        self.open("cac:Country", &[])?;
        self.leaf("cbc:IdentificationCode", &[], &party.address.country_code)?;
        self.close("cac:Country")?;
        self.close("cac:Address")?;
        self.close("cac:PhysicalLocation")?;

        self.open("cac:PartyTaxScheme", &[])?;
        self.leaf("cbc:RegistrationName", &[], &party.name)?;
        // The check digit is an attribute, so a party without one simply has no
        // `schemeID`: an empty attribute would be a different claim.
        let check_digit = identification.check_digit.map(|d| d.to_string());
        let scheme_name = identification.kind.code();
        let mut attributes: Vec<Attribute<'_>> = Vec::with_capacity(2);
        if let Some(digit) = check_digit.as_deref() {
            attributes.push(("schemeID", digit));
        }
        attributes.push(("schemeName", scheme_name));
        self.leaf("cbc:CompanyID", &attributes, &identification.number)?;
        self.tax_scheme()?;
        self.close("cac:PartyTaxScheme")?;

        if party.phone.is_some() || party.email.is_some() {
            self.open("cac:Contact", &[])?;
            if let Some(phone) = &party.phone {
                self.leaf("cbc:Telephone", &[], phone)?;
            }
            if let Some(email) = &party.email {
                self.leaf("cbc:ElectronicMail", &[], email)?;
            }
            self.close("cac:Contact")?;
        }

        self.close("cac:Party")?;
        self.close(element)
    }

    fn tax_scheme(&mut self) -> Result<(), XmlError> {
        self.open("cac:TaxScheme", &[])?;
        self.leaf("cbc:ID", &[], TAX_SCHEME_ID)?;
        self.leaf("cbc:Name", &[], TAX_SCHEME_NAME)?;
        self.close("cac:TaxScheme")
    }

    fn payment_means(&mut self, invoice: &Invoice) -> Result<(), XmlError> {
        self.open("cac:PaymentMeans", &[])?;
        self.leaf("cbc:ID", &[], &invoice.payment_means.code)?;
        self.leaf(
            "cbc:PaymentMeansCode",
            &[],
            &invoice.payment_means.method_code,
        )?;
        if let Some(due_date) = invoice.payment_means.due_date {
            let rendered = due_date
                .format(DATE_FORMAT)
                .map_err(|e| XmlError::Serialisation(e.to_string()))?;
            self.leaf("cbc:PaymentDueDate", &[], &rendered)?;
        }
        self.close("cac:PaymentMeans")
    }

    /// The document-level `cac:TaxTotal`. Omitted when nothing is taxed.
    fn document_tax_total(&mut self, totals: &Totals, currency: &str) -> Result<(), XmlError> {
        if totals.subtotals.is_empty() {
            return Ok(());
        }
        self.open("cac:TaxTotal", &[])?;
        self.amount("cbc:TaxAmount", totals.tax_total, currency)?;
        for subtotal in &totals.subtotals {
            self.tax_subtotal(
                subtotal.taxable_amount,
                subtotal.tax_amount,
                &subtotal.rate.to_string(),
                currency,
            )?;
        }
        self.close("cac:TaxTotal")
    }

    fn tax_subtotal(
        &mut self,
        taxable_amount: Money,
        tax_amount: Money,
        percent: &str,
        currency: &str,
    ) -> Result<(), XmlError> {
        self.open("cac:TaxSubtotal", &[])?;
        self.amount("cbc:TaxableAmount", taxable_amount, currency)?;
        self.amount("cbc:TaxAmount", tax_amount, currency)?;
        self.open("cac:TaxCategory", &[])?;
        self.leaf("cbc:Percent", &[], percent)?;
        self.tax_scheme()?;
        self.close("cac:TaxCategory")?;
        self.close("cac:TaxSubtotal")
    }

    fn legal_monetary_total(&mut self, totals: &Totals, currency: &str) -> Result<(), XmlError> {
        self.open("cac:LegalMonetaryTotal", &[])?;
        self.amount(
            "cbc:LineExtensionAmount",
            totals.line_extension_amount,
            currency,
        )?;
        self.amount(
            "cbc:TaxExclusiveAmount",
            totals.tax_exclusive_amount,
            currency,
        )?;
        self.amount(
            "cbc:TaxInclusiveAmount",
            totals.tax_inclusive_amount,
            currency,
        )?;
        self.amount(
            "cbc:AllowanceTotalAmount",
            totals.allowance_total_amount,
            currency,
        )?;
        self.amount("cbc:PayableAmount", totals.payable_amount, currency)?;
        self.close("cac:LegalMonetaryTotal")
    }

    fn invoice_line(
        &mut self,
        line: &InvoiceLine,
        number: usize,
        currency: &str,
    ) -> Result<(), XmlError> {
        let amounts = line
            .amounts()
            .ok_or_else(|| XmlError::Serialisation(format!("line {number} overflowed")))?;
        let quantity = line.quantity.to_string();

        self.open("cac:InvoiceLine", &[])?;
        self.leaf("cbc:ID", &[], &number.to_string())?;
        self.leaf(
            "cbc:InvoicedQuantity",
            &[("unitCode", line.unit_code.as_str())],
            &quantity,
        )?;
        self.amount("cbc:LineExtensionAmount", amounts.taxable_amount, currency)?;
        self.line_allowance(&amounts, currency)?;
        self.line_tax_total(line, &amounts, currency)?;

        self.open("cac:Item", &[])?;
        self.leaf("cbc:Description", &[], &line.description)?;
        if let Some(item_code) = &line.item_code {
            self.open("cac:SellersItemIdentification", &[])?;
            self.leaf("cbc:ID", &[], item_code)?;
            self.close("cac:SellersItemIdentification")?;
        }
        self.close("cac:Item")?;

        self.open("cac:Price", &[])?;
        self.amount("cbc:PriceAmount", line.unit_price, currency)?;
        self.leaf(
            "cbc:BaseQuantity",
            &[("unitCode", line.unit_code.as_str())],
            &quantity,
        )?;
        self.close("cac:Price")?;

        self.close("cac:InvoiceLine")
    }

    fn line_allowance(&mut self, amounts: &LineAmounts, currency: &str) -> Result<(), XmlError> {
        if !amounts.allowance_amount.is_positive() {
            return Ok(());
        }
        self.open("cac:AllowanceCharge", &[])?;
        self.leaf("cbc:ID", &[], "1")?;
        self.leaf("cbc:ChargeIndicator", &[], "false")?;
        self.leaf("cbc:AllowanceChargeReason", &[], ALLOWANCE_REASON)?;
        self.amount("cbc:Amount", amounts.allowance_amount, currency)?;
        self.amount("cbc:BaseAmount", amounts.gross_amount, currency)?;
        self.close("cac:AllowanceCharge")
    }

    /// The line-level `cac:TaxTotal`. An `excluido` line emits none at all.
    fn line_tax_total(
        &mut self,
        line: &InvoiceLine,
        amounts: &LineAmounts,
        currency: &str,
    ) -> Result<(), XmlError> {
        if line.tax.is_excluded() {
            return Ok(());
        }
        self.open("cac:TaxTotal", &[])?;
        self.amount("cbc:TaxAmount", amounts.tax_amount, currency)?;
        self.tax_subtotal(
            amounts.taxable_amount,
            amounts.tax_amount,
            &line.tax.rate().to_string(),
            currency,
        )?;
        self.close("cac:TaxTotal")
    }
}

fn format_issue_date(invoice: &Invoice) -> Result<String, XmlError> {
    invoice
        .issue_date
        .format(DATE_FORMAT)
        .map_err(|e| XmlError::Serialisation(e.to_string()))
}

fn format_issue_time(invoice: &Invoice) -> Result<String, XmlError> {
    // Same placeholder-date trick as in `crate::input`: a `Time` cannot render an
    // offset on its own, and `TIME_FORMAT` emits no date component.
    let placeholder_date = time::Date::from_ordinal_date(2000, 1)
        .map_err(|e| XmlError::Serialisation(e.to_string()))?;
    time::OffsetDateTime::new_in_offset(placeholder_date, invoice.issue_time, invoice.issue_offset)
        .format(TIME_FORMAT)
        .map_err(|e| XmlError::Serialisation(e.to_string()))
}
