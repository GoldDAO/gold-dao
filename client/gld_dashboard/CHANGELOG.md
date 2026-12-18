# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## Versions

### [2.7.1] - 2026-12-18

#### Changed

- The Earn page says that GLDT staking has closed and that the staking canister (gldt_stake 1.1.0) paid every position out to its owner: the staked GLDT, amounts still dissolving included, and the claimable rewards. It no longer offers to stake, claim or withdraw. A connected user sees an amount only while a payout of theirs is not final yet. The page no longer reads the maintenance flag of the management canister.
- The GLDT token in the wallet no longer has an Earn button.

### [2.7.0] - 2026-12-15

#### Added

- Confirmation of participation (SNS motion 428) on the Govern page. A card above "My GOLDAO neurons" shows whether the neurons of the connected principal are confirmed, by when to confirm, or how far their rewards have fallen. Its button opens a dialog with the statement "I vote myself, or I chose the neuron I follow", and one confirmation covers all of the principal's neurons.
- The neuron list gets a Participation column with the state of each neuron: confirmed, confirmation due, rewards falling (with the current share), no rewards, or not eligible for a neuron that earns nothing anyway (dissolve delay below two years, or dissolving). The card leaves such neurons out.
- Card and column stay hidden until sns_rewards has a start date for the confirmation, so this version changes nothing before the sns_rewards upgrade that sets it.

#### Changed

- The Add Neuron dialog says to add only principals you trust as a hotkey, since every principal added to a neuron can claim the neuron's rewards.

#### Fix

- A login whose delegation has expired (after 7 days) is logged out when the page loads. The dashboard used to show it as connected and send its claims and confirmations as the anonymous principal, which sns_rewards refuses.
- When sns_rewards refuses a confirmation as anonymous, the dialog asks to log in again instead of "Please retry later".

### [2.6.2] - 2026-12-10

#### Fix

- Prices load again while ICPSwap has its pools in withdraw-only mode. Every price used to come from an ICPSwap quote, with ICPSwap's token list canister as the fallback, which has been stopped since November. Without a price the wallet balances, the Govern rewards and the Earn positions never finished loading.
- When ICPSwap cannot quote a token, the price now comes from `api.gold-dao.org`: GLDT at the live value of its gold (100 GLDT per gram), ICP, GOLDAO, OGY and WTN at the latest daily price. GOLDAO and WTN only trade on ICPSwap, so they keep the price of their last trading day (3 December 2026) until swaps resume.
- A price is fetched once per token every 30 seconds instead of once per transaction row.
- A built-in token for which no source has a price shows "No price" instead of keeping its balance from loading.

### [2.6.1] - 2026-11-19

#### Changed

- Read the gold price from `api.gold-dao.org`, the new address of the Gold DAO API, instead of `api.gldt.org`. The Content-Security-Policy allows the new host and no longer the old one.

### [2.6.0] - 2026-11-18

#### Added

- Add any ICRC-1 token to the wallet by the canister ID of its ledger, with "Add token" at the end of the token list. The app reads symbol, name, decimals and logo from the ledger and shows them for review before the token is added.
- An added token shows its balance, counts in the total value, and can be transferred and removed again. Its transaction history is shown when the ledger names an index canister or one is entered by hand.
- The price of an added token comes from its ICPSwap pool against ICP. Without such a pool the token shows "No price" and counts as 0 in the total.
- A token whose symbol is already in the wallet cannot be added. This keeps imitations of the built-in tokens out.
- The added tokens are saved in the browser, so they do not follow the account to another device.

#### Changed

- Transfer amounts are converted exactly instead of through floating point, which is needed for tokens with 18 decimals.

#### Fix

- The review step of a transfer divided every amount by 10^8, so amounts of tokens with other decimals were shown wrong (ckUSDT 100 times too small). Only the display was affected, not the amount that was sent.
- The Transfer button stayed active when a valid recipient was changed into an invalid one, and the "Invalid Principal" message stayed after the recipient became valid.
- A subaccount that is not hexadecimal, for example with a `0x` prefix or a leading space, was accepted and then ignored, so the transfer would have gone to the default account of the principal. It is refused now.
- Switching to "Use Principal & Subaccount" also submitted the transfer form.
- The back arrow in the review step of the transfer, mint and burn dialogs was not visible.

### [2.5.1] - 2026-11-18

#### Changed

- The Docs link and the staking guide link in the "Add Neuron" dialog open the docs on `www.gold-dao.org/docs`. They pointed to `docs.gold-dao.org`, which is only a forward to the new docs now.

#### Fix

- Allow requests to `api.gldt.org` in the Content-Security-Policy. Version 2.5.0 reads the gold price from there, but the policy still listed the previous price source, so the browser blocked the request and the USD value of the GLD NFTs was still not shown.

