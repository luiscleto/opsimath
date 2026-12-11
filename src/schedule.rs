//! Review cards: the one place that talks to the FSRS crate.

use chrono::{Duration, FixedOffset, NaiveDate, NaiveTime, Utc};
use rs_fsrs::{Card, FSRS, Parameters, Rating};

use crate::clock::Time;
use crate::evidence::Grade;

pub struct Scheduler {
    parameters: Parameters,
    fsrs: FSRS,
}

#[derive(Debug, Clone)]
struct DayCredit {
    day: NaiveDate,
    start_card: Card,
    rem: f64,
}

#[derive(Debug, Clone)]
pub struct ReviewCard {
    card: Card,
    day_credit: Option<DayCredit>,
    last_direct_day: Option<NaiveDate>,
}

impl Scheduler {
    pub fn new(retention: f64) -> Scheduler {
        // Evidence arrives days apart, so the crate's minute-long learning steps would only
        // make every new card due again within the hour. The long-term scheduler gives day
        // intervals from the first rating.
        let parameters = Parameters {
            request_retention: retention,
            enable_short_term: false,
            ..Parameters::default()
        };
        Scheduler {
            fsrs: FSRS::new(parameters.clone()),
            parameters,
        }
    }

    /// A new card whose first rating is `good` at `ts`.
    pub fn start(&self, ts: Time) -> ReviewCard {
        let utc = ts.with_timezone(&Utc);
        let blank = Card {
            due: utc,
            last_review: utc,
            ..Card::default()
        };
        let mut card = ReviewCard {
            card: blank,
            day_credit: None,
            last_direct_day: None,
        };
        self.rate(&mut card, Grade::Good, ts);
        card
    }

    pub fn rate(&self, card: &mut ReviewCard, grade: Grade, ts: Time) {
        let rating = match grade {
            Grade::Again => Rating::Again,
            Grade::Hard => Rating::Hard,
            Grade::Good => Rating::Good,
            Grade::Easy => Rating::Easy,
        };
        let day = ts.date_naive();
        if let Some(dc) = card.day_credit.take()
            && dc.day == day
        {
            card.card = dc.start_card;
        }
        let utc = ts.with_timezone(&Utc);
        card.card = self.fsrs.next(card.card.clone(), utc, rating).card;
        card.last_direct_day = Some(day);
    }

    /// Resets a card after a tutor went over the lesson: keeps difficulty, reps, lapses
    /// and state, caps stability at a fresh card's initial stability, and restarts spacing
    /// from `ts`.
    pub fn reset(&self, card: &mut ReviewCard, ts: Time) {
        let day = ts.date_naive();
        if let Some(dc) = card.day_credit.take()
            && dc.day == day
        {
            card.card = dc.start_card;
        }
        let s0 = self.parameters.init_stability(Rating::Good);
        let stability = card.card.stability.min(s0);
        let days = (self.parameters.next_interval(stability, 0).round() as i64).max(1);
        let utc = ts.with_timezone(&Utc);
        card.card.stability = stability;
        card.card.last_review = utc;
        card.card.scheduled_days = days;
        card.card.due = utc + Duration::days(days);
        card.last_direct_day = Some(day);
    }

    /// Weighted credit from a covering node: updates stability geometrically and
    /// `last_review` linearly toward a direct `good` pass, combining same-day credits
    /// via probabilistic union from the day's starting card state. Elapsed time is
    /// measured in whole days as `rate` does; credit on a day already directly rated does
    /// nothing. Difficulty stays untouched, and `due` never moves earlier.
    pub fn credit(&self, card: &mut ReviewCard, ts: Time, weight: f64) {
        let w = weight.clamp(0.0, 1.0);
        if w <= 0.0 {
            return;
        }
        let day = ts.date_naive();
        if card.last_direct_day == Some(day) {
            return;
        }
        let utc = ts.with_timezone(&Utc);
        let start_lr = card
            .day_credit
            .as_ref()
            .filter(|c| c.day == day)
            .map_or(card.card.last_review, |c| c.start_card.last_review);
        if (utc - start_lr).num_days() <= 0 {
            return;
        }
        let state = match &mut card.day_credit {
            Some(existing) if existing.day == day => existing,
            slot => slot.insert(DayCredit {
                day,
                start_card: card.card.clone(),
                rem: 1.0,
            }),
        };
        state.rem *= 1.0 - w;
        let w_eff = 1.0 - state.rem;
        let direct = self
            .fsrs
            .next(state.start_card.clone(), utc, Rating::Good)
            .card;
        let start_s = state.start_card.stability;
        let s_new = start_s * (direct.stability / start_s).powf(w_eff);
        let elapsed_secs = (utc - state.start_card.last_review).num_seconds() as f64;
        let lr_new =
            state.start_card.last_review + Duration::seconds((w_eff * elapsed_secs).round() as i64);
        let scheduled_days = (self.parameters.next_interval(s_new, 0).round() as i64).max(1);
        let candidate_due = lr_new + Duration::days(scheduled_days);
        card.card.stability = s_new;
        card.card.last_review = lr_new;
        card.card.scheduled_days = scheduled_days;
        if candidate_due > card.card.due {
            card.card.due = candidate_due;
        }
    }
}

