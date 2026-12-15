use candid::CandidType;
use serde::{Deserialize, Serialize};

// NOTE: take into account the zero_to_one variable value, and set constraints accordingly. E.g. if zero_to_one=true, MaxSellRatio(500) means at most 0.5 ICP per GOLDAO.
#[derive(CandidType, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum SwapConstraint {
    // Only swap if sell_amount / buy_amount <= N. E.g. MaxSellRatio(500): at most 500 ICP per GOLDAO.
    MaxSellRatio(u64),
    // Only swap if sell_amount / buy_amount >= N. E.g. MinSellRatio(100): at least 100 ICP per GOLDAO.
    MinSellRatio(u64),
    // Only swap if buy_amount / sell_amount <= N. E.g. MaxBuyRatio(10000): at most 10000 GOLDAO per ICP.
    MaxBuyRatio(u64),
    // Only swap if buy_amount / sell_amount >= N. E.g. MinBuyRatio(5000): at least 5000 GOLDAO per ICP.
    MinBuyRatio(u64),
    // Only swap if buy_amount / sell_amount >= N / 10^8, for prices that need
    // decimals. E.g. MinBuyRatioE8s(180_000_000): at least 1.8 GLDT per ICP.
    MinBuyRatioE8s(u64),
}

const E8S: u128 = 100_000_000;

// Default for the slippage a job accepts between the quote and the swap.
pub const DEFAULT_MAX_SLIPPAGE_BPS: u32 = 100;
// Highest slippage a job can be configured with.
pub const MAX_SLIPPAGE_BPS: u32 = 1_000;
const BPS: u128 = 10_000;

impl SwapConstraint {
    // Returns true if the quote satisfies the constraint.
    // Uses cross-multiplication to avoid integer division precision loss.
    pub fn check_quote(&self, sell_amount: u128, buy_amount: u128) -> bool {
        if sell_amount == 0 || buy_amount == 0 {
            return false;
        }
        match self {
            SwapConstraint::MaxSellRatio(n) => sell_amount <= *n as u128 * buy_amount,
            SwapConstraint::MinSellRatio(n) => sell_amount >= *n as u128 * buy_amount,
            SwapConstraint::MaxBuyRatio(n) => buy_amount <= *n as u128 * sell_amount,
            SwapConstraint::MinBuyRatio(n) => buy_amount >= *n as u128 * sell_amount,
            SwapConstraint::MinBuyRatioE8s(n) => match (
                buy_amount.checked_mul(E8S),
                sell_amount.checked_mul(*n as u128),
            ) {
                (Some(buy), Some(sell)) => buy >= sell,
                _ => false,
            },
        }
    }

    // Smallest amount to buy for `sell_amount` that the constraint accepts, for
    // the constraints that put a floor under the price.
    pub fn min_buy_amount(&self, sell_amount: u128) -> Option<u128> {
        match self {
            SwapConstraint::MinBuyRatio(n) => Some(sell_amount.saturating_mul(*n as u128)),
            SwapConstraint::MinBuyRatioE8s(n) => {
                Some(div_ceil(sell_amount.saturating_mul(*n as u128), E8S))
            }
            SwapConstraint::MaxSellRatio(0) => Some(u128::MAX),
            SwapConstraint::MaxSellRatio(n) => Some(div_ceil(sell_amount, *n as u128)),
            SwapConstraint::MinSellRatio(_) | SwapConstraint::MaxBuyRatio(_) => None,
        }
    }
}

fn div_ceil(a: u128, b: u128) -> u128 {
    a / b + u128::from(a % b != 0)
}

// Highest floor the constraints put under the amount to buy for `sell_amount`,
// None when no constraint sets a floor.
pub fn min_buy_amount(constraints: &[SwapConstraint], sell_amount: u128) -> Option<u128> {
    constraints
        .iter()
        .filter_map(|c| c.min_buy_amount(sell_amount))
        .max()
}

// amountOutMinimum for a swap of `sell_amount` quoted at `quote`: the floor of
// the job's price constraints, the quote less the slippage the job accepts and
// the job's minimum, whichever is highest. None when no constraint sets a
// floor: such a job must not swap, the pool could fill it at any price.
pub fn min_amount_out(
    constraints: &[SwapConstraint],
    max_slippage_bps: u32,
    min_amount: u128,
    sell_amount: u128,
    quote: u128,
) -> Option<u128> {
    let floor = min_buy_amount(constraints, sell_amount)?;
    let slippage = u128::from(max_slippage_bps.min(BPS as u32));
    let from_quote = quote.saturating_mul(BPS - slippage) / BPS;
    Some(floor.max(from_quote).max(min_amount))
}

#[cfg(test)]
mod tests {
    use super::*;

    // MaxSellRatio: sell/buy <= N
    #[test]
    fn max_sell_ratio_passes() {
        // sell=100, buy=100 → sell/buy=1, max=1 → pass
        assert!(SwapConstraint::MaxSellRatio(1).check_quote(100, 100));
    }

    #[test]
    fn max_sell_ratio_fails() {
        // sell=199, buy=100 → sell/buy=1.99, max=1 → fail
        assert!(!SwapConstraint::MaxSellRatio(1).check_quote(199, 100));
    }

