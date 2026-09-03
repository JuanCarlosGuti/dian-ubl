use quick_xml::XmlVersion;
use quick_xml::encoding::Decoder;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;
use time::parsing::Parsed;
use time::{Date, Time, UtcOffset};

use super::NS_INVOICE;
use crate::model::{
    Address, DocumentKind, Environment, IdentificationKind, Invoice, InvoiceLine, LineTax,
    NS_CREDIT_NOTE, Party, PartyIdentification, PaymentMeans,
};
use crate::money::{Money, Quantity, TaxRate};
use crate::validate::{ValidationCode, ValidationError, ValidationReport};

/// `cbc:IssueDate`.
const DATE_FORMAT: &[BorrowedFormatItem<'_>] = format_description!("[year]-[month]-[day]");
/// `cbc:IssueTime`, offset included.
const TIME_FORMAT: &[BorrowedFormatItem<'_>] =
    format_description!("[hour]:[minute]:[second][offset_hour sign:mandatory]:[offset_minute]");

/// An invoice recovered from an existing UBL document, together with the
/// document-level values that were *written* in it (as opposed to recomputed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedInvoice {
    /// Which document this was read from.
    pub kind: DocumentKind,
    /// The reconstructed domain object.
    pub invoice: Invoice,
    /// `cbc:UUID` exactly as it appeared, before any shape check.
    pub declared_cufe: String,
    /// `cbc:LineExtensionAmount` as written in `cac:LegalMonetaryTotal`.
    pub declared_line_extension_amount: String,
    /// `cbc:TaxExclusiveAmount` as written.
    pub declared_tax_exclusive_amount: String,
    /// `cbc:TaxInclusiveAmount` as written.
    pub declared_tax_inclusive_amount: String,
    /// `cbc:PayableAmount` as written.
    pub declared_payable_amount: String,
    /// `cbc:TaxAmount` of the document-level `cac:TaxTotal`, as written.
    pub declared_tax_total: String,
    /// The document-level `cac:TaxSubtotal` elements, already parsed. Empty when
    /// the document carries no `cac:TaxTotal` at all.
    pub declared_tax_subtotals: Vec<DeclaredTaxSubtotal>,
    /// Present only when [`ParsedInvoice::kind`] is
    /// [`DocumentKind::CreditNote`].
    pub credit_note: Option<CreditNoteFields>,
}

/// The invoice a credit note points at, as written in
/// `cac:BillingReference/cac:InvoiceDocumentReference`.
///
/// This is the piece a reconciliation needs: `uuid` carries the **CUFE of the
/// referenced invoice**, which is what lets a consumer decide whether the note
/// points at a document that actually exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BillingReference {
    /// `cbc:ID` — the referenced invoice's number, e.g. `SETP990000015`.
    pub id: String,
    /// `cbc:UUID` — the referenced invoice's CUFE, exactly as written.
    pub uuid: String,
    /// The `schemeName` attribute of `cbc:UUID`, normally `CUFE-SHA384`.
    pub uuid_scheme: Option<String>,
    /// `cbc:IssueDate` of the referenced invoice, as written.
    pub issue_date: Option<String>,
}

/// What a `CreditNote` carries that an `Invoice` does not.
///
/// Every field is read without failing the parse: an absent type code or a
/// missing reference is a *rule* violation (`E-CN-*`), not a document that
/// cannot be read. Keeping the two apart is what lets a consumer receive the
/// full list of findings instead of stopping at the first one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CreditNoteFields {
    /// `cbc:CreditNoteTypeCode` as written. `None` when the element is absent.
    pub type_code: Option<String>,
    /// The referenced invoice, when `cac:BillingReference` is present.
    pub billing_reference: Option<BillingReference>,
    /// `cac:DiscrepancyResponse/cbc:ResponseCode` — the correction concept.
    pub discrepancy_code: Option<String>,
    /// Whether `cac:InvoicePeriod` is present. Required on a type `22` note.
    pub has_invoice_period: bool,
}