impl ReviewCard {
    pub fn due(&self) -> Time {
        self.card.due.fixed_offset()
    }

    /// When the review can be taken: from the start of the day the card falls due, in
    /// `offset`, as sessions and surfaces name reviews by their day. Never on the day of the
    /// last rating.
    pub fn opens(&self, offset: FixedOffset) -> Time {
        let due_day = self.card.due.with_timezone(&offset).date_naive();
        let rated_day = self.card.last_review.with_timezone(&offset).date_naive();
        let day = due_day.max(rated_day.succ_opt().unwrap_or(NaiveDate::MAX));
        let midnight = day.and_time(NaiveTime::MIN);
        let utc = midnight - Duration::seconds(i64::from(offset.local_minus_utc()));
        Time::from_naive_utc_and_offset(utc, offset)
    }

    pub fn interval_days(&self) -> i64 {
        self.card.scheduled_days
    }

    pub fn stability(&self) -> f64 {
        self.card.stability
    }

    pub fn difficulty(&self) -> f64 {
        self.card.difficulty
    }

    /// The crate's FSRS-4.5 forgetting curve, counted in whole days since the last rating.
    pub fn retrievability(&self, now: Time) -> f64 {
        self.card.get_retrievability(now.with_timezone(&Utc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn at(text: &str) -> Time {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    #[test]
    fn a_new_card_is_due_in_days() {
        let scheduler = Scheduler::new(0.9);
        let card = scheduler.start(at("2026-11-01T10:00:00+00:00"));
        assert_eq!(card.interval_days(), 3);
        assert_eq!(card.due(), at("2026-11-04T10:00:00+00:00"));
        assert!((card.retrievability(at("2026-11-01T10:00:00+00:00")) - 1.0).abs() < 1e-9);
        assert!(card.retrievability(at("2026-11-04T10:00:00+00:00")) > 0.85);
    }

    #[test]
    fn ratings_apply_in_order() {
        let scheduler = Scheduler::new(0.9);
        let mut card = scheduler.start(at("2026-11-01T10:00:00+00:00"));
        scheduler.rate(&mut card, Grade::Good, at("2026-11-04T10:00:00+00:00"));
        let after_good = card.interval_days();
        assert!(after_good > 3);
        scheduler.rate(&mut card, Grade::Again, at("2026-11-20T10:00:00+00:00"));
        assert!(card.interval_days() < after_good);
        assert!(card.due() > at("2026-11-20T10:00:00+00:00"));
    }

    #[test]
    fn a_review_opens_at_the_start_of_its_day_in_the_offset_given() {
        let scheduler = Scheduler::new(0.9);
        let card = scheduler.start(at("2026-11-01T10:00:00+00:00"));
        assert_eq!(card.due(), at("2026-11-04T10:00:00+00:00"));
        let utc = *at("2026-11-01T00:00:00+00:00").offset();
        assert_eq!(card.opens(utc), at("2026-11-04T00:00:00+00:00"));
        let east = *at("2026-11-01T00:00:00+02:00").offset();
        assert_eq!(card.opens(east), at("2026-11-04T00:00:00+02:00"));
        let west = *at("2026-11-01T00:00:00-11:00").offset();
        assert_eq!(card.opens(west), at("2026-11-03T00:00:00-11:00"));
    }

    #[test]
    fn a_review_never_opens_on_the_day_the_card_was_rated() {
        let card = ReviewCard {
            card: Card {
                last_review: at("2026-11-04T01:00:00+00:00").with_timezone(&Utc),
                due: at("2026-11-04T20:00:00+00:00").with_timezone(&Utc),
                ..Card::default()
            },
            day_credit: None,
            last_direct_day: None,
        };
        let utc = *at("2026-11-01T00:00:00+00:00").offset();
        assert_eq!(card.opens(utc), at("2026-11-05T00:00:00+00:00"));
    }

    #[test]
    fn weighted_credit_stays_strictly_below_direct_passes_and_unions_same_day() {
        let scheduler = Scheduler::new(0.8);
        let t0 = at("2026-11-01T10:00:00+00:00");
        let t1 = at("2026-11-09T10:00:00+00:00");

        // Single credit (w < 1) stays strictly below a direct Good pass.
        let mut credited = scheduler.start(t0);
        let mut direct = credited.clone();
        let difficulty = credited.card.difficulty;
        scheduler.credit(&mut credited, t1, 0.5);
        scheduler.rate(&mut direct, Grade::Good, t1);
        assert!(credited.stability() > scheduler.start(t0).stability());
        assert!(credited.stability() < direct.stability());
        assert!(credited.card.last_review < direct.card.last_review);
        assert!(credited.due() < direct.due());
        assert_eq!(credited.card.difficulty, difficulty);

        // 10 same-day 0.5 credits still stay strictly below 1 direct Good pass.
        let mut burst = scheduler.start(t0);
        for _ in 0..10 {
            scheduler.credit(&mut burst, t1, 0.5);
        }
        assert!(burst.stability() < direct.stability());
        assert!(burst.card.last_review < direct.card.last_review);
        assert!(burst.due() <= direct.due());

        // Multi-day credits stay strictly below direct Good passes on those same days.
        let mut multi_credit = scheduler.start(t0);
        let mut multi_direct = scheduler.start(t0);
        for day in [5, 15, 30, 50] {
            let ts = t0 + Duration::days(day);
            scheduler.credit(&mut multi_credit, ts, 0.5);
            scheduler.rate(&mut multi_direct, Grade::Good, ts);
        }
        assert!(multi_credit.stability() < multi_direct.stability());

        // A small 0.2 credit on a 60-day-overdue card leaves it due and fading.
        let mut overdue = scheduler.start(t0);
        let t60 = t0 + Duration::days(60);
        scheduler.credit(&mut overdue, t60, 0.2);
        let utc = *t60.offset();
        assert!(overdue.opens(utc) <= t60, "card must stay due");
        assert!(
            overdue.retrievability(t60) < 0.6,
            "card must stay fading: R={}",
            overdue.retrievability(t60)
        );

        // Direct rate() and reset() clear the same-day credit accumulator.
        let mut cleared = scheduler.start(t0);
        scheduler.credit(&mut cleared, t1, 0.5);
        assert!(cleared.day_credit.is_some());
        scheduler.rate(&mut cleared, Grade::Good, t1);
        assert!(cleared.day_credit.is_none());
        let t2 = t1 + Duration::days(10);
        scheduler.credit(&mut cleared, t2, 0.5);
        assert!(cleared.day_credit.is_some());
        scheduler.reset(&mut cleared, t2);
        assert!(cleared.day_credit.is_none());
    }

    #[test]
    fn reset_caps_stability_at_s0_and_keeps_difficulty_and_lower_stability() {
        let scheduler = Scheduler::new(0.8);
        let mut card = scheduler.start(at("2026-11-01T10:00:00+00:00"));
        let s0 = card.stability();
        scheduler.rate(&mut card, Grade::Good, at("2026-11-09T10:00:00+00:00"));
        scheduler.rate(&mut card, Grade::Good, at("2026-11-30T10:00:00+00:00"));
        assert!(card.stability() > s0 * 3.0);
        let difficulty = card.card.difficulty;
        let reps = card.card.reps;
        let lapses = card.card.lapses;
        let state = card.card.state;

        let ts = at("2026-12-10T10:00:00+00:00");
        scheduler.reset(&mut card, ts);
        assert!((card.stability() - s0).abs() < 1e-9);
        assert_eq!(card.card.difficulty, difficulty);
        assert_eq!(card.card.reps, reps);
        assert_eq!(card.card.lapses, lapses);
        assert_eq!(card.card.state, state);
        assert_eq!(card.due(), ts + Duration::days(card.interval_days()));
        assert!(card.interval_days() >= 1);

        // A card already below S0 after a lapse keeps its lower stability.
        scheduler.rate(&mut card, Grade::Again, at("2026-12-18T10:00:00+00:00"));
        let low = card.stability();
        assert!(low < s0, "expected lapsed stability {low} < {s0}");
        let ts2 = at("2026-12-19T10:00:00+00:00");
        scheduler.reset(&mut card, ts2);
        assert!((card.stability() - low).abs() < 1e-9);
        assert_eq!(card.due(), ts2 + Duration::days(card.interval_days()));
    }

    #[test]
    fn reset_restores_pre_credit_card_on_same_day() {
        let scheduler = Scheduler::new(0.8);
        let t0 = at("2026-11-01T10:00:00+00:00");
        let mut reset_only = scheduler.start(t0);
        scheduler.rate(
            &mut reset_only,
            Grade::Again,
            at("2026-11-10T10:00:00+00:00"),
        );
        let lapsed = reset_only.stability();

        let mut credited_then_reset = reset_only.clone();
        scheduler.credit(
            &mut credited_then_reset,
            at("2026-11-20T09:00:00+00:00"),
            0.75,
        );
        assert!(
            credited_then_reset.stability() > lapsed,
            "credit should lift lapsed stability before reset"
        );

        let reset_ts = at("2026-11-20T11:00:00+00:00");
        scheduler.reset(&mut reset_only, reset_ts);
        scheduler.reset(&mut credited_then_reset, reset_ts);

        assert!(
            (credited_then_reset.stability() - reset_only.stability()).abs() < 1e-9,
            "credit->reset S {} != reset S {}",
            credited_then_reset.stability(),
            reset_only.stability()
        );
        assert_eq!(credited_then_reset.due(), reset_only.due());
    }

    #[test]
    fn credit_and_direct_rate_never_beat_or_distort_each_other_at_fractional_days() {
        let scheduler = Scheduler::new(0.8);
        let t0 = at("2026-11-01T00:00:00+00:00");
        let utc = *t0.offset();

        // Day 1 (23h after start) and Day 2 (47h after start): 0.75 credit never beats direct pass.
        for ts_str in ["2026-11-01T23:00:00+00:00", "2026-11-02T23:00:00+00:00"] {
            let ts = at(ts_str);
            let mut direct = scheduler.start(t0);
            scheduler.rate(&mut direct, Grade::Good, ts);
            let mut credited = scheduler.start(t0);
            scheduler.credit(&mut credited, ts, 0.75);
            assert!(
                credited.stability() <= direct.stability(),
                "{ts_str}: credited S {} > direct S {}",
                credited.stability(),
                direct.stability()
            );
            assert!(
                credited.opens(utc) <= direct.opens(utc),
                "{ts_str}: credited due {} > direct due {}",
                credited.opens(utc),
                direct.opens(utc)
            );
        }

        // Day 10 at 23:00Z: credit(1.0) and 10x credit(0.5) never beat direct pass at same time.
        let d10_23 = at("2026-11-11T23:00:00+00:00");
        let mut direct_10 = scheduler.start(t0);
        scheduler.rate(&mut direct_10, Grade::Good, d10_23);

        let mut credit_1 = scheduler.start(t0);
        scheduler.credit(&mut credit_1, d10_23, 1.0);
        assert!(credit_1.stability() <= direct_10.stability() + 1e-9);
        assert!(credit_1.opens(utc) <= direct_10.opens(utc));

        let mut burst = scheduler.start(t0);
        for _ in 0..10 {
            scheduler.credit(&mut burst, d10_23, 0.5);
        }
        assert!(burst.stability() < direct_10.stability());
        assert!(burst.opens(utc) <= direct_10.opens(utc));

        // Same-day credit -> direct equals direct alone (neither inflated nor penalized),
        // and same-day direct -> credit does nothing (on both Day 10 and Day 60 overdue).
        for (c_ts, r_ts, after_ts) in [
            (
                at("2026-11-11T09:00:00+00:00"),
                at("2026-11-11T10:00:00+00:00"),
                at("2026-11-11T21:00:00+00:00"),
            ),
            (
                at("2026-12-31T09:00:00+00:00"),
                at("2026-12-31T10:00:00+00:00"),
                at("2026-12-31T21:00:00+00:00"),
            ),
        ] {
            let mut direct_only = scheduler.start(t0);
            scheduler.rate(&mut direct_only, Grade::Good, r_ts);

            let mut credit_then_direct = scheduler.start(t0);
            scheduler.credit(&mut credit_then_direct, c_ts, 0.5);
            scheduler.rate(&mut credit_then_direct, Grade::Good, r_ts);
            assert!(
                (credit_then_direct.stability() - direct_only.stability()).abs() < 1e-9,
                "credit->direct S {} != direct S {}",
                credit_then_direct.stability(),
                direct_only.stability()
            );
            assert_eq!(credit_then_direct.opens(utc), direct_only.opens(utc));

            let mut direct_then_credit = scheduler.start(t0);
            scheduler.rate(&mut direct_then_credit, Grade::Good, r_ts);
            scheduler.credit(&mut direct_then_credit, after_ts, 0.8);
            assert!(
                (direct_then_credit.stability() - direct_only.stability()).abs() < 1e-9,
                "direct->credit S {} != direct S {}",
                direct_then_credit.stability(),
                direct_only.stability()
            );
            assert_eq!(direct_then_credit.opens(utc), direct_only.opens(utc));
        }
    }
}
