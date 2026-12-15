use crate::state::{mutate_state, RuntimeState};

pub mod distribute_gldt_rewards;
pub mod distribute_rewards;
pub mod refresh_neuron_index;
pub mod synchronise_neurons;

/// Runs `clear` when dropped. A job holds one for its in-progress flag, so the flag is
/// cleared when the job ends, and also when a callback of the job traps: the executor
/// then drops the job's future.
pub(crate) struct ClearOnDrop(pub fn(&mut RuntimeState));

impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        mutate_state(self.0);
    }
}

pub(crate) fn start() {
    refresh_neuron_index::start();
    synchronise_neurons::start_job();
    distribute_rewards::start_job();
    distribute_gldt_rewards::start_job_14_feb();
    distribute_gldt_rewards::start_job();
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use super::ClearOnDrop;
    use crate::state::{init_state, mutate_state, read_state, RuntimeState};

    #[test]
    fn the_flag_is_cleared_when_the_job_is_dropped() {
        init_state(RuntimeState::default());
        mutate_state(|s| s.data.reward_distribution_in_progress = Some(true));

        let job = async {
            let _lock = ClearOnDrop(|s| s.data.reward_distribution_in_progress = Some(false));
            std::future::pending::<()>().await;
        };
        let mut job = Box::pin(job);
        let waker = futures::task::noop_waker();
        let _ = job
            .as_mut()
            .poll(&mut std::task::Context::from_waker(&waker));
        assert_eq!(
            read_state(|s| s.data.reward_distribution_in_progress),
            Some(true)
        );

        drop(job);
        assert_eq!(
            read_state(|s| s.data.reward_distribution_in_progress),
            Some(false)
        );
    }
}
