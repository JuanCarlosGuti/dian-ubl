use std::fmt;

use super::ValidationCode;

/// A single rule failure, anchored to a field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ValidationError {
    /// Location in UBL element terms, e.g. `/Invoice/InvoiceLine[2]/InvoicedQuantity`.
    /// Indices are 1-based. The same path is used whether the source was JSON or XML.
    pub path: String,
    /// Which rule failed.
    pub code: ValidationCode,
    /// Human-readable explanation, in English, with the offending value inlined.
    pub message: String,
}

impl fmt::Display for ValidationError {
    /// `"{path}: [{code}] {message}"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: [{}] {}", self.path, self.code, self.message)
    }
}

/// The complete set of failures found in one pass.
///
/// Errors are stored sorted by `(path, code)` so that output is deterministic
/// and golden-comparable regardless of the order the rules ran in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationReport {
    errors: Vec<ValidationError>,
}

impl ValidationReport {
    /// An empty report, i.e. "valid so far".
    #[must_use]
    pub fn new() -> ValidationReport {
        ValidationReport { errors: Vec::new() }
    }

    /// Adds an error. Sorting is re-established lazily; [`ValidationReport::errors`]
    /// always observes the sorted order.
    pub fn push(&mut self, error: ValidationError) {
        // Inserting in place keeps the invariant "errors are always sorted"
        // without a separate `sort()` call that a new rule could forget.
        let at = self.errors.partition_point(|existing| existing < &error);
        self.errors.insert(at, error);
    }

    /// Merges another report into this one.
    pub fn extend(&mut self, other: ValidationReport) {
        for error in other.errors {
            self.push(error);
        }
    }

    /// Sorted by `(path, code)`.
    #[must_use]
    pub fn errors(&self) -> &[ValidationError] {
        &self.errors
    }

    /// `true` when no rule failed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    /// Number of errors collected.
    #[must_use]
    pub fn len(&self) -> usize {
        self.errors.len()
    }

    /// `true` when `is_empty()`; reads better at call sites.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// Codes in report order, convenient for assertions.
    #[must_use]
    pub fn codes(&self) -> Vec<ValidationCode> {
        self.errors.iter().map(|e| e.code).collect()
    }

    /// Consumes the report and yields the sorted errors.
    #[must_use]
    pub fn into_errors(self) -> Vec<ValidationError> {
        self.errors
    }

    /// Renders the machine-readable JSON form used by `dian-ubl validate --format json`.
    ///
    /// Written by hand rather than derived: the key order (`code`, `path`,
    /// `message`) and the single-line layout are part of the CLI contract, and
    /// neither survives a `#[derive(Serialize)]` refactor unnoticed.
    #[must_use]
    pub fn to_json(&self) -> String {
        let errors: Vec<String> = self
            .errors
            .iter()
            .map(|e| {
                format!(
                    r#"{{"code":{},"path":{},"message":{}}}"#,
                    json_string(e.code.as_str()),
                    json_string(&e.path),
                    json_string(&e.message),
                )
            })
            .collect();
        format!(
            r#"{{"valid":{},"error_count":{},"errors":[{}]}}"#,
            self.is_valid(),
            self.errors.len(),
            errors.join(",")
        )
    }
}

/// Escapes `s` as a JSON string literal, quotes included.
fn json_string(s: &str) -> String {
    serde_json::Value::String(s.to_owned()).to_string()
}

impl fmt::Display for ValidationReport {
    /// One error per line, no trailing newline. Empty report renders as `""`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, error) in self.errors.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationReport {}

impl FromIterator<ValidationError> for ValidationReport {
    fn from_iter<I: IntoIterator<Item = ValidationError>>(iter: I) -> ValidationReport {
        let mut report = ValidationReport::new();
        for error in iter {
            report.push(error);
        }
        report
    }
}
