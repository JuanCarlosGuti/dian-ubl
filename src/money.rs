//! Exact monetary and rate arithmetic.
//!
//! [`Money`] is a scaled integer: the inner value counts *centavos* (COP minor
//! units, scale 2). No `f32`/`f64` value ever participates in a monetary
//! computation. [`Quantity`] and [`TaxRate`] use `rust_decimal::Decimal`, which is
//! also exact base-10.

use std::fmt;
use std::str::FromStr;

use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, RoundingStrategy, ToPrimitive};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Number of decimal places every monetary amount is stored and rendered with.
pub const MONEY_SCALE: u32 = 2;
/// Maximum number of decimal places accepted for a [`Quantity`].
pub const QUANTITY_SCALE: u32 = 6;
/// Maximum number of decimal places accepted for a [`TaxRate`].
pub const RATE_SCALE: u32 = 3;

/// Errors produced when constructing [`Money`], [`Quantity`] or [`TaxRate`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AmountError {
    /// The input string was empty or only whitespace.
    #[error("empty amount")]
    Empty,
    /// The input string is not a decimal literal.
    #[error("`{0}` is not a valid decimal literal")]
    NotDecimal(String),
    /// More decimal places than the target type allows.
    #[error("`{value}` has {found} decimal places, at most {max} are allowed")]
    TooManyDecimals {
        /// The literal as written.
        value: String,
        /// Decimal places counted.
        found: u32,
        /// Decimal places allowed.
        max: u32,
    },
    /// The value does not fit the target representation.
    #[error("value `{0}` is out of the representable range")]
    OutOfRange(String),
}

/// A decimal literal split into the pieces the constructors need.
struct DecimalLiteral<'a> {
    negative: bool,
    integer_digits: &'a str,
    fraction_digits: &'a str,
}

impl DecimalLiteral<'_> {
    fn scale(&self) -> u32 {
        // A literal is rejected long before it can carry 2^32 decimal places.
        u32::try_from(self.fraction_digits.len()).unwrap_or(u32::MAX)
    }
}

/// Splits `s` into sign, integer digits and fraction digits.
///
/// The accepted grammar is deliberately narrow — `[+-]?\d+(\.\d+)?` — because
/// every amount ends up in the CUFE input string, which admits exactly one
/// textual form. Thousands separators, exponents and dangling dots are refused.
fn split_decimal_literal<'a>(
    trimmed: &'a str,
    original: &str,
) -> Result<DecimalLiteral<'a>, AmountError> {
    let not_decimal = || AmountError::NotDecimal(original.to_owned());

    let (negative, digits) = match trimmed.as_bytes().first() {
        Some(b'-') => (true, &trimmed[1..]),
        Some(b'+') => (false, &trimmed[1..]),
        _ => (false, trimmed),
    };

    let (integer_digits, fraction_digits) = match digits.split_once('.') {
        Some((int_part, fraction)) => (int_part, fraction),
        None => (digits, ""),
    };

    let all_ascii_digits =
        |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !all_ascii_digits(integer_digits) {
        return Err(not_decimal());
    }
    if digits.contains('.') && !all_ascii_digits(fraction_digits) {
        return Err(not_decimal());
    }

    Ok(DecimalLiteral {
        negative,
        integer_digits,
        fraction_digits,
    })
}

/// Parses a literal into a [`Decimal`], enforcing `max_scale` decimal places.
fn parse_decimal(s: &str, max_scale: u32) -> Result<Decimal, AmountError> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(AmountError::Empty);
    }
    let literal = split_decimal_literal(trimmed, s)?;
    if literal.scale() > max_scale {
        return Err(AmountError::TooManyDecimals {
            value: s.to_owned(),
            found: literal.scale(),
            max: max_scale,
        });
    }
    Decimal::from_str_exact(trimmed).map_err(|_| AmountError::OutOfRange(s.to_owned()))
}

/// Rejects a [`Decimal`] whose significant scale exceeds `max_scale`.
fn check_decimal_scale(d: Decimal, max_scale: u32) -> Result<Decimal, AmountError> {
    let normalised = d.normalize();
    if normalised.scale() > max_scale {
        return Err(AmountError::TooManyDecimals {
            value: d.to_string(),
            found: normalised.scale(),
            max: max_scale,
        });
    }
    Ok(d)
}

