use crate::guards::caller_is_governance_principal;
use crate::state::read_state;
use crate::types::neuron_manager::NeuronConfig;
use bity_ic_canister_tracing_macros::trace;
use ic_cdk::query;
use ic_cdk::update;
use sns_governance_canister::types::{
    manage_neuron::Command, manage_neuron_response, ManageNeuron,
};
pub use sns_neuron_controller_api_canister::manage_sns_neuron::Args as ManageSnsNeuronArgs;
pub use sns_neuron_controller_api_canister::manage_sns_neuron::Response as ManageSnsNeuronResponse;
use tracing::{error, info};
use types::CanisterId;

#[query(guard = "caller_is_governance_principal", hidden = true)]
#[trace]
async fn manage_sns_neuron_validate(args: ManageSnsNeuronArgs) -> Result<String, String> {
    serde_json::to_string_pretty(&args).map_err(|_| "invalid payload".to_string())
}

/// Fails (traps) when the command fails, so that the proposal that ran it fails too: SNS
/// governance only looks at whether a generic function call was rejected, not at its reply.
#[update(guard = "caller_is_governance_principal")]
#[trace]
async fn manage_sns_neuron(args: ManageSnsNeuronArgs) -> ManageSnsNeuronResponse {
    let canister_id = read_state(|state| {
        state
            .data
            .neuron_managers
            .get_neuron_manager(args.neuron_type)
            .unwrap()
            .get_sns_governance_canister_id()
    });

    match manage_sns_neuron_impl(canister_id, args.neuron_id, args.command).await {
        Ok(ok) => ManageSnsNeuronResponse::Success(ok),
        Err(err) => ic_cdk::trap(err),
    }
}

pub(crate) async fn manage_sns_neuron_impl(
    canister_id: CanisterId,
    neuron_id: Vec<u8>,
    command: Command,
) -> Result<String, String> {
    let args = ManageNeuron {
        subaccount: neuron_id,
        command: Some(command),
    };

    let response = sns_governance_canister_c2c_client::manage_neuron(canister_id, &args)
        .await
        .map_err(|e| {
            let error_message = format!("Failed to execute a neuron command: {e:?}");
            error!("{error_message}");
            error_message
        })?;

    match response.command {
        Some(manage_neuron_response::Command::Error(e)) => {
            let error_message = format!(
                "SNS governance refused the neuron command: {} (error type {})",
                e.error_message, e.error_type
            );
            error!("{error_message}");
            Err(error_message)
        }
        Some(command) => {
            info!("Successfully executed a neuron command: {command:?}");
            Ok(format!(
                "Successfully executed a neuron command: {command:?}"
            ))
        }
        None => {
            let error_message =
                "SNS governance answered the neuron command without a result".to_string();
            error!("{error_message}");
            Err(error_message)
        }
    }
}
