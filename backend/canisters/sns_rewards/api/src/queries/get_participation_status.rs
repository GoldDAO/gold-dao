use candid::CandidType;
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::NeuronId;
use types::TimestampMillis;

/// The most neuron IDs one call accepts.
pub const MAX_NEURON_IDS: usize = 500;

#[derive(CandidType, Serialize, Deserialize, Debug, Clone)]
pub struct Args {
    /// At most `MAX_NEURON_IDS`; a longer list is rejected.
    pub neuron_ids: Vec<NeuronId>,
}

/// All times are in milliseconds since the Unix epoch.
#[derive(CandidType, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub now: TimestampMillis,
    /// When unconfirmed neurons start to lose rewards. `None` while it is not set:
    /// then every neuron earns in full and confirmations are not open yet.
    pub enforcement_start: Option<TimestampMillis>,
    /// Until when a confirmation made now would be valid, `None` while confirmations
    /// are not open.
    pub confirmation_valid_until: Option<TimestampMillis>,
    /// How long it takes for the rewards of an expired neuron to fall to zero.
    pub decay_period_ms: u64,
    pub neurons: Vec<NeuronParticipation>,
}

#[derive(CandidType, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct NeuronParticipation {
    pub neuron_id: NeuronId,
    pub confirmed_until: Option<TimestampMillis>,
    /// When the neuron's rewards start to fall, `None` while no enforcement start is set.
    pub expires_at: Option<TimestampMillis>,
    /// Share of the neuron's maturity gain that counts towards rewards right now,
    /// in basis points (10_000 is 100%).
    pub reward_share_bps: u16,
    /// Whether the neuron met the conditions for rewards at the last daily update: a
    /// dissolve delay of at least 730 days and not dissolving. A neuron that didn't
    /// earns nothing, confirmed or not, and its confirmation changes nothing until it
    /// meets them.
    pub reward_eligible: bool,
}
