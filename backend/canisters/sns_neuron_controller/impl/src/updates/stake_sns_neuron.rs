use crate::guards::caller_is_governance_principal;
use crate::state::{mutate_state, read_state};
use crate::types::neuron_manager::NeuronManager;
use bity_ic_canister_tracing_macros::trace;
use ic_cdk::{query, update};
pub use sns_neuron_controller_api_canister::stake_sns_neuron::Args as StakeSnsNeuronArgs;
pub use sns_neuron_controller_api_canister::stake_sns_neuron::Response as StakeSnsNeuronResponse;
use tracing::{error, info};

#[query(guard = "caller_is_governance_principal", hidden = true)]
#[trace]
async fn stake_sns_neuron_validate(args: StakeSnsNeuronArgs) -> Result<String, String> {
    serde_json::to_string_pretty(&args).map_err(|_| "invalid payload".to_string())
}

#[update(guard = "caller_is_governance_principal")]
#[trace]
async fn stake_sns_neuron(args: StakeSnsNeuronArgs) -> StakeSnsNeuronResponse {
    match stake_sns_neuron_impl(args).await {
        Ok(neuron_id) => StakeSnsNeuronResponse::Success(neuron_id),
        Err(error) => {
            error!(error);
            StakeSnsNeuronResponse::InternalError(error)
        }
    }
}

async fn stake_sns_neuron_impl(args: StakeSnsNeuronArgs) -> Result<Vec<u8>, String> {
    let manager = read_state(|s| {
        s.data
            .neuron_managers
            .get_neuron_manager(args.neuron_type.clone())
    })
    .ok_or_else(|| "Neuron manager not found".to_string())?;

    let neuron_id = manager.stake_sns_neuron(args.amount).await?;

    // The canister holds the neuron from here on, so it is managed even if raising the
    // dissolve delay fails below.
    let managed = mutate_state(|s| {
        s.data.neuron_managers.update_managed_neurons(
            &args.neuron_type,
            vec![neuron_id.clone()],
            vec![],
        )
    });
    info!(neuron_type = ?args.neuron_type, %neuron_id, managed = managed.len(), "Staked a neuron, now managed");

    if let Some(additional_dissolve_delay_seconds) = args.add_disolve_delay {
        manager
            .increase_dissolve_delay(&neuron_id, additional_dissolve_delay_seconds)
            .await
            .map_err(|e| {
                format!(
                    "Neuron {neuron_id} was staked and is managed, but its dissolve delay was not increased: {e}"
                )
            })?;
    }

    Ok(neuron_id.id)
}
