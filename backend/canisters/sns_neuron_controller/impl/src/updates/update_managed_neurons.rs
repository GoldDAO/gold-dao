use crate::guards::caller_is_governance_principal;
use crate::state::mutate_state;
use bity_ic_canister_tracing_macros::trace;
use ic_cdk::{query, update};
use sns_governance_canister::types::NeuronId;
pub use sns_neuron_controller_api_canister::update_managed_neurons::Args as UpdateManagedNeuronsArgs;
pub use sns_neuron_controller_api_canister::update_managed_neurons::Response as UpdateManagedNeuronsResponse;
use tracing::info;

/// SNS neuron IDs are 32 bytes (the neuron's subaccount).
const NEURON_ID_LENGTH: usize = 32;

#[query(guard = "caller_is_governance_principal", hidden = true)]
#[trace]
async fn update_managed_neurons_validate(args: UpdateManagedNeuronsArgs) -> Result<String, String> {
    validate_args(&args)?;
    serde_json::to_string_pretty(&args).map_err(|_| "invalid payload".to_string())
}

#[update(guard = "caller_is_governance_principal")]
#[trace]
fn update_managed_neurons(args: UpdateManagedNeuronsArgs) -> UpdateManagedNeuronsResponse {
    if let Err(error) = validate_args(&args) {
        return UpdateManagedNeuronsResponse::InternalError(error);
    }

    let managed = mutate_state(|s| {
        s.data.neuron_managers.update_managed_neurons(
            &args.neuron_type,
            args.add.clone(),
            args.remove.clone(),
        )
    });
    info!(
        neuron_type = ?args.neuron_type,
        add = ?args.add,
        remove = ?args.remove,
        managed = ?managed,
        "Managed neurons updated"
    );

    UpdateManagedNeuronsResponse::Success(managed)
}

fn validate_args(args: &UpdateManagedNeuronsArgs) -> Result<(), String> {
    if args.add.is_empty() && args.remove.is_empty() {
        return Err("Nothing to add or remove".to_string());
    }
    for neuron_id in args.add.iter().chain(args.remove.iter()) {
        validate_neuron_id(neuron_id)?;
    }
    if let Some(neuron_id) = args.add.iter().find(|id| args.remove.contains(id)) {
        return Err(format!("Neuron {neuron_id} is both added and removed"));
    }
    Ok(())
}

fn validate_neuron_id(neuron_id: &NeuronId) -> Result<(), String> {
    if neuron_id.id.len() == NEURON_ID_LENGTH {
        Ok(())
    } else {
        Err(format!(
            "Neuron ID {neuron_id} has {} bytes, expected {NEURON_ID_LENGTH}",
            neuron_id.id.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sns_neuron_controller_api_canister::neuron_type::NeuronType;

    fn id(byte: u8) -> NeuronId {
        NeuronId {
            id: vec![byte; NEURON_ID_LENGTH],
        }
    }

    fn args(add: Vec<NeuronId>, remove: Vec<NeuronId>) -> UpdateManagedNeuronsArgs {
        UpdateManagedNeuronsArgs {
            neuron_type: NeuronType::OGY,
            add,
            remove,
        }
    }

    #[test]
    fn accepts_32_byte_ids() {
        assert!(validate_args(&args(vec![id(1)], vec![id(2)])).is_ok());
        assert!(validate_args(&args(vec![], vec![id(2)])).is_ok());
    }

    #[test]
    fn refuses_empty_change() {
        assert!(validate_args(&args(vec![], vec![])).is_err());
    }

    #[test]
    fn refuses_ids_of_the_wrong_length() {
        let short = NeuronId { id: vec![1; 31] };
        let long = NeuronId { id: vec![1; 33] };
        assert!(validate_args(&args(vec![short], vec![])).is_err());
        assert!(validate_args(&args(vec![], vec![long])).is_err());
        assert!(validate_args(&args(vec![NeuronId { id: vec![] }], vec![])).is_err());
    }

    #[test]
    fn refuses_an_id_both_added_and_removed() {
        assert!(validate_args(&args(vec![id(1), id(2)], vec![id(2)])).is_err());
    }
}
