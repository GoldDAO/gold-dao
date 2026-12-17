/*!
# Confirmation of participation (SNS proposal 428)

A neuron earns rewards only while it is confirmed. A confirmation covers calendar
quarters (UTC):

- A confirmation is valid until the end of the quarter in which it is made.
- A confirmation made in the last 14 days of a quarter also covers the next quarter.
- Launch rule: a confirmation made before the end of the quarter in which enforcement
  starts covers the quarter after it as well, so nobody has to confirm twice at launch.

When a confirmation expires, the share of a neuron's maturity gain that counts towards
rewards falls linearly from 100% to 0% over 28 days. A neuron that never confirmed
expires at the enforcement start.
*/

use candid::Principal;
use serde::{Deserialize, Serialize};
use sns_governance_canister::types::NeuronId;
use std::collections::BTreeMap;
use time::{Date, Month, OffsetDateTime};
use types::TimestampMillis;

pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Confirmations made this close to the end of a quarter also cover the next quarter.
pub const CONFIRMATION_WINDOW_MS: u64 = 14 * DAY_MS;
/// Time over which the counted share of the maturity gain falls from 100% to 0%.
pub const DECAY_PERIOD_MS: u64 = 28 * DAY_MS;
/// How far ahead an enforcement start can be set. A later one is most likely a wrong
/// value, and the launch rule would keep confirmations made before it valid for years.
pub const MAX_ENFORCEMENT_START_AHEAD_MS: u64 = 365 * DAY_MS;

#[derive(Serialize, Deserialize, Default)]
pub struct Participation {
    /// When unconfirmed neurons start to lose rewards. While `None`, every neuron
    /// earns as if it were confirmed.
    pub enforcement_start: Option<TimestampMillis>,
    pub confirmations: BTreeMap<NeuronId, Confirmation>,
    /// Maturity gain that did not count towards rewards because its neuron was not
    /// confirmed. Its share of the rewards went to the confirmed neurons.
    pub forfeited_maturity: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Confirmation {
    pub confirmed_until: TimestampMillis,
    pub confirmed_at: TimestampMillis,
    pub confirmed_by: Principal,
}

/// 100% in basis points.
pub const FULL_SHARE_BPS: u16 = 10_000;

impl Participation {
    /// Sets when unconfirmed neurons start to lose rewards. Passing the current value
    /// again is always accepted. Refused, because each is most likely a mistake:
    ///
    /// - a start in the past, which would cut the rewards of every unconfirmed neuron
    ///   at once, such as one in seconds instead of milliseconds;
    /// - a start more than `MAX_ENFORCEMENT_START_AHEAD_MS` ahead;
    /// - any change once the current start has passed, because neurons have been
    ///   losing rewards under it since.
    ///
    /// A new start applies to the confirmations made so far as if it had been set from
    /// the beginning: each one is valid until `confirmation_valid_until` of its latest
    /// confirmation under the new start. That is exact, because a later confirmation
    /// is never valid for a shorter time. So when the start is postponed, neurons that
    /// confirmed early don't lose rewards before those that confirm later.
    pub fn set_enforcement_start(
        &mut self,
        start: TimestampMillis,
        now: TimestampMillis,
    ) -> Result<(), String> {
        if self.enforcement_start == Some(start) {
            return Ok(());
        }
        if let Some(current) = self.enforcement_start {
            if current <= now {
                return Err(format!(
                    "participation enforcement started at {current} (now is {now}), so its \
                     start can no longer be changed"
                ));
            }
        }
        if start < now {
            return Err(format!(
                "participation_enforcement_start {start} is in the past (now is {now}). \
                 It is in milliseconds since the Unix epoch."
            ));
        }
        if start - now > MAX_ENFORCEMENT_START_AHEAD_MS {
            return Err(format!(
                "participation_enforcement_start {start} is more than a year ahead (now is \
                 {now}). It is in milliseconds since the Unix epoch."
            ));
        }

        self.enforcement_start = Some(start);
        for confirmation in self.confirmations.values_mut() {
            confirmation.confirmed_until =
                confirmation_valid_until(confirmation.confirmed_at, start);
        }
        Ok(())
    }

