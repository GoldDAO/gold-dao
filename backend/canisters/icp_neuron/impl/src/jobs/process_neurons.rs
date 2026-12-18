use crate::state::{mutate_state, read_state};
use crate::updates::manage_nns_neuron::manage_nns_neuron_impl;
use bity_ic_canister_time::{run_now_then_interval, DAY_IN_MS, MINUTE_IN_MS};
use candid::Nat;
use icp_ledger_canister::account_balance::Args as AccountBalanceArgs;

use bity_ic_ledger_utils::icrc_account_to_legacy_account_id;
use ic_ledger_types::AccountIdentifier;
use icp_ledger_canister_c2c_client::account_balance;
use icp_neuron_common::neurons::Neurons;
use icp_neuron_common::outstanding_payments::{NextPayment, PaymentStatus, PaymentsList};
use icrc_ledger_types::icrc1::account::Account;
use nns_governance_canister::get_neuron_info;
use nns_governance_canister::types::governance_error::ErrorType;
use nns_governance_canister::types::{
    manage_neuron::{disburse::Amount, Command, Disburse, Spawn},
    Neuron,
};
use nns_governance_canister::types::{AccountIdentifier as NNSAccountIdentifier, ListNeurons};
use std::time::Duration;
use tracing::{error, info, warn};
use types::{CanisterId, Milliseconds, NnsNeuronId, RewardsRecipientList, TimestampMillis};
use utils::{consts::E8S_PER_ICP, env::Environment};

// Refresh daily to distribute potential rewards but add 1 minute offset to leave enough time in case a neuron is spawned
const REFRESH_NEURONS_INTERVAL: Milliseconds = DAY_IN_MS + MINUTE_IN_MS;

// Maturity above this limit is spawned by the daily job, which pays the rewards out one week
// later. For one payout per week the limit must satisfy 6 * daily_reward <= limit < 7 * daily_reward,
// because maturity grows by one NNS reward round per day. Measured in October 2026: neuron
// 7446549063176501841 earns about 125 ICP per round when it votes on every proposal, so 780 ICP
// keeps the weekly rhythm for daily rewards between roughly 112 and 130 ICP. Re-tune when the
// reward rate drifts (NNS reward pool decay, age bonus, missed votes on Governance proposals).
const SPAWN_LIMIT_ICP: u64 = 780;

// The NNS rejects a spawn when the maturity, after the worst case maturity modulation of -5%,
// would mint less than the minimum neuron stake of 1 ICP. 1.1 ICP keeps a small margin above that.
const MIN_SPAWNABLE_MATURITY_E8S: u64 = 110_000_000;

pub fn start_job() {
    run_now_then_interval(Duration::from_millis(REFRESH_NEURONS_INTERVAL), run);
}

pub fn run() {
    ic_cdk::futures::spawn(run_async());
}

/// Only one run of the job may be in progress at a time. The daily timer, the re-run five minutes
/// after an update and the manual trigger all go through `run_async`, and two overlapping runs
/// would work on the same neurons and payment lists. The guard clears the flag when it is
/// dropped, which also happens when a callback traps.
struct RunGuard;

impl RunGuard {
    fn new() -> Option<RunGuard> {
        mutate_state(|state| {
            if state.data.process_neurons_running {
                None
            } else {
                state.data.process_neurons_running = true;
                Some(RunGuard)
            }
        })
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        mutate_state(|state| state.data.process_neurons_running = false);
    }
}

async fn run_async() {
    let Some(_guard) = RunGuard::new() else {
        info!("The neuron processing job is already running. Skipping this run.");
        return;
    };

    let nns_governance_canister_id = read_state(|state| state.data.nns_governance_canister_id);

    match nns_governance_canister_c2c_client::list_neurons(
        nns_governance_canister_id,
        &(ListNeurons {
            neuron_ids: Vec::new(),
            include_neurons_readable_by_caller: true,
        }),
    )
    .await
    {
        Ok(response) => {
            let now = read_state(|state| state.env.now());

            let neurons_to_spawn: Vec<_> = response
                .full_neurons
                .iter()
                .filter(|n| should_spawn(n))
                .filter_map(|n| n.id.as_ref().map(|id| id.id))
                .collect();

            let neurons_to_disburse: Vec<Neuron> = response
                .full_neurons
                .iter()
                .filter(|n| n.is_dissolved(now) && n.cached_neuron_stake_e8s > 0)
                .cloned()
                .collect();

            mutate_state(|state| {
                let mut active_neurons = Vec::new();
                let mut spawning_neurons = Vec::new();
                let mut disbursed_neurons = Vec::new();
                for neuron in response.full_neurons.into_iter() {
                    if neuron.maturity_e8s_equivalent == 0 && neuron.cached_neuron_stake_e8s == 0 {
                        if let Some(neuron_id) = neuron.id {
                            disbursed_neurons.push(neuron_id.id);
                        }
                    } else if neuron.spawn_at_timestamp_seconds.is_some() {
                        spawning_neurons.push(neuron);
                    } else {
                        active_neurons.push(neuron);
                    }
                }

                state.data.neurons = Neurons {
                    timestamp: now,
                    active_neurons,
                    spawning_neurons,
                    disbursed_neurons,
                };
            });

            // Whether a spawn or a disburse may have gone out in this run
            let mut sent_any = false;

            if !neurons_to_spawn.is_empty() {
                sent_any |= spawn_neurons(neurons_to_spawn).await;
            }

            let payer = NnsPayer {
                nns_governance_canister_id,
            };
            let dissolved_neuron_ids = neuron_ids(&neurons_to_disburse);
            if !neurons_to_disburse.is_empty() {
                let neurons = disburse_to_cycle_management_accounts(neurons_to_disburse).await;
                sent_any |= pay_out_to_reward_recipients(&payer, neuron_ids(&neurons)).await;
            }
            drop_lists_without_stake(&payer, &dissolved_neuron_ids).await;

            mutate_state(|s| s.data.outstanding_payments.cleanup());

            if sent_any {
                // Refresh the neurons again given that they've been updated (spawned neurons and
                // disbursed neurons), and go on with the payments: the next payment of a list is
                // sent once the stake of its neuron shows the previous one.
                // Add a delay of 5 minutes to give enough time for transactions to pass
                ic_cdk_timers::set_timer(Duration::from_millis(5 * MINUTE_IN_MS), || {
                    ic_cdk::futures::spawn(run_async())
                });
            }
        }
        Err(err) => {
            error!("Error fetching neuron list: {err:?}")
        }
    }
}

