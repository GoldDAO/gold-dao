/*!
# Claim the rewards of several neurons

The caller may claim the rewards of neurons on which they hold a permission. The
rewards are paid to the caller, so the permission is checked with SNS governance at the
time of the call. One `list_neurons` call returns the caller's neurons, all of them for
a caller with fewer than 100. SNS governance lists no more than the first 100 of a
principal, so for a caller with more, the claimed neurons missing from that list are
looked up in the neuron index (`model::neuron_index`) and each one found there is
checked with a `get_neuron` call. The index can be a day old, and the call makes sure
that a permission removed since then no longer counts. A claimed neuron in neither list
isn't the caller's and costs no call.

Repeated entries are claimed once, and the guard turns away the anonymous principal
and oversized arguments before the argument is decoded.
*/

use crate::guards::claim_rewards_batch_limits;
use crate::state::{read_state, RuntimeState};
use crate::transfer_rewards;
use crate::utils::{
    authenticate_by_hotkey, fetch_neuron_data_by_id, list_first_neuron_ids_of,
    AuthenticateByHotkeyResponse, FetchNeuronDataByIdResponse, LIST_NEURONS_PAGE_SIZE,
};
use candid::Principal;
use ic_cdk::update;
use sns_governance_canister::types::NeuronId;
pub use sns_rewards_api_canister::claim_rewards_batch::{
    Args as ClaimRewardsBatchArgs, Response as ClaimRewardsBatchResponse,
};
use sns_rewards_api_canister::claim_rewards_batch::{
    ClaimRewardArgs, ClaimRewardError, ClaimRewardErrorType, MAX_ENTRIES,
};
use std::collections::{BTreeMap, BTreeSet};
use tracing::error;
use types::TokenSymbol;
use utils::env::Environment;

/// How many `get_neuron` calls run at the same time.
const GET_NEURON_CALLS_AT_ONCE: usize = 50;

#[update(guard = "claim_rewards_batch_limits")]
async fn claim_rewards_batch(args: ClaimRewardsBatchArgs) -> ClaimRewardsBatchResponse {
    if args.claim_reward_args.len() > MAX_ENTRIES {
        ic_cdk::trap(format!(
            "claim_rewards_batch accepts at most {MAX_ENTRIES} entries, not {}",
            args.claim_reward_args.len()
        ));
    }
    let caller = read_state(|s| s.env.caller());
    claim_rewards_batch_impl(args.claim_reward_args, caller).await
}

