#!/usr/bin/env bash

NETWORK=$1
DEPLOYMENT_VIA="direct"

. ./scripts/extract_commit_tag_data_and_commit_sha.sh management $NETWORK

if [[ $REINSTALL == "reinstall" ]]; then

  if [[ $NETWORK =~ ^(local|staging)$ ]]; then
    TESTMODE=true
    # the key that runs this deploy (in CI the PEM_FILE_STAGING key)
    AUTHORIZED_PRINCIPALS="principal \"$(dfx identity get-principal)\";"
  elif [[ $NETWORK =~ ^(ic)$ ]]; then
    TESTMODE=false
    # Gold DAO SNS governance and gold_dao_master (wmy6h), no deployment key. The list is set
    # at install only: a release tagged management-vX.Y.Z-reinstall applies it. The canister
    # keeps nothing else than the maintenance flag, which a reinstall sets to false.
    AUTHORIZED_PRINCIPALS="principal \"tr3th-kiaaa-aaaaq-aab6q-cai\"; principal \"wmy6h-hcvng-76kf7-uj5m2-tgm3w-nmo7m-avslw-qmsrg-32yuq-uccuk-5ae\";"
  else
    echo "Error: unknown network for deployment. Found $NETWORK."
    exit 2
  fi

  ARGUMENTS="(variant { Init = record {
    test_mode = $TESTMODE;
    commit_hash = \"$COMMIT_SHA\";
    version = $BUILD_VERSION;
    authorized_principals = vec { $AUTHORIZED_PRINCIPALS };
  }})"

else
  ARGUMENTS="(variant { Upgrade = record {
    version = $BUILD_VERSION;
    commit_hash = \"$COMMIT_SHA\";
  }})"
fi

. ./scripts/deploy_backend_canister.sh management $NETWORK "$ARGUMENTS" $DEPLOYMENT_VIA $VERSION $REINSTALL