### [2.5.0] - 2026-11-18

#### Added

- Show the total USD value of the wallet: the token balances plus the gold value of the GLD NFTs

#### Changed

- Move Earn out of the navigation; it is now a button in the GLDT tab of the wallet
- List the wallet tokens as GOLDAO, ICP, OGY, GLDT, GLD NFT, ckUSDT, WTN and select GOLDAO by default
- Drop `app.gldt.org` from the custom domains and the Internet Identity alternative origins; the domain now forwards to app.gold-dao.org at the DNS level

#### Fix

- Read the gold price from api.gldt.org; the previous source stopped answering, so the USD value of the GLD NFTs was not shown

### [2.4.0] - 2026-11-17

#### Changed

- Rebrand the app from GLDT to Gold DAO: title "Gold DAO dApp", Gold DAO logo and wordmark, favicon, description and Open Graph tags
- Add `app.gold-dao.org` as custom domain and Internet Identity alternative origin; `app.gldt.org` stays listed during the transition
- Point the Docs link to docs.gold-dao.org and the "Buy GLDT" button in the burn flow to gldt.org
- `pnpm dev` now runs against the mainnet canisters (`.env.development`)

#### Fix

- `deploy:staging` and `deploy:preprod` deployed `gldt_swap_app` instead of `gld_dashboard`

### [2.3.3] - 2026-10-27

#### Fix

- Remove the failing call to the stopped GOLDAO super_stats canister on the home page

### [2.3.2] - 2026-05-13

#### Fix

- Bug fixes

### [2.3.1] - 2026-05-13

#### Fix

- Internet Identity login failing with `Unable to connect` after the migration from `identity.internetcomputer.org` to `id.ai`

### [2.3.0] - 2026-04-02

#### Changed

- Prepare for KongSwap shutdown
- Replaced all KongSwap canister calls with ICPSwap's getAllTokens API for USD price lookups across the app (govern, earn, wallet)
- Made /govern the default route, with /buy redirecting to it
- Minor fix regarding the position of the $ sign

#### Removed

- Removed the buy page and swap feature from the wallet
- Removed KongSwap service files, useFetchSwapAmount hook, and KONGSWAP_CANISTER_ID_IC constant

### [2.2.5] - 2026-01-22

#### Changed

- Disable the ability to claim GOLDAO rewards
- Enable the ability to claim GLDT rewards
- Minor improvements for better user experience

### [2.2.4] - 2025-12-11

#### Changed

- Disabled the ability to stake GLDT on the dashboard

### [2.2.3] - 2025-12-10

#### Added

- Gold NFT viewer
- User can select specific NFTs for transfer, mint and burn
- Minor improvements for better user experience

### [2.2.2] - 2025-12-01

#### Fix

- Display correct NFT value on wallet transactions history view

### [2.2.1] - 2025-11-27

#### Fix

- Use correct canisters for NFT collections

### [2.2.0] - 2025-11-24

#### Changed

- Update for the new NFT version
- UI improvements for better user experience

### [2.1.4] - 2025-10-16

#### Changed

- UI improvements for better user experience

### [2.1.3] - 2025-10-15

#### Changed

- Remove rewards OGY & ICP on GLDT stake

### [2.1.2] - 2025-10-09

#### Fix

- Fetching stake user positions
- Incorrect stake fee amount
- Minor UI

### [2.1.1] - 2025-09-09

#### Changed

- Fix affected qix package versions

### [2.1.0] - 2025-09-05

#### Added

- GLDT Stake
- Enable PLUG wallet

#### Changed

- UI improvements for better user experience

### [2.0.8] - 2025-08-08

#### Fix

- Increase transfer fee decimals precision

### [2.0.7] - 2025-07-15

#### Added

- Swap tokens feature on wallet view
- Set max balance button on Buy GLDT view

#### Changed

- Minor UI fix & improvements

### [2.0.6] - 2025-07-11

#### Changed

- Separate calls for fetching GLD NFT's and gold price in USD

### [2.0.5] - 2025-07-11

#### Changed

- Update request headers in ic-assets.json5

### [2.0.4] - 2025-07-11

#### Fix

- CORS Removing header Access-Control-Allow-Origin

### [2.0.3] - 2025-07-09

#### Fix

- Gold USD price not fetched from API
- Range error on Buy GLDT amount input

### [2.0.2] - 2025-07-03

#### Fix

- Security policy issue

### [2.0.1] - 2025-07-03

#### Fix

- Fetching Gold price API not working

### [2.0.0] - 2025-06-30

#### Description

This marks the initial release of Gold DAO dApp.
