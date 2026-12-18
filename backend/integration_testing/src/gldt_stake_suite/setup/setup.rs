use crate::gldt_stake_suite::setup::setup_gldt_stake::setup_gldt_stake_canister;
use crate::gldt_stake_suite::setup::setup_ledger::setup_ledgers;
use crate::gldt_stake_suite::setup::setup_rewards::setup_rewards_canister;
use crate::gldt_stake_suite::setup::*;
use crate::sns_test_env::sns_test_env::SnsTestEnv;
use crate::sns_test_env::utils::generate_neuron_data;
use crate::utils::random_principal;
use crate::wasms::GLDT_STAKE;
use bity_ic_icrc3_old::config::ICRC3Config;
use bity_ic_icrc3_old::config::ICRC3Properties;
use bity_ic_types::BuildVersion;
use candid::CandidType;
use candid::Deserialize;
use candid::Principal;
use gldt_stake_api_canister::Args;
use icrc_ledger_types::icrc1::account::Account;
use icrc_ledger_types::icrc3::blocks::SupportedBlockType;
use pocket_ic::{PocketIc, PocketIcBuilder};
use sns_governance_canister::types::Neuron;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use std::time::SystemTime;
use types::CanisterId;
use types::CanisterWasm;

#[derive(CandidType, Deserialize, Debug)]
pub struct RegisterDappCanisterRequest {
    pub canister_id: Option<Principal>,
}

pub struct GldtStakeTestEnv {
    pub controller: Principal,
    pub gld_sns_test_env: SnsTestEnv,
    pub neuron_data: HashMap<usize, Neuron>,
    pub token_ledgers: HashMap<String, Principal>,
    pub gldt_stake_canister_id: CanisterId,
    pub gld_rewards_canister_id: CanisterId, // could be mocked
    pub pic: Rc<RefCell<PocketIc>>,
    pub ledger_fees: HashMap<String, Nat>,
}

impl std::fmt::Debug for GldtStakeTestEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("GldtStakeTestEnv")
            .field("controller", &self.controller)
            .field("gld_sns_test_env", &self.gld_sns_test_env)
            .field("neuron_data", &self.neuron_data)
            .field("token_ledgers", &self.token_ledgers)
            .field("gldt_stake_canister_id", &self.gldt_stake_canister_id)
            .field("gld_rewards_canister_id", &self.gld_rewards_canister_id)
            .field("ledger_fees", &self.ledger_fees)
            .finish()
    }
}

pub struct GldtStakeTestEnvBuilder {
    controller: Principal,
    token_symbols: Vec<String>,
    // Canister ids parameters
    sns_governance_id: CanisterId,
    gld_rewards_canister_id: CanisterId, // could be mocked
    // Ledger parameters
    initial_ledger_accounts: Vec<(Account, Nat)>,
    ledger_fees: HashMap<String, Nat>,
    gldt_stake_wasm: CanisterWasm,
    icrc3_constants: ICRC3Properties,
}

/// Small limits, so the tests reach the archiving and throttling paths.
fn test_icrc3_constants() -> ICRC3Properties {
    let mut constants = ICRC3Properties::default();
    constants.max_memory_size_bytes = 60000;
    constants.tx_window = Duration::from_millis(500);
    constants.max_transactions_in_window = 10;
    constants.max_blocks_per_response = 100;
    constants.max_transactions_to_purge = 5;
    constants.initial_cycles = 5_000_000_000_000;
    constants.reserved_cycles = 5_000_000_000_000;
    constants
}

/// What gldt_stake on mainnet reports through icrc3_get_properties (December 2026).
pub fn mainnet_icrc3_constants() -> ICRC3Properties {
    let mut constants = ICRC3Properties::default();
    constants.max_memory_size_bytes = 1_073_741_824;
    constants.tx_window = Duration::from_secs(86_400);
    constants.max_transactions_in_window = 1_000;
    constants.max_blocks_per_response = 100;
    constants.max_transactions_to_purge = 500;
    constants.max_unarchived_transactions = 1_000;
    constants.ttl_for_non_archived_transactions = Duration::from_secs(120);
    constants.initial_cycles = 5_000_000_000_000;
    constants.reserved_cycles = 2_000_000_000_000;
    constants
}

impl Default for GldtStakeTestEnvBuilder {
    fn default() -> Self {
        Self {
            controller: random_principal(),
            sns_governance_id: Principal::from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            gld_rewards_canister_id: Principal::from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            token_symbols: vec![],
            initial_ledger_accounts: vec![],
            ledger_fees: HashMap::new(),
            gldt_stake_wasm: GLDT_STAKE.clone(),
            icrc3_constants: test_icrc3_constants(),
        }
    }
}

impl GldtStakeTestEnvBuilder {
    pub fn new() -> Self {
        GldtStakeTestEnvBuilder::default()
    }

    pub fn with_controller(mut self, principal: Principal) -> Self {
        self.controller = principal;
        self
    }

    /// Installs this wasm instead of the one built from this branch.
    pub fn with_gldt_stake_wasm(mut self, wasm: CanisterWasm) -> Self {
        self.gldt_stake_wasm = wasm;
        self
    }

    pub fn with_icrc3_constants(mut self, constants: ICRC3Properties) -> Self {
        self.icrc3_constants = constants;
        self
    }

    pub fn add_token_ledger(
        mut self,
        symbol: &str,
        initial_balances: &mut Vec<(Account, Nat)>,
        transaction_fee: Nat,
    ) -> Self {
        self.token_symbols.push(symbol.to_string());
        self.initial_ledger_accounts.append(initial_balances);
        self.ledger_fees.insert(symbol.to_string(), transaction_fee);
        self
    }

