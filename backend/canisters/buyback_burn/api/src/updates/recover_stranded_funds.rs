use candid::CandidType;
use serde::{Deserialize, Serialize};

#[derive(CandidType, Serialize, Deserialize, Clone, Debug, Default)]
pub struct Args {
    // Jobs whose pools to recover funds from, all jobs when None.
    pub exchange_job_ids: Option<Vec<u128>>,
}

#[derive(CandidType, Serialize, Deserialize, Debug)]
pub enum Response {
    // The recovery runs in the background, see the metrics for its outcome.
    Started,
}
