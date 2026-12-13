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

thread_local! {
    static CALLERS_IN_PROGRESS: std::cell::RefCell<std::collections::BTreeSet<candid::Principal>> =
        std::cell::RefCell::new(std::collections::BTreeSet::new());
}

/// Lets only one call per caller run at a time. The lock is released when the guard
/// is dropped, which also happens when the callback after an await traps. Never bind
/// it to `_`, which drops it at once.
pub struct CallerGuard {
    principal: candid::Principal,
}

impl CallerGuard {
    /// Returns `None` while another call of the same caller holds the lock.
    pub fn new(principal: candid::Principal) -> Option<Self> {
        CALLERS_IN_PROGRESS
            .with(|callers| callers.borrow_mut().insert(principal))
            .then_some(Self { principal })
    }
}

impl Drop for CallerGuard {
    fn drop(&mut self) {
        CALLERS_IN_PROGRESS.with(|callers| {
            callers.borrow_mut().remove(&self.principal);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::CallerGuard;
    use candid::Principal;

    #[test]
    fn caller_guard_allows_one_call_per_caller() {
        let alice = Principal::from_slice(&[1]);
        let bob = Principal::from_slice(&[2]);

        let first = CallerGuard::new(alice);
        assert!(first.is_some());
        assert!(CallerGuard::new(alice).is_none());
        assert!(CallerGuard::new(bob).is_some());

        drop(first);
        assert!(CallerGuard::new(alice).is_some());
    }
}
