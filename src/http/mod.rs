//! The HTTP service of `ADR-009`.
//!
//! `dian-ubl` is a library first: the domain, the money arithmetic, the CUFE and
//! the validation rules live in the other modules and know nothing about HTTP.
//! This module is a thin wrapper that exposes the *same* validation the CLI
//! performs, so that consumers written in other languages can use it without
//! FFI — the NestJS core through its `ValidadorEstructuralPort`, and the Java
//! revisor through its `ClienteDianUbl`.
//!
//! Because those two consumers were written against an assumed contract before
//! this service existed, the shapes below are deliberately *theirs*: the field
//! names are Spanish (`esValido`, `errores`, `ruta`) and the response of
//! `POST /validar-factura` matches `ResultadoValidacionEstructural` exactly.
//! This module adapts to them; they do not adapt to Rust.
//!
//! # What is an error and what is not
//!
//! A document that fails validation answers `200` with `esValido: false` and the
//! list of findings. `application/problem+json` is reserved for failures of the
//! *request*: a malformed body, a body over the limit, an unknown route. See
//! [`problem`].

pub mod dto;
pub mod problem;

use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::cufe::{SoftwarePin, TechnicalKey};
use crate::validate::validate_xml_with;
use crate::xml::read_document;
use crate::{DEFAULT_CURRENCY, nit};

use dto::{
    ErrorEstructural, RespuestaDigitoVerificacion, RespuestaSalud, ResultadoValidacionEstructural,
    SolicitudValidacion,
};
use problem::Problem;

/// Default maximum request body, in bytes.
///
/// Deliberately generous: real DIAN invoices with many lines run to several
/// megabytes, and the revisor's own fixture set includes a document above 5 MB
/// precisely to exercise this boundary. A limit that rejected those would push
/// the consumers into chunking a document that is meaningless in pieces.
pub const DEFAULT_BODY_LIMIT_BYTES: usize = 16 * 1024 * 1024;

/// Everything a handler needs. Cheap to clone: the key sits behind an [`Arc`].
#[derive(Clone)]
pub struct EstadoServicio {
    key: Option<Arc<TechnicalKey>>,
    pin: Option<Arc<SoftwarePin>>,
    body_limit: usize,
}

impl std::fmt::Debug for EstadoServicio {
    /// Never prints the key, not even redacted-with-length.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EstadoServicio")
            .field("key", &self.key.as_ref().map(|_| "<presente>"))
            .field("pin", &self.pin.as_ref().map(|_| "<presente>"))
            .field("body_limit", &self.body_limit)
            .finish()
    }
}

impl EstadoServicio {
    /// A service that verifies the CUFE against `key`.
    #[must_use]
    pub fn con_clave(key: TechnicalKey) -> EstadoServicio {
        EstadoServicio {
            key: Some(Arc::new(key)),
            pin: None,
            body_limit: DEFAULT_BODY_LIMIT_BYTES,
        }
    }

    /// Adds the software PIN, which is what lets a credit note's CUDE be
    /// recomputed. Separate from the key on purpose: they are different secrets
    /// and a deployment may legitimately hold only one of them.
    #[must_use]
    pub fn con_pin(mut self, pin: SoftwarePin) -> EstadoServicio {
        self.pin = Some(Arc::new(pin));
        self
    }

    /// A service without the DIAN technical key.
    ///
    /// Everything still validates except the CUFE, which is only checked for
    /// shape. [`RespuestaSalud::verifica_cufe`] reports this so that a consumer
    /// can tell a partial deployment from a complete one instead of silently
    /// trusting a CUFE nobody recomputed.
    #[must_use]
    pub fn sin_clave() -> EstadoServicio {
        EstadoServicio {
            key: None,
            pin: None,
            body_limit: DEFAULT_BODY_LIMIT_BYTES,
        }
    }

    /// Overrides [`DEFAULT_BODY_LIMIT_BYTES`].
    #[must_use]
    pub fn con_limite_de_cuerpo(mut self, bytes: usize) -> EstadoServicio {
        self.body_limit = bytes;
        self
    }

    /// `true` when an invoice's CUFE is recomputed rather than shape-checked.
    #[must_use]
    pub fn verifica_cufe(&self) -> bool {
        self.key.is_some()
    }

    /// `true` when a credit note's CUDE is recomputed rather than shape-checked.
    #[must_use]
    pub fn verifica_cude(&self) -> bool {
        self.pin.is_some()
    }
}

