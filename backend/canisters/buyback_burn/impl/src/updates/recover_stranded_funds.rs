use crate::guards::caller_is_governance_principal;
use crate::state::read_state;
use bity_ic_canister_tracing_macros::trace;
pub use buyback_burn_api::recover_stranded_funds::Args as RecoverStrandedFundsArgs;
pub use buyback_burn_api::recover_stranded_funds::Response as RecoverStrandedFundsResponse;
use ic_cdk_macros::{query, update};

#[query(guard = "caller_is_governance_principal", hidden = true)]
#[trace]
async fn recover_stranded_funds_validate(args: RecoverStrandedFundsArgs) -> Result<String, String> {
    validate(&args)?;
    serde_json::to_string_pretty(&args).map_err(|_| "invalid payload".to_string())
}

/// Runs a recovery round now instead of at the next interval of the recovery
/// job. It runs in the background; the metrics show the outcome per job.
#[update(guard = "caller_is_governance_principal")]
#[trace]
fn recover_stranded_funds(args: RecoverStrandedFundsArgs) -> RecoverStrandedFundsResponse {
    crate::jobs::recover_funds::run(args.exchange_job_ids);
    RecoverStrandedFundsResponse::Started
}

fn validate(args: &RecoverStrandedFundsArgs) -> Result<(), String> {
    let Some(ids) = &args.exchange_job_ids else {
        return Ok(());
    };
    read_state(|s| {
        ids.iter()
            .find(|id| s.data.exchange_jobs.get_exchange_job(**id).is_none())
            .map_or(Ok(()), |id| Err(format!("Unknown exchange job {id}")))
    })
}
