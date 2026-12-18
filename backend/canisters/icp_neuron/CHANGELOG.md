# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## Versions

### [1.1.9] - 2026-12-18

#### Changed

- **Reward payouts checked against the stake of the neuron**: the job pays the list of a dissolved neuron out one payment at a time, in a fixed order, and reads the stake of the neuron from the NNS (`get_neuron_info`) before each step. A payment is marked as sent before its disburse goes out, counts as made once the stake shows it, and only then is the next payment of the list sent. A payment the stake doesn't show is sent again once its signed message can't be executed any more (after one hour). Until now a payment counted as made when the call was sent, and the payments of a list were sent in no fixed order, so the stored statuses could differ from what was actually paid, in either direction. Payments lists stored by 1.1.8 load unchanged; their open payments are paid in order once the stake shows that none of them was made.
- A new payments list is split from the stake the NNS reports for the neuron.
- Only one run of the neuron processing job can be in progress at a time. A run that starts while another one is in progress stops right away.
- The job runs again five minutes after a run only when a spawn or a disburse may have gone out in it, not after every run that found neurons to spawn or to disburse.
- The cycle management accounts only take neurons that have no payments list.
- The hidden `process_neurons_manual` method has the same governance guard as the other update methods.

#### Fixed

- A signed call counts as sent only when the IC answers with HTTP status 202. Before, every answer counted, and an answer body that was not valid UTF-8 made the call trap.
- Payments lists of neurons without stake are removed, and the payments they still showed as open are logged. This removes the list of neuron 13989127570425086474, whose stake is 0 while two of its payments were still marked as pending.

### [1.1.8] - 2026-11-18

#### Changed

- The candid library the canister is built with goes from 0.10.17 to 0.10.20. The canister interface does not change.

#### Removed

- The job that set the NNS neurons to public visibility each time the canister started. Version 1.1.5 added it for a single run, which made the Gold DAO neuron public. Neurons spawned for the reward payouts keep the NNS default (private).

### [1.1.7] - 2026-10-05

#### Changed

- **Weekly reward payouts**: the limit at which the daily job spawns the maturity of the Gold DAO NNS neuron is lowered from 1000 ICP to 780 ICP. The job spawns the maturity once it exceeds the limit, the NNS mints the spawned neuron seven days later, and the job disburses it to the reward recipients the same day. Since the seven NNS neurons were merged into neuron 7446549063176501841, that neuron earns about 125 ICP per daily NNS reward round when it votes on every proposal, about 880 ICP per week. With the 1000 ICP limit a payout therefore happened only every eight to nine days and the payout day kept shifting. With 780 ICP the maturity stays below the limit after six reward rounds (about 750 ICP) and exceeds it after seven (about 880 ICP), so a spawn, and one week later a payout, happens every seven days. The margin keeps the weekly rhythm as long as the daily reward stays between roughly 112 and 130 ICP, for example when a vote on a Governance proposal is missed (such proposals count 20 times as much as other proposals in the reward calculation). Payouts become smaller and regular; the total amount distributed does not change.

#### Removed

- The one-off reset of the cycle management account list that version 1.1.6 applied during its upgrade. It has done its job and would otherwise overwrite the list on every future upgrade.

### [1.1.6] - 2026-09-08

- Spawn the maturity of ICP neurons without stake (leftover voting rewards of the six neurons that were merged into neuron 7446549063176501841). The spawned neurons are disbursed by the regular daily job.

### [1.1.5] - 2026-07-14

- Set neuron's visibility to public

### [1.1.4] - 2025-10-22

- Fix in cycles account conversion

### [1.1.3] - 2025-10-17

#### Updated

- Update cycles management account
  
### [1.1.2] - 2025-07-18

#### Added

- **Support of ICRC10 standard**: ICRC-10 is a standard aimed at simplifying the discovery of supported standards by canisters on the Internet Computer. By providing a unified method, icrc10_supported_standards, canisters can easily expose the standards they implement, enhancing interoperability and easing integration efforts across the ecosystem.

### [1.1.1] - 2025-02-07

- **Refresh neurons**: With DFINITY introducing the 6 month refresh neuron restriction, the followees of the NNS neurons of the Gold DAO need to also be refreshed every six months. The API had to be updated to enable proposals to call the RefreshVotingPower command on the canister.

### [1.1.0] - 2024-11-12

- **Cycle Management**: This feature transfers from the DAO ICP neurons to a cycle management platform which in turn
distributes converts ICP to cycles to be used for DAO owned canisters. If the cycle wallet on the platform is below 1000 ICP then spawned maturity is used to top up. This ensures the DAO's canisters can be funded with a continous and reliable supply of cycles.

### [1.0.3] - 2024-09-25

#### New

- **State**: Include versioning and commit info in state.

### [1.0.2] - 2024-09-04

#### Changed

- **Dependencies**: Updated Rust CDK dependencies to the latest versions to improve compatibility and performance.
  
### [1.0.1] - 2024-03-26

#### Added

- enabled automatic maturity disbursement when 1000 ICP are accumulated in maturity
  
### [1.0.0] - 2024-03-15

#### Added

- first release with all management methods of the ICP neuron
