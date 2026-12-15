pub mod allocate_rewards;
#[cfg(feature = "inttest")]
pub mod claim_neuron_rewards;
pub mod process_empty_stake_positions;
// pub mod process_proposals;
pub mod process_rewards;
pub mod shutdown;
pub mod sync_neurons;
pub mod sync_token_usd_values;
pub mod transfer_instant_dissolve_fees;

/// GLDT staking is closed: only the payouts and the neuron refresh run.
pub(crate) fn start() {
    sync_neurons::start_job();
    shutdown::start_job();
}