fn neuron_ids(neurons: &[Neuron]) -> Vec<NnsNeuronId> {
    neurons
        .iter()
        .filter_map(|n| n.id.as_ref().map(|id| id.id))
        .collect()
}

/// The maturity of a neuron is spawned once it exceeds the spawn limit. A neuron without stake
/// (e.g. one that was merged into another neuron and received its trailing voting rewards
/// afterwards) cannot earn anything more, so its maturity is spawned as soon as the NNS accepts
/// the amount. Neurons that are already spawning are skipped.
fn should_spawn(neuron: &Neuron) -> bool {
    if neuron.spawn_at_timestamp_seconds.is_some() {
        return false;
    }
    let over_spawn_limit = neuron.maturity_e8s_equivalent > SPAWN_LIMIT_ICP * E8S_PER_ICP;
    let stakeless_leftover = neuron.cached_neuron_stake_e8s == 0
        && neuron.maturity_e8s_equivalent >= MIN_SPAWNABLE_MATURITY_E8S;
    over_spawn_limit || stakeless_leftover
}

/// Returns whether the IC accepted a spawn.
async fn spawn_neurons(neuron_ids: Vec<u64>) -> bool {
    let mut accepted = false;
    for neuron_id in neuron_ids {
        info!(neuron_id, "Spawning neuron from maturity");
        match manage_nns_neuron_impl(neuron_id, Command::Spawn(Spawn::default())).await {
            Ok(_) => {
                info!("Sent the spawn of neuron {neuron_id}.");
                accepted = true;
            }
            Err(err) => warn!("Error spawning neuron {neuron_id}: {err}"),
        }
    }
    accepted
}

/// What paying out a neuron needs from outside the canister. The job uses the NNS, the tests a
/// mock of it.
trait NeuronPayer {
    /// The stake of the neuron (minus its fees) as the NNS reports it, `None` when the NNS
    /// doesn't know the neuron.
    async fn stake_e8s(&self, neuron_id: NnsNeuronId) -> Result<Option<u64>, String>;

    /// Sends a disburse of `amount_e8s` from the neuron to the account. `Ok` means that the IC
    /// accepted the message, not that the NNS executed it.
    async fn disburse(
        &self,
        neuron_id: NnsNeuronId,
        account: Account,
        amount_e8s: u64,
    ) -> Result<(), String>;

    fn now(&self) -> TimestampMillis;
}

struct NnsPayer {
    nns_governance_canister_id: CanisterId,
}

impl NeuronPayer for NnsPayer {
    async fn stake_e8s(&self, neuron_id: NnsNeuronId) -> Result<Option<u64>, String> {
        let response = nns_governance_canister_c2c_client::get_neuron_info(
            self.nns_governance_canister_id,
            neuron_id,
        )
        .await
        .map_err(|err| format!("{err:?}"))?;
        stake_from_neuron_info(response)
    }

    async fn disburse(
        &self,
        neuron_id: NnsNeuronId,
        account: Account,
        amount_e8s: u64,
    ) -> Result<(), String> {
        let to_account = NNSAccountIdentifier {
            hash: icrc_account_to_legacy_account_id(account).as_ref().to_vec(),
        };
        manage_nns_neuron_impl(
            neuron_id,
            Command::Disburse(Disburse {
                to_account: Some(to_account),
                amount: Some(Amount { e8s: amount_e8s }),
            }),
        )
        .await
        .map(|_| ())
    }

    fn now(&self) -> TimestampMillis {
        read_state(|state| state.env.now())
    }
}

fn stake_from_neuron_info(response: get_neuron_info::Response) -> Result<Option<u64>, String> {
    match response {
        Ok(info) => Ok(Some(info.stake_e8s)),
        Err(err) if err.error_type == ErrorType::NotFound as i32 => Ok(None),
        Err(err) => Err(format!(
            "get_neuron_info failed with error type {}: {}",
            err.error_type, err.error_message
        )),
    }
}

/// Pays the stake of dissolved neurons out to the reward recipients. A neuron gets its payments
/// list the first time it is paid out, split from the stake the NNS reports for it. Returns
/// whether a disburse may have gone out.
async fn pay_out_to_reward_recipients<P: NeuronPayer>(
    payer: &P,
    neuron_ids: Vec<NnsNeuronId>,
) -> bool {
    let rewards_recipients = read_state(|state| state.data.rewards_recipients.clone());
    if rewards_recipients.is_empty() {
        warn!("Skipping disbursement of neurons because no reward recipients are defined.");
        return false;
    }

    let mut sent_any = false;
    for neuron_id in neuron_ids {
        info!(neuron_id, "Disbursing neuron.");
        let has_list = read_state(|s| {
            s.data
                .outstanding_payments
                .get_outstanding_payments(neuron_id)
                .is_some()
        });
        if !has_list && !create_payments_list(payer, neuron_id, &rewards_recipients).await {
            continue;
        }
        sent_any |= pay_out_list(payer, neuron_id).await;
    }
    sent_any
}

