//! CUFE computation (`Codigo Unico de Facturacion Electronica`).
//!
//! The CUFE is the lowercase hex SHA-384 digest of the UTF-8 concatenation of
//! fifteen fields, in a fixed order and with a fixed textual format. See
//! [`cufe_input_string`] for the exact layout.

use std::fmt;

use sha2::{Digest, Sha384};
use thiserror::Error;
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;

use crate::model::{IdentificationKind, Invoice, Totals};

/// `FecFac`: the issue date, always `YYYY-MM-DD`.
const DATE_FORMAT: &[BorrowedFormatItem<'_>] = format_description!("[year]-[month]-[day]");
/// `HorFac`: the local time followed by its offset, e.g. `10:30:00-05:00`.
const TIME_FORMAT: &[BorrowedFormatItem<'_>] = format_description!("[hour]:[minute]:[second]");
/// The offset part of `HorFac`, always written with an explicit sign.
const OFFSET_FORMAT: &[BorrowedFormatItem<'_>] =
    format_description!("[offset_hour sign:mandatory]:[offset_minute]");

/// `ValInc` and `ValIca`: v1 computes neither INC nor ICA, so both slots carry a
/// literal zero, which is what DIAN expects when the tax does not apply.
const UNUSED_TAX_AMOUNT: &str = "0.00";

/// Length in characters of a rendered CUFE (SHA-384 in hex).
pub const CUFE_LENGTH: usize = 96;

/// DIAN tax code for IVA, first tax slot of the CUFE input.
pub const TAX_CODE_IVA: &str = "01";
/// DIAN tax code for INC, second tax slot. Always `0.00` in v1.
pub const TAX_CODE_INC: &str = "04";
/// DIAN tax code for ICA, third tax slot. Always `0.00` in v1.
pub const TAX_CODE_ICA: &str = "03";

/// Environment variable read by [`TechnicalKey::from_env`].
pub const TECHNICAL_KEY_ENV: &str = "DIAN_TECHNICAL_KEY";

/// Why a [`TechnicalKey`] could not be built.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TechnicalKeyError {
    /// The key had zero length after trimming.
    #[error("technical key is empty")]
    Empty,
    /// The key contained whitespace or ASCII control characters.
    #[error("technical key contains whitespace or control characters")]
    InvalidCharacters,
    /// The key exceeded [`TechnicalKey::MAX_LENGTH`].
    #[error("technical key is longer than {max} characters")]
    TooLong {
        /// The limit that was exceeded.
        max: usize,
    },
    /// [`TECHNICAL_KEY_ENV`] was not present in the environment.
    #[error("environment variable `{0}` is not set")]
    MissingEnv(String),
}

/// The `ClTec` value handed out by DIAN with a numbering resolution.
///
/// It is a secret. It is never logged: [`fmt::Debug`] and [`fmt::Display`] both
/// render `TechnicalKey(<redacted>)`. Use [`TechnicalKey::expose`] to read it.
#[derive(Clone, PartialEq, Eq)]
pub struct TechnicalKey(String);

impl TechnicalKey {
    /// Maximum accepted length.
    pub const MAX_LENGTH: usize = 200;

    /// Validates and wraps a key. Leading/trailing whitespace is *not* trimmed:
    /// a key with whitespace is rejected outright.
    pub fn new(key: impl Into<String>) -> Result<TechnicalKey, TechnicalKeyError> {
        let key = key.into();
        if key.is_empty() {
            return Err(TechnicalKeyError::Empty);
        }
        if key
            .chars()
            .any(|c| c.is_whitespace() || c.is_ascii_control())
        {
            return Err(TechnicalKeyError::InvalidCharacters);
        }
        if key.chars().count() > TechnicalKey::MAX_LENGTH {
            return Err(TechnicalKeyError::TooLong {
                max: TechnicalKey::MAX_LENGTH,
            });
        }
        Ok(TechnicalKey(key))
    }

    /// Reads [`TECHNICAL_KEY_ENV`]. A trailing `\n` is trimmed before validation.
    pub fn from_env() -> Result<TechnicalKey, TechnicalKeyError> {
        let raw = std::env::var(TECHNICAL_KEY_ENV)
            .map_err(|_| TechnicalKeyError::MissingEnv(TECHNICAL_KEY_ENV.to_owned()))?;
        // Shell pipelines and secret managers routinely append a newline; nothing
        // else is trimmed, so a key with an embedded space is still an error.
        TechnicalKey::new(raw.trim_end_matches(['\n', '\r']))
    }

    /// Reads the key from a file; the whole content is trimmed of ASCII whitespace.
    pub fn from_file(path: &std::path::Path) -> Result<TechnicalKey, std::io::Error> {
        let raw = std::fs::read_to_string(path)?;
        TechnicalKey::new(raw.trim())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    /// Deliberately verbose accessor for the secret material.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// What both [`fmt::Debug`] and [`fmt::Display`] print instead of the secret.
const REDACTED: &str = "TechnicalKey(<redacted>)";

impl fmt::Debug for TechnicalKey {
    /// Redacted on purpose: a `#[derive(Debug)]` on any struct holding a key
    /// must not be able to leak it. See `DECISIONES.md`, decision 6.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl fmt::Display for TechnicalKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

/// Environment variable the software PIN is read from.
pub const SOFTWARE_PIN_ENV: &str = "DIAN_SOFTWARE_PIN";

/// The PIN of the registered software, used to build the **CUDE** of documents
/// that are not invoices.
///
/// It is a *different secret* from [`TechnicalKey`], and the distinction is the
/// whole reason this is its own type rather than a `String`: the CUFE of an
/// invoice is built with the technical key, the CUDE of a credit note with this
/// PIN, and swapping them silently produces a digest that is wrong but perfectly
/// well-formed — 96 hex characters that no verifier would flag as malformed.
///
/// See `DECISIONES.md`, decision 12.
#[derive(Clone, PartialEq, Eq)]
pub struct SoftwarePin(String);

impl SoftwarePin {
    /// Maximum accepted length, mirroring [`TechnicalKey::MAX_LENGTH`].
    pub const MAX_LENGTH: usize = 200;

    /// Validates and wraps a PIN, with the same rules as [`TechnicalKey::new`].
    pub fn new(pin: impl Into<String>) -> Result<SoftwarePin, TechnicalKeyError> {
        let pin = pin.into();
        if pin.is_empty() {
            return Err(TechnicalKeyError::Empty);
        }
        if pin
            .chars()
            .any(|c| c.is_whitespace() || c.is_ascii_control())
        {
            return Err(TechnicalKeyError::InvalidCharacters);
        }
        if pin.chars().count() > SoftwarePin::MAX_LENGTH {
            return Err(TechnicalKeyError::TooLong {
                max: SoftwarePin::MAX_LENGTH,
            });
        }
        Ok(SoftwarePin(pin))
    }

    /// Reads [`SOFTWARE_PIN_ENV`]. A trailing `\n` is trimmed before validation.
    pub fn from_env() -> Result<SoftwarePin, TechnicalKeyError> {
        let raw = std::env::var(SOFTWARE_PIN_ENV)
            .map_err(|_| TechnicalKeyError::MissingEnv(SOFTWARE_PIN_ENV.to_owned()))?;
        SoftwarePin::new(raw.trim_end_matches('\n'))
    }

    /// Deliberately verbose accessor for the secret material.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

const REDACTED_PIN: &str = "SoftwarePin(<redacted>)";

impl fmt::Debug for SoftwarePin {
    /// Redacted, for the same reason [`TechnicalKey`] is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED_PIN)
    }
}

impl fmt::Display for SoftwarePin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED_PIN)
    }
}

/// Why a CUFE could not be produced or parsed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CufeError {
    /// `NitOFE` is undefined because the supplier is not identified by a NIT.
    #[error("supplier identification must be a NIT to build a CUFE")]
    SupplierMustBeNit,
    /// The candidate string is not a well-formed digest.
    #[error("`{0}` is not a 96-character lowercase hex string")]
    NotAHexDigest(String),
    /// Aggregating the totals exceeded the monetary range.
    #[error("monetary overflow while computing invoice totals")]
    Overflow,
    /// The issue date or time could not be rendered in the CUFE format.
    #[error("the issue timestamp cannot be rendered in the CUFE format")]
    UnformattableTimestamp,
}

/// A computed CUFE: 96 lowercase hexadecimal characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cufe(String);

impl Cufe {
    /// Accepts only 96 chars in `[0-9a-f]`. Uppercase input is rejected.
    pub fn parse(s: &str) -> Result<Cufe, CufeError> {
        let well_formed = s.len() == CUFE_LENGTH
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if well_formed {
            Ok(Cufe(s.to_owned()))
        } else {
            Err(CufeError::NotAHexDigest(s.to_owned()))
        }
    }

    /// The digest as 96 lowercase hex characters.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Cufe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Builds the exact string that gets hashed. Exposed so tests can assert on it
/// without reversing a digest.
///
/// Concatenation order, with no separators:
/// `NumFac | FecFac | HorFac | ValFac | "01" | ValIva | "04" | ValInc |
///  "03" | ValIca | ValTot | NitOFE | NumAdq | ClTec | TipoAmbiente`
pub fn cufe_input_string(
    invoice: &Invoice,
    totals: &Totals,
    key: &TechnicalKey,
) -> Result<String, CufeError> {
    unique_code_input(invoice, totals, key.expose())
}

/// The string hashed to obtain the **CUDE** of a credit note.
///
/// Identical to [`cufe_input_string`] in every field and in their order, with a
/// single substitution: the technical key is replaced by the software PIN.
///
/// Concatenation order, with no separators:
/// `NumFac | FecFac | HorFac | ValFac | "01" | ValIva | "04" | ValInc |
///  "03" | ValIca | ValTot | NitOFE | NumAdq | PIN | TipoAmbiente`
///
/// **Confianza en la fórmula: ALTA, pero no verificada contra la fuente
/// primaria.** Se trianguló en dos implementaciones independientes en
/// producción (`bit4bit/facho` en Python y `OCA/l10n-colombia` para Odoo), y una
/// tercera que usa la clave técnica se descartó por contradecir a las otras dos.
/// El Anexo Técnico oficial de la DIAN, sección 11.1, es un PDF de más de 700
/// páginas que no se pudo leer completo. Ver `DECISIONES.md`, decisión 12.
pub fn cude_input_string(
    invoice: &Invoice,
    totals: &Totals,
    pin: &SoftwarePin,
) -> Result<String, CufeError> {
    unique_code_input(invoice, totals, pin.expose())
}

/// The shared body of both. `secret` is the technical key for a CUFE and the
/// software PIN for a CUDE; nothing else differs.
fn unique_code_input(
    invoice: &Invoice,
    totals: &Totals,
    secret: &str,
) -> Result<String, CufeError> {
    if invoice.supplier.identification.kind != IdentificationKind::Nit {
        return Err(CufeError::SupplierMustBeNit);
    }

    // `time` only fails to format when the description asks for a component the
    // value does not carry, which cannot happen for these three descriptions.
    let format_failed = |_| CufeError::UnformattableTimestamp;
    let issue_date = invoice
        .issue_date
        .format(DATE_FORMAT)
        .map_err(format_failed)?;
    let issue_time = invoice
        .issue_time
        .format(TIME_FORMAT)
        .map_err(format_failed)?;
    let issue_offset = invoice
        .issue_offset
        .format(OFFSET_FORMAT)
        .map_err(format_failed)?;

    Ok(format!(
        "{num_fac}{issue_date}{issue_time}{issue_offset}{val_fac}\
         {TAX_CODE_IVA}{val_iva}{TAX_CODE_INC}{UNUSED_TAX_AMOUNT}\
         {TAX_CODE_ICA}{UNUSED_TAX_AMOUNT}{val_tot}{nit_ofe}{num_adq}{cl_tec}{ambiente}",
        num_fac = invoice.document_id(),
        val_fac = totals.line_extension_amount,
        val_iva = totals.tax_total,
        val_tot = totals.payable_amount,
        nit_ofe = invoice.supplier.identification.number,
        num_adq = invoice.customer.identification.number,
        cl_tec = secret,
        ambiente = invoice.environment.code(),
    ))
}

/// SHA-384 of [`cufe_input_string`], rendered as lowercase hex.
pub fn compute_cufe(
    invoice: &Invoice,
    totals: &Totals,
    key: &TechnicalKey,
) -> Result<Cufe, CufeError> {
    Ok(digest_of(&cufe_input_string(invoice, totals, key)?))
}

/// SHA-384 of [`cude_input_string`], rendered as lowercase hex.
///
/// The result is a [`Cufe`] because a CUDE has the same shape — 96 lowercase hex
/// characters — and every consumer treats it the same way. What differs is how
/// it is built, not what it is.
pub fn compute_cude(
    invoice: &Invoice,
    totals: &Totals,
    pin: &SoftwarePin,
) -> Result<Cufe, CufeError> {
    Ok(digest_of(&cude_input_string(invoice, totals, pin)?))
}

fn digest_of(input: &str) -> Cufe {
    let digest = Sha384::digest(input.as_bytes());
    let mut hex = String::with_capacity(CUFE_LENGTH);
    for byte in digest {
        // Lowercase hex is the only accepted rendering; see `Cufe::parse`.
        hex.push_str(&format!("{byte:02x}"));
    }
    Cufe(hex)
}
