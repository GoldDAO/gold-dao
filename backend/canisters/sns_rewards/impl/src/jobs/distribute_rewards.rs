/*!
# SNS reward distribution

- fn distribute_rewards
Distributes reward tokens based on a neuron's accumulated maturity
on a WEEKLY basis.

- Sub accounts
reward pool - [0u8;32] -> holds ICP, OGY, GOLDAO pre distribution
payment round pool - [0u8;30,u16] -> all 0's except from the last 2. represents a reward pool for a specific distribution round
neuron / user reward - [u8;32] -> based on the NeuronId ( since both are a [u8;32] )

- PaymentRounds & Payments
a token gets a new PaymentRound only when it has no active round. Payments are done in
batches and upon each individual transfer response its status is updated; a completed
payment adds its maturity delta to the neuron's rewarded maturity at that moment.
Failed payments are tried again up to MAX_RETRIES times. Then every active round moves
to the history, paid in full or not, and what is left in its sub account goes back to
the reward pool, so the neurons it could not pay get their share in a later round.

*/

use crate::{
    jobs::ClearOnDrop,
    model::payment_processor::RoundFunds,
    state::{mutate_state, read_state, RuntimeState},
    utils::transfer_token,
};
use bity_ic_canister_time::{start_job_weekly_at, timestamp_millis};
use candid::{Nat, Principal};
use futures::{
    future::{err, join_all},
    Future,
};
use icrc_ledger_types::icrc1::account::Account;
use sns_governance_canister::types::NeuronId;
use sns_rewards_api_canister::{
    payment_round::{MaturityDelta, Payment, PaymentRound, PaymentRoundStatus, PaymentStatus},
    subaccounts::REWARD_POOL_SUB_ACCOUNT,
};
use std::time::Duration;
use tracing::{debug, error, info};
use types::{TimestampMillis, TokenInfo, TokenSymbol};

pub const MAX_RETRIES: u8 = 3;

pub fn start_job() {
    start_job_weekly_at(time::Weekday::Wednesday, 14, run, &|| timestamp_millis());
}

pub fn run() {
    ic_cdk::futures::spawn(run_async());
}

async fn run_async() {
    run_distribution(timestamp_millis());
}

pub fn run_distribution(initial_run_time: TimestampMillis) {
    if read_state(|s| s.get_is_synchronizing_neurons()) {
        schedule_retry(initial_run_time, Duration::from_secs(60 * 5));
        return;
    }

    if read_state(|s| s.data.reward_distribution_in_progress.unwrap_or(false)) {
        info!("Rewards distribution already in progress. Skipping.");
        return;
    }

    if read_state(|s| s.data.gldt_distribution_in_progress.unwrap_or(false)) {
        info!("GLDT reward distribution is in progress. Retrying in 5 minutes.");
        schedule_retry(initial_run_time, Duration::from_secs(60 * 5));
        return;
    }

    mutate_state(|s| {
        s.data.reward_distribution_in_progress = Some(true);
    });
    let lock = ClearOnDrop(|s| s.data.reward_distribution_in_progress = Some(false));

    ic_cdk::futures::spawn(async move {
        let _lock = lock;
        distribute_rewards().await;
    });
}

fn schedule_retry(initial_run_time: TimestampMillis, delay: Duration) {
    ic_cdk_timers::set_timer(delay, move || run_distribution(initial_run_time));
}

pub async fn distribute_rewards() {
    info!("REWARD_DISTRIBUTION - START");

    return_funds_of_closed_rounds().await;
    create_new_payment_rounds().await;
    pay_active_rounds().await;

    info!("REWARD_DISTRIBUTION - FINISH");
}

/// Pays the active rounds, then closes them and sends what they could not pay back
/// to the reward pool.
pub async fn pay_active_rounds() {
    pay_and_close_rounds(process_payment_round).await;
    return_funds_of_closed_rounds().await;
}

