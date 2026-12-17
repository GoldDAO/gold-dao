use crate::model::maturity_history::MaturityHistory;
use crate::model::participation::Participation;
use crate::state::SyncInfo;
use serde::Deserialize;
use serde::Serialize;
use sns_governance_canister::types::{Neuron, NeuronId};
use std::collections::BTreeMap;
use std::collections::{btree_map, HashMap};
use tracing::debug;
use types::NeuronInfo;

#[derive(Serialize, Deserialize, Default)]
pub struct NeuronSystem {
    /// Information about periodic synchronization
    pub sync_info: SyncInfo,
    /// Internal accounting: accumulated maturity and reward history
    pub neuron_maturity: BTreeMap<NeuronId, NeuronInfo>,
    /// The history of each neuron's maturity.
    pub maturity_history: MaturityHistory,
}

// TODO: add here check that neuron is eligible for GLDT rewards
impl NeuronSystem {
    // Save the neuron stake info and update total staked power accordingly.
    // Only the part of a maturity gain that `participation` credits counts towards
    // rewards; the rest is consumed here, so it is never paid later.
    pub fn upsert_neuron(&mut self, neuron: &Neuron, participation: &mut Participation) {
        // Save the neuron maturity info and total maturity accordingly
        if let Some(id) = &neuron.id {
            if !neuron.is_reward_eligible() {
                // If the neuron is no longer eligible, we remove it from the active
                // tracking map so it doesn't accrue rewards in the next distribution.
                if self.neuron_maturity.remove(id).is_some() {
                    debug!(
                        "Neuron {} removed from system: no longer eligible for rewards.",
                        id
                    );
                }
                return;
            }

            let updated_neuron: Option<(NeuronId, NeuronInfo)>;

            let maturity = neuron.calculate_total_maturity();

            let neuron_info = NeuronInfo {
                last_synced_maturity: maturity,
                accumulated_maturity: 0,
                rewarded_maturity: HashMap::new(),
                // Maturity that is already being disbursed when the neuron starts to be
                // tracked (again) was earned before, so it is not a gain.
                last_disburse_event_considered: Some(newest_disbursement_timestamp(neuron)),
            };

            // TODO - check age of neuron to avoid someone gaming the system by spawning neurons (check if really relevant)
            match self.neuron_maturity.entry(id.clone()) {
                btree_map::Entry::Vacant(entry) => {
                    entry.insert(neuron_info.clone());
                    updated_neuron = Some((id.clone(), neuron_info));
                }
                btree_map::Entry::Occupied(mut entry) => {
                    let neuron_info_entry = entry.get_mut();
                    let spawning_maturity =
                        extract_and_sum_up_new_disburse_events(neuron, neuron_info_entry);
                    let total_maturity = maturity.saturating_add(spawning_maturity);
                    let gain = total_maturity.saturating_sub(neuron_info_entry.last_synced_maturity);

                    if gain == 0 && neuron_info_entry.last_synced_maturity == maturity {
                        // nothing changed since the last sync
                        return;
                    }
                    if gain > 0 {
                        let credited = participation.credit_maturity_gain(
                            id,
                            gain,
                            self.sync_info.last_synced_start,
                        );
                        // update accumulated maturity
                        neuron_info_entry.accumulated_maturity = neuron_info_entry
                            .accumulated_maturity
                            .checked_add(credited)
                            .unwrap_or(neuron_info_entry.accumulated_maturity);
                    }
                    // Always take the current maturity as the new base, also when it went
                    // down (a disbursement), so that later gains are measured from it.
                    neuron_info_entry.last_synced_maturity = maturity;
                    updated_neuron = Some((id.clone(), neuron_info_entry.clone()));
                }
            }
            // update history
            if let Some((n_id, n_info)) = updated_neuron {
                self.maturity_history
                    .insert((n_id, self.sync_info.last_synced_start), n_info)
            }
        }
    }
}

/// The time of the latest maturity disbursement the neuron has in progress, 0 if none.
fn newest_disbursement_timestamp(neuron: &Neuron) -> u64 {
    neuron
        .disburse_maturity_in_progress
        .iter()
        .map(|event| event.timestamp_of_disbursement_seconds)
        .max()
        .unwrap_or(0)
}

