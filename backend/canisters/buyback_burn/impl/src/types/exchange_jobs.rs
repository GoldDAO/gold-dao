use crate::types::SwapClientEnum;
use crate::utils::run_now_then_interval_with_args;
use crate::UpdateExchangeConfigArgs;
use buyback_burn_api::exchange_job_config::ExchangeJobConfig;
use buyback_burn_api::post_transfer_action::PostTransferAction;
use buyback_burn_api::swap_config::SwapConfig;
use buyback_burn_api::swap_constraint::{SwapConstraint, DEFAULT_MAX_SLIPPAGE_BPS};
use ic_cdk_timers::TimerId;
use ic_ledger_types::Tokens;
use icrc_ledger_types::icrc1::account::Account;
use icrc_ledger_types::icrc1::account::Subaccount;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use tracing::info;
use utils::numeric::Rate;

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct ExchangeJobs {
    pub exchange_jobs: HashMap<u128, ExchangeJob>,
    pub last_used_id: u128,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ExchangeJob {
    pub id: u128,
    pub exchange: SwapClientEnum,
    pub rate_per_interval: Rate,
    // NOTE: timers are not preserved, so there is no need to serialize them
    #[serde(skip)]
    pub timer_id: Option<TimerId>,
    pub job_interval: Duration,
    pub source_subaccount: Option<Subaccount>, // NOTE: subaccount from which tokens are sold
    pub min_amount: Tokens,                    // in token that is bought
    pub max_amount: Option<Tokens>,
    pub destination_account: Option<Account>,
    pub constraints: Vec<SwapConstraint>,
    pub post_transfer_action: Option<PostTransferAction>,
    #[serde(default)]
    pub max_slippage_bps: Option<u32>,
    // None for jobs stored before 1.4.0: they run on their own timer when they
    // have no constraints. post_upgrade pins the value so that adding a
    // constraint later does not move a job to the other schedule.
    #[serde(default)]
    pub own_timer: Option<bool>,
}

impl ExchangeJob {
    pub fn has_own_timer(&self) -> bool {
        self.own_timer.unwrap_or(self.constraints.is_empty())
    }

    pub fn max_slippage_bps(&self) -> u32 {
        self.max_slippage_bps.unwrap_or(DEFAULT_MAX_SLIPPAGE_BPS)
    }
}

impl TryFrom<(u128, ExchangeJobConfig)> for ExchangeJob {
    type Error = String;

    // NOTE: is gonna be used for GLDT job
    fn try_from((exchange_job_id, config): (u128, ExchangeJobConfig)) -> Result<Self, Self::Error> {
        Ok(Self {
            id: exchange_job_id,
            exchange: SwapClientEnum::build_swap_client(SwapConfig {
                swap_client_id: exchange_job_id,
                input_token: config.token_to_sell,
                output_token: config.token_to_buy,
                exchange_config: config.exchange,
            }),
            rate_per_interval: Rate::from_scaled(config.rate_per_interval),
            timer_id: None,
            job_interval: Duration::from_millis(config.job_interval_ms),
            source_subaccount: config.source_subaccount,
            min_amount: config.min_amount,
            max_amount: config.max_amount,
            destination_account: config.destination_account,
            own_timer: Some(config.own_timer.unwrap_or(config.constraints.is_empty())),
            constraints: config.constraints,
            post_transfer_action: config.post_transfer_action,
            max_slippage_bps: config.max_slippage_bps,
        })
    }
}

impl ExchangeJobs {
    pub fn init() -> Self {
        Self {
            exchange_jobs: HashMap::new(),
            last_used_id: 0,
        }
    }

    pub fn add_exchange_job(&mut self, config: ExchangeJobConfig) -> Result<(), String> {
        let id = self.get_next_id();
        let job: ExchangeJob = (id, config).try_into()?;

        // 1. Insert into state FIRST so 'run(id)' can find it
        self.exchange_jobs.insert(id, job.clone());
        self.last_used_id = id;

        // 2. Start the timer, unless the job runs in the shared timer
        if job.has_own_timer() {
            let timer_id = run_now_then_interval_with_args(job.job_interval, move || {
                crate::jobs::swap_tokens::run(id);
            });

            // 3. Update the stored job with the timer_id
            if let Some(stored_job) = self.exchange_jobs.get_mut(&id) {
                stored_job.timer_id = Some(timer_id);
            }
        }

        info!("Added exchange job {}", id);
        Ok(())
    }

    /// Fixes the schedule of jobs stored before 1.4.0 to the one they had.
    pub fn pin_schedules(&mut self) {
        for job in self.exchange_jobs.values_mut() {
            job.own_timer = Some(job.has_own_timer());
        }
    }

    // Stores the job in state without starting a timer.
    // Used for jobs driven by an external orchestrating job
    pub fn add_exchange_job_no_timer(&mut self, config: ExchangeJobConfig) -> Result<u128, String> {
        let id = self.get_next_id();
        let job: ExchangeJob = (id, config).try_into()?;
        self.exchange_jobs.insert(id, job);
        self.last_used_id = id;
        info!("Added exchange job {} (no timer)", id);
        Ok(id)
    }

    pub fn remove_exchange_job(&mut self, exchange_job_id: u128) -> Result<(), String> {
        let job_opt = self.exchange_jobs.remove(&exchange_job_id);

        if let Some(job) = job_opt {
            if let Some(timer_id) = job.timer_id {
                ic_cdk_timers::clear_timer(timer_id);
            }
            info!("Cleared timer for exchange job {}", exchange_job_id);
        }

        info!("Removed exchange job {}", exchange_job_id);
        Ok(())
    }

    pub fn clear_exchange_jobs(&mut self) {
        self.exchange_jobs.clear();
        self.last_used_id = 0;
    }

    pub fn get_next_id(&self) -> u128 {
        self.last_used_id + 1
    }

    pub fn get_exchange_job(&self, swap_client_id: u128) -> Option<&ExchangeJob> {
        self.exchange_jobs.get(&swap_client_id)
    }

    pub fn iter(&self) -> std::collections::hash_map::Values<'_, u128, ExchangeJob> {
        self.exchange_jobs.values()
    }

    pub fn update_config_and_restart_timer(
        &mut self,
        update: UpdateExchangeConfigArgs,
    ) -> Result<(), String> {
        // Get the updated job
        let job = self
            .exchange_jobs
            .get_mut(&update.exchange_job_id)
            .ok_or(String::from("Job not found"))?;

        if let Some(rate_per_interval) = update.rate_per_interval {
            job.rate_per_interval = Rate::from_scaled(rate_per_interval);
        }

        if let Some(source_subaccount) = update.source_subaccount {
            job.source_subaccount = source_subaccount;
        }

        if let Some(min_amount) = update.min_amount {
            job.min_amount = min_amount;
        }

        if let Some(max_amount) = update.max_amount {
            job.max_amount = max_amount;
        }

        if let Some(destination_account) = update.destination_account {
            job.destination_account = destination_account;
        }

        if let Some(constraints) = update.constraints {
            job.constraints = constraints;
        }

        if let Some(max_slippage_bps) = update.max_slippage_bps {
            job.max_slippage_bps = Some(max_slippage_bps);
        }

        // Validate: max_amount must be greater than min_amount if both exist
        if let Some(max) = job.max_amount {
            if max.e8s() <= job.min_amount.e8s() {
                return Err(String::from("Max less than or equal to min amount"));
            }
        }

        if let Some(job_interval_ms) = update.job_interval_ms {
            job.job_interval = Duration::from_millis(job_interval_ms);

            // Jobs in the shared timer run at the interval of the stake ICP config
            if job.has_own_timer() {
                // Cancel old timer if it exists
                if let Some(timer_id) = job.timer_id {
                    ic_cdk_timers::clear_timer(timer_id);
                }

                // Start new timer with updated configuration
                let timer_id = run_now_then_interval_with_args(job.job_interval, move || {
                    crate::jobs::swap_tokens::run(update.exchange_job_id);
                });

                job.timer_id = Some(timer_id);
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candid::Principal;
    use icpswap_client::ICPSwapClient;
    use types::TokenSymbol;

    fn job(id: u128, constraints: Vec<SwapConstraint>, own_timer: Option<bool>) -> ExchangeJob {
        ExchangeJob {
            id,
            exchange: SwapClientEnum::ICPSwapClient(ICPSwapClient::new(
                id,
                Principal::anonymous(),
                Principal::anonymous(),
                TokenSymbol::ICP,
                TokenSymbol::GLDT,
                true,
            )),
            rate_per_interval: Rate::from_scaled(3_571_428),
            timer_id: None,
            job_interval: Duration::from_secs(21_600),
            source_subaccount: None,
            min_amount: Tokens::from_e8s(10_000_000),
            max_amount: None,
            destination_account: None,
            constraints,
            post_transfer_action: None,
            max_slippage_bps: None,
            own_timer,
        }
    }

    fn jobs(list: Vec<ExchangeJob>) -> ExchangeJobs {
        ExchangeJobs {
            last_used_id: list.iter().map(|j| j.id).max().unwrap_or(0),
            exchange_jobs: list.into_iter().map(|j| (j.id, j)).collect(),
        }
    }

    #[test]
    fn adding_a_constraint_keeps_a_pinned_job_on_its_own_timer() {
        let mut jobs = jobs(vec![
            job(1, vec![], None),
            job(2, vec![SwapConstraint::MinBuyRatio(500)], None),
        ]);
        jobs.pin_schedules();
        assert_eq!(jobs.exchange_jobs[&1].own_timer, Some(true));
        assert_eq!(jobs.exchange_jobs[&2].own_timer, Some(false));

        jobs.update_config_and_restart_timer(UpdateExchangeConfigArgs {
            exchange_job_id: 1,
            constraints: Some(vec![SwapConstraint::MinBuyRatioE8s(180_000_000)]),
            max_slippage_bps: Some(50),
            ..Default::default()
        })
        .unwrap();
        let updated = &jobs.exchange_jobs[&1];
        assert_eq!(
            updated.constraints,
            vec![SwapConstraint::MinBuyRatioE8s(180_000_000)]
        );
        assert_eq!(updated.max_slippage_bps(), 50);
        assert!(updated.has_own_timer());
    }

    #[test]
    fn slippage_defaults_to_one_percent() {
        assert_eq!(job(1, vec![], None).max_slippage_bps(), 100);
    }
}
