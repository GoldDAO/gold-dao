//! Pays every position out and takes the other principals off the canister's neurons, see
//! model/shutdown.rs. Runs right after the upgrade and then every ten minutes until done.

use crate::model::event_transaction::{
    EventTransaction, EventTransactionData, StakePositionStateChange,
};
use crate::model::neuron_system::sync_neurons;
use crate::state::{icrc3_add_transaction, mutate_state, read_state};
use bity_ic_canister_time::{run_now_then_interval, timestamp_millis, timestamp_seconds};
use candid::{Nat, Principal};
use gldt_stake_common::accounts::{ALLOCATED_REWARDS_POOL, USER_STAKES_POOL};
use gldt_stake_common::shutdown::{
    apply_transfer_outcome, clear_paid_amount, plan_payouts, HotkeyRemoval, PayoutKind,
    PayoutStatus, Pool, TransferOutcome, PAYOUT_MEMO,
};
use icrc_ledger_canister_c2c_client::{icrc1_balance_of, icrc1_fee, icrc1_transfer};
use icrc_ledger_types::icrc1::account::{Account, Subaccount};
use icrc_ledger_types::icrc1::transfer::{Memo, TransferArg};
use sns_governance_canister::types::manage_neuron::{Command, RemoveNeuronPermissions};
use sns_governance_canister::types::manage_neuron_response;
use sns_governance_canister::types::{ManageNeuron, NeuronPermissionList};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::time::Duration;
use tracing::{error, info};
use types::TokenSymbol;
use utils::env::Environment;

const INTERVAL: Duration = Duration::from_secs(10 * 60);

