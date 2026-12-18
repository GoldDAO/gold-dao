# Changelog
All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## Versions

### [1.4.1] - 2026-12-18

Version 1.4.0 was tagged on 2026-12-18 but never deployed to production. The upgrade goes from 1.3.1 straight to this version and brings every change listed here, those tagged as 1.4.0 included.

#### Added

- **Fund recovery job**: Runs one minute after an upgrade and then every six hours. Per exchange job it gets back what sits in the pool's subaccount for this canister (withdrawMistransferBalance), withdraws what the pool credited and nobody withdrew, and puts inputs back into the job's source subaccount. A pool that refuses is tried again at the next round, and a round that finds another job running tries again after five minutes, at most three times. The metrics show what was recovered per job.
- **recover_stranded_funds**: Governance method (with recover_stranded_funds_validate) that runs a recovery round at once, for some or all exchange jobs.
- **Slippage per job**: max_slippage_bps in the exchange job config and in update_exchange_config, 1% by default and at most 10%.
- **MinBuyRatioE8s constraint**: A price floor with eight decimals, for pairs where a whole number ratio is too coarse (ICP to GLDT).

#### Changed

- **ICP fallback while a pool is closed**: The shared timer stakes ICP into the NNS neuron only when every job on it turned its swap down (price below the floor, amount too small). When a job cannot use its pool (pool not in Normal mode or not available, a quote, balance or transfer call failed, funds of an earlier swap still to recover, no price floor), the round keeps the ICP in the canister for the swaps. Until now a closed pool counted like a price below the floor: since the ICPSwap pools went withdraw-only, every round staked 1/42 of the ICP balance into the neuron, about 245 ICP between 2026-12-10 and 2026-12-18.
- **Staging authorized principals**: Staging and local installs put the key that runs the deploy on the list instead of the fixed staging key `465sx`.
- **Price floor of a swap**: amountOutMinimum is the highest of the floor set by the job's price constraints, the quote less the job's slippage and min_amount. A job without a price constraint (MinBuyRatio, MinBuyRatioE8s or MaxSellRatio) does not swap.
- **Deposits**: A swap approves the pool for the deposit (ICRC-2, expiring after 10 minutes) and calls depositFrom, instead of transferring the input into the pool's subaccount. A deposit that fails leaves the input in the canister's own accounts, and an input that was not swapped goes back to the job's source subaccount.
- **Pool checks**: A job swaps only when its pool is in Normal mode and available, and when none of its earlier swaps has funds still to recover.
- **Calls to the pools**: Use bounded wait (120 s). A call whose outcome is unknown is settled from the pool's balances.
- **Schedules**: Whether a job runs on its own timer is stored per job (own_timer), so adding a constraint to the GLDT job does not move it into the timer shared with the other jobs.
- **update_exchange_config**: Applies constraints, which it ignored before.
- **remove_exchange_jobs**: Refuses a job that still has funds to recover.
- **Ingress calls**: canister_inspect_message turns away ingress calls to the governance methods from callers that are not authorized. The methods keep their guard.

#### Fixed

- **Swap history**: post_upgrade moved every active swap to the history, also swaps whose funds were still in a pool. Only settled swaps go to the history now.
- **Swap records**: Error texts from other canisters are cut, so a record always fits the stable history.
- **Concurrent jobs**: One job at a time moves funds (swaps, staking ICP and the recovery job), the guard is held for the whole run, and swap records are updated field by field after each call.

### [1.3.1] - 2026-06-20

#### Changed

- **GOLDAO fee**: Updated the GOLDAO fee value

### [1.3.0] - 2026-05-27

#### Added

- **Exchange job constraints**: Buy and burn GOLDAO if the ratio is 1:500 GOLDAO or higher. Buy and stake OGY as long as the ratio is 1:1000 OGY or higher (current is 1:3000). If neither of the above conditions is met, increase the ICP neuron and compound the interest.
- **Neuron Staking deature**: Added the ClaimOrRefresh call to the governance canister after funds transfer (both NNS and SNS support)

#### Fixed

- **GLDT Buyback Subaccount**: Fixed an issue where the subaccount was reset during previous upgrades and restored it to its correct state.

### [1.2.1] - 2026-04-16

#### Fixed

- **ICP-GLDT exchange job**: Add exchange job fix that allows timer to run immediately

### [1.2.0] - 2026-03-03

#### Removed

- **ICP-GOLDAO exchange job**: The automated GOLDAO buyback mechanism has been permanently disabled.
- **GOLDAO token burn**: The final canister-initiated GOLDAO burn is executed immediately after post_upgrade, ensuring the canister’s GOLDAO balance is reduced to zero.


### [1.1.0] - 2026-01-19

#### Added

- **GLDT distribution job for GOLDAO stakers**: Introduced a new exchange job that continuously converts 33% of ICP rewards into GLDT and routes the acquired GLDT to a reward pool for distribution to GOLDAO stakers.
- **Multi-job support in buyback & burn canister**: Extended the canister to support multiple exchange jobs with distinct interval and post-swap behaviors (burn vs. reward distribution), enabling future expansion without deploying additional canisters.

### [1.0.3] - 2025-07-18

#### Added

- **Support of ICRC10 standard**: ICRC-10 is a standard aimed at simplifying the discovery of supported standards by canisters on the Internet Computer. By providing a unified method, icrc10_supported_standards, canisters can easily expose the standards they implement, enhancing interoperability and easing integration efforts across the ecosystem.

### [1.0.2] - 2024-12-03

#### Changed

- **Burn frequency**: The burn process would become less frequent - once per day at 12:00 UTC.

### [1.0.1] - 2024-10-14

#### Changed

- **Burn amount calculation**: Previously, the buyback&burn amount was calculated once per week, while in current version, it's calculated dynamically every interval.

### [1.0.0] - 2024-08-29

#### Description
This marks the initial release of the buyback_burn canister. The canister is designed to support a deflationary tokenomics model by recieving ICP tokens from various sources and selling them on a decentralized exchange (DEX). The obtained GOLDAO tokens are then sent to a minting address to be burned, thereby reducing the token supply over time. Currently, the canister supports swaps through ICPSwap.

#### Added
- **DEX Integration** : Support for ICPSwap to facilitate ICP token swaps. The design is scalable, so that other DEXs could be added in future
- **Token Burning** : Mechanism to send swapped tokens to a minting address for burning.
- **Error Handling** : Basic error handling during swap and burn processes to ensure reliable operations.
