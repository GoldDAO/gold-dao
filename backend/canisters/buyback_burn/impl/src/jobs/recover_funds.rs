//! Gets the funds of failed swaps back from the pools.
//!
//! Swaps made before the switch to approve and depositFrom transferred the
//! input into the pool's subaccount for this canister; when the pool did not
//! credit the deposit, the input stayed there. withdrawMistransferBalance
//! returns it to the default account, from where the share of a job that sells
//! from a subaccount goes back to that subaccount. The job also withdraws what
//! a pool credited and nobody withdrew, settles approvals whose use by the
//! pool is unknown and returns inputs waiting in the default account. A pool
//! that refuses (e.g. in WithdrawOnly mode) is tried again at the next round.

use crate::guards::{GuardExchangeJob, RECOVERY_GUARD_ID};
use crate::jobs::swap_tokens::{
    return_to_source, source_subaccount, transfer_to_destination, withdraw_credited, APPROVAL_TTL,
};
use crate::state::{mutate_state, read_state};
use crate::types::{ExchangeJob, InFlightWithdrawal, PoolRecovery, SwapClientEnum, TokenSwap};
use crate::utils::{
    approve_spender, get_account_balance, get_allowance, get_token_balance_u128, nat_to_u128,
    this_canister_account, transfer_token, ApproveFailure, RETRY_DELAY,
};
use buyback_burn_api::token_swaps::SwapFundsState;
use icpswap_client::{ICPSwapClient, TokenSide};
use icrc_ledger_types::icrc1::account::Account;
use std::time::Duration;
use tracing::{error, info};
use utils::env::Environment;

const RECOVERY_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const FIRST_RUN_DELAY: Duration = Duration::from_secs(60);
const MAX_RETRIES_WHEN_BUSY: u8 = 3;
// Time after the approval expired before a deposit with an unknown outcome
// counts as not taken: a depositFrom still running has finished by then.
const DEPOSIT_SETTLE_TIME: Duration = Duration::from_secs(60 * 60);

pub fn start_job() {
    ic_cdk_timers::set_timer(FIRST_RUN_DELAY, || run(None));
    ic_cdk_timers::set_timer_interval(RECOVERY_INTERVAL, || run(None));
}

/// Runs a recovery round for the given jobs, all jobs when None.
pub fn run(exchange_job_ids: Option<Vec<u128>>) {
    ic_cdk::futures::spawn(run_async(exchange_job_ids, MAX_RETRIES_WHEN_BUSY));
}

/// A round that finds another job running tries again after RETRY_DELAY, at most
/// `retries_left` times, so a swap that runs at the same time does not push the
/// round back by a whole interval.
async fn run_async(exchange_job_ids: Option<Vec<u128>>, retries_left: u8) {
    let _guard = match GuardExchangeJob::new(RECOVERY_GUARD_ID) {
        Ok(guard) => guard,
        Err(e) if retries_left > 0 => {
            info!(
                "Recovery not run now ({}), trying again in {:?}",
                e, RETRY_DELAY
            );
            ic_cdk_timers::set_timer(RETRY_DELAY, move || {
                ic_cdk::futures::spawn(run_async(exchange_job_ids, retries_left - 1))
            });
            return;
        }
        Err(e) => {
            info!("Recovery not run now: {}", e);
            return;
        }
    };
    let mut jobs: Vec<ExchangeJob> = read_state(|s| {
        s.data
            .exchange_jobs
            .exchange_jobs
            .values()
            .filter(|j| {
                exchange_job_ids
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&j.id))
            })
            .cloned()
            .collect()
    });
    jobs.sort_by_key(|j| j.id);
    for job in jobs {
        recover_job(&job).await;
    }
}

/// One recovery round for one job. The caller holds the guard.
pub(crate) async fn recover_job(job: &ExchangeJob) {
    let SwapClientEnum::ICPSwapClient(pool) = &job.exchange;
    let now = read_state(|s| s.env.now());
    update_recovery(job.id, |r| {
        r.attempts += 1;
        r.last_attempt_at = Some(now);
    });
    let mut errors = Vec::new();

    if let Err(e) = recover_pool_subaccount(job, pool).await {
        errors.push(e);
    }
    if let Err(e) = revoke_unused_approvals(job, pool).await {
        errors.push(e);
    }
    if let Err(e) = recover_unused_balance(job, pool).await {
        errors.push(e);
    }
    for swap_id in ids_in_state(job.id, SwapFundsState::InDefaultAccount) {
        return_to_source(job, swap_id).await;
    }
    if let Err(e) = return_recovered_input(job, pool).await {
        errors.push(e);
    }
    if let Err(e) = forward_output(job, pool).await {
        errors.push(e);
    }

    mutate_state(|s| {
        let ids: Vec<u128> = s
            .data
            .token_swaps
            .iter()
            .filter(|swap| swap.swap_client_id == job.id)
            .map(|swap| swap.swap_id)
            .collect();
        for swap_id in ids {
            s.data.token_swaps.archive_if_settled(swap_id);
        }
    });
    if !errors.is_empty() {
        error!("Recovery for job {}: {}", job.id, errors.join("; "));
    }
    update_recovery(job.id, |r| r.set_last_error(&errors));
}

