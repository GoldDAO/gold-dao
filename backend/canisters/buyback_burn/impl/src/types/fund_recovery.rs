use buyback_burn_api::token_swaps::shorten_text;
use serde::{Deserialize, Serialize};
use types::TimestampMillis;

const MAX_LAST_ERROR_LEN: usize = 600;

/// Time after a withdrawMistransferBalance call that got no reply before the
/// job calls again. A call still running in the pool has finished by then.
pub const WITHDRAWAL_SETTLE_MS: u64 = 60 * 60 * 1000;

/// What the recovery job got back from the pool of one exchange job. Amounts
/// are in e8s of the job's input token unless named after the output.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PoolRecovery {
    /// Balance of the pool's subaccount for this canister at the last check:
    /// transfers the pool never credited.
    pub pool_subaccount_balance: Option<u128>,
    /// Got back from the pool's subaccount with withdrawMistransferBalance.
    pub recovered_from_pool_subaccount: u128,
    /// Of that, what still has to go to the job's source subaccount.
    pub to_return_to_source: u128,
    pub returned_to_source: u128,
    /// Withdrawn from the balance the pool credited and nobody withdrew.
    pub unused_input_withdrawn: u128,
    pub unused_output_withdrawn: u128,
    /// Balance of the pool's subaccount when a withdrawMistransferBalance call
    /// got no reply, and when that was. Later rounds tell from the balance
    /// whether it went through.
    pub withdrawal_in_flight: Option<u128>,
    pub withdrawal_in_flight_at: Option<TimestampMillis>,
    pub attempts: u64,
    pub last_attempt_at: Option<TimestampMillis>,
    pub last_recovered_at: Option<TimestampMillis>,
    pub last_error: Option<String>,
}

/// Outcome of a withdrawMistransferBalance call that got no reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InFlightWithdrawal {
    /// There is no such call.
    None,
    /// It went through: `credited` came back to the default account.
    Landed { credited: u128 },
    /// The balance does not show it yet and it may still be running.
    Pending,
    /// The balance does not show it and it was long enough ago: it did not
    /// go through.
    Failed,
}

impl PoolRecovery {
    pub fn set_last_error(&mut self, errors: &[String]) {
        self.last_error = if errors.is_empty() {
            None
        } else {
            let mut text = errors.join("; ");
            shorten_text(&mut text, MAX_LAST_ERROR_LEN);
            Some(text)
        };
    }

    /// Notes a withdrawal that got no reply, made when the pool's subaccount
    /// held `balance`.
    pub fn start_withdrawal_in_flight(&mut self, balance: u128, now: TimestampMillis) {
        self.withdrawal_in_flight = Some(balance);
        self.withdrawal_in_flight_at = Some(now);
    }

    /// Settles a withdrawal that got no reply from the pool subaccount's
    /// `balance` now. The pool sends the balance less one `fee`. Only a
    /// Pending withdrawal stays noted, so nothing is credited twice and the
    /// job does not call again while the earlier call may still run.
    pub fn settle_withdrawal_in_flight(
        &mut self,
        balance: u128,
        fee: u128,
        now: TimestampMillis,
    ) -> InFlightWithdrawal {
        let Some(before) = self.withdrawal_in_flight else {
            return InFlightWithdrawal::None;
        };
        let outcome = if balance < before {
            InFlightWithdrawal::Landed {
                credited: (before - balance).saturating_sub(fee),
            }
        } else if now
            < self
                .withdrawal_in_flight_at
                .unwrap_or(0)
                .saturating_add(WITHDRAWAL_SETTLE_MS)
        {
            return InFlightWithdrawal::Pending;
        } else {
            InFlightWithdrawal::Failed
        };
        self.withdrawal_in_flight = None;
        self.withdrawal_in_flight_at = None;
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEE: u128 = 10_000;

    #[test]
    fn last_error_is_cleared_and_shortened() {
        let mut recovery = PoolRecovery::default();
        recovery.set_last_error(&["a".to_string(), "b".to_string()]);
        assert_eq!(recovery.last_error.as_deref(), Some("a; b"));
        recovery.set_last_error(&["x".repeat(10_000)]);
        assert!(recovery.last_error.as_ref().unwrap().len() <= MAX_LAST_ERROR_LEN);
        recovery.set_last_error(&[]);
        assert_eq!(recovery.last_error, None);
    }

    #[test]
    fn nothing_to_settle_without_an_unanswered_withdrawal() {
        let mut recovery = PoolRecovery::default();
        assert_eq!(
            recovery.settle_withdrawal_in_flight(5 * FEE, FEE, 0),
            InFlightWithdrawal::None
        );
    }

    #[test]
    fn a_withdrawal_that_went_through_is_credited_once() {
        let mut recovery = PoolRecovery::default();
        recovery.start_withdrawal_in_flight(100 * FEE, 1_000);
        assert_eq!(
            recovery.settle_withdrawal_in_flight(0, FEE, 2_000),
            InFlightWithdrawal::Landed { credited: 99 * FEE }
        );
        assert_eq!(recovery.withdrawal_in_flight, None);
        assert_eq!(
            recovery.settle_withdrawal_in_flight(0, FEE, 3_000),
            InFlightWithdrawal::None
        );
    }

    #[test]
    fn a_withdrawal_that_may_still_run_stays_pending() {
        let mut recovery = PoolRecovery::default();
        recovery.start_withdrawal_in_flight(100 * FEE, 1_000);
        let just_before = 1_000 + WITHDRAWAL_SETTLE_MS - 1;
        for now in [1_000, just_before] {
            assert_eq!(
                recovery.settle_withdrawal_in_flight(100 * FEE, FEE, now),
                InFlightWithdrawal::Pending
            );
        }
        // it can still land after a pending check
        assert_eq!(
            recovery.settle_withdrawal_in_flight(0, FEE, just_before),
            InFlightWithdrawal::Landed { credited: 99 * FEE }
        );
    }

    #[test]
    fn a_withdrawal_not_seen_after_the_settle_time_failed() {
        let mut recovery = PoolRecovery::default();
        recovery.start_withdrawal_in_flight(100 * FEE, 1_000);
        assert_eq!(
            recovery.settle_withdrawal_in_flight(100 * FEE, FEE, 1_000 + WITHDRAWAL_SETTLE_MS),
            InFlightWithdrawal::Failed
        );
        assert_eq!(recovery.withdrawal_in_flight, None);
        assert_eq!(recovery.withdrawal_in_flight_at, None);
    }
}
