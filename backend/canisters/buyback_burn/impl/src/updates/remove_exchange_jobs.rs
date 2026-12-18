use crate::guards::caller_is_governance_principal;
use crate::state::{mutate_state, read_state, RuntimeState};
use bity_ic_canister_tracing_macros::trace;
pub use buyback_burn_api::remove_exchange_jobs::Args as RemoveExchangeJobArgs;
pub use buyback_burn_api::remove_exchange_jobs::Response as RemoveExchangeJobResponse;
use ic_cdk_macros::{query, update};
use tracing::error;

#[query(guard = "caller_is_governance_principal", hidden = true)]
#[trace]
async fn remove_exchange_jobs_validate(args: RemoveExchangeJobArgs) -> Result<String, String> {
    args.validate()
        .map_err(|e| format!("Validation error: {}", e))?;
    read_state(|state| {
        let blocked = jobs_with_funds_out(&args.exchange_configs, state);
        if blocked.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Exchange jobs {blocked:?} have funds in a pool or still to recover, remove them once the recovery job settled them"
            ))
        }
    })?;

    serde_json::to_string_pretty(&args).map_err(|_| "invalid payload".to_string())
}

#[update(guard = "caller_is_governance_principal", hidden = true)]
#[trace]
fn remove_exchange_jobs(args: RemoveExchangeJobArgs) -> RemoveExchangeJobResponse {
    mutate_state(|state| remove_exchange_jobs_impl(args, state))
}

fn remove_exchange_jobs_impl(
    args: RemoveExchangeJobArgs,
    state: &mut RuntimeState,
) -> RemoveExchangeJobResponse {
    let blocked = jobs_with_funds_out(&args.exchange_configs, state);
    for exchange_job_id in args.exchange_configs {
        if blocked.contains(&exchange_job_id) {
            // the recovery job works per job, it would not find these funds any more
            error!(
                "Not removing exchange job {}: it has funds still to recover",
                exchange_job_id
            );
            continue;
        }
        let _ = state
            .data
            .exchange_jobs
            .remove_exchange_job(exchange_job_id);
    }

    RemoveExchangeJobResponse::Success
}

/// The jobs among `ids` that still have funds of swaps out, or recovered
/// funds still to go back to their source subaccount.
fn jobs_with_funds_out(ids: &[u128], state: &RuntimeState) -> Vec<u128> {
    ids.iter()
        .copied()
        .filter(|id| {
            let recovery = state.data.pool_recoveries.get(id);
            state.data.token_swaps.has_unsettled_swaps(*id)
                || recovery
                    .is_some_and(|r| r.withdrawal_in_flight.is_some() || r.to_return_to_source > 0)
        })
        .collect()
}
