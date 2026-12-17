use crate::inspect_message::check;
use crate::state::read_state;
use ic_cdk::api::{msg_arg_data, msg_caller};

pub fn caller_is_governance_principal() -> Result<(), String> {
    if read_state(|state| state.is_caller_governance_principal()) {
        Ok(())
    } else {
        Err("Caller is not a governance principal".to_string())
    }
}

/// The limits of `inspect_message`, again for calls from other canisters, which skip
/// it, and for ingress messages that a replica let through without it.
pub fn claim_reward_limits() -> Result<(), String> {
    check("claim_reward", msg_caller(), msg_arg_data().len())
}

/// See `claim_reward_limits`.
pub fn claim_rewards_batch_limits() -> Result<(), String> {
    check("claim_rewards_batch", msg_caller(), msg_arg_data().len())
}

/// For queries whose work grows with the stored history or the number of neurons.
/// Called as an update, by another canister or as an ingress update call, the
/// canister would pay for that work, so they only run as queries.
pub fn reject_replicated_execution() -> Result<(), String> {
    if ic_cdk::api::in_replicated_execution() {
        Err("This method can only be called as a query".to_string())
    } else {
        Ok(())
    }
}
