//! Confirmation of participation (SNS proposal 428).

use crate::client::icrc1::client::balance_of;
use crate::client::rewards::{
    confirm_participation, get_all_neurons, get_neuron_by_id, get_participation_status,
};
use crate::sns_rewards_suite::setup::default_test_setup;
use crate::sns_rewards_suite::setup::setup::{RewardsTestEnv, RewardsTestEnvBuilder};
use crate::sns_rewards_suite::setup::setup_rewards::upgrade_rewards_canister;
use crate::sns_test_env::utils::generate_neuron_data;
use crate::utils::{random_principal, tick_n_blocks};
use crate::wasms;
use candid::{Encode, Nat, Principal};
use icrc_ledger_types::icrc1::account::Account;
use pocket_ic::{ErrorCode, PocketIc};
use sns_governance_canister::types::NeuronId;
use sns_rewards_api_canister::confirm_participation::ConfirmParticipationError;
use sns_rewards_api_canister::get_participation_status::{
    Args as StatusArgs, NeuronParticipation, MAX_NEURON_IDS,
};
use std::time::Duration;

const MINUTE_MS: u64 = 60 * 1000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;
// 2024-07-01 00:00 UTC
const END_OF_Q2_2024: u64 = 1_719_792_000_000;
// 2024-10-01 00:00 UTC
const END_OF_Q3_2024: u64 = 1_727_740_800_000;
// 2025-01-01 00:00 UTC
const END_OF_2024: u64 = 1_735_689_600_000;
// 2024-07-15 00:00 UTC
const START_IN_Q3_2024: u64 = 1_721_001_600_000;

fn now_ms(pic: &PocketIc) -> u64 {
    pic.get_time().as_nanos_since_unix_epoch() / 1_000_000
}

/// Makes `first` the hotkey of neurons 0 to 4 and `second` the hotkey of neurons 5 to 9,
/// with the maturity of `simulate_neuron_voting(maturity_multiplier)`. Returns the IDs
/// of both groups.
fn assign_neurons(
    test_env: &RewardsTestEnv,
    first: Principal,
    second: Principal,
    maturity_multiplier: u64,
) -> (Vec<NeuronId>, Vec<NeuronId>) {
    let (mut neurons, _) = generate_neuron_data(0, 5, maturity_multiplier, &vec![first]);
    let (second_neurons, _) = generate_neuron_data(5, 10, maturity_multiplier, &vec![second]);
    neurons.extend(second_neurons);
    test_env
        .gld_sns_test_env
        .reinstall_governance_with_neuron_data(&neurons);
    tick_n_blocks(&test_env.pic.borrow(), 5);

    let ids = |range: std::ops::Range<usize>| {
        let mut ids: Vec<NeuronId> = range
            .map(|i| neurons.get(&i).unwrap().id.clone().unwrap())
            .collect();
        ids.sort();
        ids
    };
    (ids(0..5), ids(5..10))
}

fn set_enforcement_start(test_env: &RewardsTestEnv, start: u64) {
    upgrade_rewards_canister(
        &test_env.pic.borrow(),
        test_env.rewards_canister_id,
        &test_env.controller,
        Some(start),
    )
    .expect("upgrade with an enforcement start in the future");
    tick_n_blocks(&test_env.pic.borrow(), 5);
}

