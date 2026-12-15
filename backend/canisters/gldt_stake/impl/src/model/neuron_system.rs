use crate::state::{mutate_state, read_state};
use candid::Principal;
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::governance_error::ErrorType;
use sns_governance_canister::types::{
    get_neuron_response, GetNeuron, GetNeuronResponse, Neuron, NeuronId,
};
use tracing::error;
use tracing::info;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct NeuronSystem {
    pub neurons: Vec<Neuron>,
}

impl NeuronSystem {
    pub fn new(neurons: Vec<Neuron>) -> Self {
        NeuronSystem { neurons }
    }

    pub fn set_neurons(&mut self, neurons: Vec<Neuron>) {
        self.neurons = neurons;
    }

    pub fn get_neurons(&self) -> Vec<Neuron> {
        self.neurons.clone()
    }
}

// AsRef for immutable access to the slice of neurons
impl AsRef<[Neuron]> for NeuronSystem {
    fn as_ref(&self) -> &[Neuron] {
        &self.neurons
    }
}

// AsMut for mutable access to the slice of neurons
impl AsMut<[Neuron]> for NeuronSystem {
    fn as_mut(&mut self) -> &mut [Neuron] {
        &mut self.neurons
    }
}

/// Reads a neuron the canister already holds. `Ok(None)` when governance no longer knows it.
async fn fetch_neuron(
    sns_governance_canister_id: Principal,
    neuron_id: &NeuronId,
) -> Result<Option<Neuron>, String> {
    let args = GetNeuron {
        neuron_id: Some(neuron_id.clone()),
    };
    match sns_governance_canister_c2c_client::get_neuron(sns_governance_canister_id, &args).await
    {
        Ok(GetNeuronResponse {
            result: Some(get_neuron_response::Result::Neuron(neuron)),
        }) => Ok(Some(neuron)),
        Ok(GetNeuronResponse {
            result: Some(get_neuron_response::Result::Error(error)),
        }) if error.error_type == ErrorType::NotFound as i32 => Ok(None),
        Ok(GetNeuronResponse {
            result: Some(get_neuron_response::Result::Error(error)),
        }) => Err(format!("get_neuron failed: {error:?}")),
        Ok(GetNeuronResponse { result: None }) => Err("get_neuron returned nothing".to_string()),
        Err(e) => Err(format!("get_neuron call failed: {e:?}")),
    }
}

/// Refreshes the neurons the canister holds, one `get_neuron` call each, instead of listing
/// the neurons of its principal.
pub async fn sync_neurons() -> Result<(), String> {
    info!("SYNC NEURONS :: start");
    let (sns_governance_canister_id, neuron_ids) = read_state(|s| {
        (
            s.data.goldao_sns_governance_canister_id,
            s.data
                .neuron_system
                .neurons
                .iter()
                .filter_map(|neuron| neuron.id.clone())
                .collect::<Vec<NeuronId>>(),
        )
    });

    let mut neurons = Vec::with_capacity(neuron_ids.len());
    for neuron_id in &neuron_ids {
        match fetch_neuron(sns_governance_canister_id, neuron_id).await {
            Ok(Some(neuron)) => neurons.push(neuron),
            Ok(None) => info!("SYNC NEURONS :: neuron {neuron_id} no longer exists, dropping it"),
            Err(e) => {
                error!("SYNC NEURONS :: {e}");
                return Err(e);
            }
        }
    }

    mutate_state(|s| s.data.neuron_system.set_neurons(neurons));
    info!("SYNC NEURONS :: neuron data synced successfully");
    Ok(())
}
