use crate::guards::{GuardExchangeJob, STAKE_ICP_GUARD_ID};
use crate::state::{mutate_state, read_state};
use crate::types::{ExchangeJob, SwapClient, SwapClientEnum, TokenSwap};
use crate::utils::{
    approve_spender, get_token_balance, get_token_balance_u128, nat_to_u128,
    run_now_then_interval_with_args, this_canister_account, transfer_token, ApproveFailure,
    MEMO_SWAP, RETRY_DELAY,
};
use bity_ic_canister_time::NANOS_PER_MILLISECOND;
use bity_ic_canister_tracing_macros::trace;
use buyback_burn_api::swap_constraint::{min_amount_out, min_buy_amount};
use buyback_burn_api::token_swaps::SwapFundsState;
use candid::Nat;
use icpswap_client::{ICPSwapClient, PoolCallError, PoolMode, TokenSide};
use icrc_ledger_types::icrc1::account::{Account, Subaccount};
use icrc_ledger_types::icrc1::transfer::TransferArg;
use std::time::Duration;
use tracing::{error, info};
use utils::env::Environment;
use utils::rand::generate_random_delay;

// How long a pool may use the approval for a deposit. Calls to the pool time
// out after icpswap_client::POOL_CALL_TIMEOUT_SECONDS, well within this.
pub(crate) const APPROVAL_TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunOutcome {
    /// Another job held the guard.
    Busy,
    /// Nothing was moved because the job turned the swap down: the price is
    /// below its floor, the amount is too small, or the job is gone.
    Skipped,
    /// Nothing was moved because the job could not swap: the pool is closed,
    /// a call failed, the job has no price floor, or funds of an earlier swap
    /// are still to recover.
    Unavailable,
    /// Funds were moved for a swap, whether the swap went through or not.
    Attempted,
}

pub fn start_job() {
    let jobs_with_own_timer = read_state(|s| {
        let jobs: Vec<_> = s
            .data
            .exchange_jobs
            .exchange_jobs
            .values()
            .filter(|j| j.has_own_timer())
            .cloned()
            .collect();
        jobs
    });

    // Step 1: start one independent timer per job with its own timer (GLDT)
    for job in jobs_with_own_timer {
        let job_id = job.id;
        info!(
            "Starting swap job ID: {} for exchange: {:?} with interval: {:?}",
            job_id, job.exchange, job.job_interval
        );
        let timer_id = run_now_then_interval_with_args(job.job_interval, move || run(job_id));
        mutate_state(|s| {
            if let Some(j) = s.data.exchange_jobs.exchange_jobs.get_mut(&job_id) {
                j.timer_id = Some(timer_id);
            }
        });
    }

    // Steps 2 & 3: single timer that tries the other jobs in priority order,
    // falling back to staking ICP if none of them swaps.
    let shared_jobs_interval = read_state(|s| {
        s.data
            .stake_icp_config
            .as_ref()
            .map(|c| Duration::from_millis(c.job_interval_ms))
    });
    let Some(interval) = shared_jobs_interval else {
        info!("No StakeIcpConfig found, skipping constrained swap + stake_icp job.");
        return;
    };
    run_now_then_interval_with_args(interval, || {
        ic_cdk::futures::spawn(run_constrained_jobs_then_stake_icp())
    });
}

async fn run_constrained_jobs_then_stake_icp() {
    let interval = read_state(|s| {
        s.data
            .stake_icp_config
            .as_ref()
            .map(|c| Duration::from_millis(c.job_interval_ms))
    });
    let Some(interval) = interval else { return };

    let delay = match generate_random_delay(interval).await {
        Ok(d) => d,
        Err(e) => {
            error!("Failed to generate random delay: {}", e);
            return;
        }
    };

    ic_cdk_timers::set_timer(delay, || {
        ic_cdk::futures::spawn(run_constrained_jobs_round(true))
    });
}