/// One `cac:TaxSubtotal` of the document-level `cac:TaxTotal`, as declared.
///
/// The values are the document's own, never recomputed: telling the two apart is
/// the whole point of the `E-TOTAL-*` rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclaredTaxSubtotal {
    /// `cbc:TaxableAmount`.
    pub taxable_amount: Money,
    /// `cbc:TaxAmount`.
    pub tax_amount: Money,
    /// `cac:TaxCategory/cbc:Percent`.
    pub rate: TaxRate,
}

/// A parsed XML element: local name, attributes, text and children.
///
/// A tiny tree instead of an event state machine, because the reader has to be
/// able to say *which* element is missing, and a state machine that has already
/// walked past the element cannot.
#[derive(Debug, Default)]
struct Element {
    name: String,
    attributes: Vec<(String, String)>,
    text: String,
    children: Vec<Element>,
}

impl Element {
    fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |c| c.name == name)
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Parses a UBL document into [`ParsedInvoice`].
///
/// On a document that is not well-formed XML the returned report contains
/// exactly one error with code `E-XML-001`. Otherwise every missing element and
/// unreadable amount is reported together.
///
/// One caveat worth knowing: UBL carries `cbc:ID` as the concatenation of the
/// series prefix and the consecutive number, so the split back into the two
/// domain fields is a convention — the longest trailing run of digits is taken
/// as the number. Any split reproduces the same `cbc:ID` and the same CUFE.
pub fn read_invoice(xml: &str) -> Result<ParsedInvoice, ValidationReport> {
    let (root, kind) = parse_tree(xml, Some(DocumentKind::Invoice))?;
    let mut reader = DocumentReader {
        report: ValidationReport::new(),
        kind,
    };
    let parsed = reader.invoice(&root);
    match parsed {
        Some(parsed) if reader.report.is_empty() => Ok(parsed),
        _ => Err(reader.finish()),
    }
}

/// Parses any document this crate knows: `Invoice` or `CreditNote`.
///
/// Unlike [`read_invoice`], which refuses anything that is not an invoice, this
/// dispatches on the root element and fills
/// [`ParsedInvoice::credit_note`] when the document is a credit note.
///
/// # Errors
///
/// The same report [`read_invoice`] would produce, except that `E-XML-003` names
/// both accepted roots instead of only `Invoice`.
pub fn read_document(xml: &str) -> Result<ParsedInvoice, ValidationReport> {
    let (root, kind) = parse_tree(xml, None)?;
    let mut reader = DocumentReader {
        report: ValidationReport::new(),
        kind,
    };
    match reader.invoice(&root) {
        Some(parsed) if reader.report.is_empty() => Ok(parsed),
        _ => Err(reader.finish()),
    }
}

