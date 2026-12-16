# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## Versions

### [1.2.0] - 2026-12-15

This release implements SNS motion 428, the quarterly confirmation of participation, and sets when it starts.

- **Start: 1 February 2027, 00:00 UTC.** The upgrade argument of this proposal sets `participation_enforcement_start = opt 1_801_440_000_000` (milliseconds since the Unix epoch). Until then every neuron earns rewards as before.
- **What neuron owners do**: confirm once per quarter that "I vote myself, or I chose the neuron I follow", on the Govern page of app.gold-dao.org or by calling `confirm_participation`. One confirmation covers every GOLDAO neuron on which the confirming principal had a permission, for example as a hotkey, at the last daily update (09:00 UTC). New and split neurons, and neurons that get a new hotkey, can be confirmed from the next daily update on.
- **Launch**: a confirmation made from now until 31 March 2027 is valid until 30 June 2027. After that, a confirmation is valid until the end of its quarter, or of the next quarter when made in the last 14 days of a quarter.
- **Without a confirmation**: from the start, or from the end of the confirmed period, the share of a neuron's maturity gain that counts towards rewards falls linearly from 100% to 0% over 28 days. The share is taken at each daily update (09:00 UTC) and applies to the maturity gained since the previous one, so a confirmation counts from the next daily update on, for the whole day before it. What a neuron loses goes to the confirmed neurons and is not paid back after a late confirmation.
- **Neurons owned by canisters** (such as the ORIGYN neuron controller) must call `confirm_participation` from that canister.
- **No way back after the start**: a downgrade to 1.1.5 drops all confirmations and the start, and once 1 February 2027 has passed it can't be set again as the start.

#### Added

- **Confirmation of participation**: according to proposal 428, rewards need a confirmation of participation once per quarter. `confirm_participation` confirms every GOLDAO neuron on which the caller has a permission until the end of the quarter, or of the next quarter when called in the last 14 days of a quarter. Confirmations made before the end of the quarter in which enforcement starts last until the end of the following quarter. The neurons of each principal come from an index that sns_rewards fills right after an install or upgrade and keeps up to date at the daily update, so a confirmation needs no call to SNS governance and covers any number of neurons.
- **Reward decay for unconfirmed neurons**: from `participation_enforcement_start` (upgrade argument, in milliseconds), the share of an unconfirmed neuron's maturity gain that counts towards rewards falls linearly from 100% to 0% over 28 days. The rest goes to the confirmed neurons and is not paid later. A later upgrade can move a start that is still in the future; the confirmations made so far then count as if the new start had been set from the beginning. An upgrade with a start in the past, more than a year ahead, or after the current start has passed fails.
- **Participation status**: `get_participation_status` returns the confirmation and current reward share of a list of neurons, at most 500 per call, and whether each one met the conditions for rewards at the last daily update. The metrics show how many neurons are confirmed. The daily update drops confirmations under which a neuron's share has fallen to zero, after which `confirmed_until` of that neuron is empty; its share stays zero.
- **Limits against cycle drain**: after a successful confirmation a caller waits 10 minutes before the next one (`RateLimited`). A `canister_inspect_message` turns away ingress messages to `confirm_participation` from the anonymous principal or with an argument over 64 bytes, and those to `get_participation_status` over 21 KB, before the canister pays for them.

#### Changed

- **Dependencies**: candid 0.10.20, from 0.10.17 in 1.1.5.
- **Test mode**: a canister in test mode, as on staging, scans all neurons at the daily update instead of stopping after about 500. This canister runs with test mode off, so nothing changes for it.

#### Fixed

- **Maturity gains**: A neuron that starts to be tracked, or is tracked again after it was not eligible, takes the maturity disbursements it already has in progress as accounted for. Every sync takes the current maturity as the base for the next one, also when the maturity went down.
- **Payment rounds**: A round with failed payments goes to the history after three retries, with the status of each payment, and what it could not pay goes back to the reward pool, so those neurons get their share in a later round. A round of one token no longer holds back the rounds of the other tokens. A completed payment adds its maturity to the neuron's rewarded maturity once, when it completes. The in-progress flags of the distributions are cleared when a job stops early and on upgrade.
- **History queries**: `get_n_history`, `get_maturity_history_of_neuron`, `get_all_neurons_maturity`, `get_active_payment_rounds`, `get_historic_payment_round`, `get_historic_payment_rounds` and `http_request` answer only as queries, and `canister_inspect_message` turns away ingress update calls to them. `get_n_history` and `get_maturity_history_of_neuron` return at most 1,000 entries, `get_historic_payment_rounds` the first 10 rounds, and `get_historic_payment_round` reads only the round it is asked for.
- **Next round id**: The weekly distribution picks the id of the next round from the keys of the stored rounds, without reading the rounds.
- **Cycle drain through claims**: `claim_reward` and `claim_rewards_batch` refuse the anonymous principal and oversized arguments, in `canister_inspect_message` and again in a guard for calls from other canisters. `claim_rewards_batch` accepts at most 1,000 entries, claims a repeated neuron and token pair once, and checks the caller's permissions with one `list_neurons` call instead of one `get_neuron` call per entry. SNS governance lists no more than the first 100 neurons of a principal, so for a caller with more, the claimed neurons missing from that list are looked up in the neuron index and each one found there is checked with a `get_neuron` call. Permissions are always checked with SNS governance at the time of the claim, because the rewards are paid to the caller. An entry for a neuron that is not the caller's, or that does not exist, now fails with `NeuronHotKeyInvalid` instead of `NeuronDoesNotExist`.

### [1.1.5] - 2026-06-20

#### Changed

- **GOLDAO fee**: Updated the GOLDAO fee value

