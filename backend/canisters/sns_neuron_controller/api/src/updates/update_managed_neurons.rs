use crate::neuron_type::NeuronType;
use candid::CandidType;
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::NeuronId;

/// Adds neurons to, or removes them from, the neurons of one SNS that the canister
/// manages. The jobs only fetch, claim and disburse the managed neurons; a neuron
/// that merely lists the canister among its principals is left alone.
#[derive(CandidType, Serialize, Deserialize, Clone, Debug)]
pub struct Args {
    pub neuron_type: NeuronType,
    pub add: Vec<NeuronId>,
    pub remove: Vec<NeuronId>,
}

#[derive(CandidType, Serialize, Deserialize, Debug)]
pub enum Response {
    /// The managed neurons of `neuron_type` after the change.
    Success(Vec<NeuronId>),
    InternalError(String),
}
