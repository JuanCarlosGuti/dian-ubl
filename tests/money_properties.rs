//! Property-based tests for the monetary type.
//!
//! The generator is bounded to +/-10^15 centavos so that adding three terms can
//! never overflow: overflow has its own directed tests in `tests/money.rs`,
//! against `Money::MAX` / `Money::MIN`, where it is the point rather than noise.
//!
//! Counterexamples shrunk by proptest are persisted under `proptest-regressions/`
//! and are committed, so a bug found once keeps being tested for.

mod common;

use dian_ubl::money::Money;
use proptest::prelude::*;

use common::is_money_display_shape;

/// Bound chosen so `a + b + c` stays inside `i64` by three orders of magnitude.
const BOUND: i64 = 1_000_000_000_000_000;

fn any_money() -> impl Strategy<Value = Money> {
    (-BOUND..=BOUND).prop_map(Money::from_minor_units)
}

proptest! {
    /// Property 1: addition is associative wherever it is defined.
    #[test]
    fn addition_is_associative(a in any_money(), b in any_money(), c in any_money()) {
        let left = a.checked_add(b).and_then(|ab| ab.checked_add(c));
        let right = b.checked_add(c).and_then(|bc| a.checked_add(bc));
        prop_assert_eq!(
            left,
            right,
            "(a+b)+c and a+(b+c) must agree, including on whether they overflow"
        );
    }

    /// Property 2: addition is commutative.
    #[test]
    fn addition_is_commutative(a in any_money(), b in any_money()) {
        prop_assert_eq!(a.checked_add(b), b.checked_add(a), "a+b must equal b+a");
    }

    /// Property 3: `ZERO` is the neutral element and `a - a` is `ZERO`.
    #[test]
    fn zero_is_neutral_and_self_subtraction_cancels(a in any_money()) {
        prop_assert_eq!(a.checked_add(Money::ZERO), Some(a), "a + 0.00 must be a");
        prop_assert_eq!(Money::ZERO.checked_add(a), Some(a), "0.00 + a must be a");
        prop_assert_eq!(a.checked_sub(a), Some(Money::ZERO), "a - a must be exactly 0.00");
    }

    /// Property 4: `Display` -> `parse` is a round trip.
    ///
    /// This is the property the CUFE rests on: the hash is taken over the
    /// rendered text, so rendering has to be an injective, reversible encoding.
    #[test]
    fn display_parse_round_trip(a in any_money()) {
        let rendered = a.to_string();
        let reparsed = Money::parse(&rendered);
        prop_assert!(
            reparsed.is_ok(),
            "Money::Display produced `{}`, which Money::parse rejected: {:?}",
            rendered,
            reparsed
        );
        prop_assert_eq!(
            reparsed.expect("checked to be Ok on the previous line"),
            a,
            "Money::parse(a.to_string()) must return a"
        );
    }

    /// Property 5: `Display` always produces `-?\d+\.\d{2}` and nothing exotic.
    #[test]
    fn display_shape_is_stable(a in any_money()) {
        let s = a.to_string();
        prop_assert!(
            is_money_display_shape(&s),
            "`{}` does not match -?\\d+\\.\\d{{2}}",
            s
        );
        for forbidden in ['e', 'E', ',', ' ', '\''] {
            prop_assert!(
                !s.contains(forbidden),
                "`{}` contains the forbidden character {:?}",
                s,
                forbidden
            );
        }
    }

    /// Property 6: the raw representation round-trips.
    #[test]
    fn minor_units_round_trip(n in -BOUND..=BOUND) {
        prop_assert_eq!(Money::from_minor_units(n).minor_units(), n);
    }

    /// Property 7: `try_sum` agrees with a manual fold over `checked_add`.
    #[test]
    fn try_sum_agrees_with_a_fold(items in proptest::collection::vec(any_money(), 0..30)) {
        let folded = items
            .iter()
            .try_fold(Money::ZERO, |acc, item| acc.checked_add(*item));
        prop_assert_eq!(
            Money::try_sum(items.clone()),
            folded,
            "try_sum must equal the left fold of checked_add over the same items"
        );
    }

    /// Property 8: the decimal projection keeps scale 2 for every value.
    #[test]
    fn to_decimal_keeps_scale_two(a in any_money()) {
        let d = a.to_decimal();
        prop_assert_eq!(
            d.scale(),
            2,
            "to_decimal() must always have scale 2, `{}` had scale {}",
            d,
            d.scale()
        );
    }

    /// Property 9: `Ord` matches the numeric order of the underlying centavos.
    #[test]
    fn ordering_matches_minor_units(a in any_money(), b in any_money()) {
        prop_assert_eq!(
            a.cmp(&b),
            a.minor_units().cmp(&b.minor_units()),
            "the Ord impl must agree with the numeric order of the centavos"
        );
        if a < b {
            prop_assert!(a.minor_units() < b.minor_units());
        }
    }

    /// Sign predicates partition the domain: exactly one of the three holds.
    #[test]
    fn sign_predicates_partition_the_domain(a in any_money()) {
        let flags = [a.is_negative(), a.is_zero(), a.is_positive()];
        let set = flags.iter().filter(|f| **f).count();
        prop_assert_eq!(
            set,
            1,
            "exactly one of is_negative/is_zero/is_positive must hold for `{}`",
            a
        );
    }

    /// Subtraction is addition of the negation, wherever the negation exists.
    #[test]
    fn subtraction_is_addition_of_the_negation(a in any_money(), b in any_money()) {
        let negated = b.checked_neg().expect("values inside the bound always negate");
        prop_assert_eq!(
            a.checked_sub(b),
            a.checked_add(negated),
            "a - b must equal a + (-b)"
        );
    }
}
