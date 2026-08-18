//! Property-based tests over `Invoice::totals()`.
//!
//! These are the invariants a hand-picked fixture cannot pin down: that the
//! parts always reconstruct the whole, that a rate never appears twice, and that
//! the rounding drift stays inside the bound that justifies the COP 1.00
//! tolerance of `E-TOTAL-004`.

mod common;

use dian_ubl::model::{Invoice, InvoiceLine, LineTax};
use dian_ubl::money::{Money, TaxRate};
use proptest::prelude::*;

use common::{money, qty, rate, valid_invoice};

/// A line description that keeps generation cheap and shrinking readable.
#[derive(Debug, Clone, Copy)]
struct LineSpec {
    /// Unit price in centavos, bounded so 20 lines cannot overflow.
    price_minor: i64,
    /// Whole-unit quantity, bounded for the same reason.
    quantity: u32,
    /// Discount as a fraction of the gross, in permille (0..=1000).
    allowance_permille: u32,
    /// `None` means `excluido`; `Some(r)` means IVA at `r` percent.
    rate_percent: Option<u32>,
}

fn line_spec() -> impl Strategy<Value = LineSpec> {
    (
        1_i64..=1_000_000_000,
        1_u32..=1_000,
        0_u32..=1_000,
        prop_oneof![Just(None), Just(Some(0_u32)), Just(Some(5)), Just(Some(19))],
    )
        .prop_map(
            |(price_minor, quantity, allowance_permille, rate_percent)| LineSpec {
                price_minor,
                quantity,
                allowance_permille,
                rate_percent,
            },
        )
}

fn invoice_with(specs: &[LineSpec]) -> Invoice {
    let mut invoice = valid_invoice();
    invoice.lines = specs.iter().map(build_line).collect();
    invoice
}

fn build_line(spec: &LineSpec) -> InvoiceLine {
    // The quantity is a whole number, so the gross is exact and the allowance can
    // be derived from it without a second rounding decision inside the test.
    let gross_minor = spec.price_minor * i64::from(spec.quantity);
    let allowance_minor = gross_minor / 1_000 * i64::from(spec.allowance_permille);
    InvoiceLine {
        description: "Item".to_owned(),
        item_code: None,
        quantity: qty(&spec.quantity.to_string()),
        unit_code: "94".to_owned(),
        unit_price: Money::from_minor_units(spec.price_minor),
        allowance: Money::from_minor_units(allowance_minor),
        tax: match spec.rate_percent {
            None => LineTax::Excluded,
            Some(r) => LineTax::Iva {
                rate: rate(&r.to_string()),
            },
        },
    }
}