async fn claim_rewards_batch_impl(
    entries: Vec<ClaimRewardArgs>,
    caller: Principal,
) -> ClaimRewardsBatchResponse {
    let pairs = distinct_pairs(entries);
    if pairs.is_empty() {
        return Ok(());
    }

    let claimed: BTreeSet<NeuronId> = pairs
        .iter()
        .map(|(neuron_id, _)| neuron_id.clone())
        .collect();
    let checks = match check_neurons(caller, &claimed).await {
        Ok(checks) => checks,
        Err(e) => {
            let errors = pairs
                .into_iter()
                .map(|(neuron_id, token)| ClaimRewardError {
                    neuron_id,
                    token: Some(token),
                    error: ClaimRewardErrorType::InternalError(e.clone()),
                })
                .collect();
            return Err(errors);
        }
    };

    let mut errors = vec![];
    let mut transfer_futures = vec![];
    let mut transfer_meta = vec![]; // (neuron_id, token) for each future

    for (neuron_id, token) in pairs {
        let refusal = match checks.get(&neuron_id) {
            Some(NeuronCheck::Held) => None,
            Some(NeuronCheck::Failed(e)) => Some(ClaimRewardErrorType::InternalError(e.clone())),
            None => Some(ClaimRewardErrorType::NeuronHotKeyInvalid),
        };
        if let Some(error) = refusal {
            errors.push(ClaimRewardError {
                neuron_id,
                token: Some(token),
                error,
            });
            continue;
        }
        match read_state(|s: &RuntimeState| s.data.tokens.get(&token).copied()) {
            Some(token_info) => {
                transfer_futures.push(transfer_rewards(neuron_id.clone(), caller, token_info));
                transfer_meta.push((neuron_id, token));
            }
            None => {
                error!("Token info for type {token:?} not found in state");
                errors.push(ClaimRewardError {
                    neuron_id,
                    token: Some(token),
                    error: ClaimRewardErrorType::TokenSymbolInvalid(token),
                });
            }
        }
    }

    let transfer_results = futures::future::join_all(transfer_futures).await;

    for (result, (neuron_id, token)) in transfer_results.into_iter().zip(transfer_meta) {
        if let Err(e) = result {
            errors.push(ClaimRewardError {
                neuron_id,
                token: Some(token),
                error: ClaimRewardErrorType::TransferFailed(e),
            });
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

enum NeuronCheck {
    /// The caller holds a permission on the neuron now.
    Held,
    /// SNS governance could not be asked.
    Failed(String),
}

/// Finds out which of the `claimed` neurons the caller holds a permission on now. A
/// neuron missing from the result is not the caller's, or does not exist.
async fn check_neurons(
    caller: Principal,
    claimed: &BTreeSet<NeuronId>,
) -> Result<BTreeMap<NeuronId, NeuronCheck>, String> {
    let listed = list_first_neuron_ids_of(caller).await?;
    let indexed: BTreeSet<NeuronId> =
        read_state(|state| state.data.neuron_index.neurons_of(&caller))
            .into_iter()
            .collect();
    let (held, to_check) = split_claimed(claimed, &listed, &indexed);

    let mut checks: BTreeMap<NeuronId, NeuronCheck> = held
        .into_iter()
        .map(|neuron_id| (neuron_id, NeuronCheck::Held))
        .collect();
    for chunk in to_check.chunks(GET_NEURON_CALLS_AT_ONCE) {
        let responses = futures::future::join_all(chunk.iter().map(fetch_neuron_data_by_id)).await;
        for (neuron_id, response) in chunk.iter().zip(responses) {
            match response {
                FetchNeuronDataByIdResponse::Ok(neuron) => {
                    if authenticate_by_hotkey(&neuron, &caller)
                        == AuthenticateByHotkeyResponse::Ok(true)
                    {
                        checks.insert(neuron_id.clone(), NeuronCheck::Held);
                    }
                }
                FetchNeuronDataByIdResponse::NeuronDoesNotExist => {}
                FetchNeuronDataByIdResponse::InternalError(e) => {
                    checks.insert(neuron_id.clone(), NeuronCheck::Failed(e));
                }
            }
        }
    }
    Ok(checks)
}

/// Splits the `claimed` neurons with the caller's neurons that `list_neurons` returned
/// (`listed`): those in it are held. A list shorter than `LIST_NEURONS_PAGE_SIZE` has
/// all of the caller's neurons, so no other claimed neuron is. A full list may leave
/// some out, so the other claimed neurons that the index has for the caller come back
/// to be checked one by one.
fn split_claimed(
    claimed: &BTreeSet<NeuronId>,
    listed: &BTreeSet<NeuronId>,
    indexed: &BTreeSet<NeuronId>,
) -> (Vec<NeuronId>, Vec<NeuronId>) {
    let held = claimed.intersection(listed).cloned().collect();
    let to_check = if listed.len() < LIST_NEURONS_PAGE_SIZE {
        vec![]
    } else {
        claimed
            .iter()
            .filter(|neuron_id| !listed.contains(neuron_id) && indexed.contains(neuron_id))
            .cloned()
            .collect()
    };
    (held, to_check)
}

/// The (neuron, token) pairs of `entries` in their order, each once.
fn distinct_pairs(entries: Vec<ClaimRewardArgs>) -> Vec<(NeuronId, TokenSymbol)> {
    let mut seen = BTreeSet::new();
    entries
        .into_iter()
        .map(|entry| (entry.neuron_id, entry.token))
        .filter(|pair| seen.insert(pair.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(neuron: u8, token: TokenSymbol) -> ClaimRewardArgs {
        ClaimRewardArgs {
            neuron_id: NeuronId { id: vec![neuron] },
            token,
        }
    }

    fn ids(range: std::ops::Range<u8>) -> BTreeSet<NeuronId> {
        range.map(|n| NeuronId { id: vec![n] }).collect()
    }

    #[test]
    fn a_short_list_has_all_neurons_of_the_caller() {
        // 10 listed, the index also has neurons 10 to 19, which the caller no longer holds
        let (held, to_check) = split_claimed(&ids(5..15), &ids(0..10), &ids(0..20));

        assert_eq!(held, ids(5..10).into_iter().collect::<Vec<_>>());
        assert!(to_check.is_empty());
    }

    #[test]
    fn a_full_list_leaves_the_indexed_rest_to_be_checked() {
        let listed = ids(0..100);
        // claimed: 95 to 119; the index has 0 to 109, so 110 to 119 aren't the caller's
        let (held, to_check) = split_claimed(&ids(95..120), &listed, &ids(0..110));

        assert_eq!(held, ids(95..100).into_iter().collect::<Vec<_>>());
        assert_eq!(to_check, ids(100..110).into_iter().collect::<Vec<_>>());
    }

    #[test]
    fn distinct_pairs_keeps_the_first_of_repeated_entries_in_order() {
        let entries = vec![
            entry(2, TokenSymbol::ICP),
            entry(1, TokenSymbol::ICP),
            entry(2, TokenSymbol::ICP),
            entry(2, TokenSymbol::GOLDAO),
            entry(1, TokenSymbol::ICP),
        ];

        let pairs = distinct_pairs(entries);

        assert_eq!(
            pairs,
            vec![
                (NeuronId { id: vec![2] }, TokenSymbol::ICP),
                (NeuronId { id: vec![1] }, TokenSymbol::ICP),
                (NeuronId { id: vec![2] }, TokenSymbol::GOLDAO),
            ]
        );
    }
}
