use candid::CandidType;
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::NeuronId;
use types::TimestampMillis;

pub type Args = ();

pub type Response = Result<ConfirmParticipationSuccess, ConfirmParticipationError>;

#[derive(CandidType, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ConfirmParticipationSuccess {
    /// Every neuron on which the caller has a permission. All of them are confirmed.
    pub neuron_ids: Vec<NeuronId>,
    /// End of the confirmation, in milliseconds since the Unix epoch.
    pub confirmed_until: TimestampMillis,
}

#[derive(CandidType, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum ConfirmParticipationError {
    AnonymousCaller,
    /// Confirmations open once an enforcement start is set.
    NotActive,
    /// Another confirmation by the same caller is still running.
    AlreadyInProgress,
    /// The caller confirmed a few minutes ago. Each call costs cycles, so a caller
    /// can call again only from `retry_at` on.
    RateLimited {
        retry_at: TimestampMillis,
    },
    /// The caller has no permission on any neuron. Add it to a neuron as a hotkey first.
    NoNeurons,
    InternalError(String),
}
