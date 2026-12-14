pub mod distribute_gldt_rewards;
pub mod distribute_rewards;
pub mod refresh_neuron_index;
pub mod synchronise_neurons;

pub(crate) fn start() {
    refresh_neuron_index::start();
    synchronise_neurons::start_job();
    distribute_rewards::start_job();
    distribute_gldt_rewards::start_job_14_feb();
    distribute_gldt_rewards::start_job();
}
