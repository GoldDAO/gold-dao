use candid::CandidType;
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::NeuronId;
use types::{NeuronInfo, TimestampMillis};

/// The most entries one call returns; a `size` of `None` means 100.
pub const MAX_SIZE: usize = 1_000;

#[derive(CandidType, Serialize, Deserialize, Debug)]
pub struct Args {
    pub neuron_id: NeuronId,
    pub size: Option<usize>,
}

pub type Response = Vec<(TimestampMillis, NeuronInfo)>;
