use candid::CandidType;
use serde::{Deserialize, Serialize};

#[derive(CandidType, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolMode {
    Normal,
    WithdrawOnly,
}

pub type Args = ();
pub type Response = PoolMode;
