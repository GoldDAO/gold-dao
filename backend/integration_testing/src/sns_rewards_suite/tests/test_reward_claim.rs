use candid::{Encode, Nat, Principal};
use icrc_ledger_types::icrc1::account::Account;
use pocket_ic::ErrorCode;
use sns_governance_canister::types::NeuronId;
use sns_rewards_api_canister::claim_rewards_batch::ClaimRewardArgs;
use sns_rewards_api_canister::claim_rewards_batch::ClaimRewardErrorType;
use sns_rewards_api_canister::claim_rewards_batch::{
    Args as ClaimRewardBatchArgs, ClaimRewardError, Response as ClaimRewardResponse, MAX_ENTRIES,
};
use types::TokenSymbol;

use crate::client::rewards::claim_rewards_batch;
use crate::sns_rewards_suite::setup::setup_rewards::upgrade_rewards_canister;
use crate::sns_test_env::utils::generate_neuron_data;
use crate::{
    client::icrc1::client::{balance_of, transfer},
    sns_rewards_suite::setup::{default_test_setup, test_setup_with_no_neuron_hotkeys},
    utils::{random_principal, tick_n_blocks},
};

fn is_claim_rewards_batch_failed(value: &ClaimRewardResponse) -> bool {
    matches!(value, Err(_))
}

fn is_claim_rewards_batch_success(value: &ClaimRewardResponse) -> bool {
    matches!(value, ClaimRewardResponse::Ok(_))
}

#[test]
fn test_reward_claim_happy_path() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1)); // double check the data correct ( user_1's hotkey is on the first neuron's permissions list )

    // ********************************
    // 1. simulate distribution - add reward to neuron
    // ********************************
    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);

    // ********************************
    // 3. claim reward - as user_1
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &(ClaimRewardBatchArgs {
            claim_reward_args: vec![ClaimRewardArgs {
                neuron_id: neuron_id_1.clone(),
                token: types::TokenSymbol::ICP,
            }],
        }),
    );
    tick_n_blocks(&pic, 20);
    assert!(is_claim_rewards_batch_success(&res));

    // ********************************
    // 4. Check user got the correct reward
    // ********************************
    let user_1_account = Account {
        owner: user_1.clone(),
        subaccount: None,
    };
    let user_1_icp_balance = balance_of(&pic, icp_ledger_id, user_1_account);
    tick_n_blocks(&pic, 10);
    assert_eq!(
        user_1_icp_balance,
        Nat::from(100_000_000_00u64) - Nat::from(10_000u64)
    );
    tick_n_blocks(&pic, 20);
}

#[test]
fn test_reward_claim_batch_with_duplication() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1)); // double check the data correct ( user_1's hotkey is on the first neuron's permissions list )

    // ********************************
    // 1. simulate distribution - add reward to neuron
    // ********************************
    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);

    // ********************************
    // 3. claim reward - as user_1
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &(ClaimRewardBatchArgs {
            claim_reward_args: vec![
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::ICP,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::ICP,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::ICP,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::ICP,
                },
            ],
        }),
    );
    tick_n_blocks(&pic, 20);
    // Repeated entries are claimed once, so the copies don't fail for lack of funds.
    assert_eq!(res, ClaimRewardResponse::Ok(()));

    // ********************************
    // 4. Check user got the correct reward
    // ********************************
    let user_1_account = Account {
        owner: user_1.clone(),
        subaccount: None,
    };
    let user_1_icp_balance = balance_of(&pic, icp_ledger_id, user_1_account);
    tick_n_blocks(&pic, 10);
    assert_eq!(
        user_1_icp_balance,
        Nat::from(100_000_000_00u64) - Nat::from(10_000u64)
    );
    tick_n_blocks(&pic, 20);
}

