pub mod shutdown;
pub mod sync_neurons;

/// GLDT staking is closed: only the payouts and the neuron refresh run.
pub(crate) fn start() {
    sync_neurons::start_job();
    shutdown::start_job();
}
