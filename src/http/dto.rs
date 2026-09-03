//! Wire shapes.
//!
//! These are the *consumers'* types, not the library's. `serde` renames every
//! field to the camelCase Spanish the TypeScript port and the Java client
//! already expect, so that neither of them needs a translation layer.

use serde::{Deserialize, Serialize};

/// Body of `POST /validar-factura`.
#[derive(Debug, Clone, Deserialize)]
pub struct SolicitudValidacion {
    /// The UBL 2.1 document, as text.
    pub xml: String,
}

/// Answer of `POST /validar-factura`.
///
/// Mirrors `ResultadoValidacionEstructural` in the core's
/// `validador-estructural.port.ts`, field for field.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResultadoValidacionEstructural {
    /// `true` when no rule failed.
    pub es_valido: bool,
    /// Every failure found in one pass, sorted by `(ruta, codigo)` so that two
    /// runs over the same document produce byte-identical JSON.
    pub errores: Vec<ErrorEstructural>,
    /// The document's CUFE. Present only when `esValido` is `true`.
    pub cufe: Option<String>,
}

/// One validation failure.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorEstructural {
    /// Stable rule identifier, `E-<CATEGORIA>-<numero>`.
    pub codigo: String,
    /// Human-readable explanation with the offending value inlined.
    pub mensaje: String,
    /// Field path in UBL element terms, 1-based indices. `null` when the
    /// failure is not anchored to a single field.
    pub ruta: Option<String>,
}

/// Answer of `GET /nit/{numero}/digito-verificacion`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RespuestaDigitoVerificacion {
    /// The base that was asked about, echoed back.
    pub numero: String,
    /// The computed check digit, as a one-character string.
    pub digito_verificacion: String,
    /// `numero-digito`, ready to print.
    pub nit_completo: String,
}

/// Answer of `GET /salud`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RespuestaSalud {
    /// Always `"ok"` when the service answers at all.
    pub estado: &'static str,
    /// Crate version, so a consumer can tell which build it is talking to.
    pub version: &'static str,
    /// `false` when the service runs without the DIAN technical key and can
    /// therefore only check an invoice's CUFE shape, never recompute it.
    pub verifica_cufe: bool,
    /// `false` when the service runs without the software PIN and can therefore
    /// only check a credit note's CUDE shape. The two secrets are independent:
    /// a deployment can verify invoices and not credit notes, or the reverse.
    pub verifica_cude: bool,
    /// Document kinds this build accepts, so a consumer can discover support
    /// instead of hardcoding it.
    pub documentos: &'static [&'static str],
    /// The only currency this version supports.
    pub moneda: &'static str,
}
