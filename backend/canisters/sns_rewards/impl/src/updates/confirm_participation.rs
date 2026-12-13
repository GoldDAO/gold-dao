/*!
# Confirmation of participation (SNS proposal 428)

One call confirms every neuron on which the caller has a permission, which is the
same rule as for claiming rewards. The neurons are listed by SNS governance, so the
caller cannot confirm neurons that aren't theirs.

Each call costs sns_rewards and SNS governance cycles, about 30 KB of response per
100 neurons. To keep a caller with many neurons from repeating it in a loop, a caller
waits `COOLDOWN_MS` after a successful call, and one call lists at most
`MAX_PAGES` pages.
*/

use crate::guards::CallerGuard;
use crate::state::{mutate_state, read_state};
use candid::Principal;
use ic_cdk::call::Call;
use ic_cdk::update;
use sns_governance_canister::types::NeuronId;
pub use sns_rewards_api_canister::confirm_participation::{
    ConfirmParticipationError, ConfirmParticipationSuccess,
    Response as ConfirmParticipationResponse,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use tracing::{info, warn};
use types::TimestampMillis;
use utils::env::Environment;

/// SNS governance returns at most 100 neurons per `list_neurons` call.
const PAGE_SIZE: u32 = 100;
/// Bounds the work of one call to 500 neurons. In December 2026 no principal held
/// more than 89 GOLDAO neurons, apart from NNS governance, which controls the
/// Neurons' Fund neurons and never calls this.
const MAX_PAGES: usize = 5;
const LIST_NEURONS_TIMEOUT_SECONDS: u32 = 60;
/// How long a caller waits after a successful confirmation before the next one.
const COOLDOWN_MS: TimestampMillis = 10 * 60 * 1000;

thread_local! {
    static COOLDOWN: RefCell<Cooldown> = RefCell::new(Cooldown::new(COOLDOWN_MS));
}

#[update]
async fn confirm_participation() -> ConfirmParticipationResponse {
    let caller = read_state(|state| state.env.caller());
    confirm_participation_impl(caller).await
}

async fn confirm_participation_impl(caller: Principal) -> ConfirmParticipationResponse {
    if caller == Principal::anonymous() {
        return Err(ConfirmParticipationError::AnonymousCaller);
    }
    if read_state(|state| state.data.participation.enforcement_start.is_none()) {
        return Err(ConfirmParticipationError::NotActive);
    }
    let now = read_state(|state| state.env.now());
    if let Some(retry_at) = COOLDOWN.with(|cooldown| cooldown.borrow_mut().retry_at(caller, now)) {
        return Err(ConfirmParticipationError::RateLimited { retry_at });
    }
    let Some(_guard) = CallerGuard::new(caller) else {
        return Err(ConfirmParticipationError::AlreadyInProgress);
    };

    let neuron_ids = list_neuron_ids_of(caller)
        .await
        .map_err(ConfirmParticipationError::InternalError)?;
    if neuron_ids.is_empty() {
        return Err(ConfirmParticipationError::NoNeurons);
    }

    let now = read_state(|state| state.env.now());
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

/// Returns the IDs of all neurons on which `principal` has a permission.
async fn list_neuron_ids_of(principal: Principal) -> Result<Vec<NeuronId>, String> {
    let governance = read_state(|state| state.data.sns_governance_canister);
    let mut neuron_ids = BTreeSet::new();
    let mut start_page_at = None;

    for _ in 0..MAX_PAGES {
        let args = sns_governance_canister::list_neurons::Args {
            limit: PAGE_SIZE,
            start_page_at: start_page_at.take(),
            of_principal: Some(principal),
        };
        let response: sns_governance_canister::list_neurons::Response =
            Call::bounded_wait(governance, "list_neurons")
                .change_timeout(LIST_NEURONS_TIMEOUT_SECONDS)
                .with_arg(&args)
                .await
                .map_err(|error| format!("list_neurons failed: {error:?}"))?
                .candid()
                .map_err(|error| {
                    format!("list_neurons returned an unexpected response: {error:?}")
                })?;

        let page_len = response.neurons.len();
        let mut new_ids = 0;
        for neuron_id in response.neurons.into_iter().filter_map(|neuron| neuron.id) {
            start_page_at = Some(neuron_id.clone());
            if neuron_ids.insert(neuron_id) {
                new_ids += 1;
            }
        }
        // A short page is the last one. A page without new IDs means the governance
        // canister did not move on from start_page_at, so stop instead of looping.
        if page_len < PAGE_SIZE as usize || new_ids == 0 {
            return Ok(neuron_ids.into_iter().collect());
        }
    }

    warn!(%principal, "Stopped listing neurons after {MAX_PAGES} pages");
    Ok(neuron_ids.into_iter().collect())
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
    use super::Cooldown;
    use candid::Principal;

    const MINUTE: u64 = 60 * 1000;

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
