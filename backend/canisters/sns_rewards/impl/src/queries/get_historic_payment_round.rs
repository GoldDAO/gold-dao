use ic_cdk_macros::query;
pub use sns_rewards_api_canister::get_historic_payment_round::{
    Args as GetHistoricPaymentRoundsArgs, Response as GetHistoricPaymentRoundsResponse,
};

use crate::guards::reject_replicated_execution;
use crate::state::read_state;

#[query(guard = "reject_replicated_execution", hidden = true)]
fn get_historic_payment_round(
    args: GetHistoricPaymentRoundsArgs,
) -> GetHistoricPaymentRoundsResponse {
    read_state(|state| {
        state
            .data
            .payment_processor
            .get_payment_round_history(args.token, args.round_id)
    })
}
