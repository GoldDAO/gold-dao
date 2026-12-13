/*!
Turns away ingress messages that can only fail, before the canister pays the ingress
fee for them. This runs on a single replica and is not a security check: the methods
check their caller and arguments again.

Methods that aren't listed are accepted as before.
*/

use candid::Principal;
use ic_cdk::api::{accept_message, msg_arg_data, msg_caller, msg_method_name};
use ic_cdk::inspect_message;
use sns_rewards_api_canister::get_participation_status::MAX_NEURON_IDS;

/// `()` encodes to 6 bytes.
const MAX_CONFIRM_PARTICIPATION_ARG_BYTES: usize = 64;
/// A neuron ID takes 33 bytes in candid, plus the type table.
const MAX_PARTICIPATION_STATUS_ARG_BYTES: usize = MAX_NEURON_IDS * 40 + 1024;

#[inspect_message]
fn inspect_message() {
    if accepts(&msg_method_name(), msg_caller(), msg_arg_data().len()) {
        accept_message();
    }
}

fn accepts(method: &str, caller: Principal, arg_bytes: usize) -> bool {
    match method {
        "confirm_participation" => {
            caller != Principal::anonymous() && arg_bytes <= MAX_CONFIRM_PARTICIPATION_ARG_BYTES
        }
        "get_participation_status" => arg_bytes <= MAX_PARTICIPATION_STATUS_ARG_BYTES,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candid::Encode;
    use sns_governance_canister::types::NeuronId;
    use sns_rewards_api_canister::get_participation_status::Args;

    fn user() -> Principal {
        Principal::from_slice(&[0, 0, 0, 1, 0, 1, 0, 1, 0, 1])
    }

    #[test]
    fn confirm_participation_is_refused_for_the_anonymous_caller() {
        let arg = Encode!(&()).unwrap();

        assert!(accepts("confirm_participation", user(), arg.len()));
        assert!(!accepts(
            "confirm_participation",
            Principal::anonymous(),
            arg.len()
        ));
    }

    #[test]
    fn confirm_participation_is_refused_with_a_large_argument() {
        assert!(!accepts("confirm_participation", user(), 2 * 1024 * 1024));
    }

    #[test]
    fn participation_status_accepts_the_largest_valid_request() {
        let largest = Encode!(&Args {
            neuron_ids: vec![NeuronId { id: vec![255; 32] }; MAX_NEURON_IDS],
        })
        .unwrap();

        assert!(accepts("get_participation_status", user(), largest.len()));
        assert!(!accepts(
            "get_participation_status",
            user(),
            2 * 1024 * 1024
        ));
    }

    #[test]
    fn other_methods_are_accepted_as_before() {
        assert!(accepts(
            "claim_reward",
            Principal::anonymous(),
            2 * 1024 * 1024
        ));
    }
}
