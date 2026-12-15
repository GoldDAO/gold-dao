use ic_cdk_macros::query;
pub use sns_rewards_api_canister::get_historic_payment_round::{
    Args as GetHistoricPaymentRoundsArgs, Response as GetHistoricPaymentRoundsResponse,
};

use crate::guards::reject_replicated_execution;
use crate::state::read_state;

/// The most rounds one call returns, in key order. Use `get_historic_payment_round`
/// to read a given round.
const MAX_ROUNDS: usize = 10;

#[query(guard = "reject_replicated_execution", hidden = true)]
fn get_historic_payment_rounds(_args: ()) -> GetHistoricPaymentRoundsResponse {
    read_state(|state| state.data.payment_processor.get_all_round_history(MAX_ROUNDS))
}
