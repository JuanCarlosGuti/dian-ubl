//! Directed tests for the scaled-integer money type and its two companions.
//!
//! The rounding cases are the reason this file exists: half-up *away from zero*
//! and half-even disagree on exactly one input class (`x.xx5`), and the CUFE is
//! a hash over the formatted result, so the difference is not cosmetic.

mod common;

use std::str::FromStr;

use dian_ubl::money::{
    AmountError, MONEY_SCALE, Money, QUANTITY_SCALE, Quantity, RATE_SCALE, TaxRate,
};
use rust_decimal::Decimal;

use common::{is_money_display_shape, money, qty, rate};

// ---------------------------------------------------------------------------
// Scale constants
// ---------------------------------------------------------------------------

#[test]
fn scale_constants_match_the_contract() {
    assert_eq!(MONEY_SCALE, 2, "COP is a two-decimal currency");
    assert_eq!(QUANTITY_SCALE, 6, "quantities accept up to six decimals");
    assert_eq!(RATE_SCALE, 3, "rates accept up to three decimals");
}

// ---------------------------------------------------------------------------
// Money::parse
// ---------------------------------------------------------------------------

#[test]
fn parse_accepts_zero_one_and_two_decimals() {
    let cases = [
        ("12", 1_200_i64),
        ("12.3", 1_230),
        ("12.30", 1_230),
        ("0", 0),
        ("0.00", 0),
        ("-0.05", -5),
        ("+12.00", 1_200),
        ("-12", -1_200),
        ("1000.00", 100_000),
        ("92233720368547758.07", i64::MAX),
        ("-92233720368547758.08", i64::MIN),
    ];
    for (literal, expected_minor) in cases {
        let parsed = Money::parse(literal)
            .unwrap_or_else(|e| panic!("`{literal}` must parse as Money, got error: {e}"));
        assert_eq!(
            parsed.minor_units(),
            expected_minor,
            "`{literal}` must parse to {expected_minor} centavos"
        );
    }
}

#[test]
fn parse_rejects_more_than_two_decimals_with_the_exact_error() {
    let err = Money::parse("12.345").expect_err("`12.345` has three decimals and must be rejected");
    assert_eq!(
        err,
        AmountError::TooManyDecimals {
            value: "12.345".to_owned(),
            found: 3,
            max: 2,
        },
        "the error must carry the literal, the count found and the limit"
    );
}

#[test]
fn parse_rejects_empty_and_blank_input() {
    for literal in ["", "   ", "\t", "\n"] {
        assert_eq!(
            Money::parse(literal),
            Err(AmountError::Empty),
            "`{literal:?}` carries no digits and must be AmountError::Empty"
        );
    }
}

#[test]
fn parse_rejects_anything_that_is_not_a_plain_decimal_literal() {
    // Thousands separators, exponents, currency symbols and dangling dots are
    // all rejected: the CUFE depends on a single canonical textual form.
    for literal in [
        // NOTE: leading/trailing whitespace is deliberately NOT in this list. The
        // contract says "empty or whitespace only -> Empty", which implies the
        // input is trimmed before the emptiness check, so ` 12.30` is left as an
        // implementation choice rather than pinned down here.
        "1e3",
        "12,30",
        "$12",
        "12.",
        ".5",
        "--1",
        "1 000",
        "12.3.4",
        "abc",
        "1_000",
        "0x10",
        "+",
        "-",
        "1\u{FF12}",
    ] {
        match Money::parse(literal) {
            Err(AmountError::NotDecimal(v)) => assert_eq!(
                v, literal,
                "NotDecimal must echo the offending literal verbatim"
            ),
            other => panic!("`{literal}` must be AmountError::NotDecimal, got {other:?}"),
        }
    }
}

#[test]
fn parse_reports_out_of_range_instead_of_wrapping() {
    for literal in [
        "92233720368547758.08",
        "-92233720368547758.09",
        "999999999999999999999.99",
    ] {
        match Money::parse(literal) {
            Err(AmountError::OutOfRange(v)) => assert_eq!(v, literal),
            other => panic!(
                "`{literal}` exceeds the i64 centavo range, expected OutOfRange, got {other:?}"
            ),
        }
    }
}