    /// Records that `caller` confirmed participation for `neuron_ids` at `now` and
    /// returns until when the confirmation is valid. A neuron that is already
    /// confirmed for longer keeps its date. Returns `None`, and records nothing,
    /// while no enforcement start is set.
    pub fn confirm(
        &mut self,
        neuron_ids: &[NeuronId],
        caller: Principal,
        now: TimestampMillis,
    ) -> Option<TimestampMillis> {
        let enforcement_start = self.enforcement_start?;
        let valid_until = confirmation_valid_until(now, enforcement_start);
        for neuron_id in neuron_ids {
            let confirmed_until = self
                .confirmations
                .get(neuron_id)
                .map_or(valid_until, |previous| {
                    previous.confirmed_until.max(valid_until)
                });
            self.confirmations.insert(
                neuron_id.clone(),
                Confirmation {
                    confirmed_until,
                    confirmed_at: now,
                    confirmed_by: caller,
                },
            );
        }
        Some(valid_until)
    }

    /// Returns when the neuron's rewards start to decay, or `None` while no
    /// enforcement start is set.
    pub fn expiry(&self, neuron_id: &NeuronId) -> Option<TimestampMillis> {
        let enforcement_start = self.enforcement_start?;
        let confirmed_until = self
            .confirmations
            .get(neuron_id)
            .map(|confirmation| confirmation.confirmed_until);
        Some(participation_expiry(confirmed_until, enforcement_start))
    }

    /// Returns the share of a maturity gain recorded at `now` that counts towards
    /// the neuron's rewards, in basis points.
    pub fn reward_share_bps(&self, neuron_id: &NeuronId, now: TimestampMillis) -> u16 {
        self.expiry(neuron_id).map_or(FULL_SHARE_BPS, |expiry| {
            // at most FULL_SHARE_BPS, so it fits in u16
            credited_maturity(FULL_SHARE_BPS as u64, now, expiry) as u16
        })
    }

    /// Returns the part of a neuron's maturity gain, recorded at `now`, that counts
    /// towards rewards, and adds the rest to `forfeited_maturity`.
    pub fn credit_maturity_gain(
        &mut self,
        neuron_id: &NeuronId,
        gain: u64,
        now: TimestampMillis,
    ) -> u64 {
        let Some(expiry) = self.expiry(neuron_id) else {
            return gain;
        };
        let credited = credited_maturity(gain, now, expiry);
        self.forfeited_maturity = self.forfeited_maturity.saturating_add(gain - credited);
        credited
    }