async fn run_constrained_jobs_round(retry_when_busy: bool) {
    // jobs in ascending ID order (smaller ID = higher priority)
    let mut job_ids: Vec<u128> = read_state(|s| {
        s.data
            .exchange_jobs
            .exchange_jobs
            .values()
            .filter(|j| !j.has_own_timer())
            .map(|j| j.id)
            .collect()
    });
    job_ids.sort();

    let mut outcomes = Vec::with_capacity(job_ids.len());
    for job_id in job_ids {
        match run_swap_job(job_id).await {
            // exclusive: skip lower-priority jobs and stake ICP
            RunOutcome::Attempted => return,
            RunOutcome::Busy => {
                if retry_when_busy {
                    ic_cdk_timers::set_timer(RETRY_DELAY, || {
                        ic_cdk::futures::spawn(run_constrained_jobs_round(false))
                    });
                }
                return;
            }
            outcome => outcomes.push(outcome),
        }
    }

    // Step 3: no job swapped, stake ICP as fallback, but only when every job
    // turned its swap down. While a pool is closed the ICP waits for it.
    if !may_stake_icp(&outcomes) {
        info!("A swap job could not run this round, keeping the ICP instead of staking it.");
        return;
    }
    match GuardExchangeJob::new(STAKE_ICP_GUARD_ID) {
        Ok(_guard) => {
            info!("No constrained swap conditions met, staking ICP.");
            crate::jobs::stake_icp::stake_icp().await;
        }
        Err(e) => info!("Not staking ICP this round: {}", e),
    }
}

/// Whether a round whose jobs did not swap may stake the ICP: only when every
/// job turned its swap down, not when one of them could not use its pool.
fn may_stake_icp(outcomes: &[RunOutcome]) -> bool {
    !outcomes.contains(&RunOutcome::Unavailable)
}

pub fn run(exchange_job_id: u128) {
    ic_cdk::futures::spawn(run_async_with_rand_delay(exchange_job_id));
}

#[trace]
async fn run_async_with_rand_delay(exchange_job_id: u128) {
    let interval = read_state(|s| {
        s.data
            .exchange_jobs
            .exchange_jobs
            .get(&exchange_job_id)
            .map(|j| j.job_interval)
    });

    if let Some(job_interval) = interval {
        match generate_random_delay(job_interval).await {
            Ok(random_delay) => {
                ic_cdk_timers::set_timer(random_delay, move || {
                    ic_cdk::futures::spawn(run_async(exchange_job_id))
                });
            }
            Err(e) => error!(
                "Failed to generate random delay for job {}: {}",
                exchange_job_id, e
            ),
        }
    }
}

#[trace]
async fn run_async(exchange_job_id: u128) {
    if run_swap_job(exchange_job_id).await == RunOutcome::Busy {
        // one more try once the other job is done
        ic_cdk_timers::set_timer(RETRY_DELAY, move || {
            ic_cdk::futures::spawn(async move {
                let _ = run_swap_job(exchange_job_id).await;
            })
        });
    }
}

/// Runs one swap of the job, holding the guard for the whole run.
pub(crate) async fn run_swap_job(job_id: u128) -> RunOutcome {
    let _guard = match GuardExchangeJob::new(job_id) {
        Ok(guard) => guard,
        Err(e) => {
            info!("Swap job {} not run now: {}", job_id, e);
            return RunOutcome::Busy;
        }
    };
    // read the job under the guard: the config may have changed since the timer was set
    let Some(job) = read_state(|s| s.data.exchange_jobs.get_exchange_job(job_id).cloned()) else {
        info!("Swap job {} no longer exists", job_id);
        return RunOutcome::Skipped;
    };
    swap(&job).await
}