/// Runs `process` on every active round, and again, at most MAX_RETRIES more times,
/// while a round has payments that are not completed. Then closes every active round.
async fn pay_and_close_rounds<F, Fut>(mut process: F)
where
    F: FnMut(PaymentRound, u8) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut attempt = 0;
    loop {
        let active_rounds = read_state(|state| state.data.payment_processor.get_active_rounds());
        if active_rounds.is_empty() {
            return;
        }

        for payment_round in active_rounds {
            process(payment_round, attempt).await;
        }

        let processed_payment_rounds =
            read_state(|state| state.data.payment_processor.get_active_rounds());
        if attempt >= MAX_RETRIES || !should_retry_distribution(&processed_payment_rounds) {
            let closed_rounds =
                mutate_state(|state| state.data.payment_processor.close_active_rounds());
            for payment_round in &closed_rounds {
                log_payment_round_metrics(payment_round);
            }
            return;
        }
        attempt += 1;
    }
}

/// Sends what closed rounds left in their sub accounts back to the reward pool. A
/// return that fails is tried again at the start of the next distribution.
pub async fn return_funds_of_closed_rounds() {
    let to_return = read_state(|state| state.data.payment_processor.funds_to_return.clone());

    for funds in to_return {
        if read_state(|state| state.data.payment_processor.pays_from(&funds)) {
            continue;
        }
        let Some(fee) = read_state(|state| state.data.tokens.get(&funds.token).map(|t| t.fee))
        else {
            error!(
                "ROUND ID : {} & TOKEN :{:?} - no token info, funds stay in the round sub account",
                funds.round_id, funds.token
            );
            continue;
        };

        match return_round_funds(&funds, fee).await {
            Ok(()) => mutate_state(|state| state.data.payment_processor.funds_returned(&funds)),
            Err(e) => error!(
                "ROUND ID : {} & TOKEN :{:?} - funds not returned to the reward pool yet : {}",
                funds.round_id, funds.token, e
            ),
        }
    }
}

async fn return_round_funds(funds: &RoundFunds, fee: u64) -> Result<(), String> {
    let round_sub_account = PaymentRound::sub_account_of_round(funds.round_id);
    let balance = icrc_ledger_canister_c2c_client::icrc1_balance_of(
        funds.ledger_id,
        &(Account {
            owner: ic_cdk::api::canister_self(),
            subaccount: Some(round_sub_account),
        }),
    )
    .await
    .map_err(|e| format!("balance of the round sub account : {e}"))?;

    if balance <= fee {
        return Ok(());
    }

    let reward_pool = Account {
        owner: ic_cdk::api::canister_self(),
        subaccount: Some(REWARD_POOL_SUB_ACCOUNT),
    };
    transfer_token(
        round_sub_account,
        reward_pool,
        funds.ledger_id,
        balance - Nat::from(fee),
    )
    .await
}

/// The tokens that get a new weekly round: all but GLDT, which has a monthly round of
/// its own, and all but the tokens whose last round is still active.
fn tokens_for_new_rounds(state: &RuntimeState) -> Vec<(TokenSymbol, TokenInfo)> {
    state
        .data
        .tokens
        .iter()
        .filter(|(token, _)| **token != TokenSymbol::GLDT)
        .filter(|(token, _)| {
            let active = state.data.payment_processor.has_active_round(token);
            if active {
                info!(
                    "TOKEN :{:?} - its last round is still active, no new round",
                    token
                );
            }
            !active
        })
        .map(|(token, token_info)| (*token, *token_info))
        .collect()
}

pub async fn create_new_payment_rounds() {
    let reward_tokens = read_state(tokens_for_new_rounds);

    for (token, token_info) in reward_tokens.into_iter() {
        let new_round_key = read_state(|state| state.data.payment_processor.next_key());

        let reward_pool_balance = fetch_reward_pool_balance(token_info.ledger_id).await;

        if reward_pool_balance == 0u64 {
            info!(
                "ROUND ID : {} & TOKEN :{:?} - has no rewards for distribution",
                new_round_key, token
            );
            continue;
        }

        let neuron_data = read_state(|state| state.data.neuron_system.neuron_maturity.clone());

        let new_round = PaymentRound::new(
            new_round_key,
            reward_pool_balance,
            token_info,
            token,
            neuron_data,
        );
        match new_round {
            Ok(valid_round) => match transfer_funds_to_payment_round_account(&valid_round).await {
                Ok(()) => {
                    mutate_state(|state| {
                        state
                            .data
                            .payment_processor
                            .add_active_payment_round(valid_round);
                    });
                }
                Err(e) => {
                    info!(
                        "ERROR - transferring funds to payment round sub account : {}",
                        e
                    );
                }
            },
            Err(s) => {
                info!(
                    "ROUND ID : {} & TOKEN :{:?} - Invalid round : {}",
                    new_round_key, token, s
                );
                continue;
            }
        }
    }
}