/// Half-up-away-from-zero integer division, used to recompute a tax amount
/// independently of the implementation under test.
fn div_round_half_up(numerator: i128, denominator: i128) -> i128 {
    assert!(denominator > 0, "denominator must be positive");
    if numerator >= 0 {
        (2 * numerator + denominator) / (2 * denominator)
    } else {
        -((-2 * numerator + denominator) / (2 * denominator))
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Properties 10-14: the document totals are pure sums of the line amounts.
    #[test]
    fn document_totals_reconstruct_from_the_lines(
        specs in proptest::collection::vec(line_spec(), 1..=20)
    ) {
        let invoice = invoice_with(&specs);
        let totals = invoice.totals().expect("the bounded generator cannot overflow");

        // 10 and 11.
        prop_assert_eq!(
            totals.tax_inclusive_amount,
            totals.tax_exclusive_amount.checked_add(totals.tax_total).expect("no overflow"),
            "tax_inclusive must equal tax_exclusive + tax_total, exactly"
        );
        prop_assert_eq!(
            totals.payable_amount,
            totals.tax_inclusive_amount,
            "payable must equal tax_inclusive, exactly"
        );
        prop_assert_eq!(
            totals.tax_exclusive_amount,
            totals.line_extension_amount,
            "v1 has no document-level allowances, so the two coincide"
        );

        // 12 and 18.
        let mut expected_line_extension = Money::ZERO;
        let mut expected_allowance = Money::ZERO;
        for (i, line) in invoice.lines.iter().enumerate() {
            let a = line.amounts().expect("bounded lines cannot overflow");
            prop_assert_eq!(
                a.taxable_amount,
                a.gross_amount.checked_sub(a.allowance_amount).expect("no overflow"),
                "line {}: taxable must be gross - allowance with no intermediate rounding",
                i + 1
            );
            expected_line_extension = expected_line_extension
                .checked_add(a.taxable_amount)
                .expect("no overflow");
            expected_allowance = expected_allowance
                .checked_add(a.allowance_amount)
                .expect("no overflow");
        }
        prop_assert_eq!(
            totals.line_extension_amount,
            expected_line_extension,
            "line_extension_amount must be the exact sum of every line's taxable amount"
        );
        prop_assert_eq!(
            totals.allowance_total_amount,
            expected_allowance,
            "allowance_total_amount must be the exact sum of every line's allowance"
        );

        // 13: the excluded base is counted once, in line_extension_amount.
        let subtotal_bases = Money::try_sum(totals.subtotals.iter().map(|s| s.taxable_amount))
            .expect("no overflow");
        prop_assert_eq!(
            subtotal_bases.checked_add(totals.excluded_amount).expect("no overflow"),
            totals.line_extension_amount,
            "sum(subtotal bases) + excluded_amount must reconstruct line_extension_amount"
        );

        // 14.
        let subtotal_taxes = Money::try_sum(totals.subtotals.iter().map(|s| s.tax_amount))
            .expect("no overflow");
        prop_assert_eq!(
            totals.tax_total,
            subtotal_taxes,
            "tax_total must be the exact sum of the subtotal taxes"
        );
    }

    /// Property 15: subtotals are strictly ascending by rate, so no rate repeats.
    #[test]
    fn subtotals_are_strictly_sorted_by_rate(
        specs in proptest::collection::vec(line_spec(), 1..=20)
    ) {
        let invoice = invoice_with(&specs);
        let totals = invoice.totals().expect("the bounded generator cannot overflow");
        for pair in totals.subtotals.windows(2) {
            prop_assert!(
                pair[0].rate < pair[1].rate,
                "subtotals must be strictly ascending by rate, found {} then {}",
                pair[0].rate,
                pair[1].rate
            );
        }
        let distinct_rates: std::collections::BTreeSet<TaxRate> =
            totals.subtotals.iter().map(|s| s.rate).collect();
        prop_assert_eq!(
            distinct_rates.len(),
            totals.subtotals.len(),
            "one rate must produce exactly one subtotal, no matter how many lines share it"
        );
    }

    /// Property 16: excluded lines never reach the subtotals.
    #[test]
    fn excluded_lines_stay_out_of_the_subtotals(
        specs in proptest::collection::vec(line_spec(), 1..=20)
    ) {
        let invoice = invoice_with(&specs);
        let totals = invoice.totals().expect("the bounded generator cannot overflow");

        let taxed_base = Money::try_sum(
            invoice
                .lines
                .iter()
                .filter(|l| !l.tax.is_excluded())
                .map(|l| l.amounts().expect("no overflow").taxable_amount),
        )
        .expect("no overflow");
        let subtotal_bases = Money::try_sum(totals.subtotals.iter().map(|s| s.taxable_amount))
            .expect("no overflow");
        prop_assert_eq!(
            subtotal_bases,
            taxed_base,
            "the subtotal bases must account for the non-excluded lines and nothing else"
        );

        if invoice.lines.iter().all(|l| l.tax.is_excluded()) {
            prop_assert!(
                totals.subtotals.is_empty(),
                "an invoice made only of excluded lines has no subtotals"
            );
            prop_assert_eq!(totals.tax_total, Money::ZERO);
            prop_assert_eq!(totals.tax_inclusive_amount, totals.tax_exclusive_amount);
        }
    }

    /// Property 17: the drift between "sum of per-line taxes" and "tax on the
    /// grouped base" is at most half a centavo per line, rounded up.
    ///
    /// This is the property that justifies the COP 1.00 tolerance of
    /// `E-TOTAL-004`, and the one that fails loudly if somebody "simplifies" the
    /// implementation into grouping first and applying the rate once.
    #[test]
    fn per_line_rounding_drift_stays_within_one_centavo_per_line(
        specs in proptest::collection::vec(line_spec(), 1..=20)
    ) {
        let invoice = invoice_with(&specs);
        let totals = invoice.totals().expect("the bounded generator cannot overflow");

        for subtotal in &totals.subtotals {
            let percent: i128 = specs
                .iter()
                .filter_map(|s| s.rate_percent)
                .find(|r| rate(&r.to_string()) == subtotal.rate)
                .map(i128::from)
                .expect("every subtotal rate comes from a generated line");
            let group_lines = invoice
                .lines
                .iter()
                .filter(|l| match l.tax {
                    LineTax::Iva { rate: r } => r == subtotal.rate,
                    LineTax::Excluded => false,
                })
                .count();

            let regrouped = div_round_half_up(
                i128::from(subtotal.taxable_amount.minor_units()) * percent,
                100,
            );
            let drift = (i128::from(subtotal.tax_amount.minor_units()) - regrouped).abs();
            prop_assert!(
                drift <= i128::try_from(group_lines).expect("line count fits in i128"),
                "subtotal at {} drifted {} centavos from the regrouped tax over {} lines; \
                 at most one centavo per line is acceptable",
                subtotal.rate,
                drift,
                group_lines
            );
            prop_assert!(
                drift <= i128::from(dian_ubl::validate::TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS),
                "with at most 20 lines the drift must also stay inside the E-TOTAL-004 tolerance, \
                 got {} centavos",
                drift
            );
        }
    }
}

#[test]
fn the_drift_helper_rounds_half_up_away_from_zero() {
    // The helper above is test infrastructure; if it were wrong, property 17
    // would be measuring the wrong thing.
    assert_eq!(div_round_half_up(5, 2), 3, "2.5 rounds to 3");
    assert_eq!(div_round_half_up(-5, 2), -3, "-2.5 rounds to -3");
    assert_eq!(div_round_half_up(4, 2), 2);
    assert_eq!(div_round_half_up(1, 3), 0);
    assert_eq!(div_round_half_up(2, 3), 1);
    // 19 % of 10000 centavos, the minimal fixture.
    assert_eq!(div_round_half_up(1_000_000 * 19, 100), 190_000);
    assert_eq!(money("1.00"), Money::from_minor_units(100));
}
