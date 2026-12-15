#!/usr/bin/env bash

NETWORK=$1
DEPLOYMENT_VIA="direct"

. ./scripts/extract_commit_tag_data_and_commit_sha.sh gldt_stake $NETWORK

# Shared config
ICP_LEDGER_CANISTER_ID=ryjl3-tyaaa-aaaaa-aaaba-cai
OGY_LEDGER_CANISTER_ID=lkwrt-vyaaa-aaaaq-aadhq-cai
GOLDAO_LEDGER_CANISTER_ID=tyyy3-4aaaa-aaaaq-aab7a-cai
GOLDAO_SNS_GOVERNANCE_CANISTER_ID=tr3th-kiaaa-aaaaq-aab6q-cai
GOLDAO_SNS_REWARDS_CANISTER_ID=iyehc-lqaaa-aaaap-ab25a-cai
ALLOWED_REWARD_TOKENS="vec { \"GOLDAO\" }"
ICRC3_SUPPORTED_BLOCKS="vec {
  record { block_type = \"add_stake\"; url = \"https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types\"; };
  record { block_type = \"claim_rewards\"; url = \"https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types\"; };
  record { block_type = \"start_dissolving\"; url = \"https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types\"; };
  record { block_type = \"dissolve_instantly\"; url = \"https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types\"; };
  record { block_type = \"withdraw\"; url = \"https://github.com/dfinity/ICRC/blob/main/ICRCs/ICRC-3/README.md#supported-block-types\"; };
}"
ICRC3_CONSTANTS="record {
  tx_window = record { secs = 86400 : nat64; nanos = 0 : nat32; };
  max_transactions_in_window = 1000 : nat;
  max_memory_size_bytes = 1073741824 : nat;
  max_blocks_per_response = 100 : nat;
  initial_cycles = 5_000_000_000_000 : nat;
  reserved_cycles = 2_000_000_000_000 : nat;
  max_transactions_to_purge = 500 : nat;
  ttl_for_non_archived_transactions = record { secs = 120 : nat64; nanos = 0 : nat32; };
  max_unarchived_transactions = 1000 : nat;
}"
ICRC3_CONFIG="record {
  supported_blocks = $ICRC3_SUPPORTED_BLOCKS;
  constants = $ICRC3_CONSTANTS;
}"

# Who may call the governance methods (manage_sns_neuron, manual_token_transfer and the
# others behind caller_is_governance_principal) in production: Gold DAO SNS governance and
# gold_dao_master (wmy6h). No deployment key: a CI key on this list can command the
# canister's GOLDAO neuron and move every token the canister holds. Every production
# upgrade sends this list, so the canister always has exactly these.
IC_AUTHORIZED_PRINCIPALS="vec {
  principal \"$GOLDAO_SNS_GOVERNANCE_CANISTER_ID\";
  principal \"wmy6h-hcvng-76kf7-uj5m2-tgm3w-nmo7m-avslw-qmsrg-32yuq-uccuk-5ae\"
}"

# Staging and local: the key that runs this deploy (in CI the PEM_FILE_STAGING key). Every
# staging upgrade sends it too, so a rotated CI key replaces the old one on the next deploy.
if [[ $NETWORK =~ ^(local|staging)$ ]]; then
  DEPLOYER_PRINCIPALS="vec { principal \"$(dfx identity get-principal)\" }"
fi

if [[ $REINSTALL == "reinstall" ]]; then
  if [[ $NETWORK =~ ^(local|staging)$ ]]; then
    TESTMODE=true
    AUTHORIZED_PRINCIPALS=$DEPLOYER_PRINCIPALS
    WHITELIST=$DEPLOYER_PRINCIPALS
    GLDT_LEDGER_ID=6uad6-fqaaa-aaaam-abovq-cai
  elif [[ $NETWORK =~ ^(ic)$ ]]; then
    TESTMODE=false
    AUTHORIZED_PRINCIPALS=$IC_AUTHORIZED_PRINCIPALS
    WHITELIST=$IC_AUTHORIZED_PRINCIPALS
    GLDT_LEDGER_ID=6c7su-kiaaa-aaaar-qaira-cai
  else
    echo "Error: unknown network for deployment. Found $NETWORK."
    exit 2
  fi
  ARGUMENTS="(variant { Init = record {
    test_mode = $TESTMODE;
    commit_hash = \"$COMMIT_SHA\";
    version = $BUILD_VERSION;
    authorized_principals = $AUTHORIZED_PRINCIPALS;
    whitelist = $WHITELIST;
    gldt_ledger_id = principal \"$GLDT_LEDGER_ID\";
    goldao_ledger_id = principal \"$GOLDAO_LEDGER_CANISTER_ID\";
    gld_sns_rewards_canister_id = principal \"$GOLDAO_SNS_REWARDS_CANISTER_ID\";
    gld_sns_governance_canister_id = principal \"$GOLDAO_SNS_GOVERNANCE_CANISTER_ID\";
    allowed_reward_tokens = $ALLOWED_REWARD_TOKENS;
    icrc3_config = $ICRC3_CONFIG;
    }})"
else
  if [[ $NETWORK == "ic" ]]; then
    UPGRADE_AUTHORIZED_PRINCIPALS="opt $IC_AUTHORIZED_PRINCIPALS"
  else
    UPGRADE_AUTHORIZED_PRINCIPALS="opt $DEPLOYER_PRINCIPALS"
  fi
  ARGUMENTS="(variant { Upgrade = record {
    version = $BUILD_VERSION;
    commit_hash = \"$COMMIT_SHA\";
    authorized_principals = $UPGRADE_AUTHORIZED_PRINCIPALS;
  }})"
fi

. ./scripts/deploy_backend_canister.sh gldt_stake $NETWORK "$ARGUMENTS" $DEPLOYMENT_VIA $VERSION $REINSTALL