/// Builds the router. Taking the state as an argument is what lets the test
/// suite exercise the real routes in-process, with no socket and no runtime.
pub fn enrutador(estado: EstadoServicio) -> Router {
    let limite = estado.body_limit;
    Router::new()
        .route("/salud", get(salud))
        .route("/validar-factura", post(validar_factura))
        .route(
            "/nit/{numero}/digito-verificacion",
            get(digito_verificacion),
        )
        .fallback(ruta_desconocida)
        .layer(DefaultBodyLimit::max(limite))
        .with_state(estado)
}

/// `GET /salud`
async fn salud(State(estado): State<EstadoServicio>) -> Json<RespuestaSalud> {
    Json(RespuestaSalud {
        estado: "ok",
        version: env!("CARGO_PKG_VERSION"),
        verifica_cufe: estado.verifica_cufe(),
        verifica_cude: estado.verifica_cude(),
        documentos: &["Invoice", "CreditNote"],
        moneda: DEFAULT_CURRENCY,
    })
}

/// `POST /validar-factura`
///
/// Accepts an `Invoice` or a `CreditNote`; the route keeps its name because two
/// consumers already call it and renaming it would break them for no gain.
///
/// The body is taken as a `Result` so that a malformed or oversized payload
/// becomes a problem detail instead of axum's default plain-text rejection.
async fn validar_factura(
    State(estado): State<EstadoServicio>,
    cuerpo: Result<Json<SolicitudValidacion>, JsonRejection>,
) -> Response {
    let Json(solicitud) = match cuerpo {
        Ok(cuerpo) => cuerpo,
        Err(rechazo) => return problema_de_rechazo(&rechazo).into_response(),
    };

    if solicitud.xml.trim().is_empty() {
        return Problem::new(
            StatusCode::BAD_REQUEST,
            "xml-vacio",
            "El campo xml viene vacío",
            "El cuerpo trae el campo `xml`, pero está vacío o solo tiene espacios.",
        )
        .into_response();
    }

    let reporte = validate_xml_with(&solicitud.xml, estado.key.as_deref(), estado.pin.as_deref());
    let es_valido = reporte.is_valid();

    let errores: Vec<ErrorEstructural> = reporte
        .errors()
        .iter()
        .map(|error| ErrorEstructural {
            codigo: error.code.to_string(),
            mensaje: error.message.clone(),
            // The port declares `ruta: string | null`. The library always has a
            // path, but an empty one carries no information, so it travels as
            // null rather than as "".
            ruta: if error.path.is_empty() {
                None
            } else {
                Some(error.path.clone())
            },
        })
        .collect();

    // The CUFE is only reported for a document that passed. Handing back the
    // CUFE of a document we just rejected would invite a consumer to store it.
    let cufe = if es_valido {
        read_document(&solicitud.xml)
            .ok()
            .map(|parsed| parsed.declared_cufe)
    } else {
        None
    };

    Json(ResultadoValidacionEstructural {
        es_valido,
        errores,
        cufe,
    })
    .into_response()
}

/// `GET /nit/{numero}/digito-verificacion`
async fn digito_verificacion(Path(numero): Path<String>) -> Response {
    match nit::check_digit(&numero) {
        Ok(digito) => Json(RespuestaDigitoVerificacion {
            numero: numero.clone(),
            digito_verificacion: digito.to_string(),
            nit_completo: format!("{numero}-{digito}"),
        })
        .into_response(),
        Err(error) => Problem::new(
            StatusCode::BAD_REQUEST,
            "nit-invalido",
            "El NIT no es válido",
            error.to_string(),
        )
        .into_response(),
    }
}

/// Anything that is not a declared route.
async fn ruta_desconocida() -> Problem {
    Problem::new(
        StatusCode::NOT_FOUND,
        "ruta-desconocida",
        "Esa ruta no existe",
        "Rutas disponibles: GET /salud, POST /validar-factura, \
         GET /nit/{numero}/digito-verificacion.",
    )
}

/// Turns axum's body rejection into a problem detail, preserving its status.
fn problema_de_rechazo(rechazo: &JsonRejection) -> Problem {
    let status = rechazo.status();
    let (slug, title) = match status {
        StatusCode::PAYLOAD_TOO_LARGE => {
            ("cuerpo-demasiado-grande", "El documento excede el límite")
        }
        StatusCode::UNSUPPORTED_MEDIA_TYPE => {
            ("tipo-de-contenido", "Falta Content-Type: application/json")
        }
        _ => ("cuerpo-invalido", "El cuerpo no es JSON válido"),
    };
    Problem::new(status, slug, title, rechazo.body_text())
}
