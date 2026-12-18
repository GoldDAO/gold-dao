use candid::Nat;

use self::setup::{SNCTestEnv, SNCTestEnvBuilder};

pub mod setup;
pub mod setup_ledger;
pub mod setup_rewards;
pub mod setup_sns_neuron_controller;

pub fn default_test_setup() -> SNCTestEnv {
    SNCTestEnvBuilder::new()
        .add_token_ledger("ICP", &mut vec![], Nat::from(10_000u64))
        .add_token_ledger("OGY", &mut vec![], Nat::from(200_000u64))
        .add_token_ledger("GLDGov", &mut vec![], Nat::from(100_000u64))
        .build()
}

pub fn test_setup_with_predefined_wtn_neurons() -> SNCTestEnv {
    SNCTestEnvBuilder::new()
        .with_other_user_neuron_data()
        .add_token_ledger("ICP", &mut vec![], Nat::from(10_000u64))
        .add_token_ledger("OGY", &mut vec![], Nat::from(200_000u64))
        .add_token_ledger("GLDGov", &mut vec![], Nat::from(100_000u64))
        .build()
}

/// One OGY neuron the controller canister manages, plus `foreign_neurons` OGY neurons of
/// other owners that list the controller canister as an additional principal.
pub fn test_setup_with_foreign_ogy_neurons(foreign_neurons: usize) -> SNCTestEnv {
    SNCTestEnvBuilder::new()
        .with_neuron_data()
        .with_foreign_ogy_neurons(foreign_neurons)
        .add_token_ledger("ICP", &mut vec![], Nat::from(10_000u64))
        .add_token_ledger("OGY", &mut vec![], Nat::from(200_000u64))
        .add_token_ledger("GLDGov", &mut vec![], Nat::from(100_000u64))
        .build()
}

pub fn test_setup_with_predefined_ogy_neurons() -> SNCTestEnv {
    SNCTestEnvBuilder::new()
        .with_neuron_data()
        .add_token_ledger("ICP", &mut vec![], Nat::from(10_000u64))
        .add_token_ledger("OGY", &mut vec![], Nat::from(200_000u64))
        .add_token_ledger("GLDGov", &mut vec![], Nat::from(100_000u64))
        .build()
}