// Function to update principal-neuron mapping
fn extract_and_sum_up_new_disburse_events(neuron: &Neuron, neuron_info: &mut NeuronInfo) -> u64 {
    let mut last_disburse_event_considered =
        neuron_info.last_disburse_event_considered.unwrap_or(0);
    let total_from_new_disburse_events =
        neuron
            .disburse_maturity_in_progress
            .iter()
            .fold(0u64, |mut acc, event| {
                if event.timestamp_of_disbursement_seconds
                    > neuron_info.last_disburse_event_considered.unwrap_or(0)
                {
                    acc += event.amount_e8s;
                }
                if event.timestamp_of_disbursement_seconds > last_disburse_event_considered {
                    last_disburse_event_considered = event.timestamp_of_disbursement_seconds;
                }
                acc
            });

    neuron_info.last_disburse_event_considered = Some(last_disburse_event_considered);
    println!("total_from_new_disburse_events {total_from_new_disburse_events}");
    total_from_new_disburse_events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::participation::{Confirmation, DAY_MS};
    use candid::Principal;
    use sns_governance_canister::types::neuron::DissolveState;
    use sns_governance_canister::types::DisburseMaturityInProgress;
    use time::macros::datetime;
    use types::TimestampMillis;

    fn enforcement_start() -> TimestampMillis {
        (datetime!(2027-03-01 00:00 UTC).unix_timestamp() as u64) * 1000
    }

    fn eligible_neuron() -> Neuron {
        let mut neuron = Neuron::default();
        neuron.id = Some(
            NeuronId::new("2a9ab729b173e14cc88c6c4d7f7e9f3e7468e72fc2b49f76a6d4f5af37397f98")
                .unwrap(),
        );
        neuron.dissolve_state = Some(DissolveState::DissolveDelaySeconds(65072000));
        neuron
    }

    fn enforced_participation() -> Participation {
        Participation {
            enforcement_start: Some(enforcement_start()),
            ..Default::default()
        }
    }

    fn confirm_until(participation: &mut Participation, neuron: &Neuron, until: TimestampMillis) {
        participation.confirmations.insert(
            neuron.id.clone().unwrap(),
            Confirmation {
                confirmed_until: until,
                confirmed_at: until - 90 * DAY_MS,
                confirmed_by: Principal::anonymous(),
            },
        );
    }

    /// Runs a sync at `at` in which the neuron's maturity is `maturity`.
    fn sync(
        system: &mut NeuronSystem,
        participation: &mut Participation,
        neuron: &mut Neuron,
        maturity: u64,
        at: TimestampMillis,
    ) {
        neuron.maturity_e8s_equivalent = maturity;
        system.sync_info.last_synced_start = at;
        system.upsert_neuron(neuron, participation);
    }

    fn accumulated(system: &NeuronSystem, neuron: &Neuron) -> u64 {
        system.neuron_maturity[neuron.id.as_ref().unwrap()].accumulated_maturity
    }

    fn disbursements(events: &[(u64, u64)]) -> Vec<DisburseMaturityInProgress> {
        events
            .iter()
            .map(
                |&(amount_e8s, timestamp_of_disbursement_seconds)| DisburseMaturityInProgress {
                    amount_e8s,
                    timestamp_of_disbursement_seconds,
                    account_to_disburse_to: None,
                },
            )
            .collect()
    }

    fn tracked(system: &NeuronSystem, neuron: &Neuron) -> bool {
        system
            .neuron_maturity
            .contains_key(neuron.id.as_ref().unwrap())
    }

    #[test]
    fn a_disbursement_in_progress_when_tracking_starts_is_no_gain() {
        let (mut system, mut participation) = (NeuronSystem::default(), Participation::default());
        let mut neuron = eligible_neuron();
        neuron.disburse_maturity_in_progress = disbursements(&[(5_000, 100)]);
        let start = enforcement_start();

        sync(&mut system, &mut participation, &mut neuron, 0, start);
        sync(&mut system, &mut participation, &mut neuron, 0, start + DAY_MS);
        assert_eq!(accumulated(&system, &neuron), 0);

        // gains made while tracked still count
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            1_000,
            start + 2 * DAY_MS,
        );
        assert_eq!(accumulated(&system, &neuron), 1_000);
    }

    #[test]
    fn re_entering_tracking_does_not_count_earlier_disbursements() {
        let (mut system, mut participation) = (NeuronSystem::default(), Participation::default());
        let mut neuron = eligible_neuron();
        let start = enforcement_start();

        sync(&mut system, &mut participation, &mut neuron, 0, start);
        sync(&mut system, &mut participation, &mut neuron, 1_000, start + DAY_MS);
        assert_eq!(accumulated(&system, &neuron), 1_000);

        // The neuron starts dissolving and leaves the tracking, earns more maturity
        // and starts to disburse all of it.
        let delay = neuron.dissolve_state.clone();
        neuron.dissolve_state = Some(DissolveState::WhenDissolvedTimestampSeconds(u64::MAX));
        sync(&mut system, &mut participation, &mut neuron, 4_000, start + 2 * DAY_MS);
        assert!(!tracked(&system, &neuron));
        neuron.disburse_maturity_in_progress = disbursements(&[(4_000, 300)]);

        // Back to a dissolve delay of two years: it is tracked again from scratch and
        // the disbursement started before is no gain.
        neuron.dissolve_state = delay;
        sync(&mut system, &mut participation, &mut neuron, 0, start + 3 * DAY_MS);
        sync(&mut system, &mut participation, &mut neuron, 0, start + 4 * DAY_MS);
        assert!(tracked(&system, &neuron));
        assert_eq!(accumulated(&system, &neuron), 0);

        // maturity earned after that counts, also when part of it is disbursed at once
        neuron.disburse_maturity_in_progress = disbursements(&[(4_000, 300), (600, 400)]);
        sync(&mut system, &mut participation, &mut neuron, 400, start + 5 * DAY_MS);
        assert_eq!(accumulated(&system, &neuron), 1_000);
    }

    #[test]
    fn a_disbursement_while_tracked_is_neutral() {
        let (mut system, mut participation) = (NeuronSystem::default(), Participation::default());
        let mut neuron = eligible_neuron();
        let start = enforcement_start();

        sync(&mut system, &mut participation, &mut neuron, 0, start);
        sync(&mut system, &mut participation, &mut neuron, 1_000, start + DAY_MS);

        // all 1_000 go to a disbursement, the maturity is 0 now
        neuron.disburse_maturity_in_progress = disbursements(&[(1_000, 200)]);
        sync(&mut system, &mut participation, &mut neuron, 0, start + 2 * DAY_MS);
        assert_eq!(accumulated(&system, &neuron), 1_000);
        assert_eq!(
            system.neuron_maturity[neuron.id.as_ref().unwrap()].last_synced_maturity,
            0
        );

        // the disbursement is done, nothing changes
        neuron.disburse_maturity_in_progress = vec![];
        sync(&mut system, &mut participation, &mut neuron, 0, start + 9 * DAY_MS);
        assert_eq!(accumulated(&system, &neuron), 1_000);
    }

    #[test]
    fn a_gain_after_a_disbursement_without_gain_is_counted() {
        let (mut system, mut participation) = (NeuronSystem::default(), Participation::default());
        let mut neuron = eligible_neuron();
        let start = enforcement_start();

        sync(&mut system, &mut participation, &mut neuron, 0, start);
        sync(&mut system, &mut participation, &mut neuron, 1_000, start + DAY_MS);
        neuron.disburse_maturity_in_progress = disbursements(&[(1_000, 200)]);
        sync(&mut system, &mut participation, &mut neuron, 0, start + 2 * DAY_MS);

        sync(&mut system, &mut participation, &mut neuron, 500, start + 3 * DAY_MS);
        assert_eq!(accumulated(&system, &neuron), 1_500);
    }

    #[test]
    fn gain_counts_in_full_without_enforcement() {
        let (mut system, mut participation) = (NeuronSystem::default(), Participation::default());
        let mut neuron = eligible_neuron();
        let start = enforcement_start();

        sync(&mut system, &mut participation, &mut neuron, 0, start);
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            1_000,
            start + 60 * DAY_MS,
        );

        assert_eq!(accumulated(&system, &neuron), 1_000);
        assert_eq!(participation.forfeited_maturity, 0);
    }

    #[test]
    fn confirmed_neuron_gets_full_credit() {
        let (mut system, mut participation) = (NeuronSystem::default(), enforced_participation());
        let mut neuron = eligible_neuron();
        let start = enforcement_start();
        confirm_until(&mut participation, &neuron, start + 90 * DAY_MS);

        sync(&mut system, &mut participation, &mut neuron, 0, start);
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            1_000,
            start + 10 * DAY_MS,
        );

        assert_eq!(accumulated(&system, &neuron), 1_000);
        assert_eq!(participation.forfeited_maturity, 0);
    }

    #[test]
    fn unconfirmed_neuron_decays_from_enforcement_start_to_nothing() {
        let (mut system, mut participation) = (NeuronSystem::default(), enforced_participation());
        let mut neuron = eligible_neuron();
        let start = enforcement_start();

        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            0,
            start - DAY_MS,
        );
        // before enforcement starts, the gain counts in full
        sync(&mut system, &mut participation, &mut neuron, 1_000, start);
        assert_eq!(accumulated(&system, &neuron), 1_000);

        // 7 of 28 days into the decay, 3/4 of the gain counts
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            2_000,
            start + 7 * DAY_MS,
        );
        assert_eq!(accumulated(&system, &neuron), 1_750);
        assert_eq!(participation.forfeited_maturity, 250);

        // after 28 days, nothing counts
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            3_000,
            start + 28 * DAY_MS,
        );
        assert_eq!(accumulated(&system, &neuron), 1_750);
        assert_eq!(participation.forfeited_maturity, 1_250);
    }

    #[test]
    fn expired_confirmation_decays_from_its_end() {
        let (mut system, mut participation) = (NeuronSystem::default(), enforced_participation());
        let mut neuron = eligible_neuron();
        let confirmed_until = enforcement_start() + 120 * DAY_MS;
        confirm_until(&mut participation, &neuron, confirmed_until);

        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            0,
            confirmed_until,
        );
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            1_000,
            confirmed_until + 14 * DAY_MS,
        );

        assert_eq!(accumulated(&system, &neuron), 500);
        assert_eq!(participation.forfeited_maturity, 500);
    }

    #[test]
    fn confirming_late_restores_credit_without_back_pay() {
        let (mut system, mut participation) = (NeuronSystem::default(), enforced_participation());
        let mut neuron = eligible_neuron();
        let start = enforcement_start();

        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            0,
            start + 30 * DAY_MS,
        );
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            1_000,
            start + 31 * DAY_MS,
        );
        assert_eq!(accumulated(&system, &neuron), 0);

        confirm_until(&mut participation, &neuron, start + 120 * DAY_MS);
        sync(
            &mut system,
            &mut participation,
            &mut neuron,
            1_500,
            start + 32 * DAY_MS,
        );

        // only the gain after the confirmation counts, the 1_000 before it is gone
        assert_eq!(accumulated(&system, &neuron), 500);
        assert_eq!(participation.forfeited_maturity, 1_000);
        assert_eq!(
            system.neuron_maturity[neuron.id.as_ref().unwrap()].last_synced_maturity,
            1_500
        );
    }

    #[test]
    fn a_neuron_that_appears_after_the_start_needs_its_own_confirmation() {
        let (mut system, mut participation) = (NeuronSystem::default(), enforced_participation());
        let start = enforcement_start();
        let mut parent = eligible_neuron();
        confirm_until(&mut participation, &parent, start + 120 * DAY_MS);
        sync(
            &mut system,
            &mut participation,
            &mut parent,
            0,
            start + 40 * DAY_MS,
        );

        // Split off the confirmed neuron 41 days after the start: the maturity it
        // brings is not counted, and its gains count only once it is confirmed.
        let mut split = eligible_neuron();
        split.id = Some(NeuronId { id: vec![7; 32] });
        sync(
            &mut system,
            &mut participation,
            &mut split,
            5_000,
            start + 41 * DAY_MS,
        );
        assert_eq!(accumulated(&system, &split), 0);
        sync(
            &mut system,
            &mut participation,
            &mut parent,
            1_000,
            start + 42 * DAY_MS,
        );
        sync(
            &mut system,
            &mut participation,
            &mut split,
            6_000,
            start + 42 * DAY_MS,
        );
        assert_eq!(accumulated(&system, &parent), 1_000);
        assert_eq!(accumulated(&system, &split), 0);
        assert_eq!(participation.forfeited_maturity, 1_000);

        confirm_until(&mut participation, &split, start + 120 * DAY_MS);
        sync(
            &mut system,
            &mut participation,
            &mut split,
            6_500,
            start + 43 * DAY_MS,
        );
        assert_eq!(accumulated(&system, &split), 500);
    }
}
