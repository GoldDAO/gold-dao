use crate::client::icrc1::client::{balance_of, transfer};
use crate::client::icrc1_icrc2_token::icrc2_approve;
use crate::client::pocket::execute_update;
use crate::utils::{random_principal, tick_n_blocks};
use candid::{encode_one, CandidType, Nat, Principal};
use gldt_stake_api_canister::manage_stake_position;
use gldt_stake_common::ledgers::GLDT_TX_FEE;
use icrc_ledger_types::icrc1::account::Account;
use pocket_ic::common::rest::{
    CanisterHttpReject, CanisterHttpResponse, MockCanisterHttpResponse, RawEffectivePrincipal,
};
use pocket_ic::{ErrorCode, PocketIc};
use sns_governance_canister::types::Neuron;
use std::{collections::HashMap, time::Duration};
use types::CanisterWasm;

/// Upgrades gldt_stake the way the deploy script and SNS root do: stopped, so no call of the old
/// code is still out. A response to such a call would run in the new code with a pointer into the
/// old heap and can corrupt the new state. gldt_stake's timers keep HTTP outcalls open, so an
/// upgrade of the running canister broke the next upgrade now and then.
///
/// It also waits out the install_code rate limit: the replica throttles install_code on a
/// canister that just ran a large one, and the allowance comes back over a few rounds.
pub fn upgrade_gldt_stake(
    pic: &PocketIc,
    canister_id: Principal,
    controller: Principal,
    wasm: &CanisterWasm,
    encoded_args: Vec<u8>,
) {
    stop_answering_http_outcalls(pic, canister_id, controller);
    for _ in 0..200 {
        match pic.upgrade_canister(
            canister_id,
            wasm.clone(),
            encoded_args.clone(),
            Some(controller),
        ) {
            Ok(()) => {
                pic.start_canister(canister_id, Some(controller)).unwrap();
                return;
            }
            Err(e) if e.error_code == ErrorCode::CanisterInstallCodeRateLimited => {
                pic.advance_time(Duration::from_secs(1));
                pic.tick();
            }
            Err(e) => panic!("upgrade failed: {e:?}"),
        }
    }
    panic!("upgrade still rate limited after 200 rounds");
}

#[derive(CandidType)]
struct CanisterIdRecord {
    canister_id: Principal,
}

/// Stops the canister and answers its open HTTP outcalls meanwhile. A stopping canister waits for
/// every outstanding call, and PocketIC answers an outcall only when a test mocks it or when
/// simulated time runs past its timeout, so a plain stop_canister gives up after 100 rounds while
/// gldt_stake's price fetches are open. Each outcall gets the reject the replica gives on a
/// timeout (SYS_TRANSIENT), which gldt_stake handles with its fallback price.
fn stop_answering_http_outcalls(pic: &PocketIc, canister_id: Principal, controller: Principal) {
    let stop = pic
        .submit_call_with_effective_principal(
            Principal::management_canister(),
            RawEffectivePrincipal::CanisterId(canister_id.as_slice().to_vec()),
            controller,
            "stop_canister",
            encode_one(CanisterIdRecord { canister_id }).unwrap(),
        )
        .unwrap();
    for _ in 0..200 {
        if let Some(result) = pic.ingress_status(stop.clone()) {
            result.unwrap();
            return;
        }
        for request in pic.get_canister_http() {
            pic.mock_canister_http_response(MockCanisterHttpResponse {
                subnet_id: request.subnet_id,
                request_id: request.request_id,
                response: CanisterHttpResponse::CanisterHttpReject(CanisterHttpReject {
                    reject_code: 2,
                    message: "no HTTP outcalls in the integration tests".to_string(),
                }),
                additional_responses: vec![],
            });
        }
        pic.tick();
    }
    panic!("gldt_stake did not stop after 200 rounds");
}

