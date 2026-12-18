//! Upgrades gldt_stake from 1.0.19, the version on mainnet before staking closed, and checks that
//! every position is paid out once and that only the canister is left on its neurons.

use crate::client::gldt_stake::{
    get_position, get_shutdown_status, get_total_staked, icrc3_get_blocks, manage_sns_neuron,
    manage_stake_position, manual_token_transfer, retry_shutdown_payouts,
};
use crate::client::icrc1::client::balance_of;
use crate::client::sns_governance::get_neuron;
use crate::gldt_stake_suite::setup::{default_test_setup, v1_0_19_test_setup};
use crate::gldt_stake_suite::utils::{
    add_rewards_to_neurons, stake_on_v1_0_19, upgrade_gldt_stake,
};
use crate::utils::{random_principal, tick_n_blocks, wait_1_day};
use crate::wasms::GLDT_STAKE;
use bity_ic_canister_time::{DAY_IN_MS, HOUR_IN_MS};
use bity_ic_types::BuildVersion;
use candid::{encode_args, encode_one, Nat, Principal};
use gldt_stake_api_canister::post_upgrade::UpgradeArgs;
use gldt_stake_api_canister::{manage_sns_neuron, manage_stake_position, manual_token_transfer};
use gldt_stake_common::accounts::{ALLOCATED_REWARDS_POOL, USER_STAKES_POOL};
use gldt_stake_common::manage_stake_position_interface::{GeneralError, ManageStakePositionError};
use gldt_stake_common::shutdown::{HotkeyRemoval, PayoutKind, PayoutStatus, Shutdown};
use gldt_stake_common::stake_position_response::StakePositionResponse;
use icrc_ledger_types::icrc1::account::Account;
use icrc_ledger_types::icrc1::transfer::TransferArg;
use icrc_ledger_types::icrc3::blocks::GetBlocksRequest;
use pocket_ic::PocketIc;
use sns_governance_canister::types::get_neuron_response;
use sns_governance_canister::types::manage_neuron::{AddNeuronPermissions, Command};
use sns_governance_canister::types::{GetNeuron, Neuron, NeuronId, NeuronPermissionList};
use std::collections::HashMap;
use std::time::Duration;
use types::TokenSymbol;

const E8S: u128 = 100_000_000;
const REWARD_TOKENS: [TokenSymbol; 3] = [TokenSymbol::GOLDAO, TokenSymbol::OGY, TokenSymbol::ICP];

fn to_u128(n: &Nat) -> u128 {
    n.0.clone().try_into().unwrap()
}

fn upgrade_args(authorized_principals: Option<Vec<Principal>>) -> Vec<u8> {
    encode_one(gldt_stake_api_canister::Args::Upgrade(UpgradeArgs {
        version: BuildVersion::min(),
        commit_hash: "shutdown".to_string(),
        authorized_principals,
    }))
    .unwrap()
}

fn shutdown_status(pic: &PocketIc, canister_id: Principal) -> Option<Shutdown> {
    get_shutdown_status(pic, Principal::anonymous(), canister_id, &())
}

/// Ticks until the shutdown job reports that it is done.
fn wait_for_shutdown(pic: &PocketIc, canister_id: Principal) -> Shutdown {
    for _ in 0..100 {
        tick_n_blocks(pic, 10);
        if let Some(shutdown) = shutdown_status(pic, canister_id) {
            if shutdown.finished_at.is_some() {
                return shutdown;
            }
        }
    }
    panic!(
        "the shutdown did not finish: {:?}",
        shutdown_status(pic, canister_id)
    );
}

fn neuron_from_governance(
    pic: &PocketIc,
    governance_id: Principal,
    neuron_id: &NeuronId,
) -> Neuron {
    let response = get_neuron(
        pic,
        Principal::anonymous(),
        governance_id,
        &GetNeuron {
            neuron_id: Some(neuron_id.clone()),
        },
    );
    match response.result {
        Some(get_neuron_response::Result::Neuron(neuron)) => neuron,
        _ => panic!("SNS governance does not know neuron {neuron_id}"),
    }
}

/// Sorted: governance keeps them in its own order.
fn permissions_of(neuron: &Neuron, principal: Principal) -> Vec<i32> {
    let mut permissions = neuron
        .permissions
        .iter()
        .find(|permission| permission.principal == Some(principal))
        .map(|permission| permission.permission_type.clone())
        .unwrap_or_default();
    permissions.sort();
    permissions
}

fn log_length(pic: &PocketIc, canister_id: Principal) -> u128 {
    let blocks = icrc3_get_blocks(
        pic,
        Principal::anonymous(),
        canister_id,
        &vec![GetBlocksRequest {
            start: Nat::from(0u64),
            length: Nat::from(1u64),
        }],
    );
    to_u128(&blocks.log_length)
}

