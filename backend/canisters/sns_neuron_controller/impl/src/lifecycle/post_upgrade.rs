use crate::lifecycle::init_canister;
use crate::memory::get_upgrades_memory;
// use crate::migrations::types::state::RuntimeStateV0;
use crate::state::RuntimeState;
use bity_ic_canister_logger::LogEntry;
use bity_ic_canister_tracing_macros::trace;
use bity_ic_stable_memory::get_reader;
use ic_cdk_macros::post_upgrade;
use sns_neuron_controller_api_canister::neuron_type::NeuronType;
pub use sns_neuron_controller_api_canister::Args;
use tracing::info;
use utils::env::Environment;

#[post_upgrade]
#[trace]
fn post_upgrade(args: Args) {
    match args {
        Args::Init(_) =>
            panic!(
                "Cannot upgrade the canister with an Init argument. Please provide an Upgrade argument."
            ),
        Args::Upgrade(upgrade_args) => {
            let memory = get_upgrades_memory();
            let reader = get_reader(&memory);

            // uncomment these lines if you want to do a normal upgrade
            let (mut state, logs, traces): (RuntimeState, Vec<LogEntry>, Vec<LogEntry>) = bity_ic_serializer
                ::deserialize(reader)
                .unwrap();

            state.data.neuron_managers.ogy.ogy_rewards_threshold = 10_000_000_000_000_u64.into(); // 100_000 OGY

            // uncomment these lines if you want to do an upgrade with migration
            // let (runtime_state_v0, logs, traces): (
            //     RuntimeStateV0,
            //     Vec<LogEntry>,
            //     Vec<LogEntry>,
            // ) = bity_ic_serializer::deserialize(reader).unwrap();
            // let mut state = RuntimeState::from(runtime_state_v0);

            state.env.set_version(upgrade_args.version);
            state.env.set_commit_hash(upgrade_args.commit_hash);

            bity_ic_canister_logger::init_with_logs(state.env.is_test_mode(), logs, traces);

            if let Some(principals) = upgrade_args.authorized_principals {
                info!(
                    old = ?state.data.authorized_principals,
                    new = ?principals,
                    "Replacing the authorized principals"
                );
                state.data.authorized_principals = principals;
            }

            if !state.data.managed_neurons_initialized {
                let canister_id = state.env.canister_id();
                state
                    .data
                    .neuron_managers
                    .init_managed_neurons_from_fetched(canister_id);
                state.data.managed_neurons_initialized = true;
                info!(
                    ogy = ?state.data.neuron_managers.managed_neuron_ids(&NeuronType::OGY),
                    wtn = ?state.data.neuron_managers.managed_neuron_ids(&NeuronType::WTN),
                    "Managed neurons set from the neurons this canister claimed"
                );
            }

            init_canister(state);

            info!(version = %upgrade_args.version, "Post-upgrade complete");
        }
    }
}
