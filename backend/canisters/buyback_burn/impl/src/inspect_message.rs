/*!
Turns away ingress messages to the governance methods from callers that are not
authorized principals, before the canister pays for them. This runs on a single
replica and is not a security check: the methods keep their
`caller_is_governance_principal` guard. SNS governance calls these methods from its
canister, and calls between canisters do not pass through here.

Methods that aren't listed are accepted as before.
*/

use crate::state::read_state;
use candid::Principal;
use ic_cdk::api::{accept_message, msg_caller, msg_method_name};
use ic_cdk::inspect_message;

/// The methods behind `caller_is_governance_principal`. The validate methods are
/// queries: an ingress update call to a query method also passes through here.
const GOVERNANCE_METHODS: &[&str] = &[
    "add_exchange_jobs",
    "add_exchange_jobs_validate",
    "process_burn",
    "process_burn_validate",
    "recover_stranded_funds",
    "recover_stranded_funds_validate",
    "remove_exchange_jobs",
    "remove_exchange_jobs_validate",
    "update_exchange_config",
    "update_exchange_config_validate",
    "update_stake_icp_config",
    "update_stake_icp_config_validate",
];

#[inspect_message]
fn inspect_message() {
    let method = msg_method_name();
    let caller = msg_caller();
    let accepted = read_state(|state| check(&method, caller, &state.data.authorized_principals));
    if accepted.is_ok() {
        accept_message();
    }
}

/// Whether `method` accepts an ingress message from `caller`.
pub fn check(
    method: &str,
    caller: Principal,
    authorized_principals: &[Principal],
) -> Result<(), String> {
    if !GOVERNANCE_METHODS.contains(&method) {
        return Ok(());
    }
    if caller == Principal::anonymous() {
        return Err(format!("{method} does not accept the anonymous principal"));
    }
    if !authorized_principals.contains(&caller) {
        return Err(format!("{caller} is not authorized to call {method}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn governance() -> Principal {
        Principal::from_text("tr3th-kiaaa-aaaaq-aab6q-cai").unwrap()
    }

    fn user() -> Principal {
        Principal::from_slice(&[0, 0, 0, 1, 0, 1, 0, 1, 0, 1])
    }

    #[test]
    fn governance_methods_are_refused_for_the_anonymous_caller() {
        for method in GOVERNANCE_METHODS {
            assert!(check(method, Principal::anonymous(), &[governance()]).is_err());
        }
    }

    #[test]
    fn governance_methods_are_refused_for_callers_not_authorized() {
        for method in GOVERNANCE_METHODS {
            assert!(check(method, user(), &[governance()]).is_err());
        }
    }

    #[test]
    fn governance_methods_accept_authorized_principals() {
        for method in GOVERNANCE_METHODS {
            assert!(check(method, governance(), &[governance()]).is_ok());
            assert!(check(method, user(), &[governance(), user()]).is_ok());
        }
    }

    #[test]
    fn other_methods_are_accepted_as_before() {
        for method in ["get_swap", "get_active_swaps", "http_request"] {
            assert!(check(method, Principal::anonymous(), &[governance()]).is_ok());
        }
    }
}
