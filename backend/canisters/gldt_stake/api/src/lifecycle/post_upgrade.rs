use bity_ic_types::BuildVersion;
use candid::{CandidType, Principal};
use serde::{Deserialize, Serialize};

#[derive(CandidType, Serialize, Deserialize, Debug)]
pub struct UpgradeArgs {
    pub version: BuildVersion,
    pub commit_hash: String,
    /// Replaces the principals that may call the governance methods (`manage_sns_neuron`,
    /// `manual_token_transfer` and the other `caller_is_governance_principal` methods).
    /// `None` (or the field left out) keeps the current list.
    #[serde(default)]
    pub authorized_principals: Option<Vec<Principal>>,
}