### [1.1.4] - 2026-05-08

#### FIXED

- **Token parsing bug** : Fix the bug with parsing GLDT token while claiming rewards

### [1.1.3] - 2026-03-30

#### FIXED

- **Daily SNS Neurons Synchronization** : The flag is_synchronizing_neurons was not set to the "false" value while job init. Now it's changed to "true".

### [1.1.2] - 2026-02-05

#### Added

- **GLDT rewards distribution**: Added a scheduled job that distributes GLDT rewards on the first Wednesday of each month and the first distribution on February 14th.
- **Reward eligibility adjustment**: Adjusted the criteria for staking reward eligibility for all rewards to only 2 year non-dissolving neurons, according to proposal 337.

### [1.1.1] - 2025-12-16

#### Added

- **Burn GOLDAO reserve pool call**: Added an update call that allows the GOLDAO reserve pool to be burned via a governance proposal.


### [1.1.0] - 2025-12-12

#### Changed

- **Deactivate GOLDAO reward distribution**: Deactivate daily GOLDAO reward distribution job from reserve pool.

### [1.0.13] - 2025-09-16

#### Changed

- **Updated ICRC21 types**: Aligned `Icrc21Args` and `Icrc21Response` with the latest spec, ensuring correct parsing and validation of consent messages

### [1.0.12] - 2025-08-19

#### Fixed

- **Neuron maturity history**: Drop the legacy history.

### [1.0.11] - 2025-08-19

#### Fixed

- **Neuron maturity history**: Fixed a deserialization issue in the migration logic that prevented MaturityHistory from being upgraded correctly. The migration now properly handles deserialization of NeuronInfo values, ensuring stable persistence after the introduction of WTN rewards.

### [1.0.10] - 2025-08-18

#### Fixed

- **Neuron maturity history**: The introduction of WTN rewards increased the storage space required for NeuronInfo. Since StableBTreeMap does not support in-place upgrades of value size, the migration was implemented and updated the maximum allowed value size for NeuronInfo.

### [1.0.9] - 2025-07-18

#### Added

- **Support of ICRC10 standard**: ICRC-10 is a standard aimed at simplifying the discovery of supported standards by canisters on the Internet Computer. By providing a unified method, icrc10_supported_standards, canisters can easily expose the standards they implement, enhancing interoperability and easing integration efforts across the ecosystem.
- **Support of ICRC21 standard**: Added support for retrieving human-readable consent messages from canisters before executing calls. This enables wallet signers (such as OISY) to prompt users with clear, canister-defined explanations of requested actions, improving transparency and user trust.

### [1.0.8] - 2025-07-11

#### Fixed

- **Migration issue** - Fixed a deserialization bug that caused canister upgrades to fail when migrating the canister state. The updated logic now correctly handles legacy data formats to ensure smooth migration.

### [1.0.7] - 2025-06-11

#### Added

- **WTN token support** - Added full support for the WTN token in the system, including serialization, parsing, and validation logic. This allows the system to properly handle WTN-related transactions and metadata.

#### Fixed

- **Payment rounds bug** - A serialization issue caused historical payment round data to be incorrectly serialized &deserialized or stored in memory. As a result, the internal index tracking the progression of payment rounds became corrupted. Despite this, rewards were still distributed correctly - they simply occurred under a different index than expected.

### [1.0.6] - 2025-04-07

#### Improved

- cron timing - An upgrade to how weekly scheduled tasks are run between upgrades now means our scheduled jobs can run at specific times instead of between hourly ranges.

### [1.0.5] - 2025-02-21

#### Fixed

- SNS neuron disburse events create the posibility of some neurons not gaining maturity despite being a valid neuron that should receive rewards. This change allows the system to take into consideration the maturity reset that occurs when an SNS neuron has one or more disburse events active.

### [1.0.4] - 2024-10-10

#### Changed

- let any principal in permission list claim rewards to enable actual owners of neurons to also claim rewards.

### [1.0.3] - 2024-09-25

#### Added

- **State**: Include versioning and commit info in state.

### [1.0.2] - 2024-09-04

#### Changed

- **Dependencies**: Updated Rust CDK dependencies to the latest versions to improve compatibility and performance.

### [1.0.1] - 2024-07-16

#### Description

This includes fixes and improvements

#### Added

- **Consistent distribution times across upgrades** : Upgrading a canister would mean a distribution timer would get reset and so this could result in an almost 2 week delay depending on the time of the upgrade. This new feature allows the distribution to always start at a specific time of UTC 14 - 16.
- sns_rewards canister ugprade via SNS proposal.

#### Fixed

- **History overwrite** : the history would sometimes be overwritten for early distributions, although this isn't a problem now, we have changed how history is added and added unit tests to make sure historic distributions are added to the history state correctly.

### [1.0.0] - 2024-04-18

#### Description

This marks the initial release of SNS Rewards (sns_rewards canister). SNS Rewards calculates the contribution of each GOLDAO neuron as a percentage of the total over a specified period. Subsequently, it transfers the DAO's treasury neuron rewards based on these percentages.

#### Added

- **Daily GOLDAO Neuron Synchronization** : Keeps track of each GOLDAO neuron's maturity gains on a daily basis.
- **Weekly Reward Distribution** : Calculate and distribute rewards weekly based on the proportional accumulated maturity of each neuron for that week.
- **Daily Reserve Pool Transfer** : Transfers GOLDAO tokens to a dedicated reward pool within the canister daily, ensuring a consistent payout amount each week for the weekly reward distribution of GOLDAO tokens.
- **Neuron Ownership & Reward Claims** : Easily claim ownership of a neuron via hotkeys and subsequently claim any distributed rewards.
