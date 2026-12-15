use candid::{CandidType, Principal};
use serde::{Deserialize, Serialize};

#[derive(CandidType, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AvailabilityState {
    pub available: bool,
    #[serde(rename = "whiteList")]
    pub white_list: Vec<Principal>,
}

pub type Args = ();
pub type Response = AvailabilityState;