#[test]
fn test_gldt_reward_claim_happy_path() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let gldt_ledger_id = TokenSymbol::GLDT.get_token_info(true).ledger_id;
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1)); // double check the data correct ( user_1's hotkey is on the first neuron's permissions list )

    // ********************************
    // 1. simulate distribution - add reward to neuron
    // ********************************
    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        gldt_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);

    // ********************************
    // 3. claim reward - as user_1
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &(ClaimRewardBatchArgs {
            claim_reward_args: vec![ClaimRewardArgs {
                neuron_id: neuron_id_1.clone(),
                token: types::TokenSymbol::GLDT,
            }],
        }),
    );
    tick_n_blocks(&pic, 20);
    assert!(is_claim_rewards_batch_success(&res));

    // ********************************
    // 4. Check user got the correct reward
    // ********************************
    let user_1_account = Account {
        owner: user_1.clone(),
        subaccount: None,
    };
    let user_1_gldt_balance = balance_of(&pic, gldt_ledger_id, user_1_account);
    tick_n_blocks(&pic, 10);
    assert_eq!(
        user_1_gldt_balance,
        Nat::from(100_000_000_00u64) - Nat::from(TokenSymbol::GLDT.get_token_info(true).fee)
    );
    tick_n_blocks(&pic, 20);
}

#[test]
fn test_reward_batch_claim_happy_path() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let ogy_ledger_id = test_env
        .token_ledgers
        .get("ogy_ledger_canister_id")
        .unwrap()
        .clone();
    let goldao_ledger_id = test_env
        .token_ledgers
        .get("goldao_ledger_canister_id")
        .unwrap()
        .clone();
    let gldt_ledger_id = TokenSymbol::GLDT.get_token_info(true).ledger_id;
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1)); // double check the data correct ( user_1's hotkey is on the first neuron's permissions list )

    // ********************************
    // 1. simulate distribution - add reward to neuron
    // ********************************
    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        ogy_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        goldao_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        gldt_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);

    // ********************************
    // 3. claim reward - as user_1
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::ICP,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::OGY,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::GOLDAO,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::GLDT,
                },
            ],
        },
    );

    tick_n_blocks(&pic, 20);
    assert!(is_claim_rewards_batch_success(&res));

    // ********************************
    // 4. Check user got the correct reward
    // ********************************
    let user_1_account = Account {
        owner: user_1.clone(),
        subaccount: None,
    };
    let user_1_icp_balance = balance_of(&pic, icp_ledger_id, user_1_account);
    let user_1_ogy_balance = balance_of(&pic, ogy_ledger_id, user_1_account);
    let user_1_goldao_balance = balance_of(&pic, goldao_ledger_id, user_1_account);
    let user_1_gldt_balance = balance_of(&pic, gldt_ledger_id, user_1_account);

    tick_n_blocks(&pic, 10);
    assert_eq!(
        user_1_icp_balance,
        Nat::from(100_000_000_00u64) - Nat::from(10_000u64)
    );
    assert_eq!(
        user_1_ogy_balance,
        Nat::from(100_000_000_00u64) - Nat::from(200_000u64)
    );
    assert_eq!(
        user_1_goldao_balance,
        Nat::from(100_000_000_00u64) - Nat::from(100_000u64)
    );
    assert_eq!(
        user_1_gldt_balance,
        Nat::from(100_000_000_00u64) - Nat::from(TokenSymbol::GLDT.get_token_info(true).fee)
    );
}

#[test]
fn test_reward_batch_claim_partial_tokens() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let ogy_ledger_id = test_env
        .token_ledgers
        .get("ogy_ledger_canister_id")
        .unwrap()
        .clone();
    let goldao_ledger_id = test_env
        .token_ledgers
        .get("goldao_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1));

    // ********************************
    // 1. simulate distribution - add reward to neuron (only ICP and OGY, no GOLDAO)
    // ********************************
    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (75_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        ogy_ledger_id,
        None,
        neuron_account_1,
        (125_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);

    // ********************************
    // 3. claim reward - as user_1 (request ICP and OGY only)
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::ICP,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::OGY,
                },
            ],
        },
    );
    tick_n_blocks(&pic, 20);
    assert!(is_claim_rewards_batch_success(&res));

    // ********************************
    // 4. Check user got the correct reward
    // ********************************
    let user_1_account = Account {
        owner: user_1.clone(),
        subaccount: None,
    };
    let user_1_icp_balance = balance_of(&pic, icp_ledger_id, user_1_account);
    let user_1_ogy_balance = balance_of(&pic, ogy_ledger_id, user_1_account);
    let user_1_goldao_balance = balance_of(&pic, goldao_ledger_id, user_1_account);
    tick_n_blocks(&pic, 10);
    assert_eq!(
        user_1_icp_balance,
        Nat::from(75_000_000_00u64) - Nat::from(10_000u64)
    );
    assert_eq!(
        user_1_ogy_balance,
        Nat::from(125_000_000_00u64) - Nat::from(200_000u64)
    );
    // GOLDAO balance should be 0 since no rewards were distributed
    assert_eq!(user_1_goldao_balance, Nat::from(0u64));
}