thread_local! {
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Keeps a second run from starting while one is waiting on a ledger. Dropped in the cleanup
/// context too, so a trapped callback does not leave it set.
struct RunGuard;

impl RunGuard {
    fn new() -> Option<Self> {
        RUNNING.with(|running| {
            if running.get() {
                None
            } else {
                running.set(true);
                Some(RunGuard)
            }
        })
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        RUNNING.with(|running| running.set(false));
    }
}

pub fn start_job() {
    run_now_then_interval(INTERVAL, || ic_cdk::futures::spawn(run()));
}

async fn run() {
    let Some(_guard) = RunGuard::new() else {
        return;
    };
    let _span = tracing::info_span!("SHUTDOWN").entered();

    let (started, finished, planned) = read_state(|s| match &s.data.shutdown {
        Some(shutdown) => (
            true,
            shutdown.finished_at.is_some(),
            shutdown.payouts.is_some(),
        ),
        None => (false, false, false),
    });
    if !started || finished {
        return;
    }

    if !planned {
        if let Err(e) = plan().await {
            error!("planning the payouts failed, trying again later: {e}");
            return;
        }
    }

    pay_pending().await;

    let hotkeys_pending = read_state(|s| {
        matches!(
            s.data.shutdown.as_ref().map(|shutdown| &shutdown.hotkeys),
            Some(HotkeyRemoval::Pending { .. })
        )
    });
    if hotkeys_pending {
        let (newly_removed, failure) = remove_hotkeys().await;
        if let Some(e) = &failure {
            error!("removing the neuron hotkeys failed, trying again later: {e}");
        }
        mutate_state(|s| {
            if let Some(shutdown) = s.data.shutdown.as_mut() {
                if let HotkeyRemoval::Pending { removed, .. } = &shutdown.hotkeys {
                    let mut removed = removed.clone();
                    removed.extend(newly_removed);
                    shutdown.hotkeys = match failure {
                        None => HotkeyRemoval::Done { removed },
                        Some(e) => HotkeyRemoval::Pending {
                            removed,
                            last_error: Some(e),
                        },
                    };
                }
            }
        });
    }

    mutate_state(|s| {
        if let Some(shutdown) = s.data.shutdown.as_mut() {
            if shutdown.payouts_final() && matches!(shutdown.hotkeys, HotkeyRemoval::Done { .. }) {
                shutdown.finished_at = Some(timestamp_millis());
                info!("GLDT staking is closed: every payout is final");
            }
        }
    });
}

/// Reads the pool balances and ledger fees, then fixes the payouts for good.
async fn plan() -> Result<(), String> {
    let (this_canister_id, gldt_ledger_id, reward_tokens) = read_state(|s| {
        let reward_tokens: BTreeSet<TokenSymbol> = s
            .data
            .stake_system
            .stakes
            .values()
            .flat_map(|position| {
                position
                    .claimable_rewards
                    .iter()
                    .filter(|(_, amount)| **amount > 0u64)
                    .map(|(token, _)| *token)
            })
            .collect();
        (s.env.canister_id(), s.data.gldt_ledger_id, reward_tokens)
    });

    let mut pools = vec![
        read_pool(
            this_canister_id,
            PayoutKind::Stake,
            TokenSymbol::GLDT,
            gldt_ledger_id,
            USER_STAKES_POOL,
        )
        .await?,
    ];
    for token in reward_tokens {
        // Rewards were claimed from this ledger, so that is where the pool holds them.
        let ledger_id = token.get_prod_token_info().ledger_id;
        pools.push(
            read_pool(
                this_canister_id,
                PayoutKind::Reward,
                token,
                ledger_id,
                ALLOCATED_REWARDS_POOL,
            )
            .await?,
        );
    }

    let created_at_time = ic_cdk::api::time();
    mutate_state(|s| {
        let data = &mut s.data;
        let Some(shutdown) = data.shutdown.as_mut() else {
            return;
        };
        if shutdown.payouts.is_some() {
            return;
        }
        let positions: Vec<_> = data
            .stake_system
            .stakes
            .iter()
            .map(|(owner, position)| (*owner, position.clone()))
            .collect();
        let payouts = plan_payouts(&positions, &pools, created_at_time);
        for payout in payouts.iter().filter(|p| p.status.is_final()) {
            if let Some(position) = data.stake_system.stakes.get_mut(&payout.owner) {
                clear_paid_amount(position, payout);
            }
            if payout.kind == PayoutKind::Stake {
                reduce_total_staked(&mut data.stake_system.total_staked, &payout.owed);
            }
        }
        info!(
            payouts = payouts.len(),
            pools = ?pools,
            "Planned the payouts that close GLDT staking"
        );
        shutdown.payouts = Some(payouts);
    });
    Ok(())
}

async fn read_pool(
    owner: Principal,
    kind: PayoutKind,
    token: TokenSymbol,
    ledger_id: Principal,
    subaccount: Subaccount,
) -> Result<Pool, String> {
    let account = Account {
        owner,
        subaccount: Some(subaccount),
    };
    let balance = icrc1_balance_of(ledger_id, account)
        .await
        .map_err(|e| format!("{token} balance: {e:?}"))?;
    let fee = icrc1_fee(ledger_id)
        .await
        .map_err(|e| format!("{token} fee: {e:?}"))?;
    Ok(Pool {
        kind,
        token,
        ledger_id,
        subaccount,
        balance,
        fee,
    })
}

/// Sends every pending payout once, one after the other.
async fn pay_pending() {
    let count = read_state(|s| {
        s.data
            .shutdown
            .as_ref()
            .and_then(|shutdown| shutdown.payouts.as_ref())
            .map_or(0, |payouts| payouts.len())
    });

    for index in 0..count {
        let Some(payout) = read_state(|s| {
            s.data
                .shutdown
                .as_ref()
                .and_then(|shutdown| shutdown.payouts.as_ref())
                .and_then(|payouts| payouts.get(index).cloned())
        }) else {
            continue;
        };
        if !matches!(payout.status, PayoutStatus::Pending { .. }) {
            continue;
        }

        let args = TransferArg {
            from_subaccount: Some(payout.from_subaccount),
            to: Account {
                owner: payout.owner,
                subaccount: None,
            },
            fee: Some(payout.fee.clone()),
            created_at_time: Some(payout.created_at_time),
            memo: Some(Memo::from(PAYOUT_MEMO.to_vec())),
            amount: payout.amount(),
        };
        let outcome = match icrc1_transfer(payout.ledger_id, &args).await {
            Ok(Ok(block_index)) => TransferOutcome::Ok(block_index),
            Ok(Err(e)) => TransferOutcome::Err(e),
            Err(e) => TransferOutcome::CallFailed(format!("{e:?}")),
        };

        let paid = mutate_state(|s| {
            let data = &mut s.data;
            let payout = data
                .shutdown
                .as_mut()
                .and_then(|shutdown| shutdown.payouts.as_mut())
                .and_then(|payouts| payouts.get_mut(index))?;
            apply_transfer_outcome(payout, outcome);
            if !payout.status.is_final() {
                error!(?payout, "payout not done yet");
                return None;
            }
            if let Some(position) = data.stake_system.stakes.get_mut(&payout.owner) {
                clear_paid_amount(position, payout);
            }
            if payout.kind == PayoutKind::Stake {
                reduce_total_staked(&mut data.stake_system.total_staked, &payout.owed);
            }
            info!(?payout, "payout done");
            Some(payout.clone())
        });

        if let Some(payout) = paid {
            if matches!(payout.status, PayoutStatus::Paid { .. }) {
                record_payout(&payout);
            }
        }
    }
}

fn reduce_total_staked(total_staked: &mut Nat, amount: &Nat) {
    *total_staked = if *total_staked > *amount {
        total_staked.clone() - amount.clone()
    } else {
        Nat::from(0u64)
    };
}

/// Adds the payout to the canister's ICRC-3 log. The archive job is not running any more, so
/// nothing holds the log while a call is out.
fn record_payout(payout: &gldt_stake_common::shutdown::Payout) {
    let change = match payout.kind {
        PayoutKind::Stake => StakePositionStateChange::Withdraw {
            amount_withdrawn: payout.amount(),
            dissolved_events: vec![],
        },
        PayoutKind::Reward => StakePositionStateChange::ClaimRewards {
            rewards_before_claim: vec![(payout.token, payout.owed.clone())],
            reward_updates: vec![(payout.token, Nat::from(0u64))],
        },
    };
    let op = match payout.kind {
        PayoutKind::Stake => "withdraw",
        PayoutKind::Reward => "claim_rewards",
    };
    let timestamp = timestamp_seconds();
    let transaction = EventTransaction {
        btype: op.to_string(),
        timestamp,
        tx: EventTransactionData {
            op: op.to_string(),
            created_at_time: Some(timestamp.into()),
            stake_position_change: change,
            caller: payout.owner,
        },
    };
    if let Err(e) = icrc3_add_transaction(transaction) {
        error!("could not log the payout to {}: {e:?}", payout.owner);
    }
}

/// Takes every other principal off the canister's neurons, so nobody but SNS governance can act
/// on them through this canister. Returns the principals removed in this run and, if it stopped
/// early, why.
async fn remove_hotkeys() -> (Vec<Principal>, Option<String>) {
    let mut removed = vec![];
    if let Err(e) = sync_neurons().await {
        return (removed, Some(e));
    }
    let (this_canister_id, governance_id, neurons) = read_state(|s| {
        (
            s.env.canister_id(),
            s.data.goldao_sns_governance_canister_id,
            s.data.neuron_system.get_neurons(),
        )
    });

    for neuron in neurons {
        let Some(neuron_id) = neuron.id.clone() else {
            continue;
        };
        for permission in &neuron.permissions {
            let Some(principal) = permission.principal else {
                continue;
            };
            // Never touch the canister's own permissions: without them the neuron is lost.
            if principal == this_canister_id || permission.permission_type.is_empty() {
                continue;
            }
            let args = ManageNeuron {
                subaccount: neuron_id.id.clone(),
                command: Some(Command::RemoveNeuronPermissions(RemoveNeuronPermissions {
                    principal_id: Some(principal),
                    permissions_to_remove: Some(NeuronPermissionList {
                        permissions: permission.permission_type.clone(),
                    }),
                })),
            };
            let failure =
                match sns_governance_canister_c2c_client::manage_neuron(governance_id, &args).await
                {
                    Ok(response) => match response.command {
                        Some(manage_neuron_response::Command::RemoveNeuronPermission(_)) => {
                            info!("removed {principal} from neuron {neuron_id}");
                            removed.push(principal);
                            None
                        }
                        other => Some(format!("{other:?}")),
                    },
                    Err(e) => Some(format!("{e:?}")),
                };
            if let Some(e) = failure {
                return (
                    removed,
                    Some(format!("removing {principal} from neuron {neuron_id}: {e}")),
                );
            }
        }
    }

    if let Err(e) = sync_neurons().await {
        return (removed, Some(e));
    }
    (removed, None)
}