/// Stores the payments list of a neuron, split from its stake. Returns whether the neuron has a
/// list now.
async fn create_payments_list<P: NeuronPayer>(
    payer: &P,
    neuron_id: NnsNeuronId,
    rewards_recipients: &RewardsRecipientList,
) -> bool {
    let stake_e8s = match payer.stake_e8s(neuron_id).await {
        Ok(Some(stake_e8s)) if stake_e8s > 0 => stake_e8s,
        Ok(_) => {
            info!("Neuron {neuron_id} has no stake to pay out.");
            return false;
        }
        Err(err) => {
            warn!("Could not read the stake of neuron {neuron_id}, it is paid out at a later run. Error: {err}");
            return false;
        }
    };

    let payments_list = match rewards_recipients.split_amount_to_each_recipient(stake_e8s) {
        Ok(list) => PaymentsList::new(list),
        Err(err) => {
            error!("Error splitting amount to each recipient for neuron {neuron_id}. Error: {err}");
            return false;
        }
    };

    if mutate_state(|s| s.data.outstanding_payments.insert(neuron_id, payments_list)).is_err() {
        // Only one run of the job works on the lists at a time, so this should not happen.
        warn!("A payments list for neuron {neuron_id} was stored while its stake was read. Paying out that list.");
    }
    true
}

/// Makes the open payments of the list of a neuron, one at a time and in the order of the list.
/// Before each step the stake of the neuron is read, and the list is brought in line with it
/// (see `PaymentsList::reconcile`): a payment counts as made only when the stake shows it, the
/// next payment goes out only after that, and a payment whose disburse may still be executed is
/// not sent again. A payment is marked as sent before its disburse goes out, so a lost answer
/// can't lead to a second disburse. Returns whether a disburse may have gone out.
async fn pay_out_list<P: NeuronPayer>(payer: &P, neuron_id: NnsNeuronId) -> bool {
    let Some(payments) = read_state(|s| {
        s.data
            .outstanding_payments
            .get_outstanding_payments(neuron_id)
            .map(|list| list.list.len())
    }) else {
        return false;
    };

    let mut sent_any = false;
    // Every round but the last sends a payment, so one round per payment and one more to confirm
    // the last payment are enough.
    for _ in 0..=payments {
        let stake_e8s = match payer.stake_e8s(neuron_id).await {
            Ok(stake_e8s) => stake_e8s.unwrap_or(0),
            Err(err) => {
                warn!("Could not read the stake of neuron {neuron_id}, its payments wait for a later run. Error: {err}");
                break;
            }
        };
        let now = payer.now();
        let next = mutate_state(|s| {
            s.data
                .outstanding_payments
                .reconcile(neuron_id, stake_e8s, now)
        });

        match next {
            None => break,
            Some(NextPayment::Done) => {
                mutate_state(|s| s.data.outstanding_payments.remove_from_list(neuron_id));
                info!("All payments of neuron {neuron_id} are made.");
                break;
            }
            Some(NextPayment::Wait { account }) => {
                info!("The payment of neuron {neuron_id} to {account} was sent and the stake of the neuron doesn't show it yet.");
                break;
            }
            Some(NextPayment::NoStakeLeft) => {
                drop_list_of_neuron_without_stake(neuron_id);
                break;
            }
            Some(NextPayment::Mismatch {
                stake_e8s,
                open_e8s,
            }) => {
                error!("The stake of neuron {neuron_id} ({stake_e8s} e8s) doesn't match its open payments ({open_e8s} e8s). Nothing is sent for it until the list is settled by hand.");
                break;
            }
            Some(NextPayment::Send {
                account,
                amount_e8s,
            }) => {
                mutate_state(|s| {
                    s.data.outstanding_payments.update_status_of_entry_in_list(
                        neuron_id,
                        account,
                        PaymentStatus::Sent(now),
                    )
                });
                sent_any = true;
                match payer.disburse(neuron_id, account, amount_e8s).await {
                    Ok(()) => {
                        info!("Sent the payment of {amount_e8s} e8s from neuron {neuron_id} to {account}.");
                    }
                    Err(err) => {
                        warn!("The payment of {amount_e8s} e8s from neuron {neuron_id} to {account} may not have gone out. The stake of the neuron shows at a later run whether it did. Error: {err}");
                        break;
                    }
                }
            }
        }
    }
    sent_any
}

/// Drops the payments lists of neurons that have no stake left, e.g. a list whose last payments
/// were made but not marked as complete. The lists of the dissolved neurons that still have
/// stake are left to `pay_out_list`. A list is kept when the stake of its neuron can't be read.
async fn drop_lists_without_stake<P: NeuronPayer>(payer: &P, dissolved_neuron_ids: &[NnsNeuronId]) {
    let neuron_ids = read_state(|s| s.data.outstanding_payments.neuron_ids());
    for neuron_id in neuron_ids {
        if dissolved_neuron_ids.contains(&neuron_id) {
            continue;
        }
        match payer.stake_e8s(neuron_id).await {
            Ok(None) | Ok(Some(0)) => {
                let now = payer.now();
                let next =
                    mutate_state(|s| s.data.outstanding_payments.reconcile(neuron_id, 0, now));
                if next == Some(NextPayment::Done) {
                    mutate_state(|s| s.data.outstanding_payments.remove_from_list(neuron_id));
                    info!("All payments of neuron {neuron_id} are made.");
                } else {
                    drop_list_of_neuron_without_stake(neuron_id);
                }
            }
            Ok(Some(stake_e8s)) => {
                info!("Neuron {neuron_id} has a payments list and {stake_e8s} e8s of stake, but is not dissolved. Its list is kept.");
            }
            Err(err) => {
                warn!("Could not read the stake of neuron {neuron_id}, its payments list is kept. Error: {err}");
            }
        }
    }
}