#[test]
fn test_reward_batch_claim_empty_tokens_list() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1));

    // ********************************
    // 1. simulate distribution - add reward to neuron
    // ********************************
    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);

    // ********************************
    // 3. claim reward - as user_1 with empty tokens list
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![],
        },
    );
    tick_n_blocks(&pic, 20);
    assert!(is_claim_rewards_batch_success(&res));

    // ********************************
    // 4. Check user balance unchanged
    // ********************************
    let user_1_account = Account {
        owner: user_1.clone(),
        subaccount: None,
    };
    let user_1_icp_balance = balance_of(&pic, icp_ledger_id, user_1_account);
    tick_n_blocks(&pic, 10);
    // Should be 0 or minimal since no tokens were claimed
    assert_eq!(user_1_icp_balance, Nat::from(0u64));
}

#[test]
fn test_reward_batch_claim_different_amounts() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let ogy_ledger_id = test_env
        .token_ledgers
        .get("ogy_ledger_canister_id")
        .unwrap()
        .clone();
    let goldao_ledger_id = test_env
        .token_ledgers
        .get("goldao_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    println!("neuron_1: {:?}", neuron_1);
    println!("user_1: {:?}", user_1);
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1));

    // ********************************
    // 1. simulate distribution - add different reward amounts
    // ********************************
    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (200_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        ogy_ledger_id,
        None,
        neuron_account_1,
        (50_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        goldao_ledger_id,
        None,
        neuron_account_1,
        (300_000_000_00u64).into(),
    )
    .unwrap();
    tick_n_blocks(&pic, 10);

    // ********************************
    // 3. claim reward - as user_1
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::ICP,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::OGY,
                },
                ClaimRewardArgs {
                    neuron_id: neuron_id_1.clone(),
                    token: types::TokenSymbol::GOLDAO,
                },
            ],
        },
    );
    tick_n_blocks(&pic, 20);
    assert!(is_claim_rewards_batch_success(&res));

    // ********************************
    // 4. Check user got the correct reward
    // ********************************
    let user_1_account = Account {
        owner: user_1.clone(),
        subaccount: None,
    };
    let user_1_icp_balance = balance_of(&pic, icp_ledger_id, user_1_account);
    let user_1_ogy_balance = balance_of(&pic, ogy_ledger_id, user_1_account);
    let user_1_goldao_balance = balance_of(&pic, goldao_ledger_id, user_1_account);
    tick_n_blocks(&pic, 10);
    assert_eq!(
        user_1_icp_balance,
        Nat::from(200_000_000_00u64) - Nat::from(10_000u64)
    );
    assert_eq!(
        user_1_ogy_balance,
        Nat::from(50_000_000_00u64) - Nat::from(200_000u64)
    );
    assert_eq!(
        user_1_goldao_balance,
        Nat::from(300_000_000_00u64) - Nat::from(100_000u64)
    );
}