    pub fn build(&mut self) -> GldtStakeTestEnv {
        let pic_ref: Rc<RefCell<PocketIc>> = Rc::new(RefCell::new(
            PocketIcBuilder::new()
                .with_sns_subnet()
                .with_application_subnet()
                .with_fiduciary_subnet()
                .with_nns_subnet()
                .with_system_subnet()
                .build(),
        ));
        let pic = pic_ref.borrow();
        pic.set_time(
            (SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(1718776800000)).into(),
        ); // Wednesday Jun 19, 2024, 6:00:00 AM

        let sns_subnet = pic.topology().get_sns().unwrap();

        self.gld_rewards_canister_id =
            pic.create_canister_on_subnet(Some(self.controller.clone()), None, sns_subnet);
        let gldt_stake_canister_id =
            pic.create_canister_on_subnet(Some(self.controller.clone()), None, sns_subnet);

        // NOTE: Neuron Permissions should be granted to the controller
        let (gldt_stake_neuron_data, _) =
            generate_neuron_data(0, 2, 1, &vec![gldt_stake_canister_id]);

        let gld_sns_test_env =
            SnsTestEnv::goldao(&pic_ref, self.controller, &gldt_stake_neuron_data, None);
        let sns_gov_canister_id = gld_sns_test_env.governance_id;

        self.sns_governance_id = sns_gov_canister_id;
        println!("sns_governance_id : {}", sns_gov_canister_id);

        let mut token_ledgers = setup_ledgers(
            &pic,
            self.controller.clone(),
            self.token_symbols.clone(),
            self.initial_ledger_accounts.clone(),
            self.ledger_fees.clone(),
        );
        let goldao_sns_ledger_canister_id = gld_sns_test_env.ledger_id;
        token_ledgers.insert(
            "gldgov_ledger_canister_id".to_string(),
            goldao_sns_ledger_canister_id,
        );

        let gld_sns_rewards_canister_id = setup_rewards_canister(
            &pic,
            self.gld_rewards_canister_id,
            &token_ledgers,
            sns_gov_canister_id,
            &self.controller,
        );

        let mut reward_types = HashMap::new();
        reward_types.insert(
            "GOLDAO".to_string(),
            (
                token_ledgers
                    .get("goldao_ledger_canister_id")
                    .unwrap()
                    .clone(),
                self.ledger_fees.get("GOLDAO").unwrap().clone(),
            ),
        );
        reward_types.insert(
            "OGY".to_string(),
            (
                token_ledgers.get("ogy_ledger_canister_id").unwrap().clone(),
                self.ledger_fees.get("OGY").unwrap().clone(),
            ),
        );
        reward_types.insert(
            "ICP".to_string(),
            (
                token_ledgers.get("icp_ledger_canister_id").unwrap().clone(),
                self.ledger_fees.get("ICP").unwrap().clone(),
            ),
        );
        reward_types.insert(
            "WTN".to_string(),
            (
                token_ledgers.get("icp_ledger_canister_id").unwrap().clone(),
                self.ledger_fees.get("ICP").unwrap().clone(),
            ),
        );
        // pic.set_time(
        //     (SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(1733486460000)).into(),
        // ); // Friday 6 Dec 2024, 12:01:00

        let constants = self.icrc3_constants.clone();

        let gldt_stake_init_args = Args::Init(gldt_stake_api_canister::init::InitArgs {
            test_mode: true,
            version: BuildVersion::min(),
            commit_hash: "integration_testing".to_string(),
            authorized_principals: vec![self.controller],
            gld_sns_rewards_canister_id: gld_sns_rewards_canister_id,
            gld_sns_governance_canister_id: self.sns_governance_id,
            goldao_ledger_id: token_ledgers
                .get("goldao_ledger_canister_id")
                .unwrap()
                .clone(),
            gldt_ledger_id: token_ledgers
                .get("gldt_ledger_canister_id")
                .unwrap()
                .clone(),
            allowed_reward_tokens: vec!["GOLDAO".to_string(), "ICP".to_string(), "OGY".to_string()],
            apy_limit: None,
            icrc3_config: ICRC3Config {
                supported_blocks: vec![SupportedBlockType {
                    block_type: "add_stake".to_string(),
                    url: "https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types".to_string(),
                },SupportedBlockType {
                    block_type: "claim_rewards".to_string(),
                    url: "https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types".to_string(),
                },SupportedBlockType {
                    block_type: "start_dissolving".to_string(),
                    url: "https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types".to_string(),
                },SupportedBlockType {
                    block_type: "dissolve_instantly".to_string(),
                    url: "https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types".to_string(),
                },SupportedBlockType {
                    block_type: "withdraw".to_string(),
                    url: "https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types".to_string(),
                },],
                constants,
            },
        });

        setup_gldt_stake_canister(
            &pic,
            gldt_stake_canister_id,
            self.gldt_stake_wasm.clone(),
            gldt_stake_init_args,
            self.controller,
        );

        GldtStakeTestEnv {
            controller: self.controller,
            gld_sns_test_env: gld_sns_test_env,
            neuron_data: gldt_stake_neuron_data,
            token_ledgers,
            gldt_stake_canister_id: gldt_stake_canister_id,
            gld_rewards_canister_id: self.gld_rewards_canister_id,
            pic: Rc::clone(&pic_ref),
            ledger_fees: self.ledger_fees.clone(),
        }
    }
}