/// The open payments of a neuron without stake can't be made any more. They are logged with the
/// list, as the list may not be up to date: lists stored by earlier versions marked payments as
/// complete from the answer to the call, not from the stake.
fn drop_list_of_neuron_without_stake(neuron_id: NnsNeuronId) {
    mutate_state(|s| {
        if let Some(list) = s
            .data
            .outstanding_payments
            .get_outstanding_payments(neuron_id)
        {
            warn!(
                "Neuron {neuron_id} has no stake left. Dropping its payments list with the open payments {}.",
                list.describe_open_payments()
            );
            s.data.outstanding_payments.remove_from_list(neuron_id);
        }
    });
}

/// Disburses a whole neuron to each cycle management account whose ICP balance is low. Only
/// neurons without a payments list are taken: the stake of a neuron with a list must change only
/// by the payments of its list. Returns the neurons that are left for the reward recipients.
async fn disburse_to_cycle_management_accounts(mut neurons: Vec<Neuron>) -> Vec<Neuron> {
    let cycle_management_accounts = read_state(|state| state.data.cycle_management_account.clone());
    if cycle_management_accounts.is_empty() {
        warn!("No cycle management account defined, skipping disbursement to cycle management account and disbursing normally.");
        return neurons;
    }
    for account in cycle_management_accounts {
        if last_neuron_without_payments_list(&neurons).is_none() {
            break;
        }
        match fetch_cycle_management_icp_balance(account.clone()).await {
            Ok(amount) => {
                if amount < Nat::from(100_000_000_000u64) {
                    let neuron = last_neuron_without_payments_list(&neurons)
                        .map(|index| neurons.remove(index));
                    let result =
                        disburse_to_cycle_management_account(neuron, account.clone()).await;
                    info!("{result:?}");
                }
            }
            Err(e) => info!(e),
        }
    }
    neurons
}

fn last_neuron_without_payments_list(neurons: &[Neuron]) -> Option<usize> {
    read_state(|s| {
        neurons.iter().rposition(|neuron| {
            neuron.id.as_ref().is_some_and(|id| {
                s.data
                    .outstanding_payments
                    .get_outstanding_payments(id.id)
                    .is_none()
            })
        })
    })
}

async fn fetch_cycle_management_icp_balance(
    cycle_management_account: AccountIdentifier,
) -> Result<Nat, String> {
    let icp_ledger = read_state(|s| s.data.icp_ledger_canister_id);

    match account_balance(
        icp_ledger,
        AccountBalanceArgs {
            account: cycle_management_account,
        }
    )
    .await {
        Ok(amount) => Ok(Nat::from(amount.e8s)),
        Err(e) => Err(format!("ERROR :: fetch_cycle_management_icp_balance :: error fetching icp balance of account :: {e:?}"))
    }
}

