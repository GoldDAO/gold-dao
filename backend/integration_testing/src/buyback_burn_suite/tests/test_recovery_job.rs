//! The swap pool and the ledgers are not installed here, so every call the jobs
//! make to them is refused. This checks that the swap job and the recovery job
//! run, record the errors, release their guard and keep their state across an
//! upgrade, and that only authorized principals reach the governance methods.

use crate::buyback_burn_suite::setup::default_test_setup;
use crate::buyback_burn_suite::setup::setup_buyback_burn::upgrade_buyback_burn_canister;
use crate::client::pocket::execute_update;
use crate::utils::{random_principal, tick_n_blocks};
use buyback_burn_api::recover_stranded_funds::{Args, Response};
use candid::{encode_one, Principal};
use pocket_ic::PocketIc;
use serde_bytes::ByteBuf;
use serde_json::Value;
use std::time::Duration;
use types::{CanisterId, HttpRequest, HttpResponse};

const JOB_ID: &str = "1";

fn metrics(pic: &PocketIc, canister_id: CanisterId) -> Value {
    let request = HttpRequest {
        method: "GET".to_string(),
        url: "/metrics".to_string(),
        headers: vec![],
        body: ByteBuf::new(),
    };
    let response: HttpResponse = candid::decode_one(
        &pic.query_call(
            canister_id,
            Principal::anonymous(),
            "http_request",
            encode_one(request).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(response.status_code, 200);
    serde_json::from_slice(&response.body).unwrap()
}

fn recovery_attempts(pic: &PocketIc, canister_id: CanisterId) -> u64 {
    metrics(pic, canister_id)["pool_recoveries"][JOB_ID]["attempts"]
        .as_u64()
        .unwrap_or(0)
}

/// Lets `duration` pass in steps of five minutes, so the timers fire one after the other
/// as they would on mainnet instead of all in the same round.
fn run_timers(pic: &PocketIc, duration: Duration) {
    let step = Duration::from_secs(5 * 60);
    let mut passed = Duration::ZERO;
    while passed < duration {
        let next = step.min(duration - passed);
        pic.advance_time(next);
        tick_n_blocks(pic, 5);
        passed += next;
    }
    tick_n_blocks(pic, 20);
}

#[test]
fn recovery_job_runs_records_errors_and_survives_an_upgrade() {
    let env = default_test_setup();
    let pic = &env.pic;
    let canister_id = env.buyback_burn_id;

    // the first round runs a minute after the install
    run_timers(pic, Duration::from_secs(2 * 60));
    let metrics_after_install = metrics(pic, canister_id);
    let recovery = &metrics_after_install["pool_recoveries"][JOB_ID];
    assert_eq!(recovery["attempts"].as_u64(), Some(1), "{recovery}");
    assert!(
        recovery["last_error"]
            .as_str()
            .is_some_and(|e| !e.is_empty()),
        "{recovery}"
    );
    assert_eq!(recovery["recovered_from_pool_subaccount"].as_u64(), Some(0));
    assert_eq!(
        metrics_after_install["exchange_jobs"]["exchange_jobs"][JOB_ID]["own_timer"],
        Value::Bool(true)
    );
    // the swap job did not get past the closed pool
    assert_eq!(
        metrics_after_install["token_swaps_metrics"]["active_swaps_len"].as_u64(),
        Some(0)
    );

    // governance starts a round at once: the guard of the last round was released
    let response: Response = execute_update(
        pic,
        env.controller,
        canister_id,
        "recover_stranded_funds",
        &Args {
            exchange_job_ids: Some(vec![1]),
        },
    );
    assert!(matches!(response, Response::Started));
    tick_n_blocks(pic, 30);
    assert_eq!(recovery_attempts(pic, canister_id), 2);

    // anyone else is turned away
    for caller in [Principal::anonymous(), random_principal()] {
        let result = pic.update_call(
            canister_id,
            caller,
            "recover_stranded_funds",
            encode_one(Args::default()).unwrap(),
        );
        assert!(result.is_err(), "{caller} reached recover_stranded_funds");
    }
    assert_eq!(recovery_attempts(pic, canister_id), 2);

    // the job runs every six hours
    run_timers(pic, Duration::from_secs(6 * 60 * 60));
    assert_eq!(recovery_attempts(pic, canister_id), 3);

    // the recovery state is kept across an upgrade, and a round runs a minute after it
    upgrade_buyback_burn_canister(pic, canister_id, &env.controller).unwrap();
    tick_n_blocks(pic, 5);
    assert_eq!(recovery_attempts(pic, canister_id), 3);
    run_timers(pic, Duration::from_secs(2 * 60));
    assert_eq!(recovery_attempts(pic, canister_id), 4);
    let metrics_after_upgrade = metrics(pic, canister_id);
    assert_eq!(
        metrics_after_upgrade["exchange_jobs"]["exchange_jobs"][JOB_ID]["own_timer"],
        Value::Bool(true)
    );
}
