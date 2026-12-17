use std::time::Duration;

use bity_ic_canister_time::{DAY_IN_MS, HOUR_IN_MS, MINUTE_IN_MS};
use candid::{Nat, Principal};
use icrc_ledger_types::icrc1::account::Account;
use sns_rewards_api_canister::{
    get_historic_payment_round,
    payment_round::{PaymentRound, PaymentStatus},
    subaccounts::REWARD_POOL_SUB_ACCOUNT,
};
use types::TokenSymbol;

use crate::{
    client::{
        icrc1::client::balance_of,
        rewards::{
            force_payment_round_to_fail, get_active_payment_rounds, get_historic_payment_round,
            get_neuron_by_id,
        },
    },
    sns_rewards_suite::setup::default_test_setup,
    utils::tick_n_blocks,
};

/// While the OGY ledger is stopped, every OGY payment fails. ICP and GOLDAO are paid
/// in the same run, the OGY round is closed with its failures after the retries, and
/// the next distribution sends its funds back to the reward pool and pays them out.
#[test]
fn a_failing_ledger_holds_back_only_its_own_rewards() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();
    let rewards = test_env.rewards_canister_id;
    // the SNS governance canister controls the test ledgers
    let ledger_controller = test_env.sns_gov_canister_id;
    let icp_ledger = test_env.token_ledgers["icp_ledger_canister_id"];
    let ogy_ledger = test_env.token_ledgers["ogy_ledger_canister_id"];
    let neuron_id = test_env.neuron_data[&0usize].id.clone().unwrap();

    let neuron_account = Account {
        owner: rewards,
        subaccount: Some(neuron_id.clone().into()),
    };
    let reward_pool = Account {
        owner: rewards,
        subaccount: Some(REWARD_POOL_SUB_ACCOUNT),
    };
    let round_1 = Account {
        owner: rewards,
        subaccount: Some(PaymentRound::sub_account_of_round(1)),
    };
    let history = |token: TokenSymbol, round_id: u16| {
        get_historic_payment_round(
            &pic,
            Principal::anonymous(),
            rewards,
            &get_historic_payment_round::Args { token, round_id },
        )
        .pop()
        .map(|(_, round)| round)
    };

    // Every neuron gains 100_000 maturity, synced on Wednesday at 09:00.
    test_env.simulate_neuron_voting(2);
    tick_n_blocks(&pic, 20);
    pic.advance_time(Duration::from_millis(DAY_IN_MS));
    tick_n_blocks(&pic, 100);

    // Round 1 of each token is created and funded, then the OGY ledger stops.
    force_payment_round_to_fail(&pic, test_env.sns_gov_canister_id, rewards, &vec![]);
    assert_eq!(
        get_active_payment_rounds(&pic, Principal::anonymous(), rewards, &()).len(),
        3
    );
    pic.stop_canister(ogy_ledger, Some(ledger_controller))
        .unwrap();

    // The weekly payout on Wednesday at 14:00.
    pic.advance_time(Duration::from_millis(HOUR_IN_MS * 5));
    tick_n_blocks(&pic, 40);
    pic.advance_time(Duration::from_millis(MINUTE_IN_MS * 6));
    tick_n_blocks(&pic, 100);

    // 10 neurons with the same gain: a tenth of the pool, less one fee per transfer
    // and one for the round.
    let icp_reward = (100_000_000_000u64 - 11 * 10_000) / 10;
    assert_eq!(balance_of(&pic, icp_ledger, neuron_account), icp_reward);
    assert!(get_active_payment_rounds(&pic, Principal::anonymous(), rewards, &()).is_empty());
    let icp_round = history(TokenSymbol::ICP, 1).unwrap();
    assert!(icp_round
        .payments
        .values()
        .all(|(_, status, _)| *status == PaymentStatus::Completed));
    let ogy_round = history(TokenSymbol::OGY, 1).unwrap();
    assert_eq!(ogy_round.retries, 3);
    assert!(ogy_round
        .payments
        .values()
        .all(|(_, status, _)| matches!(status, PaymentStatus::Failed(_))));

    // The OGY funds are still in the round's sub account.
    pic.start_canister(ogy_ledger, Some(ledger_controller))
        .unwrap();
    let ogy_fee = 200_000u64;
    assert_eq!(balance_of(&pic, ogy_ledger, neuron_account), 0u64);
    assert_eq!(balance_of(&pic, ogy_ledger, reward_pool), 0u64);
    assert_eq!(
        balance_of(&pic, ogy_ledger, round_1),
        100_000_000_000u64 - ogy_fee
    );

    // The next payout returns them to the pool first and pays them in round 2.
    pic.advance_time(Duration::from_millis(HOUR_IN_MS * 19));
    tick_n_blocks(&pic, 30);
    pic.advance_time(Duration::from_millis(HOUR_IN_MS * 5 + DAY_IN_MS * 6));
    tick_n_blocks(&pic, 30);
    pic.advance_time(Duration::from_millis(MINUTE_IN_MS * 6));
    tick_n_blocks(&pic, 100);

    let returned = 100_000_000_000u64 - 2 * ogy_fee;
    let ogy_reward = (returned - ogy_fee - 10 * ogy_fee) / 10;
    assert_eq!(balance_of(&pic, ogy_ledger, round_1), 0u64);
    assert_eq!(balance_of(&pic, ogy_ledger, neuron_account), ogy_reward);
    let ogy_round = history(TokenSymbol::OGY, 2).unwrap();
    assert!(ogy_round
        .payments
        .values()
        .all(|(_, status, _)| *status == PaymentStatus::Completed));

    // Each payment counted its maturity once.
    let neuron = get_neuron_by_id(&pic, Principal::anonymous(), rewards, &neuron_id).unwrap();
    assert_eq!(neuron.rewarded_maturity[&TokenSymbol::ICP], 100_000);
    assert_eq!(neuron.rewarded_maturity[&TokenSymbol::OGY], 100_000);
    assert_eq!(neuron.rewarded_maturity[&TokenSymbol::GOLDAO], 100_000);
    assert_eq!(
        balance_of(&pic, icp_ledger, neuron_account),
        Nat::from(icp_reward)
    );
}
