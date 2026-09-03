//! RFC 9457 `application/problem+json` responses.
//!
//! Only *request-level* failures are problems: a malformed body, a body that is
//! too large, an unknown route. A document that fails validation is **not** a
//! problem — it is a successful validation whose answer happens to be "no", and
//! it comes back as `200` with `esValido: false`. Conflating the two would force
//! every consumer to treat a normal outcome as an error path.

use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

/// The media type mandated by RFC 9457.
pub const PROBLEM_JSON: &str = "application/problem+json";

/// A problem detail. Field names are the RFC's, not translated.
#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    /// URI reference identifying the problem type.
    #[serde(rename = "type")]
    pub tipo: String,
    /// Short, human-readable summary. Stable for a given `type`.
    pub title: String,
    /// The HTTP status code, repeated in the body as the RFC allows.
    pub status: u16,
    /// Human-readable explanation specific to this occurrence.
    pub detail: String,
}

impl Problem {
    /// Builds a problem whose `type` is `about:blank`-relative to this service.
    #[must_use]
    pub fn new(status: StatusCode, slug: &str, title: &str, detail: impl Into<String>) -> Problem {
        Problem {
            tipo: format!("https://dian-ubl.crearcode.co/problemas/{slug}"),
            title: title.to_owned(),
            status: status.as_u16(),
            detail: detail.into(),
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, [(header::CONTENT_TYPE, PROBLEM_JSON)], Json(self)).into_response()
    }
}
