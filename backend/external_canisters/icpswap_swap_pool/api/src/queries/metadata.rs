use crate::ICPSwapResult;
use candid::{CandidType, Nat};
use serde::{Deserialize, Serialize};

#[derive(CandidType, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub address: String,
    pub standard: String,
}

// Only the fields that are used; candid skips the other fields of the pool's
// metadata record.
#[derive(CandidType, Serialize, Deserialize, Clone, Debug)]
pub struct PoolMetadata {
    pub fee: Nat,
    pub token0: Token,
    pub token1: Token,
}

pub type Args = ();
pub type Response = ICPSwapResult<PoolMetadata>;