#[test]
fn confirm_participation_confirms_the_neurons_of_the_caller() {
    let test_env = default_test_setup();
    let (alice, bob, stranger) = (random_principal(), random_principal(), random_principal());
    let (alice_neurons, bob_neurons) = assign_neurons(&test_env, alice, bob, 1);
    let rewards = test_env.rewards_canister_id;

    // Before an enforcement start is set, confirmations are not open.
    {
        let pic = test_env.pic.borrow();
        assert_eq!(
            confirm_participation(&pic, alice, rewards, &()),
            Err(ConfirmParticipationError::NotActive)
        );
    }

    // In Q3 2024, so the launch rule makes confirmations made before October valid
    // until the end of the year. The clock is 13 days before the end of Q2, where the
    // 14-day window alone would give the end of Q3.
    let start = START_IN_Q3_2024;
    assert!(END_OF_Q2_2024 - now_ms(&test_env.pic.borrow()) < 14 * DAY_MS);
    set_enforcement_start(&test_env, start);
    let pic = test_env.pic.borrow();

    // The anonymous caller is turned away before the canister pays for the message.
    let anonymous = pic.update_call(
        rewards,
        Principal::anonymous(),
        "confirm_participation",
        Encode!(&()).unwrap(),
    );
    assert_eq!(
        anonymous.unwrap_err().error_code,
        ErrorCode::CanisterRejectedMessage
    );

    assert_eq!(
        confirm_participation(&pic, stranger, rewards, &()),
        Err(ConfirmParticipationError::NoNeurons)
    );

    // Confirmed before the end of the quarter in which enforcement starts, it lasts
    // until the end of the following quarter.
    let confirmed = confirm_participation(&pic, alice, rewards, &()).unwrap();
    assert_eq!(confirmed.neuron_ids, alice_neurons);
    assert_eq!(confirmed.confirmed_until, END_OF_2024);

    // A second call within ten minutes is refused.
    let now = now_ms(&pic);
    match confirm_participation(&pic, alice, rewards, &()) {
        Err(ConfirmParticipationError::RateLimited { retry_at }) => {
            assert!(
                retry_at > now && retry_at <= now + 10 * MINUTE_MS,
                "{retry_at}"
            );
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
    pic.advance_time(Duration::from_millis(10 * MINUTE_MS));
    tick_n_blocks(&pic, 2);
    assert!(confirm_participation(&pic, alice, rewards, &()).is_ok());

    // Status: Alice's neurons are confirmed, Bob's expire at the enforcement start.
    let status = get_participation_status(
        &pic,
        stranger,
        rewards,
        &StatusArgs {
            neuron_ids: vec![alice_neurons[0].clone(), bob_neurons[0].clone()],
        },
    );
    assert_eq!(status.enforcement_start, Some(start));
    assert_eq!(status.confirmation_valid_until, Some(END_OF_2024));
    assert_eq!(
        status.neurons,
        vec![
            NeuronParticipation {
                neuron_id: alice_neurons[0].clone(),
                confirmed_until: Some(END_OF_2024),
                expires_at: Some(END_OF_2024),
                reward_share_bps: 10_000,
                reward_eligible: true,
            },
            NeuronParticipation {
                neuron_id: bob_neurons[0].clone(),
                confirmed_until: None,
                expires_at: Some(start),
                reward_share_bps: 10_000,
                reward_eligible: true,
            },
        ]
    );
}

/// SNS governance lists at most 100 neurons of a principal and can't page past them,
/// so the neurons come from the index that sns_rewards keeps. The upgrade fills it, and
/// the daily sync follows changes of permissions.
#[test]
fn confirm_participation_confirms_more_than_100_neurons_and_follows_the_sync() {
    let test_env = default_test_setup();
    let (alice, bob) = (random_principal(), random_principal());
    let rewards = test_env.rewards_canister_id;
    let neuron_ids = |neurons: &std::collections::HashMap<usize, _>| {
        let mut ids: Vec<NeuronId> = neurons
            .values()
            .map(|neuron: &sns_governance_canister::types::Neuron| neuron.id.clone().unwrap())
            .collect();
        ids.sort();
        ids
    };

    let (neurons, _) = generate_neuron_data(0, 150, 1, &vec![alice]);
    test_env
        .gld_sns_test_env
        .reinstall_governance_with_neuron_data(&neurons);
    tick_n_blocks(&test_env.pic.borrow(), 5);
    set_enforcement_start(&test_env, now_ms(&test_env.pic.borrow()) + HOUR_MS);

    {
        let pic = test_env.pic.borrow();
        let confirmed = confirm_participation(&pic, alice, rewards, &()).unwrap();
        assert_eq!(confirmed.neuron_ids, neuron_ids(&neurons));
    }

    // Bob becomes the hotkey of ten of the neurons in place of Alice.
    let (mut alice_neurons, _) = generate_neuron_data(0, 140, 1, &vec![alice]);
    let (bob_neurons, _) = generate_neuron_data(140, 150, 1, &vec![bob]);
    let bob_ids = neuron_ids(&bob_neurons);
    alice_neurons.extend(bob_neurons);
    test_env
        .gld_sns_test_env
        .reinstall_governance_with_neuron_data(&alice_neurons);
    let pic = test_env.pic.borrow();
    tick_n_blocks(&pic, 5);

    // Until the next sync, sns_rewards doesn't know Bob's permissions.
    assert_eq!(
        confirm_participation(&pic, bob, rewards, &()),
        Err(ConfirmParticipationError::NoNeurons)
    );

    // After the sync on Wednesday at 09:00, Bob confirms his ten neurons and Alice
    // her 140.
    pic.advance_time(Duration::from_millis(DAY_MS));
    tick_n_blocks(&pic, 50);
    let confirmed = confirm_participation(&pic, bob, rewards, &()).unwrap();
    assert_eq!(confirmed.neuron_ids, bob_ids);
    let confirmed = confirm_participation(&pic, alice, rewards, &()).unwrap();
    assert_eq!(confirmed.neuron_ids.len(), 140);
    assert!(confirmed.neuron_ids.iter().all(|id| !bob_ids.contains(id)));
}

#[test]
fn participation_status_refuses_too_many_neuron_ids() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();
    let args = StatusArgs {
        neuron_ids: vec![NeuronId { id: vec![1; 32] }; MAX_NEURON_IDS + 1],
    };

    let response = pic.query_call(
        test_env.rewards_canister_id,
        random_principal(),
        "get_participation_status",
        Encode!(&args).unwrap(),
    );

    assert_eq!(
        response.unwrap_err().error_code,
        ErrorCode::CanisterCalledTrap
    );
}

#[test]
fn unconfirmed_neurons_lose_their_rewards_and_get_no_back_pay() {
    let test_env = default_test_setup();
    let (alice, bob) = (random_principal(), random_principal());
    let (alice_neurons, bob_neurons) = assign_neurons(&test_env, alice, bob, 1);
    let rewards = test_env.rewards_canister_id;
    let icp_ledger = *test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap();

    // Tuesday 2024-06-18 10:00 UTC. Alice confirms, Bob does not.
    let start = now_ms(&test_env.pic.borrow()) + HOUR_MS;
    set_enforcement_start(&test_env, start);
    let pic = test_env.pic.borrow();
    confirm_participation(&pic, alice, rewards, &()).unwrap();

    // Four weeks with no maturity gain. Bob's share falls to zero. The steps stop at
    // 14:00 and 09:00, the times of the payout and the sync: a timer that fires late
    // moves its job to the time it fired.
    for _ in 0..28 {
        pic.advance_time(Duration::from_millis(5 * HOUR_MS));
        tick_n_blocks(&pic, 10);
        pic.advance_time(Duration::from_millis(19 * HOUR_MS));
        tick_n_blocks(&pic, 10);
    }
    pic.advance_time(Duration::from_millis(3 * HOUR_MS)); // Tuesday 2024-07-16 12:00
    tick_n_blocks(&pic, 5);
    drop(pic);

    // Every neuron gains 100_000 maturity, synced on Wednesday at 09:00.
    assign_neurons(&test_env, alice, bob, 2);
    let pic = test_env.pic.borrow();
    pic.advance_time(Duration::from_millis(21 * HOUR_MS));
    tick_n_blocks(&pic, 50);

    let accumulated = |neuron_id: &NeuronId| {
        get_neuron_by_id(&pic, random_principal(), rewards, neuron_id)
            .unwrap()
            .accumulated_maturity
    };
    for neuron_id in &alice_neurons {
        assert_eq!(accumulated(neuron_id), 100_000);
    }
    for neuron_id in &bob_neurons {
        assert_eq!(accumulated(neuron_id), 0);
    }

    // The weekly payout on Wednesday at 14:00 goes to Alice's five neurons only.
    pic.advance_time(Duration::from_millis(5 * HOUR_MS));
    tick_n_blocks(&pic, 40);
    pic.advance_time(Duration::from_millis(6 * MINUTE_MS)); // > 5 min retry window
    tick_n_blocks(&pic, 100);

    let icp_balance = |neuron_id: &NeuronId| {
        balance_of(
            &pic,
            icp_ledger,
            Account {
                owner: rewards,
                subaccount: Some(neuron_id.clone().into()),
            },
        )
    };
    // 100_000_000_000 in the pool, minus one fee per transfer and one for the round.
    let fees = 5 * 10_000 + 10_000;
    let expected = (100_000_000_000u64 - fees) / 5;
    for neuron_id in &alice_neurons {
        assert_eq!(icp_balance(neuron_id), Nat::from(expected));
    }
    for neuron_id in &bob_neurons {
        assert_eq!(icp_balance(neuron_id), Nat::from(0u64));
    }

    // Bob confirms now. Only the gain after his confirmation counts.
    let confirmed = confirm_participation(&pic, bob, rewards, &()).unwrap();
    assert_eq!(confirmed.confirmed_until, END_OF_Q3_2024);
    drop(pic);
    assign_neurons(&test_env, alice, bob, 3);
    let pic = test_env.pic.borrow();
    pic.advance_time(Duration::from_millis(DAY_MS));
    tick_n_blocks(&pic, 50);

    let accumulated = |neuron_id: &NeuronId| {
        get_neuron_by_id(&pic, random_principal(), rewards, neuron_id)
            .unwrap()
            .accumulated_maturity
    };
    for neuron_id in &alice_neurons {
        assert_eq!(accumulated(neuron_id), 200_000);
    }
    for neuron_id in &bob_neurons {
        assert_eq!(accumulated(neuron_id), 100_000);
    }
}

/// 1.1.5 is the version on mainnet. Its wasm in `wasms` is built from the tag on macOS;
/// the module on mainnet (sha256 a1bc4898...) was built by CI on Linux from the same
/// source, so the state they write is the same.
#[test]
fn upgrade_from_1_1_5_keeps_the_state_and_sets_the_enforcement_start() {
    let user = random_principal();
    let test_env = RewardsTestEnvBuilder::new()
        .add_random_neurons(10)
        .add_token_ledger("ICP", &mut vec![], Nat::from(10_000u64))
        .add_token_ledger("OGY", &mut vec![], Nat::from(200_000u64))
        .add_token_ledger("GOLDAO", &mut vec![], Nat::from(100_000u64))
        .with_reward_pools(Nat::from(100_000_000_000u64))
        .add_users(vec![user])
        .with_rewards_wasm(wasms::REWARDS_V1_1_5.clone())
        .build();
    let rewards = test_env.rewards_canister_id;
    let mut neuron_ids: Vec<NeuronId> = test_env
        .neuron_data
        .values()
        .map(|neuron| neuron.id.clone().unwrap())
        .collect();
    neuron_ids.sort();

    // One sync with a maturity gain and one payout on 1.1.5.
    test_env.simulate_neuron_voting(2);
    let pic = test_env.pic.borrow();
    pic.advance_time(Duration::from_millis(DAY_MS)); // Wednesday 09:00
    tick_n_blocks(&pic, 50);
    pic.advance_time(Duration::from_millis(5 * HOUR_MS)); // 14:00
    tick_n_blocks(&pic, 40);
    pic.advance_time(Duration::from_millis(6 * MINUTE_MS));
    tick_n_blocks(&pic, 100);

    let neurons_before: Vec<_> = neuron_ids
        .iter()
        .map(|id| get_neuron_by_id(&pic, user, rewards, id).unwrap())
        .collect();
    assert!(neurons_before.iter().all(
        |neuron| neuron.accumulated_maturity == 100_000 && !neuron.rewarded_maturity.is_empty()
    ));
    let upgrade = |start: Option<u64>| {
        let result = upgrade_rewards_canister(&pic, rewards, &test_env.controller, start);
        tick_n_blocks(&pic, 5);
        result
    };
    let enforcement_start = || {
        get_participation_status(&pic, user, rewards, &StatusArgs { neuron_ids: vec![] })
            .enforcement_start
    };

    // 1.1.5 has no participation methods.
    let missing = pic.query_call(
        rewards,
        user,
        "get_participation_status",
        Encode!(&StatusArgs { neuron_ids: vec![] }).unwrap(),
    );
    assert_eq!(
        missing.unwrap_err().error_code,
        ErrorCode::CanisterMethodNotFound
    );

    // The upgrade keeps the neurons and sets the enforcement start.
    let start = now_ms(&pic) + DAY_MS;
    upgrade(Some(start)).unwrap();
    let neurons_after: Vec<_> = neuron_ids
        .iter()
        .map(|id| get_neuron_by_id(&pic, user, rewards, id).unwrap())
        .collect();
    assert_eq!(neurons_after, neurons_before);
    assert_eq!(get_all_neurons(&pic, user, rewards, &()), 10);
    assert_eq!(enforcement_start(), Some(start));

    // The upgrade fills the neuron index, so confirmations work right away and not
    // only after the next sync.
    let confirmed = confirm_participation(&pic, user, rewards, &()).unwrap();
    assert_eq!(confirmed.neuron_ids, neuron_ids);

    // A start in the past fails the upgrade, which keeps the running version and state.
    let error = upgrade(Some(now_ms(&pic) - 1)).unwrap_err();
    assert!(
        error.reject_message.contains("in the past"),
        "{}",
        error.reject_message
    );
    assert_eq!(enforcement_start(), Some(start));

    // Without the argument, and with the same start again, the start and the
    // confirmations stay.
    upgrade(None).unwrap();
    upgrade(Some(start)).unwrap();
    assert_eq!(enforcement_start(), Some(start));
    let status = get_participation_status(
        &pic,
        user,
        rewards,
        &StatusArgs {
            neuron_ids: neuron_ids.clone(),
        },
    );
    assert!(status
        .neurons
        .iter()
        .all(|neuron| neuron.confirmed_until == Some(confirmed.confirmed_until)));

    // Postponing the start to 1 September applies to the confirmations made so far:
    // made before the end of Q3, they are now valid until the end of Q4.
    upgrade(Some(END_OF_Q3_2024 - 30 * DAY_MS)).unwrap();
    let status = get_participation_status(&pic, user, rewards, &StatusArgs { neuron_ids });
    assert!(status
        .neurons
        .iter()
        .all(|neuron| neuron.confirmed_until == Some(END_OF_2024)));

    // A start more than a year ahead fails the upgrade.
    let error = upgrade(Some(now_ms(&pic) + 366 * DAY_MS)).unwrap_err();
    assert!(
        error.reject_message.contains("more than a year ahead"),
        "{}",
        error.reject_message
    );
    assert_eq!(enforcement_start(), Some(END_OF_Q3_2024 - 30 * DAY_MS));
}
