use ic_cdk_macros::query;
pub use sns_rewards_api_canister::get_n_history::{
    Args as GetNHistoryArgs, Response as GetNHistoryResponse,
};
use sns_rewards_api_canister::get_n_history::MAX_SIZE;

use crate::guards::reject_replicated_execution;
use crate::state::read_state;

#[query(guard = "reject_replicated_execution", hidden = true)]
fn get_n_history(size: GetNHistoryArgs) -> GetNHistoryResponse {
    read_state(|state| {
        state
            .data
            .neuron_system
            .maturity_history
            .get(size.unwrap_or(100).min(MAX_SIZE))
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
        mutate_state(|state| {
            for ts in 0..(MAX_SIZE as u64 + 5) {
                state.data.neuron_system.maturity_history.insert(
                    (NeuronId { id: vec![1u8; 32] }, ts),
                    NeuronInfo::default(),
                );
            }
        });

        assert_eq!(get_n_history(None).len(), 100);
        assert_eq!(get_n_history(Some(7)).len(), 7);
        assert_eq!(get_n_history(Some(usize::MAX)).len(), MAX_SIZE);
    }
}