/// Gets back what sits in the pool's subaccount for this canister.
async fn recover_pool_subaccount(job: &ExchangeJob, pool: &ICPSwapClient) -> Result<(), String> {
    let input = pool.input_token().get_prod_token_info();
    let fee = input.fee as u128;
    let pool_id = pool.swap_canister_id();
    let balance = get_account_balance(input.ledger_id, pool.deposit_account_internal()).await?;
    let now = read_state(|s| s.env.now());
    let in_flight = update_recovery(job.id, |r| {
        r.pool_subaccount_balance = Some(balance);
        r.settle_withdrawal_in_flight(balance, fee, now)
    });
    match in_flight {
        InFlightWithdrawal::Landed { credited } => credit_recovered(job, credited),
        InFlightWithdrawal::Pending => {
            return Err(format!(
                "an earlier withdrawMistransferBalance on {pool_id} got no reply and may still run"
            ));
        }
        InFlightWithdrawal::None | InFlightWithdrawal::Failed => {}
    }

    if balance > fee {
        let token = pool
            .get_pool_token(TokenSide::Input)
            .await
            .map_err(|e| format!("metadata of {pool_id}: {e}"))?;
        match pool.withdraw_mistransfer_balance(token).await {
            Ok(amount) => {
                info!(
                    "Job {}: got {} back from the subaccount of pool {}",
                    job.id, amount, pool_id
                );
                credit_recovered(job, amount);
                update_recovery(job.id, |r| r.pool_subaccount_balance = Some(0));
            }
            Err(e) => {
                if !e.is_clean() {
                    update_recovery(job.id, |r| r.start_withdrawal_in_flight(balance, now));
                }
                let msg = format!("withdrawMistransferBalance on {pool_id}: {e}");
                let stranded = ids_in_state(job.id, SwapFundsState::InPoolSubaccount);
                mutate_state(|s| {
                    for swap_id in stranded {
                        s.data
                            .token_swaps
                            .update(swap_id, |r| r.recovered_at = Some(Err(msg.clone())));
                    }
                });
                return Err(msg);
            }
        }
    }

    // nothing (left) in the pool's subaccount: the swaps that sent their input there are settled
    let stranded = ids_in_state(job.id, SwapFundsState::InPoolSubaccount);
    if !stranded.is_empty() {
        info!(
            "Job {}: {} swaps settled from the pool's subaccount",
            job.id,
            stranded.len()
        );
    }
    mark_recovered(&stranded, now);
    Ok(())
}