/// The pool pulls the deposit from the default account with an ICRC-2 approval
/// (depositFrom). A deposit that fails leaves the input in our own account,
/// where it is either still in the default account or goes back to the job's
/// source subaccount.
async fn swap(job: &ExchangeJob) -> RunOutcome {
    let SwapClientEnum::ICPSwapClient(pool) = &job.exchange;
    let input = pool.input_token().get_prod_token_info();
    let output = pool.output_token().get_prod_token_info();
    let fee = input.fee as u128;
    let source = source_subaccount(job);

    // Without a floor under the price the pool could fill the swap at any price.
    if min_buy_amount(&job.constraints, 1).is_none() {
        error!(
            "Job {} has no price constraint (MinBuyRatio, MinBuyRatioE8s or MaxSellRatio), not swapping.",
            job.id
        );
        return RunOutcome::Unavailable;
    }
    if has_open_swaps(job.id) {
        // settle them first, under the guard this run already holds
        crate::jobs::recover_funds::recover_job(job).await;
        if has_open_swaps(job.id) {
            info!(
                "Job {} has swaps with funds still to recover, not swapping.",
                job.id
            );
            return RunOutcome::Unavailable;
        }
    }
    if let Err(e) = check_pool_open(pool).await {
        info!("Job {}: {}, not swapping.", job.id, e);
        return RunOutcome::Unavailable;
    }

    let available = match get_token_balance_u128(input.ledger_id, source).await {
        Ok(available) => available,
        Err(e) => {
            error!("Job {}: {}", job.id, e);
            return RunOutcome::Unavailable;
        }
    };
    let budget = match nat_to_u128(job.rate_per_interval.apply_to(&Nat::from(available))) {
        Ok(budget) => budget,
        Err(e) => {
            error!("Job {}: {}", job.id, e);
            return RunOutcome::Unavailable;
        }
    };
    let Some((moved, deposit)) = swap_amounts(budget, fee, source.is_some()) else {
        info!(
            "Job {}: {} is too small to swap after the fees, skipping.",
            job.id, budget
        );
        return RunOutcome::Skipped;
    };

    let quote = match pool.quote(deposit).await {
        Ok(quote) => quote,
        Err(e) => {
            error!("Job {}: quote failed: {}", job.id, e);
            return RunOutcome::Unavailable;
        }
    };
    if let Err(reason) = swap_limit(job, deposit, quote, output.fee) {
        info!("Job {}: {}, not swapping.", job.id, reason);
        return RunOutcome::Skipped;
    }

    let swap_id = mutate_state(|s| {
        let now = s.env.now();
        let swap_id = s
            .data
            .token_swaps
            .push_new(job.exchange.get_config(), now)
            .swap_id;
        s.data
            .token_swaps
            .update(swap_id, |r| r.amount_in = Some(moved));
        swap_id
    });
    info!(
        "Job {}: swap {} of {} started, quote {}",
        job.id, swap_id, deposit, quote
    );

    // The pool pulls deposits from the default account.
    if let Some(subaccount) = source {
        let result = transfer_token(
            input.ledger_id,
            Some(subaccount),
            this_canister_account(None),
            moved,
            input.fee,
        )
        .await;
        let funded = result.is_ok();
        update_swap(swap_id, move |r| r.funding_transfer = Some(result));
        if !funded {
            finish(swap_id, false);
            return RunOutcome::Unavailable;
        }
    }

    let pool_account = Account {
        owner: pool.swap_canister_id(),
        subaccount: None,
    };
    let expires_at = ic_cdk::api::time() + APPROVAL_TTL.as_nanos() as u64;
    match approve_spender(
        input.ledger_id,
        pool_account,
        deposit + fee,
        None,
        Some(expires_at),
    )
    .await
    {
        Ok(block) => update_swap(swap_id, |r| r.approve = Some(Ok(block))),
        Err(e) => {
            error!("Swap {}: approval failed: {}", swap_id, e);
            update_swap(swap_id, |r| r.approve = Some(Err(e.to_string())));
            return_to_source(job, swap_id).await;
            finish(swap_id, false);
            return RunOutcome::Attempted;
        }
    }

    let mut deposit_taken_without_reply = false;
    match pool.deposit_from(deposit).await {
        Ok(credited) => {
            info!("Swap {}: pool credited {}", swap_id, credited);
            update_swap(swap_id, |r| r.notified_dex_at = Some(Ok(())));
        }
        Err(deposit_error) => {
            // Take the approval back, unless the pool used it.
            match approve_spender(input.ledger_id, pool_account, 0, Some(deposit + fee), None).await
            {
                Ok(_) => {
                    info!(
                        "Swap {}: deposit failed ({}), approval revoked",
                        swap_id, deposit_error
                    );
                    update_swap(swap_id, |r| {
                        r.notified_dex_at = Some(Err(deposit_error.to_string()))
                    });
                    return_to_source(job, swap_id).await;
                    finish(swap_id, false);
                    return RunOutcome::Attempted;
                }
                Err(ApproveFailure::AllowanceChanged(current)) => {
                    info!(
                        "Swap {}: the pool used the approval ({}, allowance now {})",
                        swap_id, deposit_error, current
                    );
                    deposit_taken_without_reply = true;
                    update_swap(swap_id, |r| r.notified_dex_at = Some(Ok(())));
                }
                Err(revoke_error) => {
                    // The recovery job settles it from the allowance and the pool's balances.
                    let msg = format!("deposit: {deposit_error}; revoke: {revoke_error}");
                    error!("Swap {}: deposit outcome unknown: {}", swap_id, msg);
                    update_swap(swap_id, |r| r.recovered_at = Some(Err(msg)));
                    return RunOutcome::Attempted;
                }
            }
        }
    }

    let swapped = swap_credited(job, pool, swap_id, deposit_taken_without_reply).await;
    let withdrawn = withdraw_credited(job, pool).await;
    let output_withdrawn = matches!(&withdrawn, Ok(w) if w.output > 0);
    // a swap whose reply was lost went through if the pool held output for us
    let success = swapped.unwrap_or(output_withdrawn);
    update_swap(swap_id, |r| match withdrawn {
        Ok(w) => {
            r.withdrawn_from_dex_at = Some(Ok(ic_cdk::api::time() as u128));
            if source.is_some() && !success {
                r.returned_to_source = Some(Ok(w.input));
            }
        }
        Err(e) => r.withdrawn_from_dex_at = Some(Err(e)),
    });
    if output_withdrawn {
        if let Err(e) = transfer_to_destination(job).await {
            error!("Failed to transfer to destination: {}", e);
        }
    }
    finish(swap_id, success);
    RunOutcome::Attempted
}

