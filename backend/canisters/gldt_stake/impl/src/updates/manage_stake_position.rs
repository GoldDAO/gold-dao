use bity_ic_canister_tracing_macros::trace;
pub use gldt_stake_api_canister::manage_stake_position::Response as ManageStakePositionResponse;
use gldt_stake_common::manage_stake_position_interface::GeneralError;
pub use gldt_stake_common::manage_stake_position_interface::ManageStakePositionArgs;
use gldt_stake_common::manage_stake_position_interface::ManageStakePositionError;
use ic_cdk::update;

pub const STAKING_CLOSED: &str = "GLDT staking is closed. Every stake and its rewards are sent back to the owner's wallet; see get_shutdown_status.";

/// GLDT staking is closed, so no action on a position is possible any more.
#[update]
#[trace]
fn manage_stake_position(_args: ManageStakePositionArgs) -> ManageStakePositionResponse {
    Err(ManageStakePositionError::GeneralError(
        GeneralError::CallError(STAKING_CLOSED.to_string()),
    ))
}
