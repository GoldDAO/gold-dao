# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## Versions

### [1.1.0] - 2026-12-18

#### Added

- **Authorized principals on upgrade**: The upgrade argument takes an optional `authorized_principals` list. When given, it replaces the principals that may call the governance methods (`manage_sns_neuron`, `manual_token_transfer` and the other methods behind the same guard). Left out, the list stays as it is, so earlier upgrade arguments keep working. Until now the list could only be set at install, so taking a key off it needed a reinstall.
- **GLDT staking closes**: The first upgrade to this version closes staking for good. A job pays every position out to its owner's default account: the staked GLDT, amounts still dissolving or dissolved but not withdrawn included, and the claimable rewards of each token. Each payout is less the ledger fee, as a withdrawal or claim was. The payouts are planned once, from the pool balances read after the upgrade. A pool that holds less than its positions are owed (the GOLDAO rewards on 2026-12-15, by about 10 GOLDAO) is shared out in proportion to what each position is owed, and an amount that does not cover the fee is skipped. Every transfer keeps its `created_at_time` and memo across retries, so the ledger cannot execute it twice. The job runs right after the upgrade and then every ten minutes until every payout is final.
- **Neuron permissions**: The same job takes every principal other than the canister off the canister's neurons (on 2026-12-15 the vote and propose hotkeys `vab2v` and `pzl47` on the 100M GOLDAO neuron). The neuron stays with the canister, and the governance methods still reach it, so the GOLDAO can be disbursed once the neuron has dissolved.
- **get_shutdown_status**: Query with every payout and its status, the principals taken off the neurons, and when the closing finished.
- **retry_shutdown_payouts**: Governance method for a payout the ledger no longer deduplicates (it answered `TooOld`). It sends the payout again with a new `created_at_time`, so it is only for after a check on the ledger that the earlier attempts did not go through.

#### Changed

- **Production authorized principals**: Every production deployment, upgrade or reinstall, sets the list to Gold DAO SNS governance (`tr3th`) and `wmy6h`, the list the live canister already has. A reinstall used to put the production deployment key `2we4k` on it.
- **Staging authorized principals**: Staging and local deployments put the key that runs the deploy on the list instead of the fixed staging key `465sx`, and every staging upgrade sends it, so a new CI key replaces the old one on the next staging deploy.
- **manage_stake_position**: Every action answers with an error that says staking is closed and where the funds went.
- **manage_sns_neuron**: Fails when SNS governance refuses the command. It used to answer with success and the error inside, so a proposal calling it passed even when nothing happened.
- **Neuron sync**: Reads each neuron the canister already holds with `get_neuron` instead of listing the neurons of the canister's principal.
- **Fresh installs**: A new install starts closed, with nothing to pay out.

#### Removed

- **Staking jobs**: Reward claiming, processing and allocation, the token price sync, the transfer of instant dissolve fees, the removal of empty positions and the proposal voting job.
- **Methods**: `create_neuron`, `manual_allocate_rewards`, `manual_claim_rewards`, `set_apy_limit` and `set_dissolve_event_time`, and the test-only `_add_stake_mock`, `_set_position_withdraw_state` and `_set_token_usd_values`.
- **ICRC-3 archive job**: It no longer starts. The canister keeps the blocks it has not archived, the payouts included, and the archive canister keeps the older ones.

What stays in the canister after the closing (the instant dissolve fees, about 502 GLDT on 2026-12-15, and what is left in the pools beyond what positions were owed) can be moved by governance with `manual_token_transfer`.

### [1.0.19] - 2026-11-19

#### Changed

- **Token prices**: The hourly price job reads the price history from `api.gold-dao.org`, the new address of the Gold DAO API, instead of `api.gldt.org`.

#### Fix

- **Token prices**: The price history request accepts responses up to 128 KB instead of 32 KB. The GOLDAO history had grown past 32 KB, so every request for it failed and the canister kept an old GOLDAO price (0.004956 USD on 2026-11-19, while the 7-day median was 0.006048 USD). The APY was computed with that price.

### [1.0.18] - 2025-12-17

#### Changed

- **StartDissolving method**: Updated error handling for the start_dissolving call. When a user has 0 staked, no error is returned and the initial position is used instead.

### [1.0.17] - 2025-12-11

#### Changed

- **Disable Add Stake feature**: Preparations for the gldt_staking canister discontinuation

