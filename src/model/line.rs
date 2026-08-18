use serde::{Deserialize, Serialize};

use crate::money::{Money, Quantity, TaxRate};

/// Tax treatment of a single invoice line. v1 covers IVA only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LineTax {
    /// Subject to IVA at the given rate. A rate of `0` means `exento`.
    Iva {
        /// The IVA percentage; `0` means `exento`.
        rate: TaxRate,
    },
    /// `Excluido`: outside the IVA base entirely, no `cac:TaxSubtotal` is emitted.
    Excluded,
}

impl LineTax {
    /// The rate to apply; [`LineTax::Excluded`] behaves as 0 % for arithmetic.
    #[must_use]
    pub fn rate(self) -> TaxRate {
        match self {
            LineTax::Iva { rate } => rate,
            LineTax::Excluded => TaxRate::zero(),
        }
    }

    /// `true` for [`LineTax::Excluded`].
    #[must_use]
    pub const fn is_excluded(self) -> bool {
        matches!(self, LineTax::Excluded)
    }
}

/// One `cac:InvoiceLine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvoiceLine {
    /// `cac:Item/cbc:Description`.
    pub description: String,
    /// Seller's item identifier, `cac:Item/cac:SellersItemIdentification/cbc:ID`.
    #[serde(default)]
    pub item_code: Option<String>,
    /// `cbc:InvoicedQuantity`.
    pub quantity: Quantity,
    /// UN/ECE Recommendation 20 unit code. `94` ("unidad") is the usual default.
    pub unit_code: String,
    /// `cac:Price/cbc:PriceAmount`, price of one unit before tax.
    pub unit_price: Money,
    /// Line-level discount, always non-negative.
    #[serde(default)]
    pub allowance: Money,
    /// Tax treatment of this line.
    pub tax: LineTax,
}

/// Amounts derived from an [`InvoiceLine`]. All rounding is half-up to centavos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineAmounts {
    /// `round_half_up(unit_price * quantity)`.
    pub gross_amount: Money,
    /// The discount applied, echoed from the line.
    pub allowance_amount: Money,
    /// `gross_amount - allowance_amount`, emitted as `cbc:LineExtensionAmount`.
    pub taxable_amount: Money,
    /// `round_half_up(taxable_amount * rate / 100)`; zero when excluded.
    pub tax_amount: Money,
}

impl InvoiceLine {
    /// Computes [`LineAmounts`]; `None` on arithmetic overflow.
    ///
    /// The two rounding points of `DECISIONES.md` decision 2 live here, and
    /// nowhere else: the gross amount and the tax amount. Subtracting the
    /// allowance is exact.
    pub fn amounts(&self) -> Option<LineAmounts> {
        let gross_amount = self.unit_price.checked_mul_quantity(self.quantity)?;
        let allowance_amount = self.allowance;
        let taxable_amount = gross_amount.checked_sub(allowance_amount)?;
        let tax_amount = if self.tax.is_excluded() {
            Money::ZERO
        } else {
            taxable_amount.checked_mul_rate(self.tax.rate())?
        };
        Some(LineAmounts {
            gross_amount,
            allowance_amount,
            taxable_amount,
            tax_amount,
        })
    }
}