#[test]
fn from_str_is_the_same_thing_as_parse() {
    assert_eq!(
        Money::from_str("1234.56"),
        Money::parse("1234.56"),
        "FromStr must delegate to Money::parse, including its errors"
    );
    assert_eq!(
        Money::from_str("1234.567"),
        Money::parse("1234.567"),
        "FromStr must surface the same TooManyDecimals error"
    );
}

// ---------------------------------------------------------------------------
// Display
// ---------------------------------------------------------------------------

#[test]
fn display_always_renders_two_decimals() {
    let cases = [
        (0_i64, "0.00"),
        (5, "0.05"),
        (-5, "-0.05"),
        (100, "1.00"),
        (-100, "-1.00"),
        (1_000_000, "10000.00"),
        (i64::MAX, "92233720368547758.07"),
        (i64::MIN, "-92233720368547758.08"),
    ];
    for (minor, expected) in cases {
        let rendered = Money::from_minor_units(minor).to_string();
        assert_eq!(
            rendered, expected,
            "{minor} centavos must render as `{expected}`"
        );
        assert!(
            is_money_display_shape(&rendered),
            "`{rendered}` must match -?\\d+\\.\\d{{2}}"
        );
    }
}

#[test]
fn display_never_uses_grouping_scientific_notation_or_a_comma() {
    for minor in [
        0_i64,
        -1,
        1,
        123_456_789_012,
        -987_654_321,
        i64::MAX,
        i64::MIN,
    ] {
        let s = Money::from_minor_units(minor).to_string();
        for forbidden in ['e', 'E', ',', ' ', '\''] {
            assert!(
                !s.contains(forbidden),
                "Money::Display of {minor} produced `{s}`, which contains the forbidden char {forbidden:?}"
            );
        }
    }
}

#[test]
fn zero_renders_as_two_decimals_and_never_as_negative_zero() {
    assert_eq!(Money::ZERO.to_string(), "0.00");
    assert_eq!(
        Money::default(),
        Money::ZERO,
        "Default must be the additive identity"
    );
    assert_eq!(
        Money::from_minor_units(0).to_string(),
        "0.00",
        "zero must never render as `-0.00`"
    );
}

// ---------------------------------------------------------------------------
// Constants and raw conversions
// ---------------------------------------------------------------------------

#[test]
fn constants_sit_at_the_edges_of_the_i64_range() {
    assert_eq!(Money::ZERO.minor_units(), 0);
    assert_eq!(Money::MAX.minor_units(), i64::MAX);
    assert_eq!(Money::MIN.minor_units(), i64::MIN);
    assert_eq!(Money::MAX.to_string(), "92233720368547758.07");
    assert_eq!(Money::MIN.to_string(), "-92233720368547758.08");
}

#[test]
fn minor_units_round_trips_through_from_minor_units() {
    for n in [0_i64, 1, -1, 99, -99, 100, i64::MAX, i64::MIN] {
        assert_eq!(
            Money::from_minor_units(n).minor_units(),
            n,
            "from_minor_units/minor_units must be an exact round trip for {n}"
        );
    }
}

#[test]
fn to_decimal_always_has_scale_two() {
    for n in [0_i64, 1, -1, 100, -12_345, 999_999_999] {
        let d = Money::from_minor_units(n).to_decimal();
        assert_eq!(
            d.scale(),
            2,
            "Money::to_decimal({n}) produced `{d}` with scale {}, expected 2",
            d.scale()
        );
    }
}

