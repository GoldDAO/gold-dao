/*!
# Confirmation of participation (SNS proposal 428)

One call confirms every neuron on which the caller holds a permission, which is the
same rule as for claiming rewards. The neurons come from the index that the daily sync
keeps (`model::neuron_index`), so the caller can't confirm neurons that aren't theirs,
and the call needs no call to SNS governance. A neuron or permission added after the
last sync at 09:00 UTC can be confirmed after the next one.

Each call rewrites the confirmation of every neuron of the caller. To keep a caller with
many neurons from repeating it in a loop, a caller waits `COOLDOWN_MS` after a
successful call.
*/

use crate::guards::CallerGuard;
use crate::state::{mutate_state, read_state};
use candid::Principal;
use ic_cdk::update;
pub use sns_rewards_api_canister::confirm_participation::{
    ConfirmParticipationError, ConfirmParticipationSuccess,
    Response as ConfirmParticipationResponse,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use tracing::info;
use types::TimestampMillis;
use utils::env::Environment;

/// How long a caller waits after a successful confirmation before the next one.
const COOLDOWN_MS: TimestampMillis = 10 * 60 * 1000;

thread_local! {
    static COOLDOWN: RefCell<Cooldown> = RefCell::new(Cooldown::new(COOLDOWN_MS));
}

#[update]
fn confirm_participation() -> ConfirmParticipationResponse {
    let (caller, now) = read_state(|state| (state.env.caller(), state.env.now()));
    confirm_participation_impl(caller, now)
}

fn confirm_participation_impl(
    caller: Principal,
    now: TimestampMillis,
) -> ConfirmParticipationResponse {
    if caller == Principal::anonymous() {
        return Err(ConfirmParticipationError::AnonymousCaller);
    }
    if read_state(|state| state.data.participation.enforcement_start.is_none()) {
        return Err(ConfirmParticipationError::NotActive);
    }
    if let Some(retry_at) = COOLDOWN.with(|cooldown| cooldown.borrow_mut().retry_at(caller, now)) {
        return Err(ConfirmParticipationError::RateLimited { retry_at });
    }
    let Some(_guard) = CallerGuard::new(caller) else {
        return Err(ConfirmParticipationError::AlreadyInProgress);
    };

    let neuron_ids = read_state(|state| state.data.neuron_index.neurons_of(&caller));
    if neuron_ids.is_empty() {
        return Err(ConfirmParticipationError::NoNeurons);
    }

    let confirmed_until =
        mutate_state(|state| state.data.participation.confirm(&neuron_ids, caller, now))
            .ok_or(ConfirmParticipationError::NotActive)?;
    COOLDOWN.with(|cooldown| cooldown.borrow_mut().record(caller, now));

    info!(
        %caller,
        neurons = neuron_ids.len(),
        confirmed_until,
        "Participation confirmed"
    );
    Ok(ConfirmParticipationSuccess {
        neuron_ids,
        confirmed_until,
    })
}

/// Remembers when each caller last confirmed, for `period` milliseconds. Not kept
/// across upgrades, which only shortens a running cooldown.
struct Cooldown {
    period: TimestampMillis,
    last_call: BTreeMap<Principal, TimestampMillis>,
}

impl Cooldown {
    fn new(period: TimestampMillis) -> Self {
        Self {
            period,
            last_call: BTreeMap::new(),
        }
    }

    /// When `caller` may call again, or `None` if it may call now. Forgets callers
    /// whose cooldown is over, so the map holds only the last `period` of callers.
    fn retry_at(&mut self, caller: Principal, now: TimestampMillis) -> Option<TimestampMillis> {
        let period = self.period;
        self.last_call
            .retain(|_, last| now < last.saturating_add(period));
        self.last_call
            .get(&caller)
            .map(|last| last.saturating_add(period))
    }

    fn record(&mut self, caller: Principal, now: TimestampMillis) {
        self.last_call.insert(caller, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{init_state, RuntimeState};
    use sns_governance_canister::types::{Neuron, NeuronId, NeuronPermission};

    const MINUTE: u64 = 60 * 1000;

    fn neuron(n: u8, principal: Principal) -> Neuron {
        let mut neuron = Neuron::default();
        neuron.id = Some(NeuronId { id: vec![n; 32] });
        neuron.permissions = vec![NeuronPermission {
            principal: Some(principal),
            permission_type: vec![3, 4],
        }];
        neuron
    }

    #[test]
    fn confirms_every_neuron_of_the_caller_in_the_index() {
        // 1 February 2027, before the enforcement start on 1 March 2027.
        let (now, start) = (1_801_440_000_000, 1_803_859_200_000);
        let (alice, bob) = (Principal::from_slice(&[1]), Principal::from_slice(&[2]));
        init_state(RuntimeState::default());
        mutate_state(|state| {
            for n in 0..150 {
                state.data.neuron_index.update(&neuron(n, alice));
            }
            state.data.neuron_index.update(&neuron(200, bob));
        });

        assert_eq!(
            confirm_participation_impl(alice, now),
            Err(ConfirmParticipationError::NotActive)
        );
        mutate_state(|state| state.data.participation.set_enforcement_start(start, now)).unwrap();

        let confirmed = confirm_participation_impl(alice, now).unwrap();
        assert_eq!(confirmed.neuron_ids.len(), 150);
        read_state(|state| {
            let confirmations = &state.data.participation.confirmations;
            assert_eq!(confirmations.len(), 150);
            assert!(confirmations.values().all(|confirmation| {
                confirmation.confirmed_by == alice
                    && confirmation.confirmed_until == confirmed.confirmed_until
            }));
        });
        assert_eq!(
            confirm_participation_impl(Principal::from_slice(&[3]), now),
            Err(ConfirmParticipationError::NoNeurons)
        );
    }

    #[test]
    fn cooldown_applies_to_the_caller_until_the_period_is_over() {
        let (alice, bob) = (Principal::from_slice(&[1]), Principal::from_slice(&[2]));
        let mut cooldown = Cooldown::new(10 * MINUTE);
        let start = 1_803_859_200_000;

        assert_eq!(cooldown.retry_at(alice, start), None);
        cooldown.record(alice, start);

        assert_eq!(
            cooldown.retry_at(alice, start + 9 * MINUTE),
            Some(start + 10 * MINUTE)
        );
        assert_eq!(cooldown.retry_at(bob, start + 9 * MINUTE), None);
        assert_eq!(cooldown.retry_at(alice, start + 10 * MINUTE), None);
    }

    #[test]
    fn cooldown_forgets_callers_whose_period_is_over() {
        let mut cooldown = Cooldown::new(10 * MINUTE);
        for i in 0..100u8 {
            cooldown.record(Principal::from_slice(&[i]), u64::from(i) * MINUTE);
        }

        cooldown.retry_at(Principal::anonymous(), 100 * MINUTE);

        assert_eq!(cooldown.last_call.len(), 9);
    }
}
