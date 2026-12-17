# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## Versions

### [1.1.0] - 2026-12-18

#### Added

- **Managed neurons**: The canister keeps the IDs of the OGY and WTN neurons it manages, and the jobs fetch, claim and disburse those neurons only, with one `get_neuron` call each. `stake_sns_neuron` adds the neuron it creates, and the new `update_managed_neurons` method (with `update_managed_neurons_validate` for a generic function proposal) adds and removes IDs. The upgrade to this version takes the IDs from the neurons the canister claimed itself, today one OGY and one WTN neuron. The metrics show the managed IDs.
- **Authorized principals on upgrade**: The upgrade argument takes an optional `authorized_principals` list. When given, it replaces the principals that may call the governance methods (`manage_sns_neuron`, `stake_sns_neuron`, `update_managed_neurons` and the other methods behind the same guard). Left out, the list stays as it is, so earlier upgrade arguments keep working. Production upgrades from the deploy script send Gold DAO SNS governance (tr3th) alone.
- **Ingress inspection**: `canister_inspect_message` turns away ingress calls to the governance methods from callers that are not authorized principals, so the canister does not pay for messages that can only fail. The guards of the methods stay.

#### Fixed

- **Neuron fetching**: The jobs no longer page through `list_neurons(of_principal)`, which returns at most 100 neurons per principal.
- **Failed neuron commands**: `manage_sns_neuron` fails (traps) when SNS governance refuses the command, so the proposal that ran it fails too; it answered `Success` before. `stake_sns_neuron` stops when the ledger refuses the transfer.
- **Config kept**: The jobs write back only the neurons they fetched instead of their whole manager, so a config or managed neuron change made while a job runs stays. The upgrade no longer resets the OGY rewards threshold to 100'000 OGY.
- **Reward distribution**: `distribute_rewards` no longer traps when the ledger fee call fails or the balance does not cover the fee.

#### Changed

- **Staging authorized principals**: Staging and local installs put the key that runs the deploy on the list instead of the fixed staging key `465sx`.
- **Candid interface**: `can.did` extracted again from the canister wasm. It now also lists `update_ogy_config`, `update_wtn_config` and `icrc10_supported_standards`, which were missing.

### [1.0.10] - 2025-12-02

#### Modified

- Reduce claiming limit for OGY rewards on SNS neuron controller to 100'000 OGY.

### [1.0.9] - 2025-12-02

#### Modified

- Update all libraries to run with bity crates
  
### [1.0.8] - 2025-07-18

#### Added

- **Support of ICRC10 standard**: ICRC-10 is a standard aimed at simplifying the discovery of supported standards by canisters on the Internet Computer. By providing a unified method, icrc10_supported_standards, canisters can easily expose the standards they implement, enhancing interoperability and easing integration efforts across the ecosystem.

### [1.0.7] - 2025-03-27

#### New

- **WTN Neuron support**: Add methods allowing to stake WTN tokens and specify dissolve delay for the created neuron.

### [1.0.6] - 2024-11-19

#### Fixed

- **Candid interface**: Add __get_candid_interface_tmp_hack to depict the interface on the dashboard.

### [1.0.5] - 2024-09-25

#### New

- **State**: Include versioning and commit info in state.

### [1.0.4] - 2024-09-04

#### Changed

- **Dependencies**: Updated Rust CDK dependencies to the latest versions to improve compatibility and performance.

### [1.0.3] - 2024-08-20

#### Description

#### Fixed

- **Error handling** : Enhancing error handling while claiming rewards.
- **Job Scheduling** : Deleted unnecessary run function recursive call.

#### Added

- get_available_rewards query

### [1.0.2] - 2024-08-06

#### Description

#### Fixed

- **Neuron Metrics** : Fixed an issue where the incorrect deposit account was displayed for neuron metrics due to incorrect account owner specification. The fix involved extending the NeuronManager trait with a get_neuron_metrics function that automatically handles adding the respective SNS governance canister ID.

### [1.0.1] - 2024-08-06

#### Changed

- correct temporary authorized_principal for initial setup
  
### [1.0.0] - 2024-07-18

#### Description

This marks the initial release of SNS Neuron Controller Canister (sns_neuron_controller canister). It implements the NeuronManager trait, providing functionality to interact with the SNS governance canisters. Key features include daily processing of neurons, claiming rewards, and distributing these rewards based on specified thresholds.

#### Added

- first release with all management methods of any SNS neuron
- Introduced NeuronManager and NeuronRewardsManager traits for managing SNS neurons with the following methods:
  - fetch_and_sync_neurons
  - get_available_rewards
  - claim_rewards
  - distribute_rewards
- Implemented NeuronManager functionality for OGYNeuron
- Implemented NeuronRewardsManager functionality for OGYNeuron