pub fn should_retry_distribution(payment_rounds: &Vec<PaymentRound>) -> bool {
    let mut should_retry = false;
    for payment_round in payment_rounds {
        match determine_payment_round_status(payment_round) {
            PaymentRoundStatus::CompletedPartial => {
                should_retry = true;
            }
            PaymentRoundStatus::Failed(_) => {
                should_retry = true;
            }
            PaymentRoundStatus::InProgress => {
                should_retry = true;
            }
            PaymentRoundStatus::Pending => {
                should_retry = true;
            }
            _ => {}
        }
    }
    should_retry
}

pub fn log_payment_round_metrics(payment_round: &PaymentRound) -> String {
    let payments: Vec<(&NeuronId, &Payment)> = payment_round.payments.iter().collect();
    let overall_status = determine_payment_round_status(payment_round);

    let successful_neuron_transfers: Vec<(&NeuronId, &MaturityDelta, &TokenSymbol)> = payments
        .iter()
        .filter(|(_, (_, status, _))| status == &PaymentStatus::Completed)
        .map(|(neuron_id, (_, _, maturity))| (*neuron_id, maturity, &payment_round.token))
        .collect();
    let total_successful: u64 = successful_neuron_transfers
        .iter()
        .map(|(_, maturity_delta, _)| *maturity_delta)
        .sum();
    let total_transfers = &payments.len();

    let print_string = format!(
        "PAYMENT ROUND METRICS || round id : {}, round status : {:?}, token : {:?}, total : {}, successful : {}, maturity distributed : {}, round maturity : {}, retries : {}, tokens_to_distribute : {}",
        payment_round.id,
        overall_status,
        payment_round.token,
        total_transfers,
        successful_neuron_transfers.len(),
        total_successful,
        payment_round.total_neuron_maturity,
        payment_round.retries,
        payment_round.tokens_to_distribute
    );
    info!(print_string);
    print_string
}

pub async fn transfer_funds_to_payment_round_account(round: &PaymentRound) -> Result<(), String> {
    let total_to_transfer = round.round_funds_total.clone();
    let ledger_id = round.ledger_id;
    let round_pool_subaccount = round.get_payment_round_sub_account_id();

    let from_sub_account = REWARD_POOL_SUB_ACCOUNT;
    let account = Account {
        owner: ic_cdk::api::canister_self(),
        subaccount: Some(round_pool_subaccount),
    };

    transfer_token(from_sub_account, account, ledger_id, total_to_transfer).await
}

/// Marks the payment of `neuron_id` completed and adds its maturity delta to the
/// neuron's rewarded maturity. A payment counts once, however often this is called.
pub fn record_completed_payment(
    state: &mut RuntimeState,
    token: &TokenSymbol,
    neuron_id: &NeuronId,
) {
    let Some(maturity_delta) = state
        .data
        .payment_processor
        .complete_payment(token, neuron_id)
    else {
        return;
    };
    if let Some(neuron) = state.data.neuron_system.neuron_maturity.get_mut(neuron_id) {
        let rewarded_maturity = neuron.rewarded_maturity.entry(*token).or_insert(0);
        *rewarded_maturity = rewarded_maturity.saturating_add(maturity_delta);
    }
}