/// Builds the element tree, or reports `E-XML-001` / `E-XML-003`.
///
/// `expected` pins the accepted root: `Some(kind)` refuses anything else with the
/// message that kind's callers already rely on, `None` accepts any document this
/// crate knows and reports which one it found.
fn parse_tree(
    xml: &str,
    expected: Option<DocumentKind>,
) -> Result<(Element, DocumentKind), ValidationReport> {
    let mut reader = NsReader::from_str(xml);
    reader.config_mut().trim_text(true);
    let decoder = reader.decoder();

    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let mut root_namespace: Option<String> = None;

    loop {
        match reader.read_resolved_event() {
            Err(e) => return Err(single(malformed_xml(&e.to_string()))),
            Ok((_, Event::Eof)) => break,
            Ok((resolved, Event::Start(start))) => {
                if stack.is_empty() && root.is_some() {
                    return Err(single(malformed_xml("the document has two root elements")));
                }
                if stack.is_empty() {
                    root_namespace = namespace_of(&resolved);
                }
                stack.push(element_from_start(&start, decoder)?);
            }
            Ok((resolved, Event::Empty(start))) => {
                let element = element_from_start(&start, decoder)?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(element),
                    None => {
                        root_namespace = namespace_of(&resolved);
                        root = Some(element);
                    }
                }
            }
            Ok((_, Event::End(_))) => {
                let Some(finished) = stack.pop() else {
                    return Err(single(malformed_xml("unbalanced closing tag")));
                };
                match stack.last_mut() {
                    Some(parent) => parent.children.push(finished),
                    None => root = Some(finished),
                }
            }
            Ok((_, Event::Text(text))) => {
                if let Some(current) = stack.last_mut() {
                    let decoded = text
                        .decode()
                        .map_err(|e| single(malformed_xml(&e.to_string())))?;
                    current.text.push_str(decoded.as_ref());
                }
            }
            Ok(_) => {}
        }
    }

    let Some(root) = root else {
        return Err(single(malformed_xml("the document has no root element")));
    };
    let found = DocumentKind::from_root(&root.name, root_namespace.as_deref());
    match (expected, found) {
        // The caller asked for one kind and got it.
        (Some(wanted), Some(actual)) if wanted == actual => Ok((root, actual)),
        // The caller asked for one kind and got something else, or something
        // unrecognised. The message names the kind that was required, which is
        // what `read_invoice`'s callers have always seen.
        (Some(wanted), _) => Err(single(ValidationError {
            path: "/".to_owned(),
            code: ValidationCode::UnexpectedRoot,
            message: format!(
                "the root element must be `{}` in `{}`, found `{}`",
                wanted.root_element(),
                wanted.namespace(),
                root.name
            ),
        })),
        // The caller accepts any known document.
        (None, Some(actual)) => Ok((root, actual)),
        (None, None) => Err(single(ValidationError {
            path: "/".to_owned(),
            code: ValidationCode::UnexpectedRoot,
            message: format!(
                "the root element must be `Invoice` in `{NS_INVOICE}` or `CreditNote` in \
                 `{NS_CREDIT_NOTE}`, found `{}`",
                root.name
            ),
        })),
    }
}

fn namespace_of(resolved: &ResolveResult<'_>) -> Option<String> {
    match resolved {
        ResolveResult::Bound(namespace) => {
            Some(String::from_utf8_lossy(namespace.as_ref()).into_owned())
        }
        _ => None,
    }
}

fn element_from_start(
    start: &quick_xml::events::BytesStart<'_>,
    decoder: Decoder,
) -> Result<Element, ValidationReport> {
    let name = String::from_utf8_lossy(start.local_name().as_ref()).into_owned();
    let mut attributes = Vec::new();
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|e| single(malformed_xml(&e.to_string())))?;
        let key = String::from_utf8_lossy(attribute.key.local_name().as_ref()).into_owned();
        let value = attribute
            .decoded_and_normalized_value(XmlVersion::Explicit1_0, decoder)
            .map_err(|e| single(malformed_xml(&e.to_string())))?
            .into_owned();
        attributes.push((key, value));
    }
    Ok(Element {
        name,
        attributes,
        ..Element::default()
    })
}

fn malformed_xml(reason: &str) -> ValidationError {
    ValidationError {
        path: "/".to_owned(),
        code: ValidationCode::MalformedXml,
        message: format!("the document is not well-formed XML: {reason}"),
    }
}

fn single(error: ValidationError) -> ValidationReport {
    let mut report = ValidationReport::new();
    report.push(error);
    report
}

/// Walks the tree, collecting every structural problem instead of stopping.
struct DocumentReader {
    report: ValidationReport,
    /// Which document is being read; governs element names and reported paths.
    kind: DocumentKind,
}

impl DocumentReader {
    fn finish(mut self) -> ValidationReport {
        if self.report.is_empty() {
            // Defensive: a `None` without a recorded reason would otherwise turn
            // into an empty "invalid" report, which says nothing to the user.
            self.report.push(ValidationError {
                path: "/".to_owned(),
                code: ValidationCode::MissingElement,
                message: "the document could not be reconstructed".to_owned(),
            });
        }
        self.report
    }

    fn missing(&mut self, path: &str, message: String) {
        self.report.push(ValidationError {
            path: path.to_owned(),
            code: ValidationCode::MissingElement,
            message,
        });
    }

