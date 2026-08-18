use std::collections::BTreeMap;

use thiserror::Error;

use super::InvoiceLine;
use crate::money::{Money, TaxRate};

/// Why the totals could not be aggregated.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TotalsError {
    /// The invoice carried no lines, so there is nothing to aggregate.
    #[error("invoice has no lines")]
    NoLines,
    /// A running sum or product left the [`Money`] range.
    #[error("monetary overflow while aggregating line {line_index}")]
    Overflow {
        /// Zero-based index of the line that overflowed the accumulator.
        line_index: usize,
    },
}

/// One `cac:TaxSubtotal`, i.e. the aggregate of every line sharing a rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaxSubtotal {
    /// The IVA rate shared by every line in this group.
    pub rate: TaxRate,
    /// Sum of the `taxable_amount` of the lines in this group.
    pub taxable_amount: Money,
    /// Sum of the per-line `tax_amount` of the lines in this group.
    pub tax_amount: Money,
}

/// Document-level monetary totals (`cac:LegalMonetaryTotal` plus `cac:TaxTotal`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    /// Sum of every line's `taxable_amount`, including excluded lines.
    pub line_extension_amount: Money,
    /// Equal to `line_extension_amount` in v1 (no document-level allowances).
    pub tax_exclusive_amount: Money,
    /// `tax_exclusive_amount + tax_total`.
    pub tax_inclusive_amount: Money,
    /// Sum of every line's `allowance_amount`.
    pub allowance_total_amount: Money,
    /// Sum of every `TaxSubtotal::tax_amount`.
    pub tax_total: Money,
    /// Equal to `tax_inclusive_amount` in v1 (no prepaid amounts, no rounding).
    pub payable_amount: Money,
    /// Base of the lines tagged `Excluded`; never part of `subtotals`.
    pub excluded_amount: Money,
    /// Groups sorted by ascending rate. Empty when every line is excluded.
    pub subtotals: Vec<TaxSubtotal>,
}

impl Totals {
    /// Aggregates the amounts of `lines` into document totals.
    ///
    /// Every total is an *exact* sum of amounts that were already rounded at the
    /// line level; nothing is rounded a second time here. See `DECISIONES.md`,
    /// decision 2.
    pub(crate) fn aggregate(lines: &[InvoiceLine]) -> Result<Totals, TotalsError> {
        if lines.is_empty() {
            return Err(TotalsError::NoLines);
        }

        let mut line_extension_amount = Money::ZERO;
        let mut allowance_total_amount = Money::ZERO;
        let mut excluded_amount = Money::ZERO;
        // A BTreeMap keyed by rate gives grouping and the ascending order the
        // contract asks for in one step.
        let mut groups: BTreeMap<TaxRate, (Money, Money)> = BTreeMap::new();

        for (line_index, line) in lines.iter().enumerate() {
            let overflow = || TotalsError::Overflow { line_index };
            let amounts = line.amounts().ok_or_else(overflow)?;

            line_extension_amount = line_extension_amount
                .checked_add(amounts.taxable_amount)
                .ok_or_else(overflow)?;
            allowance_total_amount = allowance_total_amount
                .checked_add(amounts.allowance_amount)
                .ok_or_else(overflow)?;

            if line.tax.is_excluded() {
                excluded_amount = excluded_amount
                    .checked_add(amounts.taxable_amount)
                    .ok_or_else(overflow)?;
                continue;
            }

            let group = groups
                .entry(line.tax.rate())
                .or_insert((Money::ZERO, Money::ZERO));
            group.0 = group
                .0
                .checked_add(amounts.taxable_amount)
                .ok_or_else(overflow)?;
            group.1 = group
                .1
                .checked_add(amounts.tax_amount)
                .ok_or_else(overflow)?;
        }

        let subtotals: Vec<TaxSubtotal> = groups
            .into_iter()
            .map(|(rate, (taxable_amount, tax_amount))| TaxSubtotal {
                rate,
                taxable_amount,
                tax_amount,
            })
            .collect();

        let last_line = lines.len() - 1;
        let overflow = || TotalsError::Overflow {
            line_index: last_line,
        };
        let tax_total =
            Money::try_sum(subtotals.iter().map(|s| s.tax_amount)).ok_or_else(overflow)?;
        let tax_exclusive_amount = line_extension_amount;
        let tax_inclusive_amount = tax_exclusive_amount
            .checked_add(tax_total)
            .ok_or_else(overflow)?;

        Ok(Totals {
            line_extension_amount,
            tax_exclusive_amount,
            tax_inclusive_amount,
            allowance_total_amount,
            tax_total,
            payable_amount: tax_inclusive_amount,
            excluded_amount,
            subtotals,
        })
    }
}