fn stake_owed(position: &StakePositionResponse) -> u128 {
    to_u128(&position.staked)
        + position
            .dissolve_events
            .iter()
            .map(|event| to_u128(&event.amount))
            .sum::<u128>()
}

fn claimable(position: &StakePositionResponse, token: TokenSymbol) -> u128 {
    position
        .claimable_rewards
        .get(&token)
        .map(to_u128)
        .unwrap_or(0)
}

#[test]
fn upgrade_from_1_0_19_pays_every_position_out_once() {
    let env = v1_0_19_test_setup();
    let pic = env.pic.borrow();
    let pic = &*pic;
    let controller = env.controller;
    let canister_id = env.gldt_stake_canister_id;
    let governance_id = env.gld_sns_test_env.governance_id;
    let ledger = |name: &str| *env.token_ledgers.get(name).unwrap();
    let ledgers: HashMap<TokenSymbol, Principal> = [
        (TokenSymbol::GLDT, ledger("gldt_ledger_canister_id")),
        (TokenSymbol::GOLDAO, ledger("goldao_ledger_canister_id")),
        (TokenSymbol::OGY, ledger("ogy_ledger_canister_id")),
        (TokenSymbol::ICP, ledger("icp_ledger_canister_id")),
    ]
    .into();
    let fee = |token: TokenSymbol| to_u128(env.ledger_fees.get(token.symbol()).unwrap());
    let balance = |owner: Principal, token: TokenSymbol| {
        to_u128(&balance_of(pic, ledgers[&token], Account::from(owner)))
    };
    let pool = |token: TokenSymbol, subaccount| {
        to_u128(&balance_of(
            pic,
            ledgers[&token],
            Account {
                owner: canister_id,
                subaccount: Some(subaccount),
            },
        ))
    };

    // Alice keeps her stake, Bob dissolves all of his before any rewards come in, and Carol
    // starts dissolving half of hers just before the upgrade.
    let gldt = ledgers[&TokenSymbol::GLDT];
    let alice = stake_on_v1_0_19(pic, controller, gldt, canister_id, 100 * E8S);
    let bob = stake_on_v1_0_19(pic, controller, gldt, canister_id, 50 * E8S);
    let carol = stake_on_v1_0_19(pic, controller, gldt, canister_id, 30 * E8S);
    let owners = [alice, bob, carol];

    let response = manage_stake_position(
        pic,
        bob,
        canister_id,
        &manage_stake_position::Args::StartDissolving { fraction: 100 },
    );
    assert!(response.is_ok(), "{response:?}");

    // Rewards for the canister's neurons, claimed and allocated by 1.0.19's own jobs.
    add_rewards_to_neurons(
        pic,
        env.neuron_data.clone(),
        controller,
        &env.token_ledgers,
        env.gld_rewards_canister_id,
        canister_id,
        env.ledger_fees.clone(),
    );
    wait_1_day(pic);
    wait_1_day(pic);
    pic.advance_time(Duration::from_millis(HOUR_IN_MS));
    tick_n_blocks(pic, 100);
    for owner in [alice, carol] {
        let position = get_position(pic, owner, canister_id, &owner).unwrap();
        for token in REWARD_TOKENS {
            assert!(claimable(&position, token) > 0, "{owner} got no {token}");
        }
    }

    // Bob's dissolve delay of seven days runs out, then Carol starts dissolving.
    pic.advance_time(Duration::from_millis(8 * DAY_IN_MS));
    tick_n_blocks(pic, 20);
    let response = manage_stake_position(
        pic,
        carol,
        canister_id,
        &manage_stake_position::Args::StartDissolving { fraction: 50 },
    );
    assert!(response.is_ok(), "{response:?}");

    let positions: HashMap<Principal, StakePositionResponse> = owners
        .iter()
        .map(|owner| {
            (
                *owner,
                get_position(pic, *owner, canister_id, owner).unwrap(),
            )
        })
        .collect();
    assert_eq!(positions[&bob].staked, 0u64);
    assert_eq!(positions[&bob].dissolve_events.len(), 1);
    assert_eq!(positions[&carol].dissolve_events.len(), 1);
    let stake_total: u128 = positions.values().map(stake_owed).sum();
    assert_eq!(stake_total, 180 * E8S);
    assert_eq!(
        get_total_staked(pic, controller, canister_id, &()),
        Nat::from(stake_total)
    );
    assert_eq!(pool(TokenSymbol::GLDT, USER_STAKES_POOL), stake_total);

    // Take a quarter of what the positions are owed in GOLDAO out of the reward pool, so the
    // pool holds less than it owes. (Not to the controller: it is the minting account of the test
    // ledgers, and a transfer there is a burn without a fee.)
    let goldao_owed: u128 = positions
        .values()
        .map(|position| claimable(position, TokenSymbol::GOLDAO))
        .sum();
    let goldao_pool_before = pool(TokenSymbol::GOLDAO, ALLOCATED_REWARDS_POOL);
    assert!(goldao_pool_before >= goldao_owed);
    let goldao_pool = goldao_owed * 3 / 4;
    let response = manual_token_transfer(
        pic,
        controller,
        canister_id,
        &manual_token_transfer::Args {
            ledger_id: ledgers[&TokenSymbol::GOLDAO],
            transfer_args: TransferArg {
                from_subaccount: Some(ALLOCATED_REWARDS_POOL),
                to: Account::from(random_principal()),
                fee: None,
                created_at_time: None,
                memo: None,
                amount: Nat::from(goldao_pool_before - goldao_pool - fee(TokenSymbol::GOLDAO)),
            },
        },
    );
    assert!(matches!(response, Ok(Ok(_))), "{response:?}");
    assert_eq!(
        pool(TokenSymbol::GOLDAO, ALLOCATED_REWARDS_POOL),
        goldao_pool
    );

    // A hotkey on each of the canister's neurons, as on mainnet.
    let hotkey = random_principal();
    for neuron in env.neuron_data.values() {
        let neuron_id = neuron.id.clone().unwrap();
        let response = manage_sns_neuron(
            pic,
            controller,
            canister_id,
            &manage_sns_neuron::Args {
                neuron_id: neuron_id.id.clone(),
                command: Command::AddNeuronPermissions(AddNeuronPermissions {
                    principal_id: Some(hotkey),
                    permissions_to_add: Some(NeuronPermissionList {
                        permissions: vec![3, 4],
                    }),
                }),
            },
        );
        assert!(
            matches!(response, manage_sns_neuron::Response::Success(_)),
            "{response:?}"
        );
        let neuron = neuron_from_governance(pic, governance_id, &neuron_id);
        assert_eq!(permissions_of(&neuron, hotkey), vec![3, 4]);
    }

    let balances_before: HashMap<(Principal, TokenSymbol), u128> = owners
        .iter()
        .flat_map(|owner| ledgers.keys().map(move |token| (*owner, *token)))
        .map(|(owner, token)| ((owner, token), balance(owner, token)))
        .collect();
    let log_length_before = log_length(pic, canister_id);

    // The OGY ledger is stopped when the job first runs, as during a ledger upgrade. Without its
    // balance the job plans nothing and tries again ten minutes later.
    let ogy = ledgers[&TokenSymbol::OGY];
    pic.stop_canister(ogy, Some(controller)).unwrap();
    upgrade_gldt_stake(
        pic,
        canister_id,
        controller,
        &GLDT_STAKE,
        upgrade_args(Some(vec![controller])),
    );
    tick_n_blocks(pic, 50);
    let waiting = shutdown_status(pic, canister_id).unwrap();
    assert!(waiting.payouts.is_none(), "{waiting:?}");
    assert!(waiting.finished_at.is_none());
    pic.start_canister(ogy, Some(controller)).unwrap();
    pic.advance_time(Duration::from_secs(10 * 60));
    let shutdown = wait_for_shutdown(pic, canister_id);

    // A stake payout for each owner and a reward payout per token for Alice and Carol.
    let payouts = shutdown.payouts.clone().unwrap();
    assert_eq!(payouts.len(), owners.len() + 2 * REWARD_TOKENS.len());
    for payout in &payouts {
        assert!(
            matches!(payout.status, PayoutStatus::Paid { .. }),
            "{payout:?}"
        );
        let owed = match payout.kind {
            PayoutKind::Stake => stake_owed(&positions[&payout.owner]),
            PayoutKind::Reward => claimable(&positions[&payout.owner], payout.token),
        };
        assert_eq!(payout.owed, owed, "{payout:?}");
    }

    let received = |owner: Principal, token: TokenSymbol| {
        balance(owner, token) - balances_before[&(owner, token)]
    };
    for owner in owners {
        let position = &positions[&owner];
        // The stake in full, dissolving amounts included, less the ledger fee.
        assert_eq!(
            received(owner, TokenSymbol::GLDT),
            stake_owed(position) - fee(TokenSymbol::GLDT)
        );
        for token in REWARD_TOKENS {
            let owed = claimable(position, token);
            let expected = match (owed, token) {
                (0, _) => 0,
                // The short GOLDAO pool is shared out in proportion to what each is owed.
                (owed, TokenSymbol::GOLDAO) => owed * goldao_pool / goldao_owed - fee(token),
                (owed, _) => owed - fee(token),
            };
            assert_eq!(received(owner, token), expected, "{owner} {token}");
        }

        let position = get_position(pic, owner, canister_id, &owner).unwrap();
        assert_eq!(position.staked, 0u64);
        assert!(position.dissolve_events.is_empty());
        assert!(position
            .claimable_rewards
            .values()
            .all(|reward| *reward == 0u64));
    }
    assert_eq!(get_total_staked(pic, controller, canister_id, &()), 0u64);
    assert_eq!(pool(TokenSymbol::GLDT, USER_STAKES_POOL), 0);
    // Only what rounding down left behind, less than one e8s per payout.
    assert!(pool(TokenSymbol::GOLDAO, ALLOCATED_REWARDS_POOL) < 2);

    // The hotkey is gone and the canister keeps its own permissions.
    assert_eq!(
        shutdown.hotkeys,
        HotkeyRemoval::Done {
            removed: vec![hotkey; env.neuron_data.len()]
        }
    );
    for neuron in env.neuron_data.values() {
        let neuron = neuron_from_governance(pic, governance_id, neuron.id.as_ref().unwrap());
        assert!(permissions_of(&neuron, hotkey).is_empty());
        assert_eq!(
            permissions_of(&neuron, canister_id),
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9]
        );
    }

    // Every payout is in the canister's ICRC-3 log.
    assert_eq!(
        log_length(pic, canister_id),
        log_length_before + payouts.len() as u128
    );

    // Staking stays closed.
    let response = manage_stake_position(
        pic,
        alice,
        canister_id,
        &manage_stake_position::Args::ClaimRewards {
            tokens: vec![TokenSymbol::GOLDAO],
        },
    );
    assert!(
        matches!(
            &response,
            Err(ManageStakePositionError::GeneralError(GeneralError::CallError(message)))
                if message.contains("closed")
        ),
        "{response:?}"
    );

    // Another upgrade and later runs of the job pay nobody a second time.
    let balances_after: HashMap<(Principal, TokenSymbol), u128> = balances_before
        .keys()
        .map(|(owner, token)| ((*owner, *token), balance(*owner, *token)))
        .collect();
    upgrade_gldt_stake(
        pic,
        canister_id,
        controller,
        &GLDT_STAKE,
        upgrade_args(None),
    );
    tick_n_blocks(pic, 20);
    pic.advance_time(Duration::from_secs(30 * 60));
    tick_n_blocks(pic, 20);
    assert_eq!(shutdown_status(pic, canister_id), Some(shutdown));
    for ((owner, token), amount) in &balances_after {
        assert_eq!(balance(*owner, *token), *amount, "{owner} {token}");
    }

    // Nothing waits for a check, so a retry has nothing to send, and only governance may ask.
    assert_eq!(retry_shutdown_payouts(pic, controller, canister_id, &()), 0);
    let stranger = random_principal();
    let result = pic.update_call(
        canister_id,
        stranger,
        "retry_shutdown_payouts",
        encode_args(()).unwrap(),
    );
    assert!(result.is_err());
}

