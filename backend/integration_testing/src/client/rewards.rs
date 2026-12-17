use crate::{generate_pocket_query_call, generate_pocket_update_call};

use sns_rewards_api_canister::*;

generate_pocket_update_call!(claim_rewards_batch);
generate_pocket_update_call!(claim_reward);
generate_pocket_query_call!(get_all_neurons);
generate_pocket_query_call!(get_neuron_by_id);
generate_pocket_query_call!(get_active_payment_rounds);
generate_pocket_query_call!(get_reserve_transfer_amounts);
generate_pocket_query_call!(set_reward_token_types_validate);
generate_pocket_query_call!(get_reward_token_types);
generate_pocket_update_call!(set_reward_token_types);
generate_pocket_query_call!(get_historic_payment_round);
generate_pocket_update_call!(force_payment_round_to_fail);
generate_pocket_query_call!(get_maturity_history_of_neuron);
generate_pocket_query_call!(get_all_neurons_maturity);
generate_pocket_update_call!(confirm_participation);
generate_pocket_query_call!(get_participation_status);
