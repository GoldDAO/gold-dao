//! Closing GLDT staking: every position gets its stake and its claimable rewards sent back to
//! the owner's default account, once, and the canister keeps nothing but its GOLDAO neuron.
//!
//! The plan is made once from the positions and the live pool balances and ledger fees. Each
//! transfer carries a fixed `created_at_time` and memo, so sending it again after a failure the
//! ledger did not report as final is caught by the ledger's deduplication (`Duplicate`) instead of
//! paying twice. A transfer the ledger no longer deduplicates (`TooOld`) is never resent on its
//! own: it waits as `NeedsCheck` until someone has looked at the ledger.

use crate::stake_position::StakePosition;
use candid::{CandidType, Nat, Principal};
use icrc_ledger_types::icrc1::account::Subaccount;
use icrc_ledger_types::icrc1::transfer::TransferError;
use serde::{Deserialize, Serialize};
use types::{TimestampMillis, TokenSymbol};

/// Memo of every payout transfer (ICRC-1 ledgers accept at least 32 bytes).
pub const PAYOUT_MEMO: &[u8] = b"GLDT staking closed";

#[derive(CandidType, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayoutKind {
    /// Staked GLDT, dissolving amounts included.
    Stake,
    /// Claimable rewards of one token.
    Reward,
}

#[derive(CandidType, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum PayoutStatus {
    /// Not sent yet, or every attempt so far ended in a way that proves nothing moved.
    Pending {
        attempts: u32,
        last_error: Option<String>,
    },
    Paid {
        block_index: Nat,
    },
    /// The amount does not cover the ledger fee, so there is nothing to send.
    Skipped {
        reason: String,
    },
    /// The ledger no longer deduplicates this transfer. Before it is sent again someone has to
    /// check on the ledger that the earlier attempts did not go through.
    NeedsCheck {
        error: String,
    },
}

impl PayoutStatus {
    pub fn is_final(&self) -> bool {
        matches!(
            self,
            PayoutStatus::Paid { .. } | PayoutStatus::Skipped { .. }
        )
    }
}

#[derive(CandidType, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Payout {
    pub owner: Principal,
    pub kind: PayoutKind,
    pub token: TokenSymbol,
    pub ledger_id: Principal,
    pub from_subaccount: Subaccount,
    /// What the position held.
    pub owed: Nat,
    /// What the position takes out of the pool: `owed`, or its share when the pool held less
    /// than all positions together.
    pub payable: Nat,
    /// The ledger fee, paid out of `payable` as for a normal withdrawal or claim.
    pub fee: Nat,
    pub created_at_time: u64,
    pub status: PayoutStatus,
}

impl Payout {
    /// What reaches the owner.
    pub fn amount(&self) -> Nat {
        if self.payable > self.fee {
            self.payable.clone() - self.fee.clone()
        } else {
            Nat::from(0u64)
        }
    }
}

/// One pool the payouts are taken from, as read from its ledger before planning.
#[derive(Clone, Debug)]
pub struct Pool {
    pub kind: PayoutKind,
    pub token: TokenSymbol,
    pub ledger_id: Principal,
    pub subaccount: Subaccount,
    pub balance: Nat,
    pub fee: Nat,
}

#[derive(CandidType, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum HotkeyRemoval {
    Pending {
        removed: Vec<Principal>,
        last_error: Option<String>,
    },
    /// Principals whose permissions were taken off the canister's neurons.
    Done { removed: Vec<Principal> },
}

#[derive(CandidType, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Shutdown {
    pub started_at: TimestampMillis,
    /// Set by the first run of the shutdown job, which reads the pool balances and ledger fees.
    pub payouts: Option<Vec<Payout>>,
    pub hotkeys: HotkeyRemoval,
    /// Set once every payout is final and the hotkeys are gone.
    pub finished_at: Option<TimestampMillis>,
}

impl Shutdown {
    pub fn new(now: TimestampMillis) -> Self {
        Self {
            started_at: now,
            payouts: None,
            hotkeys: HotkeyRemoval::Pending {
                removed: vec![],
                last_error: None,
            },
            finished_at: None,
        }
    }