#[test]
fn try_from_decimal_accepts_two_decimals_and_rejects_three() {
    let ok = Money::try_from_decimal(Decimal::new(1_234, 2))
        .expect("12.34 has two decimals and must be accepted");
    assert_eq!(ok.minor_units(), 1_234);

    let err = Money::try_from_decimal(Decimal::new(12_345, 3))
        .expect_err("12.345 has three decimals and must be rejected");
    assert!(
        matches!(
            err,
            AmountError::TooManyDecimals {
                found: 3,
                max: 2,
                ..
            }
        ),
        "expected TooManyDecimals{{found:3,max:2}}, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Checked arithmetic
// ---------------------------------------------------------------------------

#[test]
fn checked_add_and_sub_are_exact_in_range() {
    let a = money("10.05");
    let b = money("0.95");
    assert_eq!(
        a.checked_add(b),
        Some(money("11.00")),
        "10.05 + 0.95 must be exactly 11.00"
    );
    assert_eq!(
        a.checked_sub(b),
        Some(money("9.10")),
        "10.05 - 0.95 must be exactly 9.10"
    );
}

#[test]
fn checked_add_returns_none_on_overflow_and_add_operator_panics() {
    // Both halves matter: the checked API must report, the operator must abort.
    assert_eq!(
        Money::from_minor_units(1) + Money::from_minor_units(2),
        Money::from_minor_units(3),
        "the Add operator must work for the overwhelmingly common in-range case"
    );
    assert_eq!(
        Money::MAX.checked_add(Money::from_minor_units(1)),
        None,
        "MAX + 0.01 must be reported as None, not wrapped"
    );

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let overflowed = std::panic::catch_unwind(|| Money::MAX + Money::from_minor_units(1));
    std::panic::set_hook(previous);
    assert!(
        overflowed.is_err(),
        "the `+` operator must panic on overflow instead of wrapping"
    );
}

#[test]
fn checked_sub_returns_none_on_underflow_and_sub_operator_panics() {
    assert_eq!(
        Money::from_minor_units(3) - Money::from_minor_units(2),
        Money::from_minor_units(1),
        "the Sub operator must work for the in-range case"
    );
    assert_eq!(
        Money::MIN.checked_sub(Money::from_minor_units(1)),
        None,
        "MIN - 0.01 must be reported as None"
    );

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let underflowed = std::panic::catch_unwind(|| Money::MIN - Money::from_minor_units(1));
    std::panic::set_hook(previous);
    assert!(
        underflowed.is_err(),
        "the `-` operator must panic on underflow instead of wrapping"
    );
}

#[test]
fn checked_neg_and_abs_only_fail_at_min() {
    assert_eq!(Money::ZERO.checked_neg(), Some(Money::ZERO));
    assert_eq!(money("1.23").checked_neg(), Some(money("-1.23")));
    assert_eq!(money("-1.23").checked_abs(), Some(money("1.23")));
    assert_eq!(money("1.23").checked_abs(), Some(money("1.23")));
    assert_eq!(
        Money::MIN.checked_neg(),
        None,
        "-MIN is not representable in i64 and must be None"
    );
    assert_eq!(
        Money::MIN.checked_abs(),
        None,
        "|MIN| is not representable in i64 and must be None"
    );
    assert_eq!(
        Money::MAX.checked_abs(),
        Some(Money::MAX),
        "MAX is its own absolute value"
    );
}

#[test]
fn try_sum_folds_and_reports_overflow() {
    assert_eq!(
        Money::try_sum(Vec::new()),
        Some(Money::ZERO),
        "the empty sum is 0.00, not None"
    );
    assert_eq!(
        Money::try_sum([money("1.00"), money("2.50"), money("-0.50")]),
        Some(money("3.00")),
        "try_sum must add exactly, including negative terms"
    );
    assert_eq!(
        Money::try_sum([Money::MAX, Money::from_minor_units(1)]),
        None,
        "an overflowing sum must be None rather than a wrapped total"
    );
}

#[test]
fn sign_predicates_are_strict() {
    assert!(Money::ZERO.is_zero());
    assert!(!Money::ZERO.is_negative(), "zero is not negative");
    assert!(!Money::ZERO.is_positive(), "zero is not positive");
    assert!(money("-0.01").is_negative());
    assert!(money("0.01").is_positive());
    assert!(!money("0.01").is_zero());
}

#[test]
fn ordering_follows_the_numeric_value() {
    assert!(money("-1.00") < Money::ZERO);
    assert!(Money::ZERO < money("0.01"));
    assert!(Money::MIN < Money::MAX);
    let mut v = vec![money("2.00"), money("-3.00"), money("0.00"), money("1.50")];
    v.sort();
    assert_eq!(
        v,
        vec![money("-3.00"), money("0.00"), money("1.50"), money("2.00")],
        "sorting Money must order by numeric value"
    );
}

// ---------------------------------------------------------------------------
// Rounding: half-up away from zero
// ---------------------------------------------------------------------------

#[test]
fn multiplying_by_a_quantity_rounds_half_up_away_from_zero() {
    // 1.5 x 3.33 = 4.995 -> 5.00. Half-even would also give 5.00 here, so the
    // discriminating cases live in the next test.
    assert_eq!(
        money("3.33").checked_mul_quantity(qty("1.5")),
        Some(money("5.00")),
        "1.5 x 3.33 = 4.995 must round up to 5.00"
    );
    // The value frozen in tests/fixtures/mixed_rates.json.
    assert_eq!(
        money("12345.67").checked_mul_quantity(qty("3.5")),
        Some(money("43209.85")),
        "3.5 x 12345.67 = 43209.845 must round up to 43209.85"
    );
    assert_eq!(
        money("1000.00").checked_mul_quantity(qty("10")),
        Some(money("10000.00")),
        "an exact product must not drift"
    );
    assert_eq!(
        money("100.00").checked_mul_quantity(qty("0")),
        Some(Money::ZERO),
        "a zero quantity yields exactly 0.00"
    );
    assert_eq!(
        money("100.00").checked_mul_quantity(qty("-2")),
        Some(money("-200.00")),
        "negative quantities are a format-level possibility and must compute"
    );
}

#[test]
fn half_up_and_half_even_are_distinguished() {
    // 0.005 -> 0.01 under half-up-away-from-zero, but 0.00 under half-even
    // (banker's rounding, "round half to even"). This is THE test that pins the
    // convention down, and it is the one DIAN's validator agrees with.
    assert_eq!(
        money("0.10").checked_mul_rate(rate("5")),
        Some(money("0.01")),
        "5 % of 0.10 = 0.005 must round to 0.01 (half-even would give 0.00)"
    );
    assert_eq!(
        money("-0.10").checked_mul_rate(rate("5")),
        Some(money("-0.01")),
        "5 % of -0.10 = -0.005 must round to -0.01, i.e. away from zero"
    );
    assert_eq!(
        money("0.08").checked_mul_rate(rate("5")),
        Some(Money::ZERO),
        "5 % of 0.08 = 0.004 is below the midpoint and must round to 0.00"
    );
    assert_eq!(
        money("100.05").checked_mul_rate(rate("19")),
        Some(money("19.01")),
        "19 % of 100.05 = 19.0095 must round to 19.01"
    );
}

#[test]
fn a_zero_rate_yields_exactly_zero() {
    for base in ["0.00", "0.01", "123456.78", "-99.99"] {
        let taxed = money(base)
            .checked_mul_rate(rate("0"))
            .unwrap_or_else(|| panic!("0 % of {base} must not overflow"));
        assert_eq!(
            taxed,
            Money::ZERO,
            "0 % of {base} must be exactly 0.00, got {taxed}"
        );
        assert_eq!(taxed.to_string(), "0.00", "and it must render as `0.00`");
    }
}

#[test]
fn multiplication_reports_overflow_instead_of_wrapping() {
    assert_eq!(
        Money::MAX.checked_mul_quantity(qty("2")),
        None,
        "MAX x 2 leaves the representable range and must be None"
    );
    assert_eq!(
        Money::MAX.checked_mul_rate(rate("200")),
        None,
        "200 % of MAX leaves the representable range and must be None"
    );
}

// ---------------------------------------------------------------------------
// Serde: amounts travel as JSON strings
// ---------------------------------------------------------------------------

#[test]
fn money_serialises_as_a_json_string_not_a_number() {
    // A textual comparison on purpose: going through serde_json::Value would
    // erase exactly the distinction under test.
    assert_eq!(
        serde_json::to_string(&money("1000.00")).expect("Money must serialise"),
        "\"1000.00\"",
        "Money must serialise as a quoted string with two decimals"
    );
    assert_eq!(
        serde_json::to_string(&Money::ZERO).expect("Money must serialise"),
        "\"0.00\""
    );
    assert_eq!(
        serde_json::to_string(&money("-0.05")).expect("Money must serialise"),
        "\"-0.05\""
    );
}

#[test]
fn money_deserialises_from_string_and_from_number_identically() {
    let from_string: Money = serde_json::from_str("\"1000.00\"").expect("string form must parse");
    let from_number: Money = serde_json::from_str("1000.00").expect("number form must parse");
    let from_integer: Money = serde_json::from_str("1000").expect("integer form must parse");
    assert_eq!(from_string, money("1000.00"));
    assert_eq!(
        from_string, from_number,
        "`\"1000.00\"` and `1000.00` must deserialise to the same amount"
    );
    assert_eq!(
        from_string, from_integer,
        "`\"1000.00\"` and `1000` must deserialise to the same amount"
    );
}

#[test]
fn money_deserialisation_rejects_extra_decimals_instead_of_truncating() {
    let err = serde_json::from_str::<Money>("1000.001")
        .expect_err("1000.001 has three decimals and must be refused, not truncated to 1000.00");
    let text = err.to_string();
    assert!(
        text.contains("decimal"),
        "the serde error should surface the TooManyDecimals reason, got: {text}"
    );
    serde_json::from_str::<Money>("\"1000.001\"")
        .expect_err("the string form with three decimals must be refused too");
}

// ---------------------------------------------------------------------------
// Quantity
// ---------------------------------------------------------------------------

#[test]
fn quantity_parses_up_to_six_decimals() {
    assert_eq!(Quantity::one(), qty("1"));
    for literal in ["1", "10", "3.5", "0.000001", "1234567.123456"] {
        Quantity::parse(literal)
            .unwrap_or_else(|e| panic!("`{literal}` must parse as Quantity, got: {e}"));
    }
    let err = Quantity::parse("1.1234567")
        .expect_err("seven decimals exceed QUANTITY_SCALE and must be rejected");
    assert!(
        matches!(
            err,
            AmountError::TooManyDecimals {
                found: 7,
                max: 6,
                ..
            }
        ),
        "expected TooManyDecimals{{found:7,max:6}}, got {err:?}"
    );
}

#[test]
fn quantity_is_a_format_guard_only() {
    // Decision 4: zero and negative quantities must PARSE. The rule "a quantity
    // is strictly positive" is E-LINE-002 and lives in the validator, so that a
    // bad quantity is reported alongside every other problem rather than
    // aborting deserialisation at the first offending field.
    Quantity::parse("0").expect("a zero quantity must parse; E-LINE-002 rejects it later");
    Quantity::parse("-5").expect("a negative quantity must parse; the validator rejects it later");
}

#[test]
fn quantity_display_is_normalised_without_trailing_zeros() {
    let cases = [
        ("10", "10"),
        ("10.000000", "10"),
        ("3.5", "3.5"),
        ("3.50", "3.5"),
        ("0", "0"),
        ("0.000001", "0.000001"),
        ("-2.25", "-2.25"),
    ];
    for (literal, expected) in cases {
        assert_eq!(
            qty(literal).to_string(),
            expected,
            "Quantity `{literal}` must render as `{expected}`"
        );
    }
}

#[test]
fn quantity_serde_uses_the_normalised_string() {
    assert_eq!(
        serde_json::to_string(&qty("10.000000")).expect("Quantity must serialise"),
        "\"10\"",
        "Quantity must serialise as a normalised string, never `10.000000`"
    );
    assert_eq!(
        serde_json::to_string(&qty("3.5")).expect("Quantity must serialise"),
        "\"3.5\""
    );
    let from_string: Quantity = serde_json::from_str("\"3.5\"").expect("string form must parse");
    let from_number: Quantity = serde_json::from_str("3.5").expect("number form must parse");
    assert_eq!(from_string, from_number, "both JSON forms must agree");
    assert_eq!(from_string, qty("3.5"));
}

#[test]
fn quantity_to_decimal_is_exact() {
    assert_eq!(qty("3.5").to_decimal(), Decimal::new(35, 1));
    assert_eq!(
        Quantity::try_from_decimal(Decimal::new(35, 1)).expect("scale 1 is within QUANTITY_SCALE"),
        qty("3.5")
    );
    Quantity::try_from_decimal(Decimal::new(11_234_567, 7))
        .expect_err("scale 7 exceeds QUANTITY_SCALE and must be rejected");
}

// ---------------------------------------------------------------------------
// TaxRate
// ---------------------------------------------------------------------------

#[test]
fn tax_rate_parses_up_to_three_decimals() {
    assert_eq!(TaxRate::zero(), rate("0"));
    for literal in ["0", "5", "19", "19.000", "0.001", "-3", "250"] {
        TaxRate::parse(literal)
            .unwrap_or_else(|e| panic!("`{literal}` must parse as TaxRate, got: {e}"));
    }
    let err =
        TaxRate::parse("19.0001").expect_err("four decimals exceed RATE_SCALE and are rejected");
    assert!(
        matches!(
            err,
            AmountError::TooManyDecimals {
                found: 4,
                max: 3,
                ..
            }
        ),
        "expected TooManyDecimals{{found:4,max:3}}, got {err:?}"
    );
}

#[test]
fn tax_rate_is_a_format_guard_only() {
    // Same reasoning as Quantity: `7` is not a DIAN IVA rate, but it must parse
    // so that E-LINE-007 can report it as one problem among many.
    let seven = TaxRate::parse("7").expect("an unsupported rate must still parse");
    assert!(
        !seven.is_supported_iva_rate(),
        "7 % is not one of the supported IVA rates"
    );
    TaxRate::parse("-3").expect("a negative rate must parse; the validator rejects it");
    TaxRate::parse("250").expect("an absurd rate must parse; the validator rejects it");
}

#[test]
fn supported_iva_rates_are_exactly_zero_five_and_nineteen() {
    for supported in ["0", "5", "19", "0.000", "19.000"] {
        assert!(
            rate(supported).is_supported_iva_rate(),
            "`{supported}` must be recognised as a supported IVA rate"
        );
    }
    for unsupported in ["1", "7", "16", "18.999", "19.001", "100", "-19"] {
        assert!(
            !rate(unsupported).is_supported_iva_rate(),
            "`{unsupported}` must NOT be recognised as a supported IVA rate"
        );
    }
}

#[test]
fn tax_rate_display_always_uses_two_decimals() {
    let cases = [
        ("19", "19.00"),
        ("0", "0.00"),
        ("5", "5.00"),
        ("19.5", "19.50"),
    ];
    for (literal, expected) in cases {
        assert_eq!(
            rate(literal).to_string(),
            expected,
            "TaxRate `{literal}` must render as `{expected}` (cbc:Percent format)"
        );
    }
}

#[test]
fn tax_rate_serde_uses_the_two_decimal_string() {
    assert_eq!(
        serde_json::to_string(&rate("19")).expect("TaxRate must serialise"),
        "\"19.00\"",
        "TaxRate must serialise as a quoted two-decimal string"
    );
    let from_string: TaxRate = serde_json::from_str("\"19\"").expect("string form must parse");
    let from_number: TaxRate = serde_json::from_str("19").expect("number form must parse");
    assert_eq!(from_string, from_number, "both JSON forms must agree");
    assert_eq!(from_string.percent(), Decimal::from(19));
}

#[test]
fn tax_rate_percent_returns_the_percentage_not_the_fraction() {
    assert_eq!(
        rate("19").percent(),
        Decimal::from(19),
        "percent() must return 19 for 19 %, not 0.19"
    );
    assert_eq!(rate("0").percent(), Decimal::ZERO);
}
