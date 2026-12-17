/*!
Turns away ingress messages that can only fail, before the canister pays the ingress
fee for them. This runs on a single replica and is not a security check: the methods
check their caller and arguments again, the claim methods with the same `check` in
their guards.

Methods that aren't listed are accepted as before.
*/

use candid::Principal;
use ic_cdk::api::{accept_message, msg_arg_data, msg_caller, msg_method_name};
use ic_cdk::inspect_message;
use sns_rewards_api_canister::claim_rewards_batch::MAX_ENTRIES as MAX_CLAIM_ENTRIES;
use sns_rewards_api_canister::get_participation_status::MAX_NEURON_IDS;

/// `()` encodes to 6 bytes.
const MAX_CONFIRM_PARTICIPATION_ARG_BYTES: usize = 64;
/// A neuron ID takes 33 bytes in candid, plus the type table.
const MAX_PARTICIPATION_STATUS_ARG_BYTES: usize = MAX_NEURON_IDS * 40 + 1024;
/// A neuron ID and a token symbol take about 80 bytes.
const MAX_CLAIM_REWARD_ARG_BYTES: usize = 256;
/// An entry takes 34 bytes in candid, plus the type table.
const MAX_CLAIM_REWARDS_BATCH_ARG_BYTES: usize = MAX_CLAIM_ENTRIES * 40 + 1024;

/// Queries that refuse to run as update calls, see
/// `guards::reject_replicated_execution`. An ingress update call to one of them can
/// only fail.
const QUERY_ONLY_METHODS: [&str; 7] = [
    "get_active_payment_rounds",
    "get_all_neurons_maturity",
    "get_historic_payment_round",
    "get_historic_payment_rounds",
    "get_maturity_history_of_neuron",
    "get_n_history",
    "http_request",
];

#[inspect_message]
fn inspect_message() {
    if check(&msg_method_name(), msg_caller(), msg_arg_data().len()).is_ok() {
        accept_message();
    }
}

/// Whether `method` accepts a message from `caller` with an argument of `arg_bytes`.
pub fn check(method: &str, caller: Principal, arg_bytes: usize) -> Result<(), String> {
    if QUERY_ONLY_METHODS.contains(&method) {
        return Err(format!("{method} can only be called as a query"));
    }
    let (anonymous_allowed, max_arg_bytes) = match method {
        "confirm_participation" => (false, MAX_CONFIRM_PARTICIPATION_ARG_BYTES),
        "get_participation_status" => (true, MAX_PARTICIPATION_STATUS_ARG_BYTES),
        "claim_reward" => (false, MAX_CLAIM_REWARD_ARG_BYTES),
        "claim_rewards_batch" => (false, MAX_CLAIM_REWARDS_BATCH_ARG_BYTES),
        _ => return Ok(()),
    };
    if !anonymous_allowed && caller == Principal::anonymous() {
        return Err(format!("{method} does not accept the anonymous principal"));
    }
    if arg_bytes > max_arg_bytes {
        return Err(format!(
            "The argument of {method} takes {arg_bytes} bytes, more than the limit of {max_arg_bytes}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use candid::Encode;
    use sns_governance_canister::types::NeuronId;
    use sns_rewards_api_canister::{claim_reward, claim_rewards_batch, get_participation_status};
    use types::TokenSymbol;

    fn user() -> Principal {
        Principal::from_slice(&[0, 0, 0, 1, 0, 1, 0, 1, 0, 1])
    }

    fn neuron_id() -> NeuronId {
        NeuronId { id: vec![255; 32] }
    }

    #[test]
    fn confirm_participation_is_refused_for_the_anonymous_caller() {
        let arg = Encode!(&()).unwrap();

        assert!(check("confirm_participation", user(), arg.len()).is_ok());
        assert!(check("confirm_participation", Principal::anonymous(), arg.len()).is_err());
    }

    #[test]
    fn confirm_participation_is_refused_with_a_large_argument() {
        assert!(check("confirm_participation", user(), 2 * 1024 * 1024).is_err());
    }

    #[test]
    fn participation_status_accepts_the_largest_valid_request() {
        let largest = Encode!(&get_participation_status::Args {
            neuron_ids: vec![neuron_id(); MAX_NEURON_IDS],
        })
        .unwrap();

        assert!(check("get_participation_status", user(), largest.len()).is_ok());
        assert!(check(
            "get_participation_status",
            Principal::anonymous(),
            largest.len()
        )
        .is_ok());
        assert!(check("get_participation_status", user(), 2 * 1024 * 1024).is_err());
    }

    #[test]
    fn claim_reward_accepts_a_claim_and_refuses_the_anonymous_caller() {
        let arg = Encode!(&claim_reward::Args {
            neuron_id: neuron_id(),
            token: "GOLDAO".to_string(),
        })
        .unwrap();

        assert!(check("claim_reward", user(), arg.len()).is_ok());
        assert!(check("claim_reward", Principal::anonymous(), arg.len()).is_err());
        assert!(check("claim_reward", user(), 2 * 1024 * 1024).is_err());
    }

    #[test]
    fn claim_rewards_batch_accepts_the_largest_valid_request() {
        let largest = Encode!(&claim_rewards_batch::Args {
            claim_reward_args: vec![
                claim_rewards_batch::ClaimRewardArgs {
                    neuron_id: neuron_id(),
                    token: TokenSymbol::GOLDAO,
                };
                MAX_CLAIM_ENTRIES
            ],
        })
        .unwrap();

        assert!(check("claim_rewards_batch", user(), largest.len()).is_ok());
        assert!(check("claim_rewards_batch", Principal::anonymous(), largest.len()).is_err());
        assert!(check("claim_rewards_batch", user(), 2 * 1024 * 1024).is_err());
    }

    #[test]
    fn update_calls_to_query_only_methods_are_refused() {
        for method in QUERY_ONLY_METHODS {
            assert!(check(method, user(), 64).is_err());
            assert!(check(method, Principal::anonymous(), 64).is_err());
        }
        // queries that stay cheap, and the validators SNS governance calls, are accepted
        for method in [
            "get_neuron_by_id",
            "get_participation_status",
            "icrc21_canister_call_consent_message",
            "set_reward_token_types_validate",
        ] {
            assert!(check(method, user(), 64).is_ok());
        }
    }

    #[test]
    fn other_methods_are_accepted_as_before() {
        assert!(check("get_neuron_by_id", Principal::anonymous(), 2 * 1024 * 1024).is_ok());
    }
}
