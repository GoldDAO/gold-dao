use crate::model::participation::{confirmation_valid_until, Participation, DECAY_PERIOD_MS};
use crate::state::read_state;
use ic_cdk::query;
use sns_governance_canister::types::NeuronId;
pub use sns_rewards_api_canister::get_participation_status::{
    Args as GetParticipationStatusArgs, Response as GetParticipationStatusResponse,
};
use sns_rewards_api_canister::get_participation_status::{NeuronParticipation, MAX_NEURON_IDS};
use types::TimestampMillis;
use utils::env::Environment;

#[query]
fn get_participation_status(args: GetParticipationStatusArgs) -> GetParticipationStatusResponse {
    if args.neuron_ids.len() > MAX_NEURON_IDS {
        ic_cdk::trap(format!(
            "get_participation_status accepts at most {MAX_NEURON_IDS} neuron IDs"
        ));
    }
    read_state(|state| {
        participation_status(&state.data.participation, args.neuron_ids, state.env.now())
    })
}

fn participation_status(
    participation: &Participation,
    neuron_ids: Vec<NeuronId>,
    now: TimestampMillis,
) -> GetParticipationStatusResponse {
    GetParticipationStatusResponse {
        now,
        enforcement_start: participation.enforcement_start,
        confirmation_valid_until: participation
            .enforcement_start
            .map(|enforcement_start| confirmation_valid_until(now, enforcement_start)),
        decay_period_ms: DECAY_PERIOD_MS,
        neurons: neuron_ids
            .into_iter()
            .map(|neuron_id| NeuronParticipation {
                confirmed_until: participation
                    .confirmations
                    .get(&neuron_id)
                    .map(|confirmation| confirmation.confirmed_until),
                expires_at: participation.expiry(&neuron_id),
                reward_share_bps: participation.reward_share_bps(&neuron_id, now),
                neuron_id,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::participation::DAY_MS;
    use candid::Principal;

    // 2027-03-01 00:00 UTC
    const ENFORCEMENT_START: TimestampMillis = 1_803_859_200_000;
    // 2027-07-01 00:00 UTC
    const END_OF_Q2: TimestampMillis = 1_814_400_000_000;

    #[test]
    fn status_before_enforcement_is_set() {
        let status = participation_status(
            &Participation::default(),
            vec![NeuronId { id: vec![1; 32] }],
            ENFORCEMENT_START,
        );

        assert_eq!(status.enforcement_start, None);
        assert_eq!(status.confirmation_valid_until, None);
        assert_eq!(
            status.neurons,
            vec![NeuronParticipation {
                neuron_id: NeuronId { id: vec![1; 32] },
                confirmed_until: None,
                expires_at: None,
                reward_share_bps: 10_000,
            }]
        );
    }

    #[test]
    fn status_of_a_confirmed_and_an_unconfirmed_neuron() {
        let mut participation = Participation {
            enforcement_start: Some(ENFORCEMENT_START),
            ..Default::default()
        };
        let (confirmed, unconfirmed) = (NeuronId { id: vec![1; 32] }, NeuronId { id: vec![2; 32] });
        participation.confirm(
            &[confirmed.clone()],
            Principal::from_slice(&[1]),
            ENFORCEMENT_START - DAY_MS,
        );
        let now = ENFORCEMENT_START + 7 * DAY_MS;

        let status = participation_status(
            &participation,
            vec![confirmed.clone(), unconfirmed.clone()],
            now,
        );

        assert_eq!(status.now, now);
        assert_eq!(status.enforcement_start, Some(ENFORCEMENT_START));
        assert_eq!(status.confirmation_valid_until, Some(END_OF_Q2));
        assert_eq!(status.decay_period_ms, 28 * DAY_MS);
        assert_eq!(
            status.neurons,
            vec![
                NeuronParticipation {
                    neuron_id: confirmed,
                    confirmed_until: Some(END_OF_Q2),
                    expires_at: Some(END_OF_Q2),
                    reward_share_bps: 10_000,
                },
                NeuronParticipation {
                    neuron_id: unconfirmed,
                    confirmed_until: None,
                    expires_at: Some(ENFORCEMENT_START),
                    reward_share_bps: 7_500,
                },
            ]
        );
    }
}
