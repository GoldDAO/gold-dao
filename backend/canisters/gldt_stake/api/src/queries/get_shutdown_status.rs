use gldt_stake_common::shutdown::Shutdown;

pub type Args = ();
/// `None` only on a canister that never ran a version with the closing.
pub type Response = Option<Shutdown>;
