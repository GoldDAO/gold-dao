use candid::encode_one;
use candid::Principal;
use pocket_ic::PocketIc;
use types::CanisterWasm;

pub fn setup_gldt_stake_canister(
    pic: &PocketIc,
    canister_id: Principal,
    wasm: CanisterWasm,
    args: gldt_stake_api_canister::Args,
    controller: Principal,
) -> Principal {
    pic.add_cycles(canister_id, 100_000_000_000_000_000_000);

    pic.set_controllers(
        canister_id,
        Some(controller.clone()),
        vec![controller.clone()],
    )
    .unwrap();

    pic.tick();

    pic.install_canister(
        canister_id,
        wasm,
        encode_one(args).unwrap(),
        Some(controller.clone()),
    );

    canister_id
}