/// An exact monetary amount in COP, stored as a signed count of centavos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Money(i64);

impl Money {
    /// The additive identity, rendered as `"0.00"`.
    pub const ZERO: Money = Money(0);
    /// Largest representable amount (`92233720368547758.07`).
    pub const MAX: Money = Money(i64::MAX);
    /// Smallest representable amount (`-92233720368547758.08`).
    pub const MIN: Money = Money(i64::MIN);

    /// Builds an amount from a raw centavo count. Always exact, never fails.
    #[must_use]
    pub const fn from_minor_units(minor: i64) -> Money {
        Money(minor)
    }

    /// Returns the raw centavo count.
    #[must_use]
    pub const fn minor_units(self) -> i64 {
        self.0
    }

    /// Parses a decimal literal with at most [`MONEY_SCALE`] decimal places.
    pub fn parse(s: &str) -> Result<Money, AmountError> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(AmountError::Empty);
        }
        let literal = split_decimal_literal(trimmed, s)?;
        if literal.scale() > MONEY_SCALE {
            return Err(AmountError::TooManyDecimals {
                value: s.to_owned(),
                found: literal.scale(),
                max: MONEY_SCALE,
            });
        }

        // The digits are combined as an integer count of centavos, so no
        // intermediate representation can lose precision or round.
        let out_of_range = || AmountError::OutOfRange(s.to_owned());
        let mut minor = literal
            .integer_digits
            .parse::<i128>()
            .map_err(|_| out_of_range())?
            .checked_mul(100)
            .ok_or_else(out_of_range)?;
        let fraction: i128 = match literal.fraction_digits.len() {
            0 => 0,
            1 => {
                literal
                    .fraction_digits
                    .parse::<i128>()
                    .map_err(|_| out_of_range())?
                    * 10
            }
            _ => literal
                .fraction_digits
                .parse::<i128>()
                .map_err(|_| out_of_range())?,
        };
        minor += fraction;
        if literal.negative {
            minor = -minor;
        }
        i64::try_from(minor).map(Money).map_err(|_| out_of_range())
    }

    /// Converts a [`Decimal`], rejecting any value with more than 2 decimals.
    pub fn try_from_decimal(d: Decimal) -> Result<Money, AmountError> {
        let checked = check_decimal_scale(d, MONEY_SCALE)?;
        let minor = checked
            .checked_mul(Decimal::ONE_HUNDRED)
            .and_then(|scaled| scaled.to_i64())
            .ok_or_else(|| AmountError::OutOfRange(d.to_string()))?;
        Ok(Money(minor))
    }

    /// Lossless conversion to [`Decimal`] with scale exactly 2.
    #[must_use]
    pub fn to_decimal(self) -> Decimal {
        Decimal::new(self.0, MONEY_SCALE)
    }

    /// Overflow-checked addition.
    #[must_use]
    pub const fn checked_add(self, other: Money) -> Option<Money> {
        match self.0.checked_add(other.0) {
            Some(sum) => Some(Money(sum)),
            None => None,
        }
    }

    /// Overflow-checked subtraction.
    #[must_use]
    pub const fn checked_sub(self, other: Money) -> Option<Money> {
        match self.0.checked_sub(other.0) {
            Some(difference) => Some(Money(difference)),
            None => None,
        }
    }

    /// Negation; `-Money::ZERO == Money::ZERO`.
    #[must_use]
    pub const fn checked_neg(self) -> Option<Money> {
        match self.0.checked_neg() {
            Some(negated) => Some(Money(negated)),
            None => None,
        }
    }

    /// Multiplies by a quantity and rounds the product half-up to centavos.
    #[must_use]
    pub fn checked_mul_quantity(self, q: Quantity) -> Option<Money> {
        let product = Decimal::from(self.0).checked_mul(q.to_decimal())?;
        round_half_up_to_minor_units(product).map(Money)
    }

    /// Applies a percentage rate and rounds the product half-up to centavos.
    #[must_use]
    pub fn checked_mul_rate(self, r: TaxRate) -> Option<Money> {
        let product = Decimal::from(self.0)
            .checked_mul(r.percent())?
            .checked_div(Decimal::ONE_HUNDRED)?;
        round_half_up_to_minor_units(product).map(Money)
    }

    /// Overflow-checked sum of an iterator. Empty iterator yields [`Money::ZERO`].
    pub fn try_sum<I: IntoIterator<Item = Money>>(items: I) -> Option<Money> {
        items
            .into_iter()
            .try_fold(Money::ZERO, |acc, item| acc.checked_add(item))
    }

    /// Absolute value; `None` on [`Money::MIN`].
    #[must_use]
    pub const fn checked_abs(self) -> Option<Money> {
        match self.0.checked_abs() {
            Some(absolute) => Some(Money(absolute)),
            None => None,
        }
    }

    /// `true` when the amount is exactly `0.00`.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// `true` when the amount is strictly below zero.
    #[must_use]
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    /// `true` when the amount is strictly above zero.
    #[must_use]
    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }
}