#[test]
fn test_neuron_with_no_hotkey() {
    let test_env = test_setup_with_no_neuron_hotkeys(); // every neuron has no hotkey
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    // let random_principal = Principal::anonymous();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone(); // has no hotkey
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(1) == None); // should be no hotkey on this neuron

    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };

    // ********************************
    // 1. Claim reward as user 1 - SHOULD FAIL ( random principal not owner of neuron )
    // ********************************
    // add some rewards to claim just incase.
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();

    let claim = ClaimRewardBatchArgs {
        claim_reward_args: vec![ClaimRewardArgs {
            neuron_id: neuron_id_1.clone(),
            token: types::TokenSymbol::ICP,
        }],
    };
    let res = claim_rewards_batch(&pic, random_principal(), rewards_canister_id, &claim);
    assert!(res.is_err_and(|errors| errors
        .iter()
        .all(|e| e.error == ClaimRewardErrorType::NeuronHotKeyInvalid)));

    // ********************************
    // 2. Claim reward as the anonymous principal, which this setup puts on the neuron's permissions - SHOULD FAIL
    // ( the rewards would go to the anonymous principal's account, from which anyone can take them )
    // ********************************
    let anonymous = Principal::anonymous();
    assert_eq!(
        neuron_1.permissions.get(0).unwrap().principal,
        Some(anonymous)
    );
    let res = pic.update_call(
        rewards_canister_id,
        anonymous,
        "claim_rewards_batch",
        Encode!(&claim).unwrap(),
    );
    assert_eq!(
        res.unwrap_err().error_code,
        ErrorCode::CanisterRejectedMessage
    );
    assert_eq!(
        balance_of(&pic, icp_ledger_id, neuron_account_1),
        Nat::from(100_000_000_00u64)
    );
}

#[test]
fn test_claim_rewards_batch_failures() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let user_2 = test_env.users.get(1).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1));

    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };

    // ********************************
    // 1. Simulate distribution - Transfer some rewards to neuron
    // ********************************
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (100_000_000_00u64).into(),
    )
    .unwrap();

    // ********************************
    // 1. Claim reward as user 2 - Should fail because user_2's hotkey is not on the neuron and they don't own it.
    // ********************************
    let res = claim_rewards_batch(
        &pic,
        user_2,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![ClaimRewardArgs {
                neuron_id: neuron_id_1.clone(),
                token: types::TokenSymbol::ICP,
            }],
        },
    );

    assert!(res.is_err_and(|err| {
        err.iter()
            .any(|e| matches!(e.error, ClaimRewardErrorType::NeuronHotKeyInvalid))
    }));
}

#[test]
fn test_claim_rewards_batch_fails_if_there_are_no_rewards() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let user_1 = test_env.users.get(0).unwrap().clone();
    let neuron_1 = test_env.neuron_data.get(&0usize).unwrap().clone();
    let neuron_id_1 = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .clone()
        .id
        .unwrap();
    assert!(neuron_1.permissions.get(0).unwrap().principal == Some(user_1));

    let neuron_account_1 = Account {
        owner: rewards_canister_id,
        subaccount: Some(neuron_id_1.clone().into()),
    };

    // ********************************
    // 1. Claim reward as user_1 - SHOULD FAIL ( no rewards to claim )
    // ********************************

    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![ClaimRewardArgs {
                neuron_id: neuron_id_1.clone(),
                token: types::TokenSymbol::ICP,
            }],
        },
    );
    assert!(is_claim_rewards_batch_failed(&res));

    // ********************************
    // 1. Claim reward as user_1 - SHOULD FAIL ( not enough rewards to cover the transaction fees )
    // ********************************
    transfer(
        &pic,
        test_env.sns_gov_canister_id,
        icp_ledger_id,
        None,
        neuron_account_1,
        (5_000u64).into(),
    )
    .unwrap();
    // claim the reward - should fail because the fee is set to 10_000
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![ClaimRewardArgs {
                neuron_id: neuron_id_1.clone(),
                token: types::TokenSymbol::ICP,
            }],
        },
    );
    assert!(is_claim_rewards_batch_failed(&res));
}

#[test]
fn claim_methods_refuse_the_anonymous_caller() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();
    let neuron_id = test_env
        .neuron_data
        .get(&0usize)
        .unwrap()
        .id
        .clone()
        .unwrap();

    let batch = Encode!(&ClaimRewardBatchArgs {
        claim_reward_args: vec![ClaimRewardArgs {
            neuron_id: neuron_id.clone(),
            token: TokenSymbol::ICP,
        }],
    })
    .unwrap();
    let single = Encode!(&sns_rewards_api_canister::claim_reward::Args {
        neuron_id,
        token: "ICP".to_string(),
    })
    .unwrap();

    for (method, arg) in [("claim_rewards_batch", batch), ("claim_reward", single)] {
        let response = pic.update_call(
            test_env.rewards_canister_id,
            Principal::anonymous(),
            method,
            arg,
        );
        assert_eq!(
            response.unwrap_err().error_code,
            ErrorCode::CanisterRejectedMessage,
            "{method}"
        );
    }
}

