/*!
# Confirmation of participation (SNS proposal 428)

One call confirms every neuron on which the caller has a permission, which is the
same rule as for claiming rewards. The neurons are listed by SNS governance, so the
caller cannot confirm neurons that aren't theirs.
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
use std::collections::BTreeSet;
use tracing::{info, warn};
use utils::env::Environment;

/// SNS governance returns at most 100 neurons per `list_neurons` call.
const PAGE_SIZE: u32 = 100;
/// Bounds the work of one call. 2000 neurons for one principal is far above any
/// real case.
const MAX_PAGES: usize = 20;
const LIST_NEURONS_TIMEOUT_SECONDS: u32 = 60;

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
