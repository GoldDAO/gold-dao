use crate::client::sns_neuron_controller::manage_sns_neuron;
use crate::sns_neuron_controller_suite::setup::test_setup_with_predefined_wtn_neurons;
use crate::utils::random_principal;
use candid::encode_one;
use sns_governance_canister::types::manage_neuron::{
    configure::Operation, AddNeuronPermissions, Command, Configure, StartDissolving,
};
use sns_governance_canister::types::NeuronPermissionList;
use sns_neuron_controller_api_canister::manage_sns_neuron::{Args, Response};
use sns_neuron_controller_api_canister::neuron_type::NeuronType;

fn wtn_command(neuron_id: Vec<u8>, command: Command) -> Args {
    Args {
        neuron_type: NeuronType::WTN,
        neuron_id,
        command,
    }
}

#[test]
fn test_manage_sns_neuron_fails_when_governance_refuses_the_command() {
    let test_env = test_setup_with_predefined_wtn_neurons();
    let pic = test_env.get_pic();
    let canister = test_env.sns_neuron_controller_id;
    let neuron_id = test_env.wtn_neuron_data[&0].id.clone().unwrap().id;

    // SNS governance carries out the command.
    let add_voter = wtn_command(
        neuron_id.clone(),
        Command::AddNeuronPermissions(AddNeuronPermissions {
            principal_id: Some(random_principal()),
            permissions_to_add: Some(NeuronPermissionList {
                permissions: vec![4], // Vote
            }),
        }),
    );
    let response = manage_sns_neuron(&pic, test_env.controller, canister, &add_voter);
    assert!(matches!(response, Response::Success(_)), "{response:?}");

    // SNS governance refuses the command: the test neuron is still vesting. The call
    // fails, as would a proposal that runs it.
    let start_dissolving = wtn_command(
        neuron_id,
        Command::Configure(Configure {
            operation: Some(Operation::StartDissolving(StartDissolving {})),
        }),
    );
    let error = pic
        .update_call(
            canister,
            test_env.controller,
            "manage_sns_neuron",
            encode_one(&start_dissolving).unwrap(),
        )
        .unwrap_err();
    assert!(
        error
            .reject_message
            .contains("SNS governance refused the neuron command"),
        "{error}"
    );

    // Callers that are not authorized are turned away.
    assert!(pic
        .update_call(
            canister,
            random_principal(),
            "manage_sns_neuron",
            encode_one(&add_voter).unwrap(),
        )
        .is_err());
}