#[test]
fn claim_rewards_batch_refuses_too_many_entries() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();
    let user_1 = test_env.users.get(0).unwrap().clone();
    let entry = ClaimRewardArgs {
        neuron_id: test_env
            .neuron_data
            .get(&0usize)
            .unwrap()
            .id
            .clone()
            .unwrap(),
        token: TokenSymbol::ICP,
    };
    let call = |entries: usize| {
        pic.update_call(
            test_env.rewards_canister_id,
            user_1,
            "claim_rewards_batch",
            Encode!(&ClaimRewardBatchArgs {
                claim_reward_args: vec![entry.clone(); entries],
            })
            .unwrap(),
        )
    };

    // One entry more than allowed fits the size limit, and the method refuses it.
    assert_eq!(
        call(MAX_ENTRIES + 1).unwrap_err().error_code,
        ErrorCode::CanisterCalledTrap
    );
    // A larger argument is turned away before the canister pays for the message.
    assert_eq!(
        call(2 * MAX_ENTRIES).unwrap_err().error_code,
        ErrorCode::CanisterRejectedMessage
    );
}

#[test]
fn claim_rewards_batch_claims_each_pair_once_and_only_for_own_neurons() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();

    // user_1 gets neurons 0 to 4, user_2 neurons 5 to 9.
    let user_1 = test_env.users.get(0).unwrap().clone();
    let user_2 = test_env.users.get(1).unwrap().clone();
    let (mut neurons, _) = generate_neuron_data(0, 5, 1, &vec![user_1]);
    let (user_2_neurons, _) = generate_neuron_data(5, 10, 1, &vec![user_2]);
    neurons.extend(user_2_neurons);
    test_env
        .gld_sns_test_env
        .reinstall_governance_with_neuron_data(&neurons);
    tick_n_blocks(&pic, 5);

    let icp_ledger_id = test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap()
        .clone();
    let rewards_canister_id = test_env.rewards_canister_id;

    let own_neuron = neurons.get(&0usize).unwrap().id.clone().unwrap();
    let other_neuron = neurons.get(&5usize).unwrap().id.clone().unwrap();
    let missing_neuron = NeuronId { id: vec![7; 32] };

    let reward = 100_000_000_00u64;
    for neuron_id in [&own_neuron, &other_neuron] {
        transfer(
            &pic,
            test_env.sns_gov_canister_id,
            icp_ledger_id,
            None,
            Account {
                owner: rewards_canister_id,
                subaccount: Some(neuron_id.clone().into()),
            },
            reward.into(),
        )
        .unwrap();
    }
    tick_n_blocks(&pic, 10);

    let entry = |neuron_id: &NeuronId| ClaimRewardArgs {
        neuron_id: neuron_id.clone(),
        token: TokenSymbol::ICP,
    };
    let res = claim_rewards_batch(
        &pic,
        user_1,
        rewards_canister_id,
        &ClaimRewardBatchArgs {
            claim_reward_args: vec![
                entry(&own_neuron),
                entry(&own_neuron),
                entry(&other_neuron),
                entry(&missing_neuron),
            ],
        },
    );
    tick_n_blocks(&pic, 10);

    // The repeated entry is claimed once, so it doesn't fail for lack of funds.
    let refused = |neuron_id: &NeuronId| ClaimRewardError {
        neuron_id: neuron_id.clone(),
        token: Some(TokenSymbol::ICP),
        error: ClaimRewardErrorType::NeuronHotKeyInvalid,
    };
    assert_eq!(
        res,
        Err(vec![refused(&other_neuron), refused(&missing_neuron)])
    );

    let user_1_account = Account {
        owner: user_1,
        subaccount: None,
    };
    assert_eq!(
        balance_of(&pic, icp_ledger_id, user_1_account),
        Nat::from(reward - 10_000)
    );
    let other_neuron_account = Account {
        owner: rewards_canister_id,
        subaccount: Some(other_neuron.into()),
    };
    assert_eq!(
        balance_of(&pic, icp_ledger_id, other_neuron_account),
        Nat::from(reward)
    );
}

