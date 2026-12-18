use crate::client::gldt_stake::icrc3_get_properties;
use crate::client::gldt_stake::icrc3_supported_block_types;
use crate::gldt_stake_suite::setup::{default_test_setup, setup::GldtStakeTestEnv};
use candid::Nat;

#[test]
fn test_icrc3_supported_block_types() {
    // --- Setup test environment ---
    let mut test_env = default_test_setup();
    println!("test_env: {:?}", test_env.gldt_stake_canister_id);

    let GldtStakeTestEnv {
        ref mut pic,
        controller,
        gldt_stake_canister_id,
        ..
    } = test_env;
    let pic = &pic.borrow();

    // Get supported block types
    let block_types = icrc3_supported_block_types(pic, controller, gldt_stake_canister_id, &());

    // Verify all expected block types are present
    let expected_types = vec![
        "add_stake",
        "claim_rewards",
        "dissolve_instantly",
        "start_dissolving",
        "withdraw",
    ];

    assert!(
        block_types.len() >= expected_types.len(),
        "Expected at least {} block types, got {}",
        expected_types.len(),
        block_types.len()
    );

    for expected_type in expected_types {
        let found = block_types.iter().any(|bt| bt.block_type == expected_type);
        assert!(
            found,
            "Expected block type '{}' not found in supported types",
            expected_type
        );
    }
}

#[test]
fn test_icrc3_get_properties() {
    // --- Setup test environment ---
    let mut test_env = default_test_setup();
    println!("test_env: {:?}", test_env.gldt_stake_canister_id);

    let GldtStakeTestEnv {
        ref mut pic,
        controller,
        gldt_stake_canister_id,
        ..
    } = test_env;
    let pic = &pic.borrow();

    let props = icrc3_get_properties(pic, controller, gldt_stake_canister_id, &());

    println!("props: {:?}", props);
    assert!(
        props.max_transactions_in_window > Nat::from(0u64),
        "Max transactions per request should be > 0"
    );
    assert!(
        props.max_blocks_per_response > Nat::from(0u64),
        "Max blocks per response should be > 0"
    );
}