/// Gives a new principal `amount` of staked GLDT on gldt_stake 1.0.19 built with the inttest
/// feature. That version refuses AddStake on manage_stake_position, so this goes through its
/// test-only `_add_stake_mock`, which runs the same code.
pub fn stake_on_v1_0_19(
    pic: &PocketIc,
    controller: Principal,
    gldt_ledger_id: Principal,
    gldt_stake_canister_id: Principal,
    amount: u128,
) -> Principal {
    let user = random_principal();
    let fee = GLDT_TX_FEE as u128;
    transfer(
        pic,
        controller,
        gldt_ledger_id,
        None,
        Account::from(user),
        amount + 2 * fee,
    )
    .unwrap();

    let approval = icrc2_approve(
        pic,
        user,
        gldt_ledger_id,
        &icrc2_approve::Args {
            from_subaccount: None,
            spender: Account::from(gldt_stake_canister_id),
            amount: Nat::from(amount + fee),
            expected_allowance: Some(Nat::from(0u64)),
            expires_at: None,
            fee: None,
            memo: None,
            created_at_time: None,
        },
    );
    assert!(matches!(approval, icrc2_approve::Response::Ok(_)));
    tick_n_blocks(pic, 3);

    let response: manage_stake_position::Response = execute_update(
        pic,
        user,
        gldt_stake_canister_id,
        "_add_stake_mock",
        &manage_stake_position::Args::AddStake {
            amount: Nat::from(amount + fee),
        },
    );
    let position = response.expect("_add_stake_mock failed");
    assert_eq!(position.staked, Nat::from(amount));
    assert_eq!(
        balance_of(pic, gldt_ledger_id, Account::from(user)),
        Nat::from(0u64)
    );
    user
}

// adds 10,000 neuron rewards of each token type
pub fn add_rewards_to_neurons(
    pic: &PocketIc,
    neuron_data: HashMap<usize, Neuron>,
    controller: Principal,
    token_ledgers: &HashMap<String, Principal>,
    gld_rewards_canister_id: Principal,
    gldt_stake_canister_id: Principal,
    ledger_fees: HashMap<String, Nat>,
) {
    let goldao_ledger = token_ledgers
        .get("goldao_ledger_canister_id")
        .unwrap()
        .clone();
    let goldao_tx_fee: u128 = ledger_fees
        .get("GOLDAO")
        .unwrap()
        .clone()
        .0
        .try_into()
        .unwrap();
    let icp_ledger = token_ledgers.get("icp_ledger_canister_id").unwrap().clone();
    let icp_tx_fee: u128 = ledger_fees
        .get("ICP")
        .unwrap()
        .clone()
        .0
        .try_into()
        .unwrap();
    let ogy_ledger = token_ledgers.get("ogy_ledger_canister_id").unwrap().clone();
    let ogy_tx_fee: u128 = ledger_fees
        .get("OGY")
        .unwrap()
        .clone()
        .0
        .try_into()
        .unwrap();
    // add rewards to neuron so that the staking backend can claim them and allocate rewards.
    neuron_data.into_iter().for_each(|(_, neuron)| {
        let neuron_id = neuron.id.unwrap();
        let neuron_account = Account {
            owner: gld_rewards_canister_id,
            subaccount: Some(neuron_id.clone().into()),
        };
        assert_eq!(
            neuron.permissions.get(0).unwrap().principal,
            Some(gldt_stake_canister_id)
        );

        transfer(
            pic,
            controller,
            goldao_ledger,
            None,
            neuron_account,
            500_000_000_000 + goldao_tx_fee, // 5,000 GOLDAO + 1 x fee GL
        )
        .unwrap();
        assert_eq!(
            balance_of(pic, goldao_ledger, neuron_account),
            Nat::from(500_000_000_000u128 + goldao_tx_fee)
        );

        transfer(
            pic,
            controller,
            ogy_ledger,
            None,
            neuron_account,
            500_000_000_000 + ogy_tx_fee, // 5,000 GOLDAO + 1 x fee GL
        )
        .unwrap();
        assert_eq!(
            balance_of(pic, ogy_ledger, neuron_account),
            Nat::from(500_000_000_000u128 + ogy_tx_fee)
        );

        transfer(
            pic,
            controller,
            icp_ledger,
            None,
            neuron_account,
            500_000_000_000 + icp_tx_fee, // 5,000 GOLDAO + 1 x fee GL
        )
        .unwrap();
        assert_eq!(
            balance_of(pic, icp_ledger, neuron_account),
            Nat::from(500_000_000_000u128 + icp_tx_fee)
        );
    });

    pic.advance_time(Duration::from_secs(60));
    tick_n_blocks(pic, 100);
}
