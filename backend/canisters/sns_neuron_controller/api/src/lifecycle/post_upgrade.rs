use bity_ic_types::BuildVersion;
use candid::{CandidType, Principal};
use serde::{Deserialize, Serialize};

#[derive(CandidType, Serialize, Deserialize, Debug)]
pub struct UpgradeArgs {
    pub version: BuildVersion,
    pub commit_hash: String,
    /// Replaces the principals that may call the governance methods (`manage_sns_neuron`,
    /// `stake_sns_neuron`, `update_managed_neurons` and the other
    /// `caller_is_governance_principal` methods). `None` (or the field left out) keeps the
    /// current list.
    #[serde(default)]
    pub authorized_principals: Option<Vec<Principal>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use candid::{Decode, Encode};

    #[test]
    fn an_upgrade_argument_without_principals_keeps_the_list() {
        // The upgrade argument as the deploy script sent it up to 1.0.10.
        #[derive(CandidType)]
        struct UpgradeArgsV1_0_10 {
            version: BuildVersion,
            commit_hash: String,
        }
        let bytes = Encode!(&UpgradeArgsV1_0_10 {
            version: BuildVersion::min(),
            commit_hash: "abc".to_string(),
        })
        .unwrap();

        let args = Decode!(&bytes, UpgradeArgs).unwrap();

        assert!(args.authorized_principals.is_none());
    }
}