    pub fn payouts_final(&self) -> bool {
        self.payouts
            .as_ref()
            .is_some_and(|payouts| payouts.iter().all(|p| p.status.is_final()))
    }
}

/// The GLDT a position holds: its stake plus everything in its dissolve events, which are all
/// withdrawable.
pub fn stake_owed(position: &StakePosition) -> Nat {
    position
        .dissolve_events
        .iter()
        .fold(position.staked.clone(), |acc, event| {
            acc + event.amount.clone()
        })
}

/// Makes one payout per position and token, ordered by owner. When a pool holds less than the
/// positions are owed together, every payout from it is cut to the same share of what it is
/// owed (rounded down), so the pool always covers all of them.
pub fn plan_payouts(
    positions: &[(Principal, StakePosition)],
    pools: &[Pool],
    created_at_time: u64,
) -> Vec<Payout> {
    let mut positions: Vec<&(Principal, StakePosition)> = positions.iter().collect();
    positions.sort_by_key(|(owner, _)| *owner);

    let mut payouts = vec![];
    for (owner, position) in positions {
        for pool in pools {
            let owed = match pool.kind {
                PayoutKind::Stake => stake_owed(position),
                PayoutKind::Reward => position.get_reward_by_token(&pool.token),
            };
            if owed == 0u64 {
                continue;
            }
            payouts.push(Payout {
                owner: *owner,
                kind: pool.kind,
                token: pool.token,
                ledger_id: pool.ledger_id,
                from_subaccount: pool.subaccount,
                payable: owed.clone(),
                owed,
                fee: pool.fee.clone(),
                created_at_time,
                status: PayoutStatus::Pending {
                    attempts: 0,
                    last_error: None,
                },
            });
        }
    }

    for pool in pools {
        let from_pool = |p: &&mut Payout| p.kind == pool.kind && p.token == pool.token;
        let total_owed = payouts
            .iter_mut()
            .filter(from_pool)
            .fold(Nat::from(0u64), |acc, p| acc + p.owed.clone());
        if pool.balance < total_owed {
            for payout in payouts.iter_mut().filter(from_pool) {
                payout.payable = payout.owed.clone() * pool.balance.clone() / total_owed.clone();
            }
        }
    }

    for payout in payouts.iter_mut() {
        if payout.payable <= payout.fee {
            payout.status = PayoutStatus::Skipped {
                reason: format!(
                    "{} {} does not cover the ledger fee of {}",
                    payout.payable, payout.token, payout.fee
                ),
            };
        }
    }

    payouts
}

/// How a transfer attempt ended, as far as the payout is concerned.
#[derive(Clone, Debug)]
pub enum TransferOutcome {
    Ok(Nat),
    Err(TransferError),
    /// The call was rejected, so the ledger did not run the transfer.
    CallFailed(String),
}

/// Applies the outcome of one transfer attempt to a payout.
pub fn apply_transfer_outcome(payout: &mut Payout, outcome: TransferOutcome) {
    let attempts = match &payout.status {
        PayoutStatus::Pending { attempts, .. } => attempts + 1,
        _ => 1,
    };
    let retry = |error: String| PayoutStatus::Pending {
        attempts,
        last_error: Some(error),
    };

    payout.status = match outcome {
        TransferOutcome::Ok(block_index) => PayoutStatus::Paid { block_index },
        TransferOutcome::Err(TransferError::Duplicate { duplicate_of }) => PayoutStatus::Paid {
            block_index: duplicate_of,
        },
        TransferOutcome::Err(TransferError::TooOld) => PayoutStatus::NeedsCheck {
            error: "TooOld: the ledger no longer deduplicates this transfer".to_string(),
        },
        TransferOutcome::Err(TransferError::BadFee { expected_fee }) => {
            // The ledger refused the transfer, so nothing moved: send it again with the new fee.
            payout.fee = expected_fee.clone();
            if payout.payable <= payout.fee {
                PayoutStatus::Skipped {
                    reason: format!(
                        "{} {} does not cover the ledger fee of {}",
                        payout.payable, payout.token, expected_fee
                    ),
                }
            } else {
                retry(format!("BadFee: expected {expected_fee}"))
            }
        }
        TransferOutcome::Err(error) => retry(format!("{error:?}")),
        TransferOutcome::CallFailed(error) => retry(error),
    };
}

