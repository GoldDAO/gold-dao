use bity_ic_types::BuildVersion;
use candid::CandidType;
use serde::{Deserialize, Serialize};
use types::TimestampMillis;

#[derive(CandidType, Serialize, Deserialize, Debug)]
pub struct UpgradeArgs {
    pub version: BuildVersion,
    pub commit_hash: String,
    /// When unconfirmed neurons start to lose rewards (SNS proposal 428), in
    /// milliseconds since the Unix epoch. Leave it out to keep the current value.
    pub participation_enforcement_start: Option<TimestampMillis>,
}