/// Swaps what the pool credited. Some(true) when the swap went through,
/// Some(false) when it did not, None when the reply was lost.
async fn swap_credited(
    job: &ExchangeJob,
    pool: &ICPSwapClient,
    swap_id: u128,
    deposit_taken_without_reply: bool,
) -> Option<bool> {
    let input_fee = pool.input_token().get_prod_token_info().fee as u128;
    let output_fee = pool.output_token().get_prod_token_info().fee;
    let amount_in = match pool.get_unused_balance().await {
        Ok(balance) => balance.input,
        Err(e) => {
            update_swap(swap_id, |r| {
                r.amount_swapped = Some(Err(format!("getUserUnusedBalance: {e}")))
            });
            return Some(false);
        }
    };
    if amount_in <= input_fee {
        if deposit_taken_without_reply {
            error!(
                "Swap {}: the pool used the approval and credited {} only",
                swap_id, amount_in
            );
        }
        update_swap(swap_id, |r| {
            r.amount_swapped = Some(Ok(Err(format!(
                "{amount_in} credited by the pool, nothing to swap"
            ))))
        });
        return Some(false);
    }
    let quote = match pool.quote(amount_in).await {
        Ok(quote) => quote,
        Err(e) => {
            update_swap(swap_id, |r| {
                r.amount_swapped = Some(Err(format!("quote: {e}")))
            });
            return Some(false);
        }
    };
    let min_out = match swap_limit(job, amount_in, quote, output_fee) {
        Ok(min_out) => min_out,
        Err(reason) => {
            update_swap(swap_id, |r| r.amount_swapped = Some(Ok(Err(reason))));
            return Some(false);
        }
    };
    match pool.swap_credited(amount_in, min_out).await {
        Ok(amount_out) => {
            update_swap(swap_id, |r| r.amount_swapped = Some(Ok(Ok(amount_out))));
            Some(true)
        }
        Err(PoolCallError::Pool(e)) => {
            update_swap(swap_id, |r| r.amount_swapped = Some(Ok(Err(e))));
            Some(false)
        }
        Err(e) => {
            let clean = e.is_clean();
            update_swap(swap_id, |r| r.amount_swapped = Some(Err(e.to_string())));
            if clean {
                Some(false)
            } else {
                None
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Withdrawn {
    pub input: u128,
    pub output: u128,
}

/// Withdraws what the pool holds for this canister: the output to the default
/// account, an unused input straight to the job's source subaccount.
pub(crate) async fn withdraw_credited(
    job: &ExchangeJob,
    pool: &ICPSwapClient,
) -> Result<Withdrawn, String> {
    let input_fee = pool.input_token().get_prod_token_info().fee as u128;
    let output_fee = pool.output_token().get_prod_token_info().fee as u128;
    let balance = pool
        .get_unused_balance()
        .await
        .map_err(|e| format!("getUserUnusedBalance: {e}"))?;
    let mut withdrawn = Withdrawn::default();
    let mut errors = Vec::new();
    if balance.output > output_fee {
        match pool
            .withdraw_credited(TokenSide::Output, balance.output, None)
            .await
        {
            Ok(amount) => withdrawn.output = amount,
            Err(e) => errors.push(format!("withdraw output: {e}")),
        }
    }
    if balance.input > input_fee {
        match pool
            .withdraw_credited(TokenSide::Input, balance.input, source_subaccount(job))
            .await
        {
            Ok(amount) => withdrawn.input = amount,
            Err(e) => errors.push(format!("withdraw input: {e}")),
        }
    }
    if errors.is_empty() {
        Ok(withdrawn)
    } else {
        Err(errors.join("; "))
    }
}

/// Puts the input of a swap that was not deposited back into the job's source
/// subaccount. Nothing to do for jobs that sell from the default account.
pub(crate) async fn return_to_source(job: &ExchangeJob, swap_id: u128) {
    let Some(subaccount) = source_subaccount(job) else {
        return;
    };
    let SwapClientEnum::ICPSwapClient(pool) = &job.exchange;
    let input = pool.input_token().get_prod_token_info();
    let Some(amount_in) = read_state(|s| s.data.token_swaps.get(swap_id).and_then(|r| r.amount_in))
    else {
        return;
    };
    // the approval, its revocation and this transfer cost a fee each
    let amount = amount_in.saturating_sub(3 * input.fee as u128);
    let result = if amount == 0 {
        Ok(0)
    } else {
        transfer_token(
            input.ledger_id,
            None,
            this_canister_account(Some(subaccount)),
            amount,
            input.fee,
        )
        .await
        .map(|_| amount)
    };
    if let Err(e) = &result {
        error!(
            "Swap {}: returning {} to the source subaccount failed: {}",
            swap_id, amount, e
        );
    }
    update_swap(swap_id, move |r| r.returned_to_source = Some(result));
}

async fn check_pool_open(pool: &ICPSwapClient) -> Result<(), String> {
    let pool_id = pool.swap_canister_id();
    match pool.get_mode().await {
        Ok(PoolMode::Normal) => {}
        Ok(mode) => return Err(format!("pool {pool_id} is in {mode:?} mode")),
        Err(e) => return Err(format!("getMode on {pool_id}: {e}")),
    }
    let state = pool
        .get_availability_state()
        .await
        .map_err(|e| format!("getAvailabilityState on {pool_id}: {e}"))?;
    if state.available || state.white_list.contains(&pool.this_canister_id()) {
        Ok(())
    } else {
        Err(format!("pool {pool_id} is not available"))
    }
}

/// The source subaccount of a job, None for the default account.
pub(crate) fn source_subaccount(job: &ExchangeJob) -> Option<Subaccount> {
    job.source_subaccount.filter(|s| *s != [0; 32])
}

/// Swaps of the job whose funds are in the pool, in the default account or in
/// an approval with unknown outcome. A new swap would mix its funds with them.
fn has_open_swaps(job_id: u128) -> bool {
    read_state(|s| {
        s.data.token_swaps.iter().any(|swap| {
            swap.swap_client_id == job_id
                && matches!(
                    swap.funds_state(),
                    SwapFundsState::InPool
                        | SwapFundsState::InDefaultAccount
                        | SwapFundsState::DepositUnknown
                )
        })
    })
}

/// Amount set aside in the default account for a swap, and the amount
/// deposited, out of `budget` taken from the source account. Moving the input
/// out of a source subaccount, the approval and the pool's transfer_from cost
/// a fee each.
fn swap_amounts(budget: u128, fee: u128, funded: bool) -> Option<(u128, u128)> {
    let moved = if funded {
        budget.checked_sub(fee)?
    } else {
        budget
    };
    let deposit = moved.checked_sub(2 * fee)?;
    (deposit > fee).then_some((moved, deposit))
}

/// amountOutMinimum for swapping `amount_in` at `quote`, or why not to swap.
fn swap_limit(
    job: &ExchangeJob,
    amount_in: u128,
    quote: u128,
    output_fee: u64,
) -> Result<u128, String> {
    if let Some(constraint) = job
        .constraints
        .iter()
        .find(|c| !c.check_quote(amount_in, quote))
    {
        return Err(format!(
            "quote {quote} for {amount_in} does not meet {constraint:?}"
        ));
    }
    let min_required = job.min_amount.e8s() as u128 + output_fee as u128;
    if quote < min_required {
        return Err(format!("quote {quote} is below the minimum {min_required}"));
    }
    if let Some(max_amount) = job.max_amount {
        if quote > max_amount.e8s() as u128 {
            return Err(format!(
                "quote {quote} is above the maximum {}",
                max_amount.e8s()
            ));
        }
    }
    min_amount_out(
        &job.constraints,
        job.max_slippage_bps(),
        job.min_amount.e8s() as u128,
        amount_in,
        quote,
    )
    .ok_or_else(|| "no price constraint".to_string())
}

fn update_swap<F: FnOnce(&mut TokenSwap)>(swap_id: u128, f: F) {
    mutate_state(|s| {
        s.data.token_swaps.update(swap_id, f);
    });
}

fn finish(swap_id: u128, success: bool) {
    mutate_state(|s| {
        s.data
            .token_swaps
            .update(swap_id, |r| r.success = Some(success));
        s.data.token_swaps.archive_if_settled(swap_id);
    });
}

pub(crate) async fn transfer_to_destination(exchange_job: &ExchangeJob) -> Result<Nat, String> {
    let Some(destination_account) = exchange_job.destination_account else {
        return Ok(Nat::from(0_u64));
    };

    let output_token_info = exchange_job
        .exchange
        .get_config()
        .output_token
        .get_prod_token_info();
    let available_amount = get_token_balance(output_token_info.ledger_id, None)
        .await
        .map_err(|e| format!("Error calculating available amount: {}", e))?;

    // Ensure balance covers the fee
    if available_amount <= output_token_info.fee {
        let err_string = format!(
            "Balance ({}) is too low to cover fee ({}) for destination transfer.",
            available_amount, output_token_info.fee
        );
        info!("{}", err_string);
        return Err(err_string);
    }

    let amount_to_send = available_amount.clone() - output_token_info.fee.clone();

    let now = read_state(|state| state.env.now());
    let transfer_result = match icrc_ledger_canister_c2c_client::icrc1_transfer(
        output_token_info.ledger_id,
        &(TransferArg {
            from_subaccount: Default::default(),
            to: destination_account,
            fee: Some(output_token_info.fee.into()),
            created_at_time: Some(now * NANOS_PER_MILLISECOND),
            memo: Some(MEMO_SWAP.to_vec().into()),
            amount: amount_to_send,
        }),
    )
    .await
    {
        Ok(Ok(index)) => Ok(index),
        Ok(Err(error)) => {
            error!("Ledger error transferring to destination: {:?}", error);
            Err(format!("{:?}", error))
        }
        Err(error) => {
            error!(
                "Canister call error transferring to destination: {:?}",
                error
            );
            Err(format!("{:?}", error))
        }
    }?;

    if let Some(action) = &exchange_job.post_transfer_action {
        if let Err(e) = action.execute_post_transfer_action().await {
            error!("Post-transfer action failed: {}", e);
        }
    }

    Ok(transfer_result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use buyback_burn_api::swap_constraint::SwapConstraint;
    use candid::Principal;
    use ic_ledger_types::Tokens;
    use types::TokenSymbol;
    use utils::numeric::Rate;

    fn job(constraints: Vec<SwapConstraint>) -> ExchangeJob {
        let mut subaccount = [0; 32];
        subaccount[31] = 1;
        ExchangeJob {
            id: 1,
            exchange: SwapClientEnum::ICPSwapClient(ICPSwapClient::new(
                1,
                Principal::anonymous(),
                Principal::anonymous(),
                TokenSymbol::ICP,
                TokenSymbol::GLDT,
                true,
            )),
            rate_per_interval: Rate::from_scaled(3_571_428),
            timer_id: None,
            job_interval: Duration::from_secs(21_600),
            source_subaccount: Some(subaccount),
            min_amount: Tokens::from_e8s(10_000_000),
            max_amount: None,
            destination_account: None,
            constraints,
            post_transfer_action: None,
            max_slippage_bps: None,
            own_timer: Some(true),
        }
    }

    #[test]
    fn swap_amounts_leave_room_for_the_fees() {
        // from the default account: approval and transfer_from
        assert_eq!(
            swap_amounts(100_000_000, 10_000, false),
            Some((100_000_000, 99_980_000))
        );
        // from a subaccount: one more transfer
        assert_eq!(
            swap_amounts(100_000_000, 10_000, true),
            Some((99_990_000, 99_970_000))
        );
        assert_eq!(swap_amounts(30_000, 10_000, false), None);
        assert_eq!(swap_amounts(40_000, 10_000, true), None);
        assert_eq!(swap_amounts(50_000, 10_000, true), Some((40_000, 20_000)));
    }

    #[test]
    fn swap_limit_uses_the_price_floor() {
        // 1.8 GLDT per ICP, 1% slippage: quote 1.9 per ICP
        let job = job(vec![SwapConstraint::MinBuyRatioE8s(180_000_000)]);
        assert_eq!(
            swap_limit(&job, 1_000_000_000, 1_900_000_000, 10_000_000),
            Ok(1_881_000_000)
        );
        // below the floor
        assert!(swap_limit(&job, 1_000_000_000, 1_799_999_999, 10_000_000).is_err());
        // below the job's minimum plus the output fee
        assert!(swap_limit(&job, 10_000, 19_000_000, 10_000_000).is_err());
    }

    #[test]
    fn swap_limit_refuses_a_job_without_a_floor() {
        assert!(swap_limit(&job(vec![]), 1_000_000_000, 1_900_000_000, 10_000_000).is_err());
        assert!(swap_limit(
            &job(vec![SwapConstraint::MaxBuyRatio(3)]),
            1_000_000_000,
            1_900_000_000,
            10_000_000
        )
        .is_err());
    }

    #[test]
    fn icp_is_staked_only_when_every_job_turned_its_swap_down() {
        use RunOutcome::{Skipped, Unavailable};
        assert!(may_stake_icp(&[]));
        assert!(may_stake_icp(&[Skipped]));
        assert!(may_stake_icp(&[Skipped, Skipped]));
        // a closed pool keeps the ICP, whatever the other jobs did
        assert!(!may_stake_icp(&[Unavailable]));
        assert!(!may_stake_icp(&[Unavailable, Skipped]));
        assert!(!may_stake_icp(&[Skipped, Unavailable]));
    }

    #[test]
    fn the_default_account_is_no_source_subaccount() {
        let mut job = job(vec![]);
        assert!(source_subaccount(&job).is_some());
        job.source_subaccount = Some([0; 32]);
        assert_eq!(source_subaccount(&job), None);
        job.source_subaccount = None;
        assert_eq!(source_subaccount(&job), None);
    }
}
