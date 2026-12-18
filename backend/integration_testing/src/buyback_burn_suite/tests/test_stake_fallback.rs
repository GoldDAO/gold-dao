//! The swap pool and the ledgers are not installed here, so the job on the
//! shared timer finds its pool closed, as on mainnet while ICPSwap pools are
//! withdraw-only. The round must keep the ICP instead of staking it.

use crate::buyback_burn_suite::setup::setup::TestEnvBuilder;
use crate::utils::tick_n_blocks;
use candid::{encode_one, Principal};
use pocket_ic::PocketIc;
use serde_bytes::ByteBuf;
use std::time::Duration;
use types::{CanisterId, HttpRequest, HttpResponse};

const KEPT: &str = "keeping the ICP instead of staking it";
const STAKED: &str = "No constrained swap conditions met, staking ICP.";

fn logs(pic: &PocketIc, canister_id: CanisterId) -> String {
    let request = HttpRequest {
        method: "GET".to_string(),
        url: "/logs".to_string(),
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
    String::from_utf8(response.body.to_vec()).unwrap()
}

#[test]
fn a_closed_pool_keeps_the_icp_instead_of_staking_it() {
    let env = TestEnvBuilder::new().with_stake_icp_fallback().build();
    let pic = &env.pic;

    // a round runs within each hour of the stake interval
    let step = Duration::from_secs(5 * 60);
    for _ in 0..(3 * 60 / 5) {
        pic.advance_time(step);
        tick_n_blocks(pic, 5);
    }
    tick_n_blocks(pic, 20);

    let logs = logs(pic, env.buyback_burn_id);
    assert!(logs.contains(KEPT), "no round kept the ICP:\n{logs}");
    assert!(!logs.contains(STAKED), "a round staked ICP:\n{logs}");
    assert!(!logs.contains("stake_icp:"), "a round staked ICP:\n{logs}");
}
