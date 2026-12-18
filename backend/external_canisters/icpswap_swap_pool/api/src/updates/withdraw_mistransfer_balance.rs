use crate::metadata::Token;
use crate::ICPSwapResult;
use candid::Nat;

// Returns what sits in the pool's subaccount for the caller (a transfer that
// was never credited by a deposit) to the caller.
pub type Args = Token;
pub type Response = ICPSwapResult<Nat>;
