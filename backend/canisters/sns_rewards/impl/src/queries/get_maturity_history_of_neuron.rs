use ic_cdk_macros::query;
pub use sns_rewards_api_canister::get_maturity_history_of_neuron::{
    Args as GetMaturityHistoryOfNeuronArgs, Response as GetMaturityHistoryOfNeuronResponse,
};
use sns_rewards_api_canister::get_maturity_history_of_neuron::MAX_SIZE;

use crate::guards::reject_replicated_execution;
use crate::state::read_state;

#[query(guard = "reject_replicated_execution", hidden = true)]
fn get_maturity_history_of_neuron(
    args: GetMaturityHistoryOfNeuronArgs,
) -> GetMaturityHistoryOfNeuronResponse {
    read_state(|state| {
        state
            .data
            .neuron_system
            .maturity_history
            .get_maturity_history(args.neuron_id, args.size.unwrap_or(100).min(MAX_SIZE))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{init_state, mutate_state, RuntimeState};
    use sns_governance_canister::types::NeuronId;
    use types::NeuronInfo;

    #[test]
    fn the_size_is_capped() {
        init_state(RuntimeState::default());
        let neuron_id = NeuronId { id: vec![1u8; 32] };
        mutate_state(|state| {
            for ts in 0..(MAX_SIZE as u64 + 5) {
                state
                    .data
                    .neuron_system
                    .maturity_history
                    .insert((neuron_id.clone(), ts), NeuronInfo::default());
            }
        });

        let history = |size| {
            get_maturity_history_of_neuron(GetMaturityHistoryOfNeuronArgs {
                neuron_id: neuron_id.clone(),
                size,
            })
        };
        assert_eq!(history(None).len(), 100);
        assert_eq!(history(Some(7)).len(), 7);
        assert_eq!(history(Some(usize::MAX)).len(), MAX_SIZE);
    }
}
