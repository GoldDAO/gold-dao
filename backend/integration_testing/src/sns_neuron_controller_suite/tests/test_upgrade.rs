use crate::sns_neuron_controller_suite::setup::default_test_setup;
use crate::utils::random_principal;
use crate::wasms::SNS_NEURON_CONTROLLER;
use bity_ic_types::BuildVersion;
use candid::{decode_one, encode_one, Principal};
use pocket_ic::PocketIc;
use sns_governance_canister::types::NeuronId;
use sns_neuron_controller_api_canister::neuron_type::NeuronType;
use sns_neuron_controller_api_canister::post_upgrade::UpgradeArgs;
use sns_neuron_controller_api_canister::update_managed_neurons::{
    Args as UpdateManagedNeuronsArgs, Response as UpdateManagedNeuronsResponse,
};
use sns_neuron_controller_api_canister::Args;

fn upgrade(
    pic: &PocketIc,
    canister: Principal,
    sender: Principal,
    principals: Option<Vec<Principal>>,
) {
    let args = Args::Upgrade(UpgradeArgs {
        version: BuildVersion::min(),
        commit_hash: "integration_testing".to_string(),
        authorized_principals: principals,
    });
    pic.upgrade_canister(
        canister,
        SNS_NEURON_CONTROLLER.clone(),
        encode_one(args).unwrap(),
        Some(sender),
    )
    .unwrap();
}

/// Whether `caller` may use a governance method.
fn is_authorized(pic: &PocketIc, canister: Principal, caller: Principal) -> bool {
    let args = UpdateManagedNeuronsArgs {
        neuron_type: NeuronType::WTN,
        add: vec![],
        remove: vec![NeuronId { id: vec![1; 32] }],
    };
    match pic.update_call(
        canister,
        caller,
        "update_managed_neurons",
        encode_one(args).unwrap(),
    ) {
        Ok(bytes) => matches!(
            decode_one(&bytes).unwrap(),
            UpdateManagedNeuronsResponse::Success(_)
        ),
        Err(_) => false,
    }
}

#[test]
fn test_upgrade_replaces_authorized_principals() {
    let test_env = default_test_setup();
    let pic = test_env.get_pic();
    let canister = test_env.sns_neuron_controller_id;
    let controller = test_env.controller;
    let new_principal = random_principal();

    assert!(is_authorized(&pic, canister, controller));
    assert!(!is_authorized(&pic, canister, new_principal));

    // Left out, the list stays as it is.
    upgrade(&pic, canister, controller, None);
    assert!(is_authorized(&pic, canister, controller));
    assert!(!is_authorized(&pic, canister, new_principal));

    // Given, it replaces the list.
    upgrade(&pic, canister, controller, Some(vec![new_principal]));
    assert!(!is_authorized(&pic, canister, controller));
    assert!(is_authorized(&pic, canister, new_principal));
}
