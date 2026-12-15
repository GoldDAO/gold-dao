use bity_ic_canister_logger::LogEntry;
use bity_ic_canister_tracing_macros::trace;
use bity_ic_stable_memory::get_reader;
use ic_cdk_macros::post_upgrade;
use sns_rewards_api_canister::Args;
use tracing::info;
use utils::env::Environment;

use crate::{
    memory::get_upgrades_memory, migrations::types::state::RuntimeStateV0, state::RuntimeState,
};

use super::init_canister;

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

            // uncomment these lines if you want to do an upgrade with migration
            // let (runtime_state_v0, logs, traces): (
            //     RuntimeStateV0,
            //     Vec<LogEntry>,
            //     Vec<LogEntry>,
            // ) = bity_ic_serializer::deserialize(reader).unwrap();
            // let mut state = RuntimeState::from(runtime_state_v0);

            // state.data.tokens.insert(types::TokenSymbol::GLDT, types::TokenSymbol::GLDT.get_token_info(state.env.is_test_mode()));

            state.env.set_version(upgrade_args.version);
            state.env.set_commit_hash(upgrade_args.commit_hash);

            // no job of the previous version runs on after an upgrade, so a distribution
            // flag that is still set is stale
            state.data.reward_distribution_in_progress = Some(false);
            state.data.gldt_distribution_in_progress = Some(false);

            if let Some(start) = upgrade_args.participation_enforcement_start {
                let now = state.env.now();
                // a trap here fails the upgrade and keeps the previous version and state
                if let Err(error) = state.data.participation.set_enforcement_start(start, now) {
                    panic!("{error}");
                }
                info!(start, "Participation enforcement start set");
            }

            // End migrations
            bity_ic_canister_logger::init_with_logs(state.env.is_test_mode(), logs, traces);
            init_canister(state);

            info!(version = %upgrade_args.version, "Post-upgrade complete");
        }
    }
}
