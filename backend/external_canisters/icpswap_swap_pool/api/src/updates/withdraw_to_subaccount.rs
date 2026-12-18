use crate::ICPSwapResult;
use candid::{CandidType, Nat};
use serde::Deserialize;

#[derive(CandidType, Deserialize)]
pub struct Args {
    pub token: String,
    pub amount: Nat,
    pub fee: Nat,
    pub subaccount: Vec<u8>,
}

pub type Response = ICPSwapResult<Nat>;