#[test]
fn manage_sns_neuron_fails_when_governance_refuses_the_command() {
    let env = default_test_setup();
    let pic = env.pic.borrow();
    let pic = &*pic;
    let canister_id = env.gldt_stake_canister_id;
    let governance_id = env.gld_sns_test_env.governance_id;
    let hotkey = random_principal();
    let add_hotkey = |neuron_id: Vec<u8>| manage_sns_neuron::Args {
        neuron_id,
        command: Command::AddNeuronPermissions(AddNeuronPermissions {
            principal_id: Some(hotkey),
            permissions_to_add: Some(NeuronPermissionList {
                permissions: vec![3, 4],
            }),
        }),
    };

    // Governance answers with an error for a neuron it does not know, and the call fails with
    // it, as does a proposal that makes the call.
    let result = pic.update_call(
        canister_id,
        env.controller,
        "manage_sns_neuron",
        encode_one(add_hotkey(vec![7; 32])).unwrap(),
    );
    assert!(result.is_err(), "{result:?}");

    // Only governance principals may call it.
    let neuron_id = env.neuron_data.values().next().unwrap().id.clone().unwrap();
    let result = pic.update_call(
        canister_id,
        random_principal(),
        "manage_sns_neuron",
        encode_one(add_hotkey(neuron_id.id.clone())).unwrap(),
    );
    assert!(result.is_err(), "{result:?}");

    // The same command on the canister's own neuron goes through.
    let response = manage_sns_neuron(
        pic,
        env.controller,
        canister_id,
        &add_hotkey(neuron_id.id.clone()),
    );
    assert!(
        matches!(response, manage_sns_neuron::Response::Success(_)),
        "{response:?}"
    );
    let neuron = neuron_from_governance(pic, governance_id, &neuron_id);
    assert_eq!(permissions_of(&neuron, hotkey), vec![3, 4]);
}
