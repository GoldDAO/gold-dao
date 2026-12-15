use crate::types::{GovernanceError, NeuronInfo};

pub type Args = u64;
pub type Response = Result<NeuronInfo, GovernanceError>;