pub async fn fetch_reward_pool_balance(ledger_canister_id: Principal) -> Nat {
    match icrc_ledger_canister_c2c_client::icrc1_balance_of(
        ledger_canister_id,
        &(Account {
            owner: ic_cdk::api::canister_self(),
            subaccount: Some(REWARD_POOL_SUB_ACCOUNT),
        }),
    )
    .await
    {
        Ok(t) => t,
        Err(e) => {
            error!(
                "Fail - to fetch token balance of ledger canister id {ledger_canister_id} with ERROR_CODE : {} . MESSAGE",
                e
            );
            Nat::from(0u64)
        }
    }
}

fn determine_payment_round_status(payment_round: &PaymentRound) -> PaymentRoundStatus {
    let payments: Vec<(&NeuronId, &Payment)> = payment_round.payments.iter().collect();

    let mut completed_count = 0;
    let mut failed_count = 0;

    for (_, (_, payment_status, _)) in &payments {
        match payment_status {
            PaymentStatus::Completed => {
                completed_count += 1;
            }
            PaymentStatus::Failed(_) => {
                failed_count += 1;
            }
            _ => {} // Ignore other statuses
        }
    }
    let new_status: PaymentRoundStatus;
    if completed_count > 0 && failed_count > 0 {
        new_status = PaymentRoundStatus::CompletedPartial;
    } else if completed_count == payments.len() {
        new_status = PaymentRoundStatus::CompletedFull;
    } else {
        new_status =
            PaymentRoundStatus::Failed("All payments for payment round failed".to_string());
    }
    new_status
}

pub async fn process_payment_round(payment_round: PaymentRound, retry_attempt: u8) {
    info!(
        "ROUND ID : {} & TOKEN :{:?} - STARTING PAYMENTS",
        payment_round.id, payment_round.token
    );
    let batch_limit = 45;
    let round_pool_subaccount = payment_round.get_payment_round_sub_account_id();
    let ledger_id = payment_round.ledger_id;

    let payments: Vec<(&NeuronId, &Payment)> = payment_round
        .payments
        .iter()
        .filter(|(_, (_, payment_status, _))| payment_status != &PaymentStatus::Completed)
        .collect();
    let payment_chunks = payments.chunks(batch_limit);

    // update retry count
    mutate_state(|s| {
        s.data
            .payment_processor
            .set_payment_round_retry_count(&payment_round.token, retry_attempt)
    });

    let total_to_process = payments.len();
    let mut processed_count = 0;

    for batch in payment_chunks {
        let (transfer_futures, neuron_ids): (Vec<_>, Vec<_>) = batch
            .iter()
            .map(|(neuron_id, (reward, _, _))| {
                let n_id = *neuron_id;
                let account = Account {
                    owner: ic_cdk::api::canister_self(),
                    subaccount: Some(n_id.into()),
                };
                mutate_state(|state| {
                    state.data.payment_processor.set_active_payment_status(
                        &payment_round.token,
                        neuron_id,
                        PaymentStatus::Triggered,
                    )
                });
                let transfer_future =
                    transfer_token(round_pool_subaccount, account, ledger_id, reward.clone());
                (transfer_future, *neuron_id)
                // (always_fail_future(), *neuron_id)
            })
            .unzip();

        let results = join_all(transfer_futures).await;
        for (result, neuron_id) in results.into_iter().zip(neuron_ids.into_iter()) {
            processed_count += 1;
            match result {
                Ok(_) => {
                    mutate_state(|state| {
                        record_completed_payment(state, &payment_round.token, &neuron_id)
                    });
                }
                Err(e) => {
                    mutate_state(|state| {
                        state.data.payment_processor.set_active_payment_status(
                            &payment_round.token,
                            neuron_id,
                            PaymentStatus::Failed(e.clone()),
                        )
                    });
                }
            }
        }
        debug!(
            "ROUND ID : {} & TOKEN :{:?} - processed count {} out of {} ",
            payment_round.id, payment_round.token, processed_count, total_to_process
        );
    }
    info!(
        "ROUND ID : {} & TOKEN :{:?} - FINISHED PAYMENTS",
        payment_round.id, payment_round.token
    );
}

