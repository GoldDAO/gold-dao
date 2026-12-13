/*!
# Claim the rewards of several neurons

The caller may claim the rewards of neurons on which they have a permission. One
`list_neurons` call to SNS governance, or a few for a caller with more than 100
neurons, finds these neurons, so the cost for SNS governance does not grow with the
number of entries. Repeated entries are claimed once, and the guard turns away the
anonymous principal and oversized arguments before the argument is decoded.
*/

use crate::guards::claim_rewards_batch_limits;
use crate::state::{read_state, RuntimeState};
use crate::transfer_rewards;
use crate::utils::list_neuron_ids_of;
use candid::Principal;
use ic_cdk::update;
use sns_governance_canister::types::NeuronId;
pub use sns_rewards_api_canister::claim_rewards_batch::{
    Args as ClaimRewardsBatchArgs, Response as ClaimRewardsBatchResponse,
};
use sns_rewards_api_canister::claim_rewards_batch::{
    ClaimRewardArgs, ClaimRewardError, ClaimRewardErrorType, MAX_ENTRIES,
};
use std::collections::BTreeSet;
use tracing::error;
use types::TokenSymbol;
use utils::env::Environment;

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

    let own_neuron_ids = match list_neuron_ids_of(caller).await {
        Ok(neuron_ids) => neuron_ids,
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
        if !own_neuron_ids.contains(&neuron_id) {
            errors.push(ClaimRewardError {
                neuron_id,
                token: Some(token),
                error: ClaimRewardErrorType::NeuronHotKeyInvalid,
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
