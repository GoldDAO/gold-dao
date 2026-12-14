#!/usr/bin/env bash

NETWORK=$1
DEPLOYMENT_VIA="proposal"

. ./scripts/extract_commit_tag_data_and_commit_sha.sh sns_rewards $NETWORK

if [[ $REINSTALL == "reinstall" ]]; then

  if [[ $NETWORK =~ ^(local|staging)$ ]]; then
    TESTMODE=true
    ICP_LEDGER_CANISTER_ID=ete3q-rqaaa-aaaal-qdlva-cai
    SNS_LEDGER_CANISTER_ID=irhm6-5yaaa-aaaap-ab24q-cai
    OGY_LEDGER_CANISTER_ID=j5naj-nqaaa-aaaal-ajc7q-cai
    SNS_GOVERNANCE_CANISTER_ID=j3ioe-7iaaa-aaaap-ab23q-cai
  elif [[ $NETWORK =~ ^(ic)$ ]]; then
    TESTMODE=false
    ICP_LEDGER_CANISTER_ID=ryjl3-tyaaa-aaaaa-aaaba-cai
    SNS_LEDGER_CANISTER_ID=tyyy3-4aaaa-aaaaq-aab7a-cai
    OGY_LEDGER_CANISTER_ID=lkwrt-vyaaa-aaaaq-aadhq-cai
    SNS_GOVERNANCE_CANISTER_ID=tr3th-kiaaa-aaaaq-aab6q-cai
  else
    echo "Error: unknown network for deployment. Found $NETWORK."
    exit 2
  fi

  ARGUMENTS="(variant { Init = record {
    test_mode = $TESTMODE;
    commit_hash = \"$COMMIT_SHA\";
    version = $BUILD_VERSION;
    icp_ledger_canister_id = principal \"$ICP_LEDGER_CANISTER_ID\";
    sns_ledger_canister_id = principal \"$SNS_LEDGER_CANISTER_ID\";
    ogy_ledger_canister_id = principal \"$OGY_LEDGER_CANISTER_ID\";
    sns_gov_canister_id = principal \"$SNS_GOVERNANCE_CANISTER_ID\"
  }})"

else
  # When unconfirmed neurons start to lose rewards (SNS proposal 428), in
  # milliseconds since the Unix epoch. Set PARTICIPATION_ENFORCEMENT_START when
  # starting the deploy job; without it the canister keeps the start it has. A
  # start in the past makes the upgrade fail.
  ENFORCEMENT_START_FIELD=""
  if [[ -n $PARTICIPATION_ENFORCEMENT_START ]]; then
    if [[ ! $PARTICIPATION_ENFORCEMENT_START =~ ^[0-9]{13}$ ]]; then
      echo "Error: PARTICIPATION_ENFORCEMENT_START must be milliseconds since the Unix epoch (13 digits). Found $PARTICIPATION_ENFORCEMENT_START."
      exit 2
    fi
    START_SECONDS=$((PARTICIPATION_ENFORCEMENT_START / 1000))
    echo "Participation enforcement start: $(date -u -d "@$START_SECONDS" 2>/dev/null || date -u -r "$START_SECONDS")"
    ENFORCEMENT_START_FIELD="participation_enforcement_start = opt ($PARTICIPATION_ENFORCEMENT_START : nat64);"
  fi

  # Voters see the upgrade argument only as bytes, so the proposal summary (the
  # CHANGELOG section of this version) must state the same start, as
  # "participation_enforcement_start = opt 1_803_859_200_000", or none at all.
  # `|| true`: the CI job sources this script under pipefail, so a section that
  # states no start would otherwise end the job here without a message.
  if [[ $NETWORK == "ic" ]]; then
    STATED_START=$(awk -v version="$VERSION" '/^### \[/ {p = ($2 == "["version"]")} p' backend/canisters/sns_rewards/CHANGELOG.md |
      grep -o 'participation_enforcement_start = opt [0-9_]*' | head -1 | grep -o '[0-9_]*$' | tr -d '_' || true)
    if [[ "$STATED_START" != "$PARTICIPATION_ENFORCEMENT_START" ]]; then
      echo "Error: the CHANGELOG of sns_rewards $VERSION states participation_enforcement_start '${STATED_START:-none}', but PARTICIPATION_ENFORCEMENT_START is '${PARTICIPATION_ENFORCEMENT_START:-not set}'. Make them match before sending the proposal."
      exit 2
    fi
  fi

  ARGUMENTS="(variant { Upgrade = record {
    version = $BUILD_VERSION;
    commit_hash = \"$COMMIT_SHA\";
    $ENFORCEMENT_START_FIELD
  }})"
fi

. ./scripts/deploy_backend_canister.sh sns_rewards $NETWORK "$ARGUMENTS" $DEPLOYMENT_VIA $VERSION $REINSTALL