/// SNS governance lists no more than the first 100 neurons of a principal. For a caller
/// with more, the claimed neurons missing from that list come from the neuron index and
/// each is checked with SNS governance, so a permission removed since the index was
/// filled no longer counts.
#[test]
fn claim_rewards_batch_pays_more_than_100_neurons_and_checks_permissions_now() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();
    let rewards = test_env.rewards_canister_id;
    let icp_ledger_id = *test_env
        .token_ledgers
        .get("icp_ledger_canister_id")
        .unwrap();
    let (alice, bob) = (random_principal(), random_principal());

    let (neurons, _) = generate_neuron_data(0, 150, 1, &vec![alice]);
    let neuron_id = |i: usize| neurons.get(&i).unwrap().id.clone().unwrap();
    test_env
        .gld_sns_test_env
        .reinstall_governance_with_neuron_data(&neurons);
    tick_n_blocks(&pic, 5);
    // An upgrade fills the neuron index, as the daily sync would.
    upgrade_rewards_canister(&pic, rewards, &test_env.controller, None).unwrap();
    tick_n_blocks(&pic, 10);

    let reward = 1_000_000u64;
    let fund = |ids: &[NeuronId]| {
        for neuron_id in ids {
            transfer(
                &pic,
                test_env.sns_gov_canister_id,
                icp_ledger_id,
                None,
                Account {
                    owner: rewards,
                    subaccount: Some(neuron_id.clone().into()),
                },
                reward.into(),
            )
            .unwrap();
        }
        tick_n_blocks(&pic, 5);
    };
    let claim = |caller: Principal, ids: &[NeuronId]| {
        let res = claim_rewards_batch(
            &pic,
            caller,
            rewards,
            &ClaimRewardBatchArgs {
                claim_reward_args: ids
                    .iter()
                    .map(|neuron_id| ClaimRewardArgs {
                        neuron_id: neuron_id.clone(),
                        token: TokenSymbol::ICP,
                    })
                    .collect(),
            },
        );
        tick_n_blocks(&pic, 10);
        res
    };
    let balance = |owner: Principal| {
        balance_of(
            &pic,
            icp_ledger_id,
            Account {
                owner,
                subaccount: None,
            },
        )
    };

    let all: Vec<NeuronId> = (0..150).map(neuron_id).collect();
    fund(&all);
    assert_eq!(claim(alice, &all), Ok(()));
    assert_eq!(balance(alice), Nat::from(150 * (reward - 10_000)));

    // Bob takes neurons 140 to 149 in place of Alice. The index still has them as
    // Alice's until the next sync.
    let (mut changed, _) = generate_neuron_data(0, 140, 1, &vec![alice]);
    let (bob_neurons, _) = generate_neuron_data(140, 150, 1, &vec![bob]);
    changed.extend(bob_neurons);
    test_env
        .gld_sns_test_env
        .reinstall_governance_with_neuron_data(&changed);
    tick_n_blocks(&pic, 5);
    let moved: Vec<NeuronId> = (140..150).map(neuron_id).collect();
    fund(&moved);

    let refused: Vec<ClaimRewardError> = moved
        .iter()
        .map(|neuron_id| ClaimRewardError {
            neuron_id: neuron_id.clone(),
            token: Some(TokenSymbol::ICP),
            error: ClaimRewardErrorType::NeuronHotKeyInvalid,
        })
        .collect();
    assert_eq!(claim(alice, &moved), Err(refused));
    assert_eq!(balance(alice), Nat::from(150 * (reward - 10_000)));

    // Bob has fewer than 100 neurons, so the list from SNS governance has all of them,
    // and he can claim without waiting for the sync.
    assert_eq!(claim(bob, &moved), Ok(()));
    assert_eq!(balance(bob), Nat::from(10 * (reward - 10_000)));
}
