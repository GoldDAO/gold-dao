use crate::state::read_state;
pub use gldt_stake_api_canister::get_shutdown_status::Response as GetShutdownStatusResponse;
use ic_cdk::query;

/// The payouts that close GLDT staking and their state.
#[query]
fn get_shutdown_status() -> GetShutdownStatusResponse {
    read_state(|s| s.data.shutdown.clone())
}