    /// Drops the confirmations under which a neuron's rewards had fallen to zero by
    /// `now`, so the map doesn't keep every neuron that ever confirmed, and returns how
    /// many it dropped. Without its confirmation a neuron expires at the enforcement
    /// start, which is before the end of any confirmation, so its reward share at
    /// `now` and later stays zero.
    pub fn prune_expired(&mut self, now: TimestampMillis) -> usize {
        let before = self.confirmations.len();
        self.confirmations.retain(|_, confirmation| {
            confirmation.confirmed_until.saturating_add(DECAY_PERIOD_MS) > now
        });
        before - self.confirmations.len()
    }
}

/// Returns the end of the calendar quarter that contains `ts`, which is the first
/// millisecond of the next quarter (UTC).
///
/// Returns `TimestampMillis::MAX` for timestamps the calendar can't represent
/// (past the year 9999), so the result is never earlier than `ts`.
pub fn quarter_end(ts: TimestampMillis) -> TimestampMillis {
    let Ok(secs) = i64::try_from(ts / 1000) else {
        return TimestampMillis::MAX;
    };
    let Ok(datetime) = OffsetDateTime::from_unix_timestamp(secs) else {
        return TimestampMillis::MAX;
    };

    let quarter = (u8::from(datetime.month()) - 1) / 3; // 0..=3
    let (year, month) = if quarter == 3 {
        (datetime.year() + 1, Month::January)
    } else {
        // first month of the next quarter: April, July or October
        let Ok(month) = Month::try_from(quarter * 3 + 4) else {
            return TimestampMillis::MAX;
        };
        (datetime.year(), month)
    };

    Date::from_calendar_date(year, month, 1)
        .ok()
        .and_then(|date| u64::try_from(date.midnight().assume_utc().unix_timestamp()).ok())
        .and_then(|secs| secs.checked_mul(1000))
        .unwrap_or(TimestampMillis::MAX)
}

/// Returns how long a confirmation made at `now` stays valid.
pub fn confirmation_valid_until(
    now: TimestampMillis,
    enforcement_start: TimestampMillis,
) -> TimestampMillis {
    let enforcement_quarter_end = quarter_end(enforcement_start);
    if now < enforcement_quarter_end {
        return quarter_end(enforcement_quarter_end);
    }

    let current_quarter_end = quarter_end(now);
    if current_quarter_end.saturating_sub(now) <= CONFIRMATION_WINDOW_MS {
        quarter_end(current_quarter_end)
    } else {
        current_quarter_end
    }
}

/// Returns the moment from which a neuron's rewards start to decay.
pub fn participation_expiry(
    confirmed_until: Option<TimestampMillis>,
    enforcement_start: TimestampMillis,
) -> TimestampMillis {
    confirmed_until.unwrap_or(0).max(enforcement_start)
}

/// Returns the part of a maturity gain, recorded at `now`, that counts towards rewards.
pub fn credited_maturity(gain: u64, now: TimestampMillis, expiry: TimestampMillis) -> u64 {
    let late = now.saturating_sub(expiry);
    if late == 0 {
        return gain;
    }
    if late >= DECAY_PERIOD_MS {
        return 0;
    }
    let remaining = DECAY_PERIOD_MS - late;
    // gain * remaining / DECAY_PERIOD_MS <= gain, so it fits in u64
    ((gain as u128 * remaining as u128) / DECAY_PERIOD_MS as u128) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;
    use time::PrimitiveDateTime;

    fn ms(datetime: PrimitiveDateTime) -> TimestampMillis {
        (datetime.assume_utc().unix_timestamp() as u64) * 1000
    }

    #[test]
    fn quarter_end_for_each_quarter() {
        assert_eq!(
            quarter_end(ms(datetime!(2027-01-01 00:00))),
            ms(datetime!(2027-04-01 00:00))
        );
        assert_eq!(
            quarter_end(ms(datetime!(2027-03-31 23:59:59)) + 999),
            ms(datetime!(2027-04-01 00:00))
        );
        assert_eq!(
            quarter_end(ms(datetime!(2027-04-01 00:00))),
            ms(datetime!(2027-07-01 00:00))
        );
        assert_eq!(
            quarter_end(ms(datetime!(2027-08-15 12:00))),
            ms(datetime!(2027-10-01 00:00))
        );
        assert_eq!(
            quarter_end(ms(datetime!(2027-12-31 23:59))),
            ms(datetime!(2028-01-01 00:00))
        );
    }

    #[test]
    fn quarter_end_in_a_leap_year() {
        assert_eq!(
            quarter_end(ms(datetime!(2028-02-29 10:00))),
            ms(datetime!(2028-04-01 00:00))
        );
    }

    #[test]
    fn quarter_end_beyond_the_calendar_saturates() {
        assert_eq!(quarter_end(TimestampMillis::MAX), TimestampMillis::MAX);
        assert_eq!(
            quarter_end(ms(datetime!(9999-12-31 00:00))),
            TimestampMillis::MAX
        );
    }

    const ENFORCEMENT_START: PrimitiveDateTime = datetime!(2027-03-01 00:00);

    #[test]
    fn confirmation_outside_the_window_covers_the_current_quarter() {
        assert_eq!(
            confirmation_valid_until(ms(datetime!(2027-05-10 08:00)), ms(ENFORCEMENT_START)),
            ms(datetime!(2027-07-01 00:00))
        );
    }

    #[test]
    fn window_opens_14_days_before_the_quarter_ends() {
        let window_start = ms(datetime!(2027-06-17 00:00));
        assert_eq!(
            confirmation_valid_until(window_start - 1, ms(ENFORCEMENT_START)),
            ms(datetime!(2027-07-01 00:00))
        );
        assert_eq!(
            confirmation_valid_until(window_start, ms(ENFORCEMENT_START)),
            ms(datetime!(2027-10-01 00:00))
        );
        assert_eq!(
            confirmation_valid_until(ms(datetime!(2027-07-01 00:00)) - 1, ms(ENFORCEMENT_START)),
            ms(datetime!(2027-10-01 00:00))
        );
    }

    #[test]
    fn window_at_the_end_of_the_year() {
        assert_eq!(
            confirmation_valid_until(ms(datetime!(2027-12-18 00:00)), ms(ENFORCEMENT_START)),
            ms(datetime!(2028-04-01 00:00))
        );
        assert_eq!(
            confirmation_valid_until(ms(datetime!(2027-12-17 23:59)), ms(ENFORCEMENT_START)),
            ms(datetime!(2028-01-01 00:00))
        );
    }

    #[test]
    fn launch_confirmations_cover_the_quarter_after_enforcement() {
        let end_of_q2 = ms(datetime!(2027-07-01 00:00));
        // before the enforcement quarter, before enforcement, after enforcement
        for confirmed_at in [
            datetime!(2026-12-20 10:00),
            datetime!(2027-01-25 10:00),
            datetime!(2027-03-10 10:00),
        ] {
            assert_eq!(
                confirmation_valid_until(ms(confirmed_at), ms(ENFORCEMENT_START)),
                end_of_q2,
                "confirmed at {confirmed_at}"
            );
        }
        assert_eq!(
            confirmation_valid_until(ms(datetime!(2027-04-01 00:00)) - 1, ms(ENFORCEMENT_START)),
            end_of_q2
        );
        // the first moment of Q2 follows the normal rule again
        assert_eq!(
            confirmation_valid_until(ms(datetime!(2027-04-01 00:00)), ms(ENFORCEMENT_START)),
            end_of_q2
        );
        assert_eq!(
            confirmation_valid_until(ms(datetime!(2027-06-20 00:00)), ms(ENFORCEMENT_START)),
            ms(datetime!(2027-10-01 00:00))
        );
    }

    #[test]
    fn expiry_is_never_before_enforcement_start() {
        let start = ms(ENFORCEMENT_START);
        assert_eq!(participation_expiry(None, start), start);
        assert_eq!(participation_expiry(Some(start - DAY_MS), start), start);
        assert_eq!(
            participation_expiry(Some(start + 90 * DAY_MS), start),
            start + 90 * DAY_MS
        );
    }

    #[test]
    fn full_credit_until_expiry() {
        let expiry = ms(datetime!(2027-07-01 00:00));
        assert_eq!(credited_maturity(1_000, expiry - DAY_MS, expiry), 1_000);
        assert_eq!(credited_maturity(1_000, expiry, expiry), 1_000);
    }

    #[test]
    fn credit_falls_linearly_over_28_days() {
        let expiry = ms(datetime!(2027-07-01 00:00));
        assert_eq!(credited_maturity(1_000, expiry + 7 * DAY_MS, expiry), 750);
        assert_eq!(credited_maturity(1_000, expiry + 14 * DAY_MS, expiry), 500);
        assert_eq!(credited_maturity(1_000, expiry + 21 * DAY_MS, expiry), 250);
        assert_eq!(
            credited_maturity(1_000, expiry + 28 * DAY_MS - 1, expiry),
            0
        );
        assert_eq!(credited_maturity(1_000, expiry + 28 * DAY_MS, expiry), 0);
        assert_eq!(credited_maturity(1_000, expiry + 400 * DAY_MS, expiry), 0);
    }

    #[test]
    fn credit_does_not_overflow() {
        let expiry = ms(datetime!(2027-07-01 00:00));
        assert_eq!(
            credited_maturity(u64::MAX, expiry + 14 * DAY_MS, expiry),
            u64::MAX / 2
        );
    }

    fn neuron_id(byte: u8) -> NeuronId {
        NeuronId { id: vec![byte; 32] }
    }

    fn caller() -> Principal {
        Principal::from_text("2vxsx-fae").unwrap()
    }

    fn enforced() -> Participation {
        Participation {
            enforcement_start: Some(ms(ENFORCEMENT_START)),
            ..Default::default()
        }
    }

    #[test]
    fn confirm_does_nothing_without_enforcement() {
        let mut participation = Participation::default();
        let now = ms(datetime!(2027-01-20 10:00));

        assert_eq!(participation.confirm(&[neuron_id(1)], caller(), now), None);
        assert!(participation.confirmations.is_empty());
        assert_eq!(participation.expiry(&neuron_id(1)), None);
        assert_eq!(
            participation.reward_share_bps(&neuron_id(1), now),
            FULL_SHARE_BPS
        );
    }

    #[test]
    fn confirm_records_every_neuron() {
        let mut participation = enforced();
        let now = ms(datetime!(2027-05-10 10:00));
        let end_of_q2 = ms(datetime!(2027-07-01 00:00));

        let valid_until = participation.confirm(&[neuron_id(1), neuron_id(2)], caller(), now);

        assert_eq!(valid_until, Some(end_of_q2));
        for id in [neuron_id(1), neuron_id(2)] {
            assert_eq!(
                participation.confirmations[&id],
                Confirmation {
                    confirmed_until: end_of_q2,
                    confirmed_at: now,
                    confirmed_by: caller(),
                }
            );
            assert_eq!(participation.expiry(&id), Some(end_of_q2));
        }
    }

    #[test]
    fn confirm_keeps_a_later_date() {
        let mut participation = enforced();
        let later = ms(datetime!(2027-10-01 00:00));
        participation.confirmations.insert(
            neuron_id(1),
            Confirmation {
                confirmed_until: later,
                confirmed_at: ms(datetime!(2027-06-20 00:00)),
                confirmed_by: caller(),
            },
        );

        let valid_until =
            participation.confirm(&[neuron_id(1)], caller(), ms(datetime!(2027-05-10 10:00)));

        assert_eq!(valid_until, Some(ms(datetime!(2027-07-01 00:00))));
        assert_eq!(
            participation.confirmations[&neuron_id(1)].confirmed_until,
            later
        );
    }

    #[test]
    fn confirming_again_in_the_window_extends_the_date() {
        let mut participation = enforced();
        let (end_of_q2, end_of_q3) = (
            ms(datetime!(2027-07-01 00:00)),
            ms(datetime!(2027-10-01 00:00)),
        );
        participation.confirm(&[neuron_id(1)], caller(), ms(datetime!(2027-05-10 10:00)));
        assert_eq!(participation.expiry(&neuron_id(1)), Some(end_of_q2));

        // Before the window a second confirmation changes nothing.
        participation.confirm(&[neuron_id(1)], caller(), ms(datetime!(2027-06-10 10:00)));
        assert_eq!(participation.expiry(&neuron_id(1)), Some(end_of_q2));

        // In the last 14 days of Q2 it runs until the end of Q3.
        let renewed_at = ms(datetime!(2027-06-20 10:00));
        participation.confirm(&[neuron_id(1)], caller(), renewed_at);
        assert_eq!(
            participation.confirmations[&neuron_id(1)],
            Confirmation {
                confirmed_until: end_of_q3,
                confirmed_at: renewed_at,
                confirmed_by: caller(),
            }
        );
        assert_eq!(
            participation.reward_share_bps(&neuron_id(1), end_of_q2 + 14 * DAY_MS),
            FULL_SHARE_BPS
        );
    }

    #[test]
    fn reward_share_follows_the_decay() {
        let mut participation = enforced();
        let start = ms(ENFORCEMENT_START);

        assert_eq!(
            participation.reward_share_bps(&neuron_id(1), start - DAY_MS),
            10_000
        );
        assert_eq!(
            participation.reward_share_bps(&neuron_id(1), start + 7 * DAY_MS),
            7_500
        );
        assert_eq!(
            participation.reward_share_bps(&neuron_id(1), start + 28 * DAY_MS),
            0
        );

        participation.confirm(&[neuron_id(1)], caller(), start + 28 * DAY_MS);
        assert_eq!(
            participation.reward_share_bps(&neuron_id(1), start + 28 * DAY_MS),
            10_000
        );
    }

    #[test]
    fn enforcement_start_must_not_be_in_the_past() {
        let mut participation = Participation::default();
        let now = ms(datetime!(2027-01-20 10:00));
        let start = ms(ENFORCEMENT_START);

        // in seconds instead of milliseconds, so in January 1970
        assert!(participation
            .set_enforcement_start(start / 1000, now)
            .is_err());
        assert!(participation.set_enforcement_start(now - 1, now).is_err());
        assert_eq!(participation.enforcement_start, None);

        assert_eq!(participation.set_enforcement_start(start, now), Ok(()));
        assert_eq!(participation.enforcement_start, Some(start));

        // passing the same value again after it has passed is fine
        assert_eq!(
            participation.set_enforcement_start(start, start + DAY_MS),
            Ok(())
        );
        assert!(participation
            .set_enforcement_start(start - DAY_MS, start + DAY_MS)
            .is_err());
        assert_eq!(participation.enforcement_start, Some(start));
    }

    #[test]
    fn enforcement_start_must_be_within_a_year() {
        let mut participation = Participation::default();
        let now = ms(datetime!(2027-01-20 10:00));

        // a typo with one digit too many in the year 2027, still 13 digits
        assert!(participation
            .set_enforcement_start(1_903_859_200_000, now)
            .is_err());
        assert!(participation
            .set_enforcement_start(now + MAX_ENFORCEMENT_START_AHEAD_MS + 1, now)
            .is_err());
        assert_eq!(participation.enforcement_start, None);

        assert_eq!(
            participation.set_enforcement_start(now + MAX_ENFORCEMENT_START_AHEAD_MS, now),
            Ok(())
        );
    }

    #[test]
    fn a_start_that_has_passed_cannot_be_moved() {
        let mut participation = enforced();
        let start = ms(ENFORCEMENT_START);

        let error = participation
            .set_enforcement_start(start + 90 * DAY_MS, start + DAY_MS)
            .unwrap_err();
        assert!(error.contains("can no longer be changed"), "{error}");
        assert!(participation
            .set_enforcement_start(start + 90 * DAY_MS, start)
            .is_err());
        assert_eq!(participation.enforcement_start, Some(start));
    }

    #[test]
    fn a_new_start_applies_to_earlier_confirmations() {
        let mut participation = enforced();
        // Confirmed in Q1 under the start of 1 March: valid until the end of Q2.
        participation.confirm(&[neuron_id(1)], caller(), ms(datetime!(2027-01-20 10:00)));
        assert_eq!(
            participation.expiry(&neuron_id(1)),
            Some(ms(datetime!(2027-07-01 00:00)))
        );

        // Postponed to 1 September: a confirmation before the end of Q3 is valid until
        // the end of Q4, the earlier one as well as one made after the change.
        participation
            .set_enforcement_start(
                ms(datetime!(2027-09-01 00:00)),
                ms(datetime!(2027-02-01 00:00)),
            )
            .unwrap();
        participation.confirm(&[neuron_id(2)], caller(), ms(datetime!(2027-02-10 10:00)));
        for id in [neuron_id(1), neuron_id(2)] {
            assert_eq!(
                participation.confirmations[&id].confirmed_until,
                ms(datetime!(2028-01-01 00:00))
            );
        }

        // Brought forward to 15 March: back to the end of Q2 for both.
        participation
            .set_enforcement_start(
                ms(datetime!(2027-03-15 00:00)),
                ms(datetime!(2027-02-20 00:00)),
            )
            .unwrap();
        for id in [neuron_id(1), neuron_id(2)] {
            assert_eq!(
                participation.confirmations[&id].confirmed_until,
                ms(datetime!(2027-07-01 00:00))
            );
        }
    }

    #[test]
    fn pruning_drops_only_confirmations_that_no_longer_earn() {
        let mut participation = enforced();
        let end_of_q2 = ms(datetime!(2027-07-01 00:00));
        let end_of_q3 = ms(datetime!(2027-10-01 00:00));
        // Valid until the end of Q2 (launch rule) and until the end of Q3.
        participation.confirm(&[neuron_id(1)], caller(), ms(datetime!(2027-01-20 10:00)));
        participation.confirm(&[neuron_id(2)], caller(), ms(datetime!(2027-08-01 10:00)));
        let ids = [neuron_id(1), neuron_id(2), neuron_id(3)];
        let shares = |participation: &Participation, now: TimestampMillis| {
            let later = [now, now + DAY_MS, now + 400 * DAY_MS];
            ids.iter()
                .flat_map(|id| later.map(|t| participation.reward_share_bps(id, t)))
                .collect::<Vec<u16>>()
        };

        // Still decaying: nothing is dropped.
        let now = end_of_q2 + DECAY_PERIOD_MS - 1;
        assert_eq!(participation.prune_expired(now), 0);

        // The first confirmation earns nothing any more and goes; the shares don't change.
        let now = end_of_q2 + DECAY_PERIOD_MS;
        let before = shares(&participation, now);
        assert_eq!(participation.prune_expired(now), 1);
        assert_eq!(shares(&participation, now), before);
        assert!(!participation.confirmations.contains_key(&neuron_id(1)));
        assert_eq!(
            participation.reward_share_bps(&neuron_id(2), now),
            FULL_SHARE_BPS
        );

        let now = end_of_q3 + DECAY_PERIOD_MS;
        let before = shares(&participation, now);
        assert_eq!(participation.prune_expired(now), 1);
        assert_eq!(shares(&participation, now), before);
        assert!(participation.confirmations.is_empty());
    }
}
