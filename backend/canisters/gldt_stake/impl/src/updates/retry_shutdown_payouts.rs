use crate::guards::caller_is_governance_principal;
use crate::state::mutate_state;
use bity_ic_canister_tracing_macros::trace;
pub use gldt_stake_api_canister::retry_shutdown_payouts::Response as RetryShutdownPayoutsResponse;
use gldt_stake_common::shutdown::retry_checked_payouts;
use ic_cdk::{query, update};
use tracing::info;

const WHAT_IT_DOES: &str = "Sends the GLDT staking payouts that wait for a check (the ledger answered TooOld) again, with a new created_at_time. Only adopt after checking on the ledgers that none of their earlier attempts went through, otherwise those owners are paid twice.";

#[query(guard = "caller_is_governance_principal", hidden = true)]
fn retry_shutdown_payouts_validate() -> Result<String, String> {
    Ok(WHAT_IT_DOES.to_string())
}

#[update(guard = "caller_is_governance_principal", hidden = true)]
#[trace]
fn retry_shutdown_payouts() -> RetryShutdownPayoutsResponse {
    let created_at_time = ic_cdk::api::time();
    let count = mutate_state(|s| {
        let Some(shutdown) = s.data.shutdown.as_mut() else {
            return 0;
        };
        let Some(payouts) = shutdown.payouts.as_mut() else {
            return 0;
        };
        let count = retry_checked_payouts(payouts, created_at_time);
        if count > 0 {
            shutdown.finished_at = None;
        }
        count
    });
    info!(count, "Payouts pending again after a check");
    count as u64
}