/// Revokes approvals of swaps whose deposit outcome is unknown, while the pool
/// has not used them. The swap then counts as not deposited.
async fn revoke_unused_approvals(job: &ExchangeJob, pool: &ICPSwapClient) -> Result<(), String> {
    let unknown = ids_in_state(job.id, SwapFundsState::DepositUnknown);
    if unknown.is_empty() {
        return Ok(());
    }
    let input = pool.input_token().get_prod_token_info();
    let spender = Account {
        owner: pool.swap_canister_id(),
        subaccount: None,
    };
    let allowance = get_allowance(input.ledger_id, spender).await?;
    let current = nat_to_u128(allowance.allowance)?;
    let now_nanos = ic_cdk::api::time();
    let live = current > 0 && allowance.expires_at.is_none_or(|t| t > now_nanos);
    if !live {
        // used or expired: the pool's balance tells which
        return Ok(());
    }
    match approve_spender(input.ledger_id, spender, 0, Some(current), None).await {
        Ok(_) => {
            mutate_state(|s| {
                for swap_id in unknown {
                    s.data.token_swaps.update(swap_id, |r| {
                        r.notified_dex_at = Some(Err(
                            "not deposited, approval revoked by the recovery job".to_string(),
                        ))
                    });
                }
            });
            Ok(())
        }
        Err(ApproveFailure::AllowanceChanged(_)) => {
            Err("allowance changed while revoking it, checking again next round".to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Withdraws what the pool credited and nobody withdrew: the input straight to
/// the job's source subaccount, the output to the default account.
async fn recover_unused_balance(job: &ExchangeJob, pool: &ICPSwapClient) -> Result<(), String> {
    let pool_id = pool.swap_canister_id();
    let input_fee = pool.input_token().get_prod_token_info().fee as u128;
    let output_fee = pool.output_token().get_prod_token_info().fee as u128;
    let balance = pool
        .get_unused_balance()
        .await
        .map_err(|e| format!("getUserUnusedBalance on {pool_id}: {e}"))?;
    let in_pool = balance.input > input_fee || balance.output > output_fee;
    let withdrawn = if in_pool {
        withdraw_credited(job, pool)
            .await
            .map_err(|e| format!("{pool_id}: {e}"))?
    } else {
        Default::default()
    };
    if in_pool {
        info!(
            "Job {}: withdrew {} input and {} output from pool {}",
            job.id, withdrawn.input, withdrawn.output, pool_id
        );
    }
    let now = read_state(|s| s.env.now());
    update_recovery(job.id, |r| {
        r.unused_input_withdrawn += withdrawn.input;
        r.unused_output_withdrawn += withdrawn.output;
        if in_pool {
            r.last_recovered_at = Some(now);
        }
    });

    // Whatever the pool held for these swaps is back.
    mark_recovered(&ids_in_state(job.id, SwapFundsState::InPool), now);
    // An approval that was used or expired: if the pool credited it, it was
    // withdrawn above, otherwise it counts as not deposited once any deposit
    // still running has finished.
    let unknown = ids_in_state(job.id, SwapFundsState::DepositUnknown);
    if withdrawn.input > 0 {
        mark_recovered(&unknown, now);
    } else {
        let settle_ms = (APPROVAL_TTL + DEPOSIT_SETTLE_TIME).as_millis() as u64;
        mutate_state(|s| {
            for swap_id in unknown {
                let settled = s
                    .data
                    .token_swaps
                    .get(swap_id)
                    .is_some_and(|swap| now >= swap.started.saturating_add(settle_ms));
                if settled {
                    s.data.token_swaps.update(swap_id, |r| {
                        r.notified_dex_at = Some(Err(
                            "not deposited, the approval expired or the pool credited nothing"
                                .to_string(),
                        ))
                    });
                }
            }
        });
    }
    Ok(())
}

/// Moves what came back from the pool's subaccount to the job's source
/// subaccount, once it is in the default account.
async fn return_recovered_input(job: &ExchangeJob, pool: &ICPSwapClient) -> Result<(), String> {
    let input = pool.input_token().get_prod_token_info();
    let fee = input.fee as u128;
    let pending = read_state(|s| {
        s.data
            .pool_recoveries
            .get(&job.id)
            .map_or(0, |r| r.to_return_to_source)
    });
    let subaccount = match source_subaccount(job) {
        Some(subaccount) if pending > fee => subaccount,
        // dust, or the job sells from the default account now: it stays there
        _ => {
            if pending > 0 {
                update_recovery(job.id, |r| r.to_return_to_source = 0);
            }
            return Ok(());
        }
    };
    let in_default_account = get_token_balance_u128(input.ledger_id, None).await?;
    if in_default_account < pending {
        return Err(format!(
            "{pending} to return to the source subaccount, {in_default_account} in the default account"
        ));
    }
    let amount = pending - fee;
    transfer_token(
        input.ledger_id,
        None,
        this_canister_account(Some(subaccount)),
        amount,
        input.fee,
    )
    .await?;
    update_recovery(job.id, |r| {
        r.to_return_to_source = r.to_return_to_source.saturating_sub(pending);
        r.returned_to_source += amount;
    });
    Ok(())
}

/// Sends output that reached the default account after the swap (e.g. a
/// withdrawal the pool processed later) to the job's destination.
async fn forward_output(job: &ExchangeJob, pool: &ICPSwapClient) -> Result<(), String> {
    if job.destination_account.is_none() {
        return Ok(());
    }
    let output = pool.output_token().get_prod_token_info();
    let balance = get_token_balance_u128(output.ledger_id, None).await?;
    if balance <= output.fee as u128 {
        return Ok(());
    }
    transfer_to_destination(job).await.map(|_| ())
}

fn credit_recovered(job: &ExchangeJob, amount: u128) {
    let now = read_state(|s| s.env.now());
    let to_source = source_subaccount(job).is_some();
    update_recovery(job.id, |r| {
        r.recovered_from_pool_subaccount += amount;
        if to_source {
            r.to_return_to_source += amount;
        }
        r.last_recovered_at = Some(now);
    });
}

fn ids_in_state(job_id: u128, state: SwapFundsState) -> Vec<u128> {
    read_state(|s| s.data.token_swaps.ids_in_state(job_id, state))
}

fn mark_recovered(swap_ids: &[u128], now: u64) {
    mutate_state(|s| {
        for swap_id in swap_ids {
            s.data
                .token_swaps
                .update(*swap_id, |r: &mut TokenSwap| r.recovered_at = Some(Ok(now)));
        }
    });
}

fn update_recovery<R, F: FnOnce(&mut PoolRecovery) -> R>(job_id: u128, f: F) -> R {
    mutate_state(|s| f(s.data.pool_recoveries.entry(job_id).or_default()))
}