/// Takes what a final payout covered off the position.
pub fn clear_paid_amount(position: &mut StakePosition, payout: &Payout) {
    match payout.kind {
        PayoutKind::Stake => {
            position.staked = Nat::from(0u64);
            position.dissolve_events.clear();
        }
        PayoutKind::Reward => {
            position
                .claimable_rewards
                .insert(payout.token, Nat::from(0u64));
        }
    }
}

/// Makes `NeedsCheck` payouts pending again with a new `created_at_time`, for when someone has
/// checked on the ledger that their earlier attempts did not go through. Returns how many.
pub fn retry_checked_payouts(payouts: &mut [Payout], created_at_time: u64) -> usize {
    let mut count = 0;
    for payout in payouts.iter_mut() {
        if let PayoutStatus::NeedsCheck { error } = &payout.status {
            payout.status = PayoutStatus::Pending {
                attempts: 0,
                last_error: Some(format!("checked after: {error}")),
            };
            payout.created_at_time = created_at_time;
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stake_position_event::DissolveStakeEvent;
    use std::collections::HashMap;
    use utils::numeric::Percentage;

    const GLDT_FEE: u64 = 10_000_000;
    const GOLDAO_FEE: u64 = 1_000_000_000;
    const NOW_NANOS: u64 = 1_797_000_000_000_000_000;

    fn principal(n: u8) -> Principal {
        Principal::from_slice(&[n; 29])
    }

    fn position(owner: Principal, staked: u64, dissolving: &[u64], goldao: u64) -> StakePosition {
        StakePosition {
            owned_by: owner,
            staked: Nat::from(staked),
            created_at: 0,
            age_bonus_timestamp: 0,
            claimable_rewards: HashMap::from([
                (TokenSymbol::GOLDAO, Nat::from(goldao)),
                (TokenSymbol::OGY, Nat::from(0u64)),
            ]),
            dissolve_delay: std::time::Duration::from_secs(604_800),
            claim_reward_status: crate::stake_position_event::ClaimRewardStatus::None,
            withdraw_state: Default::default(),
            dissolve_events: dissolving
                .iter()
                .map(|amount| DissolveStakeEvent {
                    percentage: Percentage::new(100).unwrap(),
                    amount: Nat::from(*amount),
                    dissolved_date: 0,
                    completed: false,
                })
                .collect(),
        }
    }

    fn stake_pool(balance: u64) -> Pool {
        Pool {
            kind: PayoutKind::Stake,
            token: TokenSymbol::GLDT,
            ledger_id: principal(100),
            subaccount: [3; 32],
            balance: Nat::from(balance),
            fee: Nat::from(GLDT_FEE),
        }
    }

    fn reward_pool(token: TokenSymbol, balance: u64, fee: u64) -> Pool {
        Pool {
            kind: PayoutKind::Reward,
            token,
            ledger_id: principal(101),
            subaccount: [2; 32],
            balance: Nat::from(balance),
            fee: Nat::from(fee),
        }
    }

    fn pending(payout: &Payout) -> bool {
        matches!(payout.status, PayoutStatus::Pending { .. })
    }

    #[test]
    fn stake_includes_dissolving_amounts() {
        let p = position(principal(1), 100, &[20, 30], 0);
        assert_eq!(stake_owed(&p), Nat::from(150u64));
    }

    #[test]
    fn one_payout_per_position_and_token_in_owner_order() {
        let positions = vec![
            (
                principal(2),
                position(principal(2), 5_000_000_000, &[], 50 * GOLDAO_FEE),
            ),
            (principal(1), position(principal(1), 0, &[2_000_000_000], 0)),
        ];
        let pools = vec![
            stake_pool(100_000_000_000),
            reward_pool(TokenSymbol::GOLDAO, 100 * GOLDAO_FEE, GOLDAO_FEE),
            reward_pool(TokenSymbol::OGY, 1_000_000, 200_000),
        ];

        let payouts = plan_payouts(&positions, &pools, NOW_NANOS);

        // Owner 1 has only dissolving stake, owner 2 stake and GOLDAO; no zero payouts.
        assert_eq!(payouts.len(), 3);
        assert_eq!(payouts[0].owner, principal(1));
        assert_eq!(payouts[0].kind, PayoutKind::Stake);
        assert_eq!(payouts[0].owed, Nat::from(2_000_000_000u64));
        assert_eq!(payouts[1].owner, principal(2));
        assert_eq!(payouts[1].kind, PayoutKind::Stake);
        assert_eq!(payouts[2].token, TokenSymbol::GOLDAO);
        assert_eq!(payouts[2].owed, Nat::from(50 * GOLDAO_FEE));
        for payout in &payouts {
            assert!(pending(payout));
            assert_eq!(payout.payable, payout.owed);
            assert_eq!(payout.created_at_time, NOW_NANOS);
        }
        // The fee comes out of the amount, as for a normal withdrawal or claim.
        assert_eq!(payouts[0].amount(), Nat::from(2_000_000_000u64 - GLDT_FEE));
    }

    #[test]
    fn short_pool_is_shared_pro_rata_and_never_overdrawn() {
        let positions = vec![
            (
                principal(1),
                position(principal(1), 0, &[], 300 * GOLDAO_FEE),
            ),
            (
                principal(2),
                position(principal(2), 0, &[], 100 * GOLDAO_FEE),
            ),
        ];
        // The pool holds 1% less than both are owed.
        let balance = 396 * GOLDAO_FEE;
        let pools = vec![reward_pool(TokenSymbol::GOLDAO, balance, GOLDAO_FEE)];

        let payouts = plan_payouts(&positions, &pools, NOW_NANOS);

        assert_eq!(payouts[0].payable, Nat::from(297 * GOLDAO_FEE));
        assert_eq!(payouts[1].payable, Nat::from(99 * GOLDAO_FEE));
        let total = payouts
            .iter()
            .fold(Nat::from(0u64), |acc, p| acc + p.payable.clone());
        assert!(total <= Nat::from(balance));
    }

    #[test]
    fn pool_holding_enough_pays_in_full() {
        let positions = vec![(
            principal(1),
            position(principal(1), 0, &[], 300 * GOLDAO_FEE),
        )];
        let pools = vec![reward_pool(
            TokenSymbol::GOLDAO,
            301 * GOLDAO_FEE,
            GOLDAO_FEE,
        )];

        let payouts = plan_payouts(&positions, &pools, NOW_NANOS);

        assert_eq!(payouts[0].payable, payouts[0].owed);
    }

    #[test]
    fn amounts_not_covering_the_fee_are_skipped() {
        let positions = vec![
            (
                principal(1),
                position(principal(1), GLDT_FEE, &[], GOLDAO_FEE / 2),
            ),
            (principal(2), position(principal(2), GLDT_FEE + 1, &[], 0)),
        ];
        let pools = vec![
            stake_pool(100 * GLDT_FEE),
            reward_pool(TokenSymbol::GOLDAO, 100 * GOLDAO_FEE, GOLDAO_FEE),
        ];

        let payouts = plan_payouts(&positions, &pools, NOW_NANOS);

        assert_eq!(payouts.len(), 3);
        assert!(matches!(payouts[0].status, PayoutStatus::Skipped { .. }));
        assert!(matches!(payouts[1].status, PayoutStatus::Skipped { .. }));
        assert!(pending(&payouts[2]));
        assert_eq!(payouts[2].amount(), Nat::from(1u64));
    }

    fn sample_payout() -> Payout {
        let positions = vec![(principal(1), position(principal(1), 50 * GLDT_FEE, &[], 0))];
        plan_payouts(&positions, &[stake_pool(100 * GLDT_FEE)], NOW_NANOS).remove(0)
    }

    #[test]
    fn ok_and_duplicate_both_mean_paid() {
        let mut payout = sample_payout();
        apply_transfer_outcome(&mut payout, TransferOutcome::Ok(Nat::from(7u64)));
        assert_eq!(
            payout.status,
            PayoutStatus::Paid {
                block_index: Nat::from(7u64)
            }
        );

        let mut payout = sample_payout();
        apply_transfer_outcome(
            &mut payout,
            TransferOutcome::Err(TransferError::Duplicate {
                duplicate_of: Nat::from(9u64),
            }),
        );
        assert_eq!(
            payout.status,
            PayoutStatus::Paid {
                block_index: Nat::from(9u64)
            }
        );
    }

    #[test]
    fn failures_that_moved_nothing_stay_pending_and_count_attempts() {
        let mut payout = sample_payout();
        apply_transfer_outcome(&mut payout, TransferOutcome::CallFailed("stopped".into()));
        apply_transfer_outcome(
            &mut payout,
            TransferOutcome::Err(TransferError::TemporarilyUnavailable),
        );
        apply_transfer_outcome(
            &mut payout,
            TransferOutcome::Err(TransferError::InsufficientFunds {
                balance: Nat::from(0u64),
            }),
        );
        match &payout.status {
            PayoutStatus::Pending {
                attempts,
                last_error,
            } => {
                assert_eq!(*attempts, 3);
                assert!(last_error.as_ref().unwrap().contains("InsufficientFunds"));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(payout.created_at_time, NOW_NANOS);
    }

    #[test]
    fn too_old_waits_for_a_check_and_is_not_resent_on_its_own() {
        let mut payout = sample_payout();
        apply_transfer_outcome(&mut payout, TransferOutcome::Err(TransferError::TooOld));
        assert!(matches!(payout.status, PayoutStatus::NeedsCheck { .. }));
        assert!(!payout.status.is_final());

        let mut payouts = vec![payout, sample_payout()];
        let later = NOW_NANOS + 2 * 86_400_000_000_000;
        assert_eq!(retry_checked_payouts(&mut payouts, later), 1);
        assert!(pending(&payouts[0]));
        assert_eq!(payouts[0].created_at_time, later);
        // A payout that never needed a check keeps its time, so the ledger still dedups it.
        assert_eq!(payouts[1].created_at_time, NOW_NANOS);
    }

    #[test]
    fn bad_fee_takes_the_new_fee_or_skips() {
        let mut payout = sample_payout();
        apply_transfer_outcome(
            &mut payout,
            TransferOutcome::Err(TransferError::BadFee {
                expected_fee: Nat::from(2 * GLDT_FEE),
            }),
        );
        assert!(pending(&payout));
        assert_eq!(payout.fee, Nat::from(2 * GLDT_FEE));
        assert_eq!(payout.amount(), Nat::from(48 * GLDT_FEE));

        apply_transfer_outcome(
            &mut payout,
            TransferOutcome::Err(TransferError::BadFee {
                expected_fee: Nat::from(50 * GLDT_FEE),
            }),
        );
        assert!(matches!(payout.status, PayoutStatus::Skipped { .. }));
    }

    #[test]
    fn clearing_a_paid_payout_empties_that_part_of_the_position() {
        let mut p = position(principal(1), 100, &[20], 5 * GOLDAO_FEE);
        let pools = vec![
            stake_pool(1_000),
            reward_pool(TokenSymbol::GOLDAO, 10 * GOLDAO_FEE, 1),
        ];
        let payouts = plan_payouts(&[(principal(1), p.clone())], &pools, NOW_NANOS);

        clear_paid_amount(&mut p, &payouts[1]);
        assert_eq!(p.get_reward_by_token(&TokenSymbol::GOLDAO), Nat::from(0u64));
        assert_eq!(p.staked, Nat::from(100u64));

        clear_paid_amount(&mut p, &payouts[0]);
        assert_eq!(p.staked, Nat::from(0u64));
        assert!(p.dissolve_events.is_empty());
    }

    #[test]
    fn memo_fits_a_default_ledger() {
        assert!(PAYOUT_MEMO.len() <= 32);
    }
}
