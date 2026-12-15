use candid::Nat;

use self::setup::{mainnet_icrc3_constants, GldtStakeTestEnv, GldtStakeTestEnvBuilder};
use crate::wasms::GLDT_STAKE_V1_0_19;

pub mod setup;
pub mod setup_gldt_stake;
pub mod setup_ledger;
pub mod setup_rewards;

fn builder() -> GldtStakeTestEnvBuilder {
    GldtStakeTestEnvBuilder::new()
        .add_token_ledger("ICP", &mut vec![], Nat::from(10_000u64))
        .add_token_ledger("OGY", &mut vec![], Nat::from(200_000u64))
        .add_token_ledger("GOLDAO", &mut vec![], Nat::from(100_000u64))
        .add_token_ledger("GLDT", &mut vec![], Nat::from(10_000_000u64))
        .add_token_ledger("WTN", &mut vec![], Nat::from(1_000_000u64))
}

pub fn default_test_setup() -> GldtStakeTestEnv {
    builder().build()
}

/// Installs gldt_stake 1.0.19, the version on mainnet before staking closed, with the ICRC-3
/// limits mainnet uses, so a test can build up stakes and rewards and then upgrade.
pub fn v1_0_19_test_setup() -> GldtStakeTestEnv {
    builder()
        .with_gldt_stake_wasm(GLDT_STAKE_V1_0_19.clone())
        .with_icrc3_constants(mainnet_icrc3_constants())
        .build()
}
