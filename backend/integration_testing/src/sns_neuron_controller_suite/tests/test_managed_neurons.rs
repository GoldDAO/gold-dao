use crate::client::icrc1::client::{balance_of, transfer};
use crate::client::sns_neuron_controller::{list_neurons, update_managed_neurons};
use crate::sns_neuron_controller_suite::setup::setup::FOREIGN_OGY_NEURON_START;
use crate::sns_neuron_controller_suite::setup::test_setup_with_foreign_ogy_neurons;
use crate::utils::{random_principal, tick_n_blocks};
use candid::{encode_one, Nat};
use icrc_ledger_types::icrc1::account::Account;
use sns_governance_canister::types::{ListNeurons, NeuronId};
use sns_neuron_controller_api_canister::neuron_type::NeuronType;
use sns_neuron_controller_api_canister::update_managed_neurons::{
    Args as UpdateManagedNeuronsArgs, Response as UpdateManagedNeuronsResponse,
};
use std::time::Duration;

// More than SNS governance returns from list_neurons for one principal (100).
const FOREIGN_NEURONS: usize = 101;
const OGY_FEE: u128 = 200_000;
const REWARD: u128 = 300_000_000_000_000; // above the 1_000_000 OGY threshold

fn ids(neurons: &[sns_governance_canister::types::Neuron]) -> Vec<NeuronId> {
    neurons.iter().filter_map(|n| n.id.clone()).collect()
}

#[test]
fn test_process_ogy_neurons_handles_only_managed_neurons() {
    let test_env = test_setup_with_foreign_ogy_neurons(FOREIGN_NEURONS);
    let pic = test_env.get_pic();
    let controller_canister = test_env.sns_neuron_controller_id;
    let ogy_ledger = test_env.ogy_sns_test_env.ledger_id;
    let ogy_governance = test_env.ogy_sns_test_env.governance_id;

    // 102 neurons list the controller canister; SNS governance returns 100 of them.
    let listed = crate::client::sns_governance::list_neurons(
        &pic,
        test_env.controller,
        ogy_governance,
        &ListNeurons {
            limit: 100,
            start_page_at: None,
            of_principal: Some(controller_canister),
        },
    );
    assert_eq!(listed.neurons.len(), 100);

    let managed_id = test_env.ogy_neuron_data[&0].id.clone().unwrap();
    let foreign_id = test_env.ogy_neuron_data[&FOREIGN_OGY_NEURON_START]
        .id
        .clone()
        .unwrap();
    let rewards_account = |neuron_id: &NeuronId| Account {
        owner: test_env.ogy_rewards_canister_id,
        subaccount: Some(neuron_id.clone().into()),
    };
    let gld_rewards_account = Account {
        owner: test_env.gld_rewards_canister_id,
        subaccount: None,
    };

    for neuron_id in [&managed_id, &foreign_id] {
        transfer(
            &pic,
            ogy_governance,
            ogy_ledger,
            None,
            rewards_account(neuron_id),
            REWARD,
        )
        .unwrap();
    }
    let initial_gld_rewards = balance_of(&pic, ogy_ledger, gld_rewards_account);

    pic.advance_time(Duration::from_secs(24 * 60 * 60));
    tick_n_blocks(&pic, 20);

    // The job ran through: the managed neuron's rewards reached Gold DAO's rewards canister.
    assert_eq!(
        balance_of(&pic, ogy_ledger, rewards_account(&managed_id)),
        Nat::from(0u8)
    );
    assert_eq!(
        balance_of(&pic, ogy_ledger, gld_rewards_account) - initial_gld_rewards.clone(),
        Nat::from(REWARD - 2 * OGY_FEE)
    );
    // The foreign neuron was not touched.
    assert_eq!(
        balance_of(&pic, ogy_ledger, rewards_account(&foreign_id)),
        Nat::from(REWARD)
    );
    let neurons = list_neurons(&pic, test_env.controller, controller_canister, &());
    assert_eq!(ids(&neurons.neurons.ogy_neurons), vec![managed_id.clone()]);

    // Only governance changes the managed neurons.
    let args = UpdateManagedNeuronsArgs {
        neuron_type: NeuronType::OGY,
        add: vec![foreign_id.clone()],
        remove: vec![],
    };
    assert!(pic
        .update_call(
            controller_canister,
            random_principal(),
            "update_managed_neurons",
            encode_one(&args).unwrap(),
        )
        .is_err());

    // A neuron taken off the managed neurons is left alone from then on.
    let response = update_managed_neurons(
        &pic,
        test_env.controller,
        controller_canister,
        &UpdateManagedNeuronsArgs {
            neuron_type: NeuronType::OGY,
            add: vec![],
            remove: vec![managed_id.clone()],
        },
    );
    match response {
        UpdateManagedNeuronsResponse::Success(managed) => assert!(managed.is_empty()),
        UpdateManagedNeuronsResponse::InternalError(error) => panic!("{error}"),
    }
    let neurons = list_neurons(&pic, test_env.controller, controller_canister, &());
    assert!(neurons.neurons.ogy_neurons.is_empty());

    transfer(
        &pic,
        ogy_governance,
        ogy_ledger,
        None,
        rewards_account(&managed_id),
        REWARD,
    )
    .unwrap();
    let gld_rewards_before = balance_of(&pic, ogy_ledger, gld_rewards_account);

    pic.advance_time(Duration::from_secs(24 * 60 * 60));
    tick_n_blocks(&pic, 20);

    assert_eq!(
        balance_of(&pic, ogy_ledger, rewards_account(&managed_id)),
        Nat::from(REWARD)
    );
    assert_eq!(
        balance_of(&pic, ogy_ledger, rewards_account(&foreign_id)),
        Nat::from(REWARD)
    );
    assert_eq!(
        balance_of(&pic, ogy_ledger, gld_rewards_account),
        gld_rewards_before
    );
}
