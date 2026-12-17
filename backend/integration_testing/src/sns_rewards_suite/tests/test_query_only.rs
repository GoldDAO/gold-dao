use candid::encode_one;
use pocket_ic::ErrorCode;
use serde_bytes::ByteBuf;
use sns_governance_canister::types::NeuronId;
use sns_rewards_api_canister::{get_historic_payment_round, get_maturity_history_of_neuron};
use types::{HttpRequest, TokenSymbol};

use crate::sns_rewards_suite::setup::default_test_setup;
use crate::utils::random_principal;

/// The history and debug queries answer query calls and refuse update calls. An
/// update call sent as ingress is already refused by `canister_inspect_message`.
#[test]
fn history_queries_refuse_update_calls() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();
    let rewards = test_env.rewards_canister_id;
    let user = random_principal();

    let calls = vec![
        ("get_active_payment_rounds", encode_one(()).unwrap()),
        ("get_all_neurons_maturity", encode_one(()).unwrap()),
        (
            "get_historic_payment_round",
            encode_one(get_historic_payment_round::Args {
                token: TokenSymbol::ICP,
                round_id: 1,
            })
            .unwrap(),
        ),
        ("get_historic_payment_rounds", encode_one(()).unwrap()),
        (
            "get_maturity_history_of_neuron",
            encode_one(get_maturity_history_of_neuron::Args {
                neuron_id: NeuronId { id: vec![1u8; 32] },
                size: Some(10),
            })
            .unwrap(),
        ),
        ("get_n_history", encode_one(Some(10usize)).unwrap()),
        (
            "http_request",
            encode_one(HttpRequest {
                method: "GET".to_string(),
                url: "/metrics".to_string(),
                headers: vec![],
                body: ByteBuf::new(),
            })
            .unwrap(),
        ),
    ];

    for (method, arg) in calls {
        assert!(
            pic.query_call(rewards, user, method, arg.clone()).is_ok(),
            "{method} should answer a query call"
        );
        let refusal = pic
            .update_call(rewards, user, method, arg)
            .expect_err(&format!("{method} should refuse an update call"));
        assert_eq!(
            refusal.error_code,
            ErrorCode::CanisterRejectedMessage,
            "{method}: {}",
            refusal.reject_message
        );
    }
}