// Create and return a future that always returns an Err
#[allow(dead_code)]
fn always_fail_future() -> impl Future<Output = Result<(), String>> {
    err("simulated failure".to_string())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::Future;

    use bity_ic_canister_time::timestamp_millis;
    use candid::{Nat, Principal};
    use sns_governance_canister::types::NeuronId;
    use sns_rewards_api_canister::payment_round::{
        PaymentRound, PaymentRoundStatus, PaymentStatus,
    };
    use types::{NeuronInfo, TokenInfo, TokenSymbol};

    use crate::model::payment_processor::RoundFunds;
    use crate::state::{init_state, mutate_state, read_state, RuntimeState};

    use super::{
        determine_payment_round_status, log_payment_round_metrics, pay_and_close_rounds,
        record_completed_payment, tokens_for_new_rounds, MAX_RETRIES,
    };

    fn init_runtime_state() {
        init_state(RuntimeState::default());
    }

    #[test]
    fn test_log_payment_round_metrics() {
        let neuron_id_1 =
            NeuronId::new("2a9ab729b173e14cc88c6c4d7f7e9f3e7468e72fc2b49f76a6d4f5af37397f98")
                .unwrap();
        let neuron_id_2 =
            NeuronId::new("3a9ab729b173e14cc88c6c4d7f7e9f3e7468e72fc2b49f76a6d4f5af37397f98")
                .unwrap();
        let neuron_id_3 =
            NeuronId::new("4a9ab729b173e14cc88c6c4d7f7e9f3e7468e72fc2b49f76a6d4f5af37397f98")
                .unwrap();
        let neuron_id_4 =
            NeuronId::new("5a9ab729b173e14cc88c6c4d7f7e9f3e7468e72fc2b49f76a6d4f5af37397f98")
                .unwrap();
        let neuron_id_5 =
            NeuronId::new("6a9ab729b173e14cc88c6c4d7f7e9f3e7468e72fc2b49f76a6d4f5af37397f98")
                .unwrap();

        let mut payments = BTreeMap::new();
        payments.insert(
            neuron_id_1,
            (
                Nat::from(1u64),
                PaymentStatus::Failed("simulated fail".to_string()),
                1,
            ),
        );
        payments.insert(neuron_id_2, (Nat::from(1u64), PaymentStatus::Completed, 1));
        payments.insert(neuron_id_3, (Nat::from(1u64), PaymentStatus::Completed, 1));
        payments.insert(neuron_id_4, (Nat::from(1u64), PaymentStatus::Completed, 1));
        payments.insert(neuron_id_5, (Nat::from(1u64), PaymentStatus::Completed, 1));

        let ledger_id = Principal::from_text("ryjl3-tyaaa-aaaaa-aaaba-cai").unwrap();
        let icp_symbol = TokenSymbol::ICP;

        let round = PaymentRound {
            id: 1u16,
            round_funds_total: Nat::from(100_000u64),
            tokens_to_distribute: Nat::from(94_000u64), // 5 payments + reward pool -> round pool
            fees: Nat::from(50_000u64),                 // 5 payments
            ledger_id,
            token: icp_symbol,
            date_initialized: timestamp_millis(),
            total_neuron_maturity: 5u64,
            payments,
            retries: 0,
        };

        let result = log_payment_round_metrics(&round);
        assert_eq!(
            result,
            "PAYMENT ROUND METRICS || round id : 1, round status : CompletedPartial, token : ICP, total : 5, successful : 4, maturity distributed : 4, round maturity : 5, retries : 0, tokens_to_distribute : 94_000"
        );
    }

    fn neuron(n: u8) -> NeuronId {
        NeuronId { id: vec![n; 32] }
    }

    fn track(neuron_id: &NeuronId) {
        mutate_state(|state| {
            state
                .data
                .neuron_system
                .neuron_maturity
                .insert(neuron_id.clone(), NeuronInfo::default());
        });
    }

    fn rewarded(neuron_id: &NeuronId, token: TokenSymbol) -> Option<u64> {
        read_state(|state| {
            state
                .data
                .neuron_system
                .neuron_maturity
                .get(neuron_id)
                .and_then(|neuron| neuron.rewarded_maturity.get(&token).copied())
        })
    }

    /// An active round of `token` with a pending payment of 1_000 for each neuron.
    fn open_round(token: TokenSymbol, id: u16, payments: &[(&NeuronId, u64)]) {
        let payments = payments
            .iter()
            .map(|(neuron_id, maturity_delta)| {
                (
                    (*neuron_id).clone(),
                    (Nat::from(1_000u64), PaymentStatus::Pending, *maturity_delta),
                )
            })
            .collect();
        mutate_state(|state| {
            state
                .data
                .payment_processor
                .add_active_payment_round(PaymentRound {
                    id,
                    round_funds_total: Nat::from(100_000u64),
                    tokens_to_distribute: Nat::from(90_000u64),
                    fees: Nat::from(10_000u64),
                    ledger_id: Principal::anonymous(),
                    token,
                    date_initialized: 0,
                    total_neuron_maturity: 1,
                    payments,
                    retries: 0,
                })
        });
    }

    fn fail_payment(token: TokenSymbol, neuron_id: &NeuronId) {
        mutate_state(|state| {
            state.data.payment_processor.set_active_payment_status(
                &token,
                neuron_id,
                PaymentStatus::Failed("Transfer error".to_string()),
            )
        });
    }

    fn history_round(token: TokenSymbol, id: u16) -> Option<PaymentRound> {
        read_state(|state| {
            state
                .data
                .payment_processor
                .get_payment_round_history(token, id)
                .pop()
                .map(|(_, round)| round)
        })
    }

    fn runs(future: impl Future<Output = ()>) {
        futures::executor::block_on(future)
    }

    #[test]
    fn a_completed_payment_counts_once() {
        init_runtime_state();
        let (alice, bob) = (neuron(1), neuron(2));
        track(&alice);
        track(&bob);
        open_round(TokenSymbol::ICP, 1, &[(&alice, 150), (&bob, 50)]);

        mutate_state(|state| record_completed_payment(state, &TokenSymbol::ICP, &alice));
        mutate_state(|state| record_completed_payment(state, &TokenSymbol::ICP, &alice));

        assert_eq!(rewarded(&alice, TokenSymbol::ICP), Some(150));
        assert_eq!(rewarded(&bob, TokenSymbol::ICP), None);
        assert_eq!(rewarded(&alice, TokenSymbol::OGY), None);
    }

    #[test]
    fn closing_a_round_keeps_failures_and_counts_nothing_again() {
        init_runtime_state();
        let (alice, bob) = (neuron(1), neuron(2));
        track(&alice);
        track(&bob);
        open_round(TokenSymbol::ICP, 4, &[(&alice, 150), (&bob, 50)]);
        mutate_state(|state| record_completed_payment(state, &TokenSymbol::ICP, &alice));
        fail_payment(TokenSymbol::ICP, &bob);

        let closed = mutate_state(|state| state.data.payment_processor.close_active_rounds());

        assert_eq!(closed.len(), 1);
        assert!(read_state(|state| state.data.payment_processor.get_active_rounds()).is_empty());
        let round = history_round(TokenSymbol::ICP, 4).unwrap();
        assert_eq!(
            determine_payment_round_status(&round),
            PaymentRoundStatus::CompletedPartial
        );
        assert_eq!(round.payments[&alice].1, PaymentStatus::Completed);
        assert_eq!(
            round.payments[&bob].1,
            PaymentStatus::Failed("Transfer error".to_string())
        );
        // the funds left in the round's sub account go back to the reward pool
        assert_eq!(
            read_state(|state| state.data.payment_processor.funds_to_return.clone()),
            vec![RoundFunds {
                token: TokenSymbol::ICP,
                ledger_id: Principal::anonymous(),
                round_id: 4,
            }]
        );
        // Bob's maturity stays unrewarded, so a later round pays him
        assert_eq!(rewarded(&alice, TokenSymbol::ICP), Some(150));
        assert_eq!(rewarded(&bob, TokenSymbol::ICP), None);
    }

    #[test]
    fn failed_payments_are_retried_a_bounded_number_of_times() {
        init_runtime_state();
        let alice = neuron(1);
        track(&alice);
        open_round(TokenSymbol::ICP, 1, &[(&alice, 150)]);

        let mut attempts = Vec::new();
        runs(pay_and_close_rounds(|round, attempt| {
            attempts.push(attempt);
            fail_payment(round.token, &alice);
            std::future::ready(())
        }));

        assert_eq!(attempts, (0..=MAX_RETRIES).collect::<Vec<_>>());
        assert!(read_state(|state| state.data.payment_processor.get_active_rounds()).is_empty());
        let round = history_round(TokenSymbol::ICP, 1).unwrap();
        assert!(matches!(
            determine_payment_round_status(&round),
            PaymentRoundStatus::Failed(_)
        ));
        assert_eq!(rewarded(&alice, TokenSymbol::ICP), None);
        assert_eq!(
            read_state(|state| state.data.payment_processor.funds_to_return.len()),
            1
        );
    }

    #[test]
    fn a_round_paid_on_a_retry_is_closed_as_complete() {
        init_runtime_state();
        let (alice, bob) = (neuron(1), neuron(2));
        track(&alice);
        track(&bob);
        open_round(TokenSymbol::OGY, 2, &[(&alice, 150), (&bob, 50)]);

        let mut attempts = Vec::new();
        runs(pay_and_close_rounds(|round, attempt| {
            attempts.push(attempt);
            for neuron_id in round.payments.keys() {
                if attempt == 0 && *neuron_id == bob {
                    fail_payment(round.token, neuron_id);
                } else {
                    mutate_state(|state| record_completed_payment(state, &round.token, neuron_id));
                }
            }
            std::future::ready(())
        }));

        assert_eq!(attempts, vec![0, 1]);
        let round = history_round(TokenSymbol::OGY, 2).unwrap();
        assert_eq!(
            determine_payment_round_status(&round),
            PaymentRoundStatus::CompletedFull
        );
        assert_eq!(rewarded(&alice, TokenSymbol::OGY), Some(150));
        assert_eq!(rewarded(&bob, TokenSymbol::OGY), Some(50));
    }

    #[test]
    fn an_active_round_does_not_hold_back_other_tokens() {
        init_runtime_state();
        let alice = neuron(1);
        mutate_state(|state| {
            state.data.tokens.clear();
            for token in [
                TokenSymbol::ICP,
                TokenSymbol::OGY,
                TokenSymbol::GOLDAO,
                TokenSymbol::GLDT,
            ] {
                state.data.tokens.insert(
                    token,
                    TokenInfo {
                        ledger_id: Principal::anonymous(),
                        fee: 10_000,
                        decimals: 8,
                    },
                );
            }
        });
        open_round(TokenSymbol::ICP, 3, &[(&alice, 150)]);
        fail_payment(TokenSymbol::ICP, &alice);

        let mut tokens: Vec<TokenSymbol> = read_state(tokens_for_new_rounds)
            .into_iter()
            .map(|(token, _)| token)
            .collect();
        tokens.sort();
        let mut expected = vec![TokenSymbol::OGY, TokenSymbol::GOLDAO];
        expected.sort();
        assert_eq!(tokens, expected);
    }

    #[test]
    fn funds_of_a_closed_round_are_returned_once() {
        init_runtime_state();
        open_round(TokenSymbol::ICP, 5, &[]);
        mutate_state(|state| state.data.payment_processor.close_active_rounds());
        let funds = read_state(|state| state.data.payment_processor.funds_to_return[0].clone());

        // a round that is active again under the same id still pays from the sub account
        open_round(TokenSymbol::ICP, 5, &[]);
        assert!(read_state(|state| state
            .data
            .payment_processor
            .pays_from(&funds)));
        mutate_state(|state| {
            state
                .data
                .payment_processor
                .delete_active_round(TokenSymbol::ICP)
        });
        assert!(!read_state(|state| state
            .data
            .payment_processor
            .pays_from(&funds)));

        mutate_state(|state| state.data.payment_processor.funds_returned(&funds));
        assert!(read_state(|state| state
            .data
            .payment_processor
            .funds_to_return
            .is_empty()));
    }
}
