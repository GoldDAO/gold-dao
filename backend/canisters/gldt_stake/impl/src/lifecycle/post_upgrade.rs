use crate::state::replace_icrc3;
use gldt_stake_common::shutdown::Shutdown;
use bity_ic_canister_time::timestamp_millis;
use crate::{memory::get_upgrades_memory, state::RuntimeState};
// use crate::migrations::types::state::RuntimeStateV0;
use bity_ic_canister_logger::LogEntry;
use bity_ic_canister_tracing_macros::trace;
use bity_ic_icrc3::icrc3::ICRC3;
use bity_ic_stable_memory::get_reader;
pub use gldt_stake_api_canister::Args;
use ic_cdk_macros::post_upgrade;
use tracing::info;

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
            let (mut state, logs, traces, icrc3): (RuntimeState, Vec<LogEntry>, Vec<LogEntry>, ICRC3) = bity_ic_serializer
                ::deserialize(reader)
                .unwrap();

            // uncomment these lines if you want to do an upgrade with migration
            // let (runtime_state_v0, logs, traces, icrc3): (RuntimeStateV0, Vec<LogEntry>, Vec<LogEntry>, ICRC3) = bity_ic_serializer
            //     ::deserialize(reader)
            //     .unwrap();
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

            if state.data.shutdown.is_none() {
                info!("Closing GLDT staking: every position will be paid out");
                state.data.shutdown = Some(Shutdown::new(timestamp_millis()));
            }

            // The ICRC-3 archive job is not started: it holds the log across calls, and the
            // payouts log to it after each transfer.
            init_canister(state);
            replace_icrc3(icrc3);

            info!(version = %upgrade_args.version, "Post-upgrade complete");
        }
    }
}