    /// A required child element.
    fn child<'a>(&mut self, parent: &'a Element, name: &str, path: &str) -> Option<&'a Element> {
        match parent.child(name) {
            Some(child) => Some(child),
            None => {
                self.missing(path, format!("required element `{name}` is missing"));
                None
            }
        }
    }

    /// The text of a required child element.
    fn text(&mut self, parent: &Element, name: &str, path: &str) -> Option<String> {
        self.child(parent, name, path).map(|c| c.text.clone())
    }

    /// The text of a required child, parsed as a monetary amount.
    fn money(&mut self, parent: &Element, name: &str, path: &str) -> Option<Money> {
        let raw = self.text(parent, name, path)?;
        self.parse_money(&raw, path)
    }

    /// The text of a required child, kept **verbatim** and checked as an amount.
    ///
    /// The literal is what the document claims; the `E-TOTAL-*` rules compare
    /// claims against recomputed values, so the text has to survive the trip.
    fn declared_amount(&mut self, parent: &Element, name: &str, path: &str) -> Option<String> {
        let raw = self.text(parent, name, path)?;
        self.parse_money(&raw, path)?;
        Some(raw)
    }

    fn parse_money(&mut self, raw: &str, path: &str) -> Option<Money> {
        match Money::parse(raw) {
            Ok(amount) => Some(amount),
            Err(e) => {
                self.report.push(ValidationError {
                    path: path.to_owned(),
                    code: ValidationCode::UnreadableAmount,
                    message: format!("amount `{raw}` is not an exact decimal: {e}"),
                });
                None
            }
        }
    }

    /// Prefixes a path with the document's root, e.g. `/CreditNote/ID`.
    fn p(&self, rest: &str) -> String {
        format!("{}{rest}", self.kind.path_prefix())
    }

    fn invoice(&mut self, root: &Element) -> Option<ParsedInvoice> {
        let document_id = self.text(root, "ID", &self.p("/ID"))?;
        let (series, number) = split_document_id(&document_id);

        let declared_cufe = self.text(root, "UUID", &self.p("/UUID"))?;
        let issue_date = self.date(root)?;
        let (issue_time, issue_offset) = self.time(root)?;
        let environment = self.environment(root)?;
        let currency = self.text(
            root,
            "DocumentCurrencyCode",
            &self.p("/DocumentCurrencyCode"),
        )?;
        let notes = root
            .children_named("Note")
            .map(|note| note.text.clone())
            .collect();

        let supplier = self.party(root, "AccountingSupplierParty")?;
        let customer = self.party(root, "AccountingCustomerParty")?;
        let payment_means = self.payment_means(root)?;
        let lines = self.lines(root)?;

        let legal_monetary_total_path = self.p("/LegalMonetaryTotal");
        let totals_element = self.child(root, "LegalMonetaryTotal", &legal_monetary_total_path)?;
        let base = legal_monetary_total_path.as_str();
        let declared_line_extension_amount = self.declared_amount(
            totals_element,
            "LineExtensionAmount",
            &format!("{base}/LineExtensionAmount"),
        )?;
        let declared_tax_exclusive_amount = self.declared_amount(
            totals_element,
            "TaxExclusiveAmount",
            &format!("{base}/TaxExclusiveAmount"),
        )?;
        let declared_tax_inclusive_amount = self.declared_amount(
            totals_element,
            "TaxInclusiveAmount",
            &format!("{base}/TaxInclusiveAmount"),
        )?;
        let declared_payable_amount = self.declared_amount(
            totals_element,
            "PayableAmount",
            &format!("{base}/PayableAmount"),
        )?;

        let (declared_tax_total, declared_tax_subtotals) = self.document_tax_total(root)?;

        let credit_note = match self.kind {
            DocumentKind::CreditNote => Some(self.credit_note_fields(root)),
            DocumentKind::Invoice => None,
        };

        Some(ParsedInvoice {
            kind: self.kind,
            invoice: Invoice {
                series,
                number,
                issue_date,
                issue_time,
                issue_offset,
                environment,
                currency,
                supplier,
                customer,
                payment_means,
                lines,
                notes,
            },
            declared_cufe,
            declared_line_extension_amount,
            declared_tax_exclusive_amount,
            declared_tax_inclusive_amount,
            declared_payable_amount,
            declared_tax_total,
            declared_tax_subtotals,
            credit_note,
        })
    }

    /// Reads the credit-note-only elements. Never reports: absence here is a
    /// rule violation for `validate`, not a document that cannot be read.
    fn credit_note_fields(&mut self, root: &Element) -> CreditNoteFields {
        let type_code = root
            .child("CreditNoteTypeCode")
            .map(|element| element.text.trim().to_owned());

        let billing_reference = root
            .child("BillingReference")
            .and_then(|reference| reference.child("InvoiceDocumentReference"))
            .map(|document| BillingReference {
                id: document
                    .child("ID")
                    .map(|e| e.text.trim().to_owned())
                    .unwrap_or_default(),
                uuid: document
                    .child("UUID")
                    .map(|e| e.text.trim().to_owned())
                    .unwrap_or_default(),
                uuid_scheme: document
                    .child("UUID")
                    .and_then(|e| e.attribute("schemeName"))
                    .map(str::to_owned),
                issue_date: document
                    .child("IssueDate")
                    .map(|e| e.text.trim().to_owned()),
            });

        let discrepancy_code = root
            .child("DiscrepancyResponse")
            .and_then(|response| response.child("ResponseCode"))
            .map(|element| element.text.trim().to_owned());

        CreditNoteFields {
            type_code,
            billing_reference,
            discrepancy_code,
            has_invoice_period: root.child("InvoicePeriod").is_some(),
        }
    }

    fn date(&mut self, root: &Element) -> Option<Date> {
        let path = self.p("/IssueDate");
        let path = path.as_str();
        let raw = self.text(root, "IssueDate", path)?;
        match Date::parse(&raw, DATE_FORMAT) {
            Ok(date) => Some(date),
            Err(e) => {
                self.missing(path, format!("issue date `{raw}` cannot be read: {e}"));
                None
            }
        }
    }

    fn time(&mut self, root: &Element) -> Option<(Time, UtcOffset)> {
        let path = self.p("/IssueTime");
        let path = path.as_str();
        let raw = self.text(root, "IssueTime", path)?;
        let mut parsed = Parsed::new();
        let readable = parsed
            .parse_items(raw.as_bytes(), TIME_FORMAT)
            .is_ok_and(|remainder| remainder.is_empty());
        let value = if readable {
            Time::try_from(parsed)
                .ok()
                .zip(UtcOffset::try_from(parsed).ok())
        } else {
            None
        };
        if value.is_none() {
            self.missing(path, format!("issue time `{raw}` is not `HH:MM:SS+-HH:MM`"));
        }
        value
    }

    fn environment(&mut self, root: &Element) -> Option<Environment> {
        let path = self.p("/ProfileExecutionID");
        let path = path.as_str();
        let raw = self.text(root, "ProfileExecutionID", path)?;
        match Environment::from_code(&raw) {
            Some(environment) => Some(environment),
            None => {
                self.missing(
                    path,
                    format!("`{raw}` is not a DIAN ProfileExecutionID (`1` or `2`)"),
                );
                None
            }
        }
    }

    fn party(&mut self, root: &Element, element: &str) -> Option<Party> {
        let base = self.p(&format!("/{element}"));
        let block = self.child(root, element, &base)?;
        let party = self.child(block, "Party", &format!("{base}/Party"))?;
        let party_path = format!("{base}/Party");

        let tax_scheme = self.child(
            party,
            "PartyTaxScheme",
            &format!("{party_path}/PartyTaxScheme"),
        )?;
        let name = self.text(
            tax_scheme,
            "RegistrationName",
            &format!("{party_path}/PartyTaxScheme/RegistrationName"),
        )?;
        let company_id_path = format!("{party_path}/PartyTaxScheme/CompanyID");
        let company_id = self.child(tax_scheme, "CompanyID", &company_id_path)?;
        let kind = match company_id
            .attribute("schemeName")
            .and_then(IdentificationKind::from_code)
        {
            Some(kind) => kind,
            None => {
                self.missing(
                    &company_id_path,
                    "attribute `schemeName` is missing or is not a DIAN document type".to_owned(),
                );
                return None;
            }
        };
        let check_digit = company_id
            .attribute("schemeID")
            .and_then(|raw| raw.parse::<u8>().ok());

        let location = self.child(
            party,
            "PhysicalLocation",
            &format!("{party_path}/PhysicalLocation"),
        )?;
        let address_path = format!("{party_path}/PhysicalLocation/Address");
        let address_element = self.child(location, "Address", &address_path)?;
        let city_code = self.text(address_element, "ID", &format!("{address_path}/ID"))?;
        let city_name = self.text(
            address_element,
            "CityName",
            &format!("{address_path}/CityName"),
        )?;
        let department_name = self.text(
            address_element,
            "CountrySubentity",
            &format!("{address_path}/CountrySubentity"),
        )?;
        let department_code = self.text(
            address_element,
            "CountrySubentityCode",
            &format!("{address_path}/CountrySubentityCode"),
        )?;
        let address_line = self.child(
            address_element,
            "AddressLine",
            &format!("{address_path}/AddressLine"),
        )?;
        let line = self.text(
            address_line,
            "Line",
            &format!("{address_path}/AddressLine/Line"),
        )?;
        let country = self.child(
            address_element,
            "Country",
            &format!("{address_path}/Country"),
        )?;
        let country_code = self.text(
            country,
            "IdentificationCode",
            &format!("{address_path}/Country/IdentificationCode"),
        )?;

        let contact = party.child("Contact");
        Some(Party {
            identification: PartyIdentification {
                kind,
                number: company_id.text.clone(),
                check_digit,
            },
            name,
            trade_name: party
                .child("PartyName")
                .and_then(|n| n.child("Name"))
                .map(|n| n.text.clone()),
            address: Address {
                line,
                city_code,
                city_name,
                department_code,
                department_name,
                country_code,
            },
            email: contact
                .and_then(|c| c.child("ElectronicMail"))
                .map(|e| e.text.clone()),
            phone: contact
                .and_then(|c| c.child("Telephone"))
                .map(|e| e.text.clone()),
        })
    }

    fn payment_means(&mut self, root: &Element) -> Option<PaymentMeans> {
        let base_owned = self.p("/PaymentMeans");
        let base = base_owned.as_str();
        let element = self.child(root, "PaymentMeans", base)?;
        let code = self.text(element, "ID", &format!("{base}/ID"))?;
        let method_code = self.text(
            element,
            "PaymentMeansCode",
            &format!("{base}/PaymentMeansCode"),
        )?;
        let due_date = match element.child("PaymentDueDate") {
            None => None,
            Some(raw) => match Date::parse(&raw.text, DATE_FORMAT) {
                Ok(date) => Some(date),
                Err(e) => {
                    self.missing(
                        &format!("{base}/PaymentDueDate"),
                        format!("due date `{}` cannot be read: {e}", raw.text),
                    );
                    return None;
                }
            },
        };
        Some(PaymentMeans {
            code,
            method_code,
            due_date,
        })
    }

    /// The document-level `cac:TaxTotal`; absent means "nothing was taxed".
    fn document_tax_total(&mut self, root: &Element) -> Option<(String, Vec<DeclaredTaxSubtotal>)> {
        let Some(tax_total) = root.child("TaxTotal") else {
            return Some((Money::ZERO.to_string(), Vec::new()));
        };
        let base_owned = self.p("/TaxTotal");
        let base = base_owned.as_str();
        let declared =
            self.declared_amount(tax_total, "TaxAmount", &format!("{base}/TaxAmount"))?;

        let mut subtotals = Vec::new();
        for (index, element) in tax_total.children_named("TaxSubtotal").enumerate() {
            let base = format!("{base}/TaxSubtotal[{}]", index + 1);
            let taxable_amount =
                self.money(element, "TaxableAmount", &format!("{base}/TaxableAmount"))?;
            let tax_amount = self.money(element, "TaxAmount", &format!("{base}/TaxAmount"))?;
            let category = self.child(element, "TaxCategory", &format!("{base}/TaxCategory"))?;
            let rate = self.rate(category, &format!("{base}/TaxCategory/Percent"))?;
            subtotals.push(DeclaredTaxSubtotal {
                taxable_amount,
                tax_amount,
                rate,
            });
        }
        Some((declared, subtotals))
    }

    fn rate(&mut self, category: &Element, path: &str) -> Option<TaxRate> {
        let raw = self.text(category, "Percent", path)?;
        match TaxRate::parse(&raw) {
            Ok(rate) => Some(rate),
            Err(e) => {
                self.missing(path, format!("percentage `{raw}` cannot be read: {e}"));
                None
            }
        }
    }

    fn lines(&mut self, root: &Element) -> Option<Vec<InvoiceLine>> {
        let elements: Vec<&Element> = root.children_named(self.kind.line_element()).collect();
        let mut lines = Vec::with_capacity(elements.len());
        for (index, element) in elements.into_iter().enumerate() {
            lines.push(self.line(element, index + 1)?);
        }
        Some(lines)
    }

    fn line(&mut self, element: &Element, number: usize) -> Option<InvoiceLine> {
        let base = self.p(&format!("/{}[{number}]", self.kind.line_element()));

        let quantity_element = self.child(
            element,
            self.kind.quantity_element(),
            &format!("{base}/{}", self.kind.quantity_element()),
        )?;
        let quantity = match Quantity::parse(&quantity_element.text) {
            Ok(quantity) => quantity,
            Err(e) => {
                self.report.push(ValidationError {
                    path: format!("{base}/{}", self.kind.quantity_element()),
                    code: ValidationCode::UnreadableAmount,
                    message: format!(
                        "quantity `{}` is not an exact decimal: {e}",
                        quantity_element.text
                    ),
                });
                return None;
            }
        };
        let unit_code = match quantity_element.attribute("unitCode") {
            Some(unit_code) => unit_code.to_owned(),
            None => {
                self.missing(
                    &format!("{base}/{}@unitCode", self.kind.quantity_element()),
                    "attribute `unitCode` is missing".to_owned(),
                );
                return None;
            }
        };

        let price = self.child(element, "Price", &format!("{base}/Price"))?;
        let unit_price = self.money(price, "PriceAmount", &format!("{base}/Price/PriceAmount"))?;

        let item = self.child(element, "Item", &format!("{base}/Item"))?;
        let description = self.text(item, "Description", &format!("{base}/Item/Description"))?;
        let item_code = item
            .child("SellersItemIdentification")
            .and_then(|i| i.child("ID"))
            .map(|i| i.text.clone());

        let allowance = match element.child("AllowanceCharge") {
            None => Money::ZERO,
            Some(charge) => {
                self.money(charge, "Amount", &format!("{base}/AllowanceCharge/Amount"))?
            }
        };

        // No `cac:TaxTotal` at all is how UBL says "excluido"; a rate of 0 %
        // (`exento`) still carries a subtotal, and the two are not the same.
        let tax = match element.child("TaxTotal") {
            None => LineTax::Excluded,
            Some(tax_total) => {
                let path = format!("{base}/TaxTotal/TaxSubtotal");
                let subtotal = self.child(tax_total, "TaxSubtotal", &path)?;
                let category =
                    self.child(subtotal, "TaxCategory", &format!("{path}/TaxCategory"))?;
                let rate = self.rate(category, &format!("{path}/TaxCategory/Percent"))?;
                LineTax::Iva { rate }
            }
        };

        Some(InvoiceLine {
            description,
            item_code,
            quantity,
            unit_code,
            unit_price,
            allowance,
            tax,
        })
    }
}

/// Splits a `cbc:ID` into the series prefix and the consecutive number.
///
/// UBL only stores the concatenation, so this is a convention: the longest
/// trailing run of digits is the number and whatever precedes it is the series.
/// Round-tripping is unaffected — the two halves are always concatenated again.
fn split_document_id(document_id: &str) -> (String, String) {
    let split_at = document_id
        .char_indices()
        .rev()
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(0, |(index, character)| index + character.len_utf8());
    (
        document_id[..split_at].to_owned(),
        document_id[split_at..].to_owned(),
    )
}
