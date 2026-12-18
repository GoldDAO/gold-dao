use crate::buyback_burn_suite::setup::setup_buyback_burn::setup_buyback_burn_canister;
use crate::utils::random_principal;
use crate::utils::tick_n_blocks;
use bity_ic_canister_time::HOUR_IN_MS;
use bity_ic_types::BuildVersion;
use buyback_burn_api::exchange_job_config::ExchangeJobConfig;
use buyback_burn_api::icpswap::ICPSwapConfig;
use buyback_burn_api::stake_icp_config::StakeIcpConfig;
use buyback_burn_api::swap_config::ExchangeConfig;
use buyback_burn_api::Args;
use candid::CandidType;
use candid::Deserialize;
use candid::Principal;
use ic_ledger_types::Tokens;
use pocket_ic::{PocketIc, PocketIcBuilder};
use std::time::Duration;
use types::CanisterId;
use types::TokenSymbol;

// The job sells from this subaccount, like the GLDT job on mainnet.
pub const GLDT_JOB_SOURCE_SUBACCOUNT: [u8; 32] = {
    let mut subaccount = [0; 32];
    subaccount[31] = 1;
    subaccount
};

#[derive(CandidType, Deserialize, Debug)]
pub struct RegisterDappCanisterRequest {
    pub canister_id: Option<Principal>,
}

pub struct TestEnv {
    pub controller: Principal,
    pub buyback_burn_id: CanisterId,
    pub pic: PocketIc,
}

use std::fmt;
use std::fmt::Debug;
use std::fmt::Formatter;
impl Debug for TestEnv {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestEnv")
            .field("buyback_burn_id", &self.buyback_burn_id.to_text())
            .finish()
    }
}
pub struct TestEnvBuilder {
    controller: Principal,
    buyback_burn_id: CanisterId,
    stake_icp_fallback: bool,
}

impl Default for TestEnvBuilder {
    fn default() -> Self {
        Self {
            controller: random_principal(),
            buyback_burn_id: Principal::from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            stake_icp_fallback: false,
        }
    }
}

impl TestEnvBuilder {
    pub fn new() -> Self {
        TestEnvBuilder::default()
    }

    pub fn with_controller(mut self, principal: Principal) -> Self {
        self.controller = principal;
        self
    }

    /// Runs the job on the shared timer, which stakes ICP when no job swaps,
    /// like the GOLDAO and OGY jobs on mainnet.
    pub fn with_stake_icp_fallback(mut self) -> Self {
        self.stake_icp_fallback = true;
        self
    }

    pub fn build(&mut self) -> TestEnv {
        let mut pic = PocketIcBuilder::new()
            .with_sns_subnet()
            .with_application_subnet()
            .build();

        let sns_subnet = pic.topology().get_sns().unwrap();

        self.buyback_burn_id =
            pic.create_canister_on_subnet(Some(self.controller.clone()), None, sns_subnet);

        let buyback_burn_init_args = Args::Init(buyback_burn_api::init::InitArgs {
            test_mode: true,
            version: BuildVersion::min(),
            exchange_configs: vec![ExchangeJobConfig {
                token_to_sell: TokenSymbol::ICP,
                token_to_buy: TokenSymbol::GLDT,
                exchange: ExchangeConfig::ICPSwap(ICPSwapConfig {
                    swap_canister_id: Principal::from_text("k46ek-4qaaa-aaaag-qcyzq-cai").unwrap(),
                    zero_for_one: true,
                }),
                rate_per_interval: 714_286,
                job_interval_ms: 6 * HOUR_IN_MS,
                source_subaccount: Some(GLDT_JOB_SOURCE_SUBACCOUNT),
                min_amount: Tokens::from_e8s(10_000_000),
                max_amount: None,
                destination_account: None,
                constraints: vec![
                    buyback_burn_api::swap_constraint::SwapConstraint::MaxSellRatio(500),
                    buyback_burn_api::swap_constraint::SwapConstraint::MinSellRatio(100),
                ],
                post_transfer_action: None,
                max_slippage_bps: None,
                own_timer: Some(!self.stake_icp_fallback),
            }],
            icp_swap_canister_id: Principal::from_text("7eikv-2iaaa-aaaag-qdgwa-cai").unwrap(),
            commit_hash: "".to_string(),
            authorized_principals: vec![self.controller.clone()],
            stake_icp_config: self.stake_icp_fallback.then(|| StakeIcpConfig {
                job_interval_ms: HOUR_IN_MS,
                ..StakeIcpConfig::default()
            }),
        });

        let buyback_burn_canister_id = setup_buyback_burn_canister(
            &mut pic,
            self.buyback_burn_id,
            buyback_burn_init_args,
            self.controller,
        );

        // Tuesday Jun 18, 2024, 9:00:00 AM
        pic.advance_time(Duration::from_millis(HOUR_IN_MS));
        tick_n_blocks(&pic, 5);

        TestEnv {
            controller: self.controller,
            buyback_burn_id: buyback_burn_canister_id,
            pic,
        }
    }
}
