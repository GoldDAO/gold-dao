use crate::gldt_stake_suite::setup::default_test_setup;
use crate::gldt_stake_suite::utils::upgrade_gldt_stake;
use crate::utils::random_principal;
use crate::wasms::GLDT_STAKE;
use bity_ic_types::BuildVersion;
use candid::{encode_args, encode_one, CandidType, Principal};
use gldt_stake_api_canister::post_upgrade::UpgradeArgs;
use gldt_stake_api_canister::Args;
use pocket_ic::PocketIc;
use serde::Serialize;

// The upgrade argument as the deploy script sent it before `authorized_principals` existed.
#[derive(CandidType, Serialize)]
struct UpgradeArgsBefore {
    version: BuildVersion,
    commit_hash: String,
}

#[derive(CandidType, Serialize)]
enum ArgsBefore {
    Upgrade(UpgradeArgsBefore),
}

fn upgrade(pic: &PocketIc, canister_id: Principal, controller: Principal, encoded_args: Vec<u8>) {
    upgrade_gldt_stake(pic, canister_id, controller, &GLDT_STAKE, encoded_args);
}

fn upgrade_with(
    pic: &PocketIc,
    canister_id: Principal,
    controller: Principal,
    authorized_principals: Option<Vec<Principal>>,
) {
    let args = Args::Upgrade(UpgradeArgs {
        version: BuildVersion::min(),
        commit_hash: "test".to_string(),
        authorized_principals,
    });
    upgrade(pic, canister_id, controller, encode_one(args).unwrap());
}

// retry_shutdown_payouts_validate is guarded by caller_is_governance_principal and changes
// nothing, so a call that goes through means the caller is authorized.
fn is_authorized(pic: &PocketIc, canister_id: Principal, caller: Principal) -> bool {
    pic.query_call(
        canister_id,
        caller,
        "retry_shutdown_payouts_validate",
        encode_args(()).unwrap(),
    )
    .is_ok()
}

#[test]
fn upgrade_keeps_or_replaces_authorized_principals() {
    let test_env = default_test_setup();
    let pic = test_env.pic.borrow();
    let canister_id = test_env.gldt_stake_canister_id;
    let controller = test_env.controller;
    let stranger = random_principal();

    // The test setup installs the canister with the controller as the only authorized principal.
    assert!(is_authorized(&pic, canister_id, controller));
    assert!(!is_authorized(&pic, canister_id, stranger));

    // An upgrade argument without the field, as every release so far has sent it, keeps the list.
    let before = ArgsBefore::Upgrade(UpgradeArgsBefore {
        version: BuildVersion::min(),
        commit_hash: "test".to_string(),
    });
    upgrade(&pic, canister_id, controller, encode_one(before).unwrap());
    assert!(is_authorized(&pic, canister_id, controller));
    assert!(!is_authorized(&pic, canister_id, stranger));

    // `None` keeps the list too.
    upgrade_with(&pic, canister_id, controller, None);
    assert!(is_authorized(&pic, canister_id, controller));

    // A new list replaces the old one completely.
    let new_admin = random_principal();
    upgrade_with(&pic, canister_id, controller, Some(vec![new_admin]));
    assert!(is_authorized(&pic, canister_id, new_admin));
    assert!(!is_authorized(&pic, canister_id, controller));

    // The next plain upgrade leaves the replaced list alone.
    upgrade_with(&pic, canister_id, controller, None);
    assert!(is_authorized(&pic, canister_id, new_admin));
    assert!(!is_authorized(&pic, canister_id, controller));

    // An empty list leaves no one authorized (the SNS governance canister included).
    upgrade_with(&pic, canister_id, controller, Some(vec![]));
    assert!(!is_authorized(&pic, canister_id, new_admin));
}
