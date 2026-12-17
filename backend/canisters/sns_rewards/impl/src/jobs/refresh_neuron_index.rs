/*!
# Refresh of the neuron index after an install or upgrade

The daily sync keeps the index of neurons by principal up to date. After an install or
upgrade this job lists all neurons once, so that `confirm_participation` works within
minutes and not only after the next sync at 09:00 UTC. That matters right after the
upgrade that adds the index, whose state starts empty. It changes nothing but the index.
*/

use crate::state::{mutate_state, read_state};
use std::time::Duration;
use tracing::{error, info};

/// SNS governance returns at most 100 neurons per `list_neurons` call.
const PAGE_SIZE: u32 = 100;

pub fn start() {
    ic_cdk_timers::set_timer(Duration::ZERO, || ic_cdk::futures::spawn(run()));
}

async fn run() {
    let governance = read_state(|state| state.data.sns_governance_canister);
    let mut args = sns_governance_canister::list_neurons::Args {
        limit: PAGE_SIZE,
        start_page_at: None,
        of_principal: None,
    };
    let mut number_of_neurons = 0;

    loop {
        let response =
            match sns_governance_canister_c2c_client::list_neurons(governance, &args).await {
                Ok(response) => response,
                Err(error) => {
                    error!(
                        ?error,
                        number_of_neurons,
                        "Stopped refreshing the neuron index; the daily sync fills in the rest"
                    );
                    return;
                }
            };
        mutate_state(|state| {
            for neuron in &response.neurons {
                state.data.neuron_index.update(neuron);
            }
        });
        number_of_neurons += response.neurons.len();

        let last_id = response.neurons.last().and_then(|neuron| neuron.id.clone());
        match last_id {
            Some(last_id) if response.neurons.len() == PAGE_SIZE as usize => {
                args.start_page_at = Some(last_id);
            }
            _ => break,
        }
    }

    let number_of_principals = read_state(|state| state.data.neuron_index.number_of_principals());
    info!(
        number_of_neurons,
        number_of_principals, "Neuron index refreshed"
    );
}
