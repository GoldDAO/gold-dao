# Changelog
All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## Versions

### [1.0.6] - 2026-12-18

#### Changed

- **Production authorized principals**: A production reinstall sets the principals that may call `update_gld_dashboard_maintenance_mode` to Gold DAO SNS governance (`tr3th`) and `wmy6h`. The production deployment key `2we4k` is no longer on it. The list is set at install only, so this needs a release tagged `management-vX.Y.Z-reinstall`; the maintenance flag starts as false again. Staging and local reinstalls put the key that runs the deploy on the list instead of the fixed staging key `465sx`.

### [1.0.5] - 2025-07-18

#### Added

- **Support of ICRC10 standard**: ICRC-10 is a standard aimed at simplifying the discovery of supported standards by canisters on the Internet Computer. By providing a unified method, icrc10_supported_standards, canisters can easily expose the standards they implement, enhancing interoperability and easing integration efforts across the ecosystem.

### [1.0.4] - 2025-05-19

#### Fix

- fix payload for dex_transfer_position_validate

### [1.0.3] - 2025-05-19

#### New

- Add dex_transfer_position_validate method to management canister. This method is required to transfer liquidity positions on DEXs owned by the DAO to another principal.
  
### [1.0.2] - 2024-09-25

#### New

- **State**: Include versioning and commit info in state.

### [1.0.1] - 2024-09-04

#### Changed

- **Dependencies**: Updated Rust CDK dependencies to the latest versions to improve compatibility and performance.

### [1.0.0] - 2024-07-16

#### Description

This marks the initial release of the management canister. Currently it provides state to indicate if the GLD Dashboard should be in maintenance mode or not. 

#### Added

- **Maintenance mode** : This is a simple piece of state that acts like a boolean on/off switch. When maintenance mode is activated the GLD Dashboard will show a maintenance page. This maintenance page is needed when both the frontend and backend canisters have made changes that rely on each other being up to date. With this feature in place we can now toggle the frontend into the maintenance mode and then update the backend canisters whilst ensuring no bad requests are made to it from an out of date frontend.
