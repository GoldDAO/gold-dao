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
