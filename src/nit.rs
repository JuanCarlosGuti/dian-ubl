//! NIT parsing and DIAN check-digit (`digito de verificacion`) arithmetic.
//!
//! The algorithm is public: multiply each digit, right to left, by the weight at
//! the same position of [`WEIGHTS`], sum the products, take the remainder modulo
//! 11, and map it with `r < 2 => r`, otherwise `11 - r`.

use std::fmt;
use thiserror::Error;

/// Prime weights applied right-to-left. Their count bounds the NIT length.
pub const WEIGHTS: [u32; 15] = [3, 7, 13, 17, 19, 23, 29, 37, 41, 43, 47, 53, 59, 67, 71];

/// Maximum number of digits accepted in the base part of a NIT.
pub const MAX_NIT_DIGITS: usize = WEIGHTS.len();

/// Characters accepted as decoration inside a NIT and stripped before parsing.
const SEPARATORS: [char; 4] = ['.', ' ', '\u{00A0}', '\t'];

/// Why a NIT could not be parsed or verified.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NitError {
    /// No digits remained after stripping separators.
    #[error("NIT is empty")]
    Empty,
    /// A character that is neither a digit nor an accepted separator.
    #[error("invalid character `{character}` at byte offset {offset}")]
    InvalidCharacter {
        /// The offending character.
        character: char,
        /// Byte offset within the original input.
        offset: usize,
    },
    /// More base digits than [`WEIGHTS`] can weigh.
    #[error("NIT has {found} digits, at most {max} are allowed")]
    TooLong {
        /// Number of base digits found.
        found: usize,
        /// The limit, [`MAX_NIT_DIGITS`].
        max: usize,
    },
    /// The supplied check digit disagrees with the computed one.
    #[error("check digit mismatch: expected {expected}, found {found}")]
    CheckDigitMismatch {
        /// The digit the algorithm produced.
        expected: u8,
        /// The digit present in the input.
        found: u8,
    },
    /// The text after the `-` was not a single decimal digit.
    #[error("check digit must be a single digit 0-9, found `{0}`")]
    MalformedCheckDigit(String),
}

/// A Colombian NIT together with its verified check digit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Nit {
    base: String,
    check_digit: u8,
}

impl Nit {
    /// Parses a NIT with or without an explicit check digit.
    ///
    /// Accepted shapes: `900373115`, `900373115-3`, `900.373.115-3`,
    /// `900 373 115 - 3`. Dots, spaces and non-breaking spaces are stripped. When
    /// a check digit is present it must match the computed one.
    pub fn parse(s: &str) -> Result<Nit, NitError> {
        let (base_part, declared) = match s.split_once('-') {
            Some((base_part, after)) => {
                let trimmed = after.trim();
                let declared = match trimmed.as_bytes() {
                    [single] if single.is_ascii_digit() => single - b'0',
                    _ => return Err(NitError::MalformedCheckDigit(trimmed.to_owned())),
                };
                (base_part, Some(declared))
            }
            None => (s, None),
        };

        let base = strip_separators(base_part)?;
        let computed = check_digit(&base)?;
        match declared {
            Some(found) if found != computed => Err(NitError::CheckDigitMismatch {
                expected: computed,
                found,
            }),
            _ => Ok(Nit {
                base,
                check_digit: computed,
            }),
        }
    }

    /// Builds a NIT from its base digits, computing the check digit.
    pub fn from_base(base: &str) -> Result<Nit, NitError> {
        let check_digit = check_digit(base)?;
        Ok(Nit {
            base: base.to_owned(),
            check_digit,
        })
    }

    /// Builds a NIT from base digits plus an expected check digit.
    pub fn from_parts(base: &str, check_digit: u8) -> Result<Nit, NitError> {
        verify(base, check_digit)?;
        Ok(Nit {
            base: base.to_owned(),
            check_digit,
        })
    }

    /// The digits without separators and without the check digit.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The verified check digit, `0..=9`.
    #[must_use]
    pub const fn check_digit(&self) -> u8 {
        self.check_digit
    }

    /// Canonical rendering `base-dv`, e.g. `900373115-3`.
    #[must_use]
    pub fn formatted(&self) -> String {
        format!("{}-{}", self.base, self.check_digit)
    }
}

impl fmt::Display for Nit {
    /// Same as [`Nit::formatted`].
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.base, self.check_digit)
    }
}

/// Removes the accepted decoration, reporting offsets into the original input.
fn strip_separators(s: &str) -> Result<String, NitError> {
    let mut digits = String::with_capacity(s.len());
    for (offset, character) in s.char_indices() {
        if character.is_ascii_digit() {
            digits.push(character);
        } else if !SEPARATORS.contains(&character) {
            return Err(NitError::InvalidCharacter { character, offset });
        }
    }
    Ok(digits)
}

/// Computes the DIAN check digit for a string of base digits.
pub fn check_digit(base: &str) -> Result<u8, NitError> {
    if base.is_empty() {
        return Err(NitError::Empty);
    }
    if let Some((offset, character)) = base.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        return Err(NitError::InvalidCharacter { character, offset });
    }
    if base.len() > MAX_NIT_DIGITS {
        return Err(NitError::TooLong {
            found: base.len(),
            max: MAX_NIT_DIGITS,
        });
    }

    // Right to left, so that leading zeros are inert: the weights are aligned on
    // the last digit, not on the first one.
    let weighted_sum: u32 = base
        .bytes()
        .rev()
        .zip(WEIGHTS)
        .map(|(digit, weight)| u32::from(digit - b'0') * weight)
        .sum();
    let remainder = weighted_sum % 11;
    let dv = if remainder < 2 {
        remainder
    } else {
        11 - remainder
    };
    Ok(u8::try_from(dv).expect("a remainder modulo 11 always maps into 0..=9"))
}

/// Returns `Ok(())` when `check_digit` matches `base`, otherwise the mismatch.
pub fn verify(base: &str, check_digit: u8) -> Result<(), NitError> {
    let expected = self::check_digit(base)?;
    if expected == check_digit {
        Ok(())
    } else {
        Err(NitError::CheckDigitMismatch {
            expected,
            found: check_digit,
        })
    }
}