/// Rounds a centavo-denominated [`Decimal`] half-up, away from zero.
///
/// This is one of the two rounding points of the whole crate (see
/// `DECISIONES.md`, decision 2); `None` means the result left the `i64` range.
fn round_half_up_to_minor_units(minor_units: Decimal) -> Option<i64> {
    minor_units
        .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
        .to_i64()
}

impl fmt::Display for Money {
    /// Renders exactly two decimal places, `.` separator, no digit grouping.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // i128 so that `Money::MIN` can be negated before splitting it up.
        let minor = i128::from(self.0);
        let sign = if minor < 0 { "-" } else { "" };
        let magnitude = minor.unsigned_abs();
        write!(f, "{sign}{}.{:02}", magnitude / 100, magnitude % 100)
    }
}

impl FromStr for Money {
    type Err = AmountError;
    fn from_str(s: &str) -> Result<Money, AmountError> {
        Money::parse(s)
    }
}

impl std::ops::Add for Money {
    type Output = Money;
    /// Panics on overflow. Use [`Money::checked_add`] to handle it.
    fn add(self, rhs: Money) -> Money {
        self.checked_add(rhs)
            .expect("monetary addition overflowed; use Money::checked_add to handle it")
    }
}

impl std::ops::Sub for Money {
    type Output = Money;
    /// Panics on overflow. Use [`Money::checked_sub`] to handle it.
    fn sub(self, rhs: Money) -> Money {
        self.checked_sub(rhs)
            .expect("monetary subtraction overflowed; use Money::checked_sub to handle it")
    }
}

impl Serialize for Money {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Money, D::Error> {
        d.deserialize_any(AmountVisitor {
            what: "a monetary amount",
            from_str: Money::parse,
            from_decimal: Money::try_from_decimal,
        })
    }
}

/// Deserialises an amount from either a JSON string or a JSON number.
///
/// Numbers are accepted because hand-written JSON has them, but they take the
/// same exactness checks as strings: a number with too many decimals is an
/// error, never a silent truncation.
struct AmountVisitor<T> {
    what: &'static str,
    from_str: fn(&str) -> Result<T, AmountError>,
    from_decimal: fn(Decimal) -> Result<T, AmountError>,
}

impl<T> AmountVisitor<T> {
    fn convert<E: serde::de::Error>(&self, d: Decimal) -> Result<T, E> {
        (self.from_decimal)(d).map_err(E::custom)
    }
}

impl<'de, T> serde::de::Visitor<'de> for AmountVisitor<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} as a decimal string or number", self.what)
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<T, E> {
        (self.from_str)(v).map_err(E::custom)
    }

    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<T, E> {
        self.convert(Decimal::from(v))
    }

    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<T, E> {
        self.convert(Decimal::from(v))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<T, E> {
        // The float never reaches the value: it is converted to an exact decimal
        // first, and the scale check below decides whether it is acceptable.
        let exact = Decimal::from_f64(v)
            .ok_or_else(|| E::custom(format!("`{v}` is not a representable decimal")))?;
        self.convert(exact)
    }
}