### [1.0.16] - 2025-12-10

#### Changed

- **Disable Proposal Voting Job**: Stop the automatic voting of the 100 million GOLDAO neuron

### [1.0.15] - 2025-10-13

#### Changed

- **Add APY limit**: Introduce APY limitation on the rewards processing in order to stabilize the rewards

### [1.0.14] - 2025-09-16

#### Changed

- **Updated ICRC21 types**: Aligned `Icrc21Args` and `Icrc21Response` with the latest spec, ensuring correct parsing and validation of consent messages

### [1.0.13] - 2025-09-12

#### Added

- Added ICRC21 for getPosition call

### [1.0.12] - 2025-09-10

#### Changed

- Fetch USD tokens price from another reliable source

### [1.0.11] - 2025-09-05

#### Changed

- Add additional field to ICRC3 transaction
- Run instant_dissolve_fees at each upgrade
- Hide testing endpoints

### [1.0.10] - 2025-09-02

#### Changed

- Change the list of rewards
- Deactivate automatic reward claiming
- Daily analytics are now returned in reverse chronological order (newest → oldest). Previously they were returned oldest → newest due to StableBTreeMap iteration order. Also adjusted other analytics endpoints

### [1.0.9] - 2025-08-29

#### Changed

- Lower the rewards transfer threshold
- Adjust the daily analytics to be returned reversed

### [1.0.8] - 2025-08-28

#### Added

- Add manual process call

### [1.0.7] - 2025-08-28

#### Modified

- **DailyAnalyticsSystem**:
  - Daily analytics are now updated instantly (removed 24h delay)
  - Metrics adjusted for improved accuracy
- **Processing rewards transfer**: Adjust the transfer amount threshold

### [1.0.6] - 2025-08-27

#### Modified

- **Authorized principals**: Adjust the list of authorized principals

### [1.0.5] - 2025-08-26

#### Removed

- **Whitelist**: remove the whitelist guard from manage_stake_position method

### [1.0.4] - 2025-08-25

#### Added

- **Daily Analytics Tracking**:  
  The `gldt_stake` canister now stores historical analytics on a **per-day basis**, including:
  - APYs
  - Staked GLDT amounts
  - Rewards per token

#### Fixed

- **APY Calculation**: APY is now calculated correctly on a **daily** basis (previously was still using weekly logic).
- **Funds Flow**: All fund movements between pools are now tracked and executed correctly.
- **General Stability**: Multiple bugs fixed, improving efficiency and reliability of the canister.

### [1.0.3] - 2025-06-05

#### Changed

- Simplified staking model: GLDT staking now enforces a single stake position per user:
  - Users can now increase their stake via the increase_stake endpoint.
  - Users can also initiate partial dissolves of their stake by specifying a dissolve fraction.
  - A maximum of 5 concurrent dissolve events per stake position ensures the system remains robust and spam-resistant.
- To reduce APY volatility and smooth out fluctuations in GOLDAO and ICP rewards, only 33% of the available rewards are distributed each week. This creates a more stable and predictable reward experience for users.

#### Added

- **Support of ICRC10 standard**: ICRC-10 is a standard aimed at simplifying the discovery of supported standards by canisters on the Internet Computer. By providing a unified method, icrc10_supported_standards, canisters can easily expose the standards they implement, enhancing interoperability and easing integration efforts across the ecosystem.
- **Support of ICRC21 standard**: Added support for retrieving human-readable consent messages from canisters before executing calls. This enables wallet signers (such as OISY) to prompt users with clear, canister-defined explanations of requested actions, improving transparency and user trust.

### [1.0.2] - 2025-04-23

#### Add

- Add the feature to vote with neurons based on the majority of the public's vote at the end of the voting period.
- Feature to increase stake of a position
- Add a method 'manual_token_transfer' to enable to let the DAO transfer funds from the canister in case needed.

#### Fix

- Correct the owner of a newly created SNS neuron to be the canister, not the caller

### [1.0.1] - 2025-03-25

#### Description

Changes get_apy to get_apy_overall which represents an APY in that instant. Also adds a new endpoint get_apy_timeseries which returns a set of weekly timestamps and corresponding APY snapshots

### [1.0.0] - 2025-03-10

#### Description

This marks the first version deployment of the GLDT Stake backend canister. Giving the GOLD DAO project the ability to stake GLDT to receive rewards.
