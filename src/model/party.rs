use serde::{Deserialize, Serialize};

use crate::nit::Nit;

/// DIAN document-type codes (`AttributeName="schemeName"` on `cbc:CompanyID`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentificationKind {
    /// `11` Registro civil de nacimiento
    CivilRegistry,
    /// `12` Tarjeta de identidad
    IdentityCard,
    /// `13` Cedula de ciudadania
    CitizenId,
    /// `21` Tarjeta de extranjeria
    ForeignerCard,
    /// `22` Cedula de extranjeria
    ForeignerId,
    /// `31` NIT
    Nit,
    /// `41` Pasaporte
    Passport,
    /// `42` Documento de identificacion extranjero
    ForeignDocument,
    /// `91` NUIP
    Nuip,
}

impl IdentificationKind {
    /// The two-character DIAN code emitted in the XML.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            IdentificationKind::CivilRegistry => "11",
            IdentificationKind::IdentityCard => "12",
            IdentificationKind::CitizenId => "13",
            IdentificationKind::ForeignerCard => "21",
            IdentificationKind::ForeignerId => "22",
            IdentificationKind::Nit => "31",
            IdentificationKind::Passport => "41",
            IdentificationKind::ForeignDocument => "42",
            IdentificationKind::Nuip => "91",
        }
    }

    /// Every variant, in DIAN code order. Used to invert [`IdentificationKind::code`].
    const ALL: [IdentificationKind; 9] = [
        IdentificationKind::CivilRegistry,
        IdentificationKind::IdentityCard,
        IdentificationKind::CitizenId,
        IdentificationKind::ForeignerCard,
        IdentificationKind::ForeignerId,
        IdentificationKind::Nit,
        IdentificationKind::Passport,
        IdentificationKind::ForeignDocument,
        IdentificationKind::Nuip,
    ];

    /// Parses a DIAN code such as `"31"`. Returns `None` for unknown codes.
    pub fn from_code(code: &str) -> Option<IdentificationKind> {
        IdentificationKind::ALL
            .into_iter()
            .find(|kind| kind.code() == code)
    }
}

/// The number DIAN reserves for an unidentified buyer ("consumidor final").
pub const FINAL_CONSUMER_NUMBER: &str = "222222222222";

/// Identification document of a party.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartyIdentification {
    /// Document type.
    pub kind: IdentificationKind,
    /// Digits only, no separators, no check digit.
    pub number: String,
    /// Present only for [`IdentificationKind::Nit`].
    #[serde(default)]
    pub check_digit: Option<u8>,
}

impl PartyIdentification {
    /// Builds a NIT identification from an already validated [`Nit`].
    #[must_use]
    pub fn nit(nit: &Nit) -> PartyIdentification {
        PartyIdentification {
            kind: IdentificationKind::Nit,
            number: nit.base().to_owned(),
            check_digit: Some(nit.check_digit()),
        }
    }

    /// Builds a `cedula de ciudadania` identification.
    #[must_use]
    pub fn citizen_id(number: impl Into<String>) -> PartyIdentification {
        PartyIdentification {
            kind: IdentificationKind::CitizenId,
            number: number.into(),
            check_digit: None,
        }
    }

    /// The DIAN "consumidor final" placeholder: kind `13`, number `222222222222`.
    #[must_use]
    pub fn final_consumer() -> PartyIdentification {
        PartyIdentification::citizen_id(FINAL_CONSUMER_NUMBER)
    }

    /// Returns the parsed [`Nit`] when this identification is a NIT.
    ///
    /// `None` when the document is of another type, when no check digit was
    /// declared, or when the declared digit disagrees with the computed one: a
    /// [`Nit`] only exists once it has been verified.
    pub fn as_nit(&self) -> Option<Nit> {
        if self.kind != IdentificationKind::Nit {
            return None;
        }
        Nit::from_parts(&self.number, self.check_digit?).ok()
    }
}

/// Physical address, restricted in v1 to the fields DIAN requires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    /// Street address, `cbc:Line` inside `cac:AddressLine`.
    pub line: String,
    /// Five-digit DANE municipality code, e.g. `11001`.
    pub city_code: String,
    /// Municipality name as registered with DANE.
    pub city_name: String,
    /// Two-digit DANE department code, e.g. `11`.
    pub department_code: String,
    /// Department name as registered with DANE.
    pub department_name: String,
    /// ISO 3166-1 alpha-2, uppercase. `CO` for Colombia.
    pub country_code: String,
}

/// Supplier (`AccountingSupplierParty`) or customer (`AccountingCustomerParty`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Party {
    /// Tax identification document of the party.
    pub identification: PartyIdentification,
    /// `cbc:RegistrationName` — legal name.
    pub name: String,
    /// `cbc:Name` — commercial name, when it differs from the legal one.
    #[serde(default)]
    pub trade_name: Option<String>,
    /// Fiscal address.
    pub address: Address,
    /// Contact e-mail, `cac:Contact/cbc:ElectronicMail`.
    #[serde(default)]
    pub email: Option<String>,
    /// Contact phone, `cac:Contact/cbc:Telephone`.
    #[serde(default)]
    pub phone: Option<String>,
}