/// An invoiced quantity: an exact decimal with at most [`QUANTITY_SCALE`] decimals.
///
/// The type is a *format* guard only. Zero and negative values parse fine; the
/// rule "a quantity must be strictly positive" belongs to
/// [`crate::validate`] so that it can be reported alongside every other problem
/// instead of aborting the parse. See `DECISIONES.md`, decision 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quantity(Decimal);

impl Quantity {
    /// The quantity `1`.
    pub fn one() -> Quantity {
        Quantity(Decimal::ONE)
    }

    /// Parses a decimal literal with at most [`QUANTITY_SCALE`] decimals.
    pub fn parse(s: &str) -> Result<Quantity, AmountError> {
        parse_decimal(s, QUANTITY_SCALE).map(Quantity)
    }

    /// Validates a [`Decimal`] as a quantity, checking only its scale.
    pub fn try_from_decimal(d: Decimal) -> Result<Quantity, AmountError> {
        check_decimal_scale(d, QUANTITY_SCALE).map(Quantity)
    }

    /// The underlying exact decimal value.
    #[must_use]
    pub fn to_decimal(self) -> Decimal {
        self.0
    }

    /// `true` when the quantity is strictly above zero.
    ///
    /// A *question*, not a guarantee: the type still accepts zero and negative
    /// values, and `E-LINE-002` is the rule that refuses them.
    #[must_use]
    pub fn is_positive(self) -> bool {
        self.0 > Decimal::ZERO
    }
}

impl fmt::Display for Quantity {
    /// Renders the normalised value: trailing zeros removed, at least one digit.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.normalize())
    }
}

impl FromStr for Quantity {
    type Err = AmountError;
    fn from_str(s: &str) -> Result<Quantity, AmountError> {
        Quantity::parse(s)
    }
}

impl Serialize for Quantity {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Quantity {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Quantity, D::Error> {
        d.deserialize_any(AmountVisitor {
            what: "a quantity",
            from_str: Quantity::parse,
            from_decimal: Quantity::try_from_decimal,
        })
    }
}

/// A tax percentage with at most [`RATE_SCALE`] decimals.
///
/// Like [`Quantity`], this is a format guard only: `-3` and `250` parse. The
/// admissible-rate rule lives in [`crate::validate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaxRate(Decimal);

impl TaxRate {
    /// `0 %` — used for IVA-exempt (`exento`) items.
    pub fn zero() -> TaxRate {
        TaxRate(Decimal::ZERO)
    }

    /// Parses a percentage literal with at most [`RATE_SCALE`] decimals.
    pub fn parse(s: &str) -> Result<TaxRate, AmountError> {
        parse_decimal(s, RATE_SCALE).map(TaxRate)
    }

    /// Validates a [`Decimal`] as a rate, checking only its scale.
    pub fn try_from_decimal(d: Decimal) -> Result<TaxRate, AmountError> {
        check_decimal_scale(d, RATE_SCALE).map(TaxRate)
    }

    /// The percentage value, e.g. `19` for 19 %.
    #[must_use]
    pub fn percent(self) -> Decimal {
        self.0
    }

    /// `true` when the rate is one of the IVA rates DIAN currently accepts.
    #[must_use]
    pub fn is_supported_iva_rate(self) -> bool {
        // The catalogue lives next to the rule that reports a violation
        // (`E-LINE-007`), so there is a single source of truth for it.
        crate::validate::SUPPORTED_IVA_RATES
            .iter()
            .filter_map(|literal| TaxRate::parse(literal).ok())
            .any(|supported| supported == self)
    }
}

impl fmt::Display for TaxRate {
    /// Renders with exactly two decimal places, e.g. `"19.00"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}", self.0)
    }
}

impl FromStr for TaxRate {
    type Err = AmountError;
    fn from_str(s: &str) -> Result<TaxRate, AmountError> {
        TaxRate::parse(s)
    }
}

impl Serialize for TaxRate {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TaxRate {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<TaxRate, D::Error> {
        d.deserialize_any(AmountVisitor {
            what: "a tax rate",
            from_str: TaxRate::parse,
            from_decimal: TaxRate::try_from_decimal,
        })
    }
}