async fn disburse_to_cycle_management_account(
    neuron: Option<Neuron>,
    cycle_management_account: AccountIdentifier,
) -> Result<(), String> {
    let neuron = neuron.ok_or_else(|| {
        "WARNING :: disburse_to_cycle_management_account :: neuron is a none value"
    })?;

    let cycle_management_account: Vec<u8> = cycle_management_account.as_bytes().try_into().map_err(|e| format!("ERROR :: disburse_to_cycle_management_account :: failed to convert account into hex with error - {e:?}"))?;

    let neuron_id = neuron
        .id
        .ok_or_else(|| {
            "ERROR :: disburse_to_cycle_management_account :: neuron doesnt have an ID - {neuron:?}"
        })?
        .id;

    match manage_nns_neuron_impl(
        neuron_id,
        Command::Disburse(Disburse {
            to_account: Some(NNSAccountIdentifier {
                hash: cycle_management_account,
            }),
            amount: Some(Amount {
                e8s: neuron.cached_neuron_stake_e8s,
            }),
        }),
    )
    .await
    {
        Ok(_) => Ok(()),
        Err(e) => Err(format!(
            "ERROR :: disburse_to_cycle_management_account :: error disbursing neuron :: {e:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        drop_lists_without_stake, last_neuron_without_payments_list, pay_out_list,
        pay_out_to_reward_recipients, should_spawn, stake_from_neuron_info, NeuronPayer,
        MIN_SPAWNABLE_MATURITY_E8S, SPAWN_LIMIT_ICP,
    };
    use bity_ic_canister_time::{DAY_IN_MS, MINUTE_IN_MS};
    use candid::Principal;
    use futures::executor::block_on;
    use ic_ledger_types::AccountIdentifier;
    use icp_neuron_common::outstanding_payments::{
        Payment, PaymentStatus, PaymentsList, SENT_PAYMENT_EXPIRY_MS,
    };
    use icrc_ledger_types::icrc1::account::Account;
    use nns_governance_canister::types::{Neuron, NeuronId};
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use types::{NnsNeuronId, RewardsRecipient, TimestampMillis};
    use utils::consts::E8S_PER_ICP;

    use crate::state::{init_state, mutate_state, read_state, RuntimeState};

    fn init_runtime_state() {
        init_state(RuntimeState::default());
    }

    #[test]
    fn test_multiple_cycles_management_accounts() {
        init_runtime_state();

        let account1 = AccountIdentifier::from_hex(
            "a51ceabd4d86c16c94936db0422d9b814b4f20e58fa013aeace0053af2305e8c",
        )
        .unwrap();
        let account2 = AccountIdentifier::from_hex(
            "8fab530a08fc70fd40140c5b4896fca7a8b8dab1e7ff2f3d60aa21f248a256e9",
        )
        .unwrap();

        mutate_state(|s| {
            s.data.cycle_management_account.push(account1.clone());
            s.data.cycle_management_account.push(account2.clone());
        });

        let accounts = read_state(|s| s.data.cycle_management_account.clone());
        assert_eq!(accounts.len(), 2);

        let cycle_management_account: Result<Vec<u8>, _> = accounts.first().unwrap().as_bytes().try_into().map_err(|e| format!("ERROR :: disburse_to_cycle_management_account :: failed to convert account into hex with error - {e:?}"));
        assert!(cycle_management_account.is_ok());

        assert_eq!(
            cycle_management_account.clone().unwrap(),
            account1.as_bytes()
        );
    }

    fn neuron(stake_e8s: u64, maturity_e8s: u64, spawn_at: Option<u64>) -> Neuron {
        Neuron {
            id: Some(NeuronId {
                id: 2_115_552_344_633_178_977,
            }),
            account: vec![],
            controller: None,
            hot_keys: vec![],
            cached_neuron_stake_e8s: stake_e8s,
            neuron_fees_e8s: 0,
            created_timestamp_seconds: 0,
            aging_since_timestamp_seconds: 0,
            spawn_at_timestamp_seconds: spawn_at,
            followees: HashMap::default(),
            recent_ballots: vec![],
            kyc_verified: false,
            maturity_e8s_equivalent: maturity_e8s,
            staked_maturity_e8s_equivalent: None,
            auto_stake_maturity: None,
            not_for_profit: false,
            joined_community_fund_timestamp_seconds: None,
            known_neuron_data: None,
            dissolve_state: None,
            voting_power_refreshed_timestamp_seconds: None,
            potential_voting_power: None,
            neuron_type: None,
            deciding_voting_power: None,
            visibility: None,
        }
    }

    #[test]
    fn only_one_run_at_a_time() {
        init_runtime_state();

        let guard = super::RunGuard::new().expect("the first run gets the guard");
        assert!(read_state(|s| s.data.process_neurons_running));
        assert!(super::RunGuard::new().is_none());

        drop(guard);
        assert!(!read_state(|s| s.data.process_neurons_running));
        assert!(super::RunGuard::new().is_some());
    }

    /// Replies of the NNS governance canister to `get_neuron_info`, as `dfx canister call --query
    /// --output raw` printed them on 2026-12-15: neuron 13989127570425086474 (dissolved, no stake
    /// left), neuron 7446549063176501841 and neuron 123456789, which doesn't exist.
    #[test]
    fn decodes_get_neuron_info_replies_of_the_nns() {
        fn decode(reply: &str) -> nns_governance_canister::get_neuron_info::Response {
            candid::decode_one(&hex::decode(reply.trim()).unwrap()).unwrap()
        }

        let dissolved = decode(include_str!("testdata/get_neuron_info_dissolved.hex")).unwrap();
        assert_eq!(dissolved.stake_e8s, 0);
        assert_eq!(dissolved.state, 3);

        let active = decode(include_str!("testdata/get_neuron_info_active.hex")).unwrap();
        assert_eq!(active.stake_e8s, 55_607_719_091_563);

        let missing = decode(include_str!("testdata/get_neuron_info_missing.hex")).unwrap_err();
        assert_eq!(
            missing.error_type,
            nns_governance_canister::types::governance_error::ErrorType::NotFound as i32
        );
    }

    #[test]
    fn reads_the_stake_from_the_neuron_info() {
        fn stake(reply: &str) -> Result<Option<u64>, String> {
            stake_from_neuron_info(candid::decode_one(&hex::decode(reply.trim()).unwrap()).unwrap())
        }

        assert_eq!(
            stake(include_str!("testdata/get_neuron_info_dissolved.hex")),
            Ok(Some(0))
        );
        assert_eq!(
            stake(include_str!("testdata/get_neuron_info_active.hex")),
            Ok(Some(55_607_719_091_563))
        );
        assert_eq!(
            stake(include_str!("testdata/get_neuron_info_missing.hex")),
            Ok(None)
        );
    }

    #[test]
    fn spawns_leftover_maturity_of_neuron_without_stake() {
        assert!(should_spawn(&neuron(0, 8_888_590_316, None)));
        assert!(should_spawn(&neuron(0, MIN_SPAWNABLE_MATURITY_E8S, None)));
    }

    #[test]
    fn does_not_spawn_maturity_below_nns_minimum() {
        assert!(!should_spawn(&neuron(
            0,
            MIN_SPAWNABLE_MATURITY_E8S - 1,
            None
        )));
        assert!(!should_spawn(&neuron(0, 0, None)));
    }

    #[test]
    fn does_not_spawn_neuron_that_is_already_spawning() {
        assert!(!should_spawn(&neuron(
            0,
            8_888_590_316,
            Some(1_788_599_490)
        )));
        assert!(!should_spawn(&neuron(
            0,
            2000 * E8S_PER_ICP,
            Some(1_788_599_490)
        )));
    }

    #[test]
    fn staked_neuron_only_spawns_above_spawn_limit() {
        let stake = 55_588_837_310_215;
        assert!(!should_spawn(&neuron(stake, 17_852_254_223, None)));
        assert!(!should_spawn(&neuron(
            stake,
            SPAWN_LIMIT_ICP * E8S_PER_ICP,
            None
        )));
        assert!(should_spawn(&neuron(
            stake,
            SPAWN_LIMIT_ICP * E8S_PER_ICP + 1,
            None
        )));
    }

    const NEURON_ID: NnsNeuronId = 2_115_552_344_633_178_977;
    const START: TimestampMillis = 1_765_800_000_000;

    /// Plays the NNS for the payment tests: a disburse that is executed lowers the stake of its
    /// neuron by its amount, and one above the stake is rejected.
    #[derive(Default)]
    struct MockNns {
        stakes: RefCell<HashMap<NnsNeuronId, u64>>,
        now: Cell<TimestampMillis>,
        /// The answer to a disburse is an error, whether or not the disburse is executed.
        answers_with_error: Cell<bool>,
        /// A disburse is executed only when `execute_queued` is called.
        executes_later: Cell<bool>,
        /// A disburse is never executed, e.g. because its message expired.
        never_executes: Cell<bool>,
        stake_unavailable: Cell<bool>,
        queued: RefCell<Vec<(NnsNeuronId, Account, u64)>>,
        sent: RefCell<Vec<(Account, u64)>>,
        paid: RefCell<Vec<(Account, u64)>>,
    }

    impl MockNns {
        fn with_stake(neuron_id: NnsNeuronId, stake_e8s: u64) -> Self {
            let nns = Self::default();
            nns.stakes.borrow_mut().insert(neuron_id, stake_e8s);
            nns.now.set(START);
            nns
        }

        fn execute(&self, neuron_id: NnsNeuronId, account: Account, amount_e8s: u64) {
            let mut stakes = self.stakes.borrow_mut();
            let stake_e8s = stakes.get_mut(&neuron_id).expect("the neuron exists");
            if amount_e8s <= *stake_e8s {
                *stake_e8s -= amount_e8s;
                self.paid.borrow_mut().push((account, amount_e8s));
            }
        }

        fn execute_queued(&self) {
            for (neuron_id, account, amount_e8s) in self.queued.take() {
                self.execute(neuron_id, account, amount_e8s);
            }
        }

        fn advance(&self, ms: TimestampMillis) {
            self.now.set(self.now.get() + ms);
        }

        fn stake(&self, neuron_id: NnsNeuronId) -> u64 {
            self.stakes.borrow()[&neuron_id]
        }
    }

    impl NeuronPayer for MockNns {
        async fn stake_e8s(&self, neuron_id: NnsNeuronId) -> Result<Option<u64>, String> {
            if self.stake_unavailable.get() {
                return Err("the NNS is not available".to_string());
            }
            Ok(self.stakes.borrow().get(&neuron_id).copied())
        }

        async fn disburse(
            &self,
            neuron_id: NnsNeuronId,
            account: Account,
            amount_e8s: u64,
        ) -> Result<(), String> {
            self.sent.borrow_mut().push((account, amount_e8s));
            if self.never_executes.get() {
            } else if self.executes_later.get() {
                self.queued
                    .borrow_mut()
                    .push((neuron_id, account, amount_e8s));
            } else {
                self.execute(neuron_id, account, amount_e8s);
            }
            if self.answers_with_error.get() {
                Err("The call was not accepted (HTTP status 503)".to_string())
            } else {
                Ok(())
            }
        }

        fn now(&self) -> TimestampMillis {
            self.now.get()
        }
    }

    fn account(n: u8) -> Account {
        Account {
            owner: Principal::from_slice(&[n]),
            subaccount: None,
        }
    }

    /// Recipients 1, 2 and 3 with 50%, 30% and 20%. Of 100 ICP they get 50, 30 and 20 ICP, in
    /// this order.
    fn set_reward_recipients() {
        let recipients = [5000, 3000, 2000]
            .iter()
            .enumerate()
            .map(|(i, &reward_weight)| RewardsRecipient {
                account: account(i as u8 + 1),
                tag: format!("recipient {}", i + 1),
                reward_weight,
            })
            .collect();
        mutate_state(|s| s.data.rewards_recipients.set(recipients).unwrap());
    }

    fn expected_payments() -> Vec<(Account, u64)> {
        vec![
            (account(1), 50 * E8S_PER_ICP),
            (account(2), 30 * E8S_PER_ICP),
            (account(3), 20 * E8S_PER_ICP),
        ]
    }

    fn stored_list(neuron_id: NnsNeuronId) -> Option<PaymentsList> {
        read_state(|s| {
            s.data
                .outstanding_payments
                .get_outstanding_payments(neuron_id)
        })
    }

    fn status(neuron_id: NnsNeuronId, account: Account) -> PaymentStatus {
        stored_list(neuron_id).unwrap().list[&account]
            .status()
            .clone()
    }

    fn store_list(neuron_id: NnsNeuronId, list: PaymentsList) {
        mutate_state(|s| s.data.outstanding_payments.insert(neuron_id, list).unwrap());
    }

    #[test]
    fn pays_out_a_dissolved_neuron_one_payment_after_the_other() {
        init_runtime_state();
        set_reward_recipients();
        let nns = MockNns::with_stake(NEURON_ID, 100 * E8S_PER_ICP);

        assert!(block_on(pay_out_to_reward_recipients(
            &nns,
            vec![NEURON_ID]
        )));

        assert_eq!(*nns.sent.borrow(), expected_payments());
        assert_eq!(*nns.paid.borrow(), expected_payments());
        assert_eq!(nns.stake(NEURON_ID), 0);
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn splits_the_stake_the_nns_reports() {
        init_runtime_state();
        set_reward_recipients();
        // e.g. a stake that changed after the neuron was listed
        let nns = MockNns::with_stake(NEURON_ID, 10 * E8S_PER_ICP + 7);
        nns.executes_later.set(true);

        block_on(pay_out_to_reward_recipients(&nns, vec![NEURON_ID]));

        let list = stored_list(NEURON_ID).unwrap();
        let total: u64 = list.list.values().map(|payment| payment.get_amount()).sum();
        assert_eq!(total, 10 * E8S_PER_ICP + 7);
        assert!(list.paid_in_order);
    }

    #[test]
    fn waits_until_the_stake_shows_a_payment_before_sending_the_next() {
        init_runtime_state();
        set_reward_recipients();
        let nns = MockNns::with_stake(NEURON_ID, 100 * E8S_PER_ICP);
        nns.executes_later.set(true);

        assert!(block_on(pay_out_to_reward_recipients(
            &nns,
            vec![NEURON_ID]
        )));
        assert_eq!(*nns.sent.borrow(), expected_payments()[..1]);
        assert_eq!(status(NEURON_ID, account(1)), PaymentStatus::Sent(START));

        // The re-run five minutes later: the disburse is not executed yet, so nothing is sent.
        nns.advance(5 * MINUTE_IN_MS);
        assert!(!block_on(pay_out_list(&nns, NEURON_ID)));
        assert_eq!(nns.sent.borrow().len(), 1);

        // Once the stake shows a payment, the next one goes out.
        for sent in 2..=3 {
            nns.execute_queued();
            nns.advance(5 * MINUTE_IN_MS);
            assert!(block_on(pay_out_list(&nns, NEURON_ID)));
            assert_eq!(*nns.sent.borrow(), expected_payments()[..sent]);
        }

        nns.execute_queued();
        nns.advance(5 * MINUTE_IN_MS);
        assert!(!block_on(pay_out_list(&nns, NEURON_ID)));
        assert_eq!(*nns.paid.borrow(), expected_payments());
        assert_eq!(nns.stake(NEURON_ID), 0);
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn a_payment_that_went_out_despite_an_error_is_not_sent_again() {
        init_runtime_state();
        set_reward_recipients();
        let nns = MockNns::with_stake(NEURON_ID, 100 * E8S_PER_ICP);
        nns.answers_with_error.set(true);

        // The disburse is executed, but the answer is an error. The run stops there.
        assert!(block_on(pay_out_to_reward_recipients(
            &nns,
            vec![NEURON_ID]
        )));
        assert_eq!(*nns.sent.borrow(), expected_payments()[..1]);
        assert_eq!(status(NEURON_ID, account(1)), PaymentStatus::Sent(START));

        nns.answers_with_error.set(false);
        nns.advance(DAY_IN_MS);
        assert!(block_on(pay_out_list(&nns, NEURON_ID)));

        assert_eq!(*nns.sent.borrow(), expected_payments());
        assert_eq!(*nns.paid.borrow(), expected_payments());
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn a_payment_that_did_not_go_out_is_sent_again_once_its_message_expired() {
        init_runtime_state();
        set_reward_recipients();
        let nns = MockNns::with_stake(NEURON_ID, 100 * E8S_PER_ICP);
        nns.answers_with_error.set(true);
        nns.never_executes.set(true);

        block_on(pay_out_to_reward_recipients(&nns, vec![NEURON_ID]));
        assert_eq!(*nns.sent.borrow(), expected_payments()[..1]);

        nns.answers_with_error.set(false);
        nns.never_executes.set(false);

        // Until the message has surely expired, the payment may still be executed.
        nns.advance(SENT_PAYMENT_EXPIRY_MS - 1);
        assert!(!block_on(pay_out_list(&nns, NEURON_ID)));
        assert_eq!(nns.sent.borrow().len(), 1);

        nns.advance(1);
        assert!(block_on(pay_out_list(&nns, NEURON_ID)));
        assert_eq!(nns.sent.borrow()[1], expected_payments()[0]);
        assert_eq!(*nns.paid.borrow(), expected_payments());
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn stake_added_to_a_neuron_does_not_stop_its_payments() {
        init_runtime_state();
        set_reward_recipients();
        let nns = MockNns::with_stake(NEURON_ID, 100 * E8S_PER_ICP);
        nns.executes_later.set(true);
        block_on(pay_out_to_reward_recipients(&nns, vec![NEURON_ID]));

        // Someone adds 1 ICP to the neuron while the first payment is on its way.
        nns.execute_queued();
        *nns.stakes.borrow_mut().get_mut(&NEURON_ID).unwrap() += E8S_PER_ICP;
        nns.executes_later.set(false);
        nns.advance(5 * MINUTE_IN_MS);

        assert!(block_on(pay_out_list(&nns, NEURON_ID)));
        assert_eq!(*nns.paid.borrow(), expected_payments());
        assert_eq!(nns.stake(NEURON_ID), E8S_PER_ICP);
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn a_payment_hidden_by_added_stake_is_made_again_only_out_of_that_stake() {
        init_runtime_state();
        set_reward_recipients();
        let nns = MockNns::with_stake(NEURON_ID, 100 * E8S_PER_ICP);
        nns.executes_later.set(true);
        block_on(pay_out_to_reward_recipients(&nns, vec![NEURON_ID]));

        // The first payment is made and someone adds as much, so the stake doesn't show it.
        nns.execute_queued();
        *nns.stakes.borrow_mut().get_mut(&NEURON_ID).unwrap() += 50 * E8S_PER_ICP;
        nns.executes_later.set(false);
        nns.advance(SENT_PAYMENT_EXPIRY_MS);
        block_on(pay_out_list(&nns, NEURON_ID));

        // The first payment once more, then the others in full
        let mut paid = nns.paid.borrow().clone();
        assert_eq!(paid.remove(0), expected_payments()[0]);
        assert_eq!(paid, expected_payments());
        assert_eq!(nns.stake(NEURON_ID), 0);
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn sends_nothing_when_the_stake_does_not_match_the_list() {
        init_runtime_state();
        let list = PaymentsList::new(expected_payments());
        store_list(NEURON_ID, list.clone());
        // Neither the 100 ICP of the list nor what is left after its first payment
        let nns = MockNns::with_stake(NEURON_ID, 90 * E8S_PER_ICP);

        assert!(!block_on(pay_out_list(&nns, NEURON_ID)));

        assert!(nns.sent.borrow().is_empty());
        assert_eq!(stored_list(NEURON_ID), Some(list));
    }

    #[test]
    fn sends_nothing_when_the_stake_cannot_be_read() {
        init_runtime_state();
        set_reward_recipients();
        let nns = MockNns::with_stake(NEURON_ID, 100 * E8S_PER_ICP);
        nns.stake_unavailable.set(true);

        assert!(!block_on(pay_out_to_reward_recipients(
            &nns,
            vec![NEURON_ID]
        )));
        assert_eq!(stored_list(NEURON_ID), None);

        let list = PaymentsList::new(expected_payments());
        store_list(NEURON_ID, list.clone());
        assert!(!block_on(pay_out_list(&nns, NEURON_ID)));

        assert!(nns.sent.borrow().is_empty());
        assert_eq!(stored_list(NEURON_ID), Some(list));
    }

    #[test]
    fn pays_a_list_of_the_previous_version_when_none_of_its_open_payments_was_made() {
        init_runtime_state();
        let mut list = PaymentsList::new(expected_payments());
        list.paid_in_order = false;
        list.update_status(account(1), PaymentStatus::Complete);
        store_list(NEURON_ID, list);
        let nns = MockNns::with_stake(NEURON_ID, 50 * E8S_PER_ICP);

        assert!(block_on(pay_out_list(&nns, NEURON_ID)));

        assert_eq!(*nns.paid.borrow(), expected_payments()[1..]);
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn drops_the_lists_of_neurons_without_stake() {
        init_runtime_state();
        // The list of neuron 13989127570425086474 as the previous version stored it. The neuron
        // has no stake left; one of the two payments still marked as pending went out on
        // 2025-05-02 (ICP block 22979921).
        const DISSOLVED: NnsNeuronId = 13_989_127_570_425_086_474;
        let mut stored = PaymentsList {
            list: HashMap::from([
                (account(4), Payment::new(971_197_885)),
                (account(1), Payment::new(32_049_530_170)),
                (account(2), Payment::new(32_049_530_170)),
                (account(3), Payment::new(32_049_530_170)),
            ]),
            paid_in_order: false,
        };
        stored.update_status(account(4), PaymentStatus::Complete);
        stored.update_status(account(3), PaymentStatus::Complete);
        store_list(DISSOLVED, stored);

        // A neuron the NNS doesn't know
        const GONE: NnsNeuronId = 1;
        store_list(GONE, PaymentsList::new(expected_payments()));
        // A neuron with stake that is not dissolved
        const NOT_DISSOLVED: NnsNeuronId = 2;
        store_list(NOT_DISSOLVED, PaymentsList::new(expected_payments()));
        // A dissolved neuron, which is left to `pay_out_list`
        store_list(NEURON_ID, PaymentsList::new(expected_payments()));

        let nns = MockNns::with_stake(DISSOLVED, 0);
        nns.stakes
            .borrow_mut()
            .insert(NOT_DISSOLVED, 100 * E8S_PER_ICP);
        nns.stakes.borrow_mut().insert(NEURON_ID, 0);

        block_on(drop_lists_without_stake(&nns, &[NEURON_ID]));

        assert_eq!(stored_list(DISSOLVED), None);
        assert_eq!(stored_list(GONE), None);
        assert!(stored_list(NOT_DISSOLVED).is_some());
        assert!(stored_list(NEURON_ID).is_some());
        assert!(nns.sent.borrow().is_empty());
    }

    #[test]
    fn drops_a_list_without_stake_left_while_paying_out() {
        init_runtime_state();
        store_list(NEURON_ID, PaymentsList::new(expected_payments()));
        let nns = MockNns::with_stake(NEURON_ID, 0);

        assert!(!block_on(pay_out_list(&nns, NEURON_ID)));

        assert!(nns.sent.borrow().is_empty());
        assert_eq!(stored_list(NEURON_ID), None);
    }

    #[test]
    fn cycle_management_takes_no_neuron_with_a_payments_list() {
        init_runtime_state();
        let dissolved_neuron = |id| {
            let mut neuron = neuron(100 * E8S_PER_ICP, 0, None);
            neuron.id = Some(NeuronId { id });
            neuron
        };
        let neurons = vec![
            dissolved_neuron(1),
            dissolved_neuron(2),
            dissolved_neuron(3),
        ];

        assert_eq!(last_neuron_without_payments_list(&neurons), Some(2));

        store_list(3, PaymentsList::new(expected_payments()));
        assert_eq!(last_neuron_without_payments_list(&neurons), Some(1));

        store_list(1, PaymentsList::new(expected_payments()));
        store_list(2, PaymentsList::new(expected_payments()));
        assert_eq!(last_neuron_without_payments_list(&neurons), None);
    }
}
