use sns_governance_canister::types::NeuronId;
use types::{NeuronInfo, TimestampMillis};

/// The most entries one call returns; `None` means 100.
pub const MAX_SIZE: usize = 1_000;

pub type Args = Option<usize>;
pub type Response = Vec<((NeuronId, TimestampMillis), NeuronInfo)>;