    // MinSellRatio: sell/buy >= N
    #[test]
    fn min_sell_ratio_passes() {
        // sell=500, buy=100 → sell/buy=5, min=5 → pass
        assert!(SwapConstraint::MinSellRatio(5).check_quote(500, 100));
    }

    #[test]
    fn min_sell_ratio_fails() {
        // sell=400, buy=100 → sell/buy=4, min=5 → fail
        assert!(!SwapConstraint::MinSellRatio(5).check_quote(400, 100));
    }

    // MaxBuyRatio: buy/sell <= N
    #[test]
    fn max_buy_ratio_passes() {
        // sell=1, buy=10000 → buy/sell=10000, max=10000 → pass
        assert!(SwapConstraint::MaxBuyRatio(10000).check_quote(1, 10000));
    }

    #[test]
    fn max_buy_ratio_fails() {
        // sell=1, buy=10001 → buy/sell=10001, max=10000 → fail
        assert!(!SwapConstraint::MaxBuyRatio(10000).check_quote(1, 10001));
    }

    // MinBuyRatio: buy/sell >= N
    #[test]
    fn min_buy_ratio_passes() {
        // sell=1, buy=10000 → buy/sell=10000, min=5000 → pass
        assert!(SwapConstraint::MinBuyRatio(5000).check_quote(1, 10000));
    }

    #[test]
    fn min_buy_ratio_fails() {
        // sell=1, buy=4999 → buy/sell=4999, min=5000 → fail
        assert!(!SwapConstraint::MinBuyRatio(5000).check_quote(1, 4999));
    }

    // MinBuyRatioE8s: buy/sell >= N / 10^8
    #[test]
    fn min_buy_ratio_e8s_passes_and_fails() {
        // 1.8 GLDT per ICP
        let c = SwapConstraint::MinBuyRatioE8s(180_000_000);
        assert!(c.check_quote(100_000_000, 180_000_000));
        assert!(!c.check_quote(100_000_000, 179_999_999));
        assert!(c.check_quote(1_000, 1_800));
        assert!(!c.check_quote(u128::MAX, u128::MAX));
    }

    #[test]
    fn floors_of_the_price_constraints() {
        assert_eq!(
            SwapConstraint::MinBuyRatio(500).min_buy_amount(3),
            Some(1_500)
        );
        assert_eq!(
            SwapConstraint::MinBuyRatioE8s(180_000_000).min_buy_amount(100_000_001),
            Some(180_000_002)
        );
        assert_eq!(SwapConstraint::MaxSellRatio(2).min_buy_amount(5), Some(3));
        assert_eq!(
            SwapConstraint::MaxSellRatio(0).min_buy_amount(5),
            Some(u128::MAX)
        );
        assert_eq!(SwapConstraint::MinSellRatio(2).min_buy_amount(5), None);
        assert_eq!(SwapConstraint::MaxBuyRatio(2).min_buy_amount(5), None);
        // every floor is accepted by its own constraint
        for c in [
            SwapConstraint::MinBuyRatio(7),
            SwapConstraint::MinBuyRatioE8s(123_456_789),
            SwapConstraint::MaxSellRatio(3),
        ] {
            for sell in [1, 99, 100_000_000, 123_456_789_012] {
                let floor = c.min_buy_amount(sell).unwrap();
                assert!(c.check_quote(sell, floor), "{c:?} {sell}");
                assert!(
                    floor == 0 || !c.check_quote(sell, floor - 1),
                    "{c:?} {sell}"
                );
            }
        }
    }

    #[test]
    fn min_amount_out_needs_a_floor() {
        assert_eq!(min_amount_out(&[], 100, 0, 1_000, 2_000), None);
        assert_eq!(
            min_amount_out(&[SwapConstraint::MaxBuyRatio(10)], 100, 0, 1_000, 2_000),
            None
        );
    }

    #[test]
    fn min_amount_out_takes_the_highest_bound() {
        let floor = [SwapConstraint::MinBuyRatioE8s(150_000_000)]; // 1.5 per unit
                                                                   // quote less 1% is above the floor
        assert_eq!(min_amount_out(&floor, 100, 0, 1_000, 2_000), Some(1_980));
        // the floor is above the quote less 10%
        assert_eq!(min_amount_out(&floor, 1_000, 0, 1_000, 1_600), Some(1_500));
        // the job's minimum is above both
        assert_eq!(
            min_amount_out(&floor, 100, 5_000, 1_000, 2_000),
            Some(5_000)
        );
        // the highest of several floors counts
        let floors = [
            SwapConstraint::MinBuyRatio(2),
            SwapConstraint::MinBuyRatioE8s(150_000_000),
        ];
        assert_eq!(min_amount_out(&floors, 1_000, 0, 1_000, 2_100), Some(2_000));
    }

    // Edge cases
    #[test]
    fn zero_amounts_always_fail() {
        assert!(!SwapConstraint::MaxSellRatio(1000).check_quote(0, 100));
        assert!(!SwapConstraint::MinBuyRatio(1).check_quote(100, 0));
    }
}
