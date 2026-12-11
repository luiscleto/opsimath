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
pub struct ReviewCard {
    card: Card,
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
        let mut card = ReviewCard { card: blank };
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
        let utc = ts.with_timezone(&Utc);
        card.card = self.fsrs.next(card.card.clone(), utc, rating).card;
    }

    /// Resets a card after a tutor went over the lesson: keeps difficulty, reps, lapses
    /// and state, caps stability at a fresh card's initial stability, and restarts spacing
    /// from `ts`.
    pub fn reset(&self, card: &mut ReviewCard, ts: Time) {
        let s0 = self.parameters.init_stability(Rating::Good);
        let stability = card.card.stability.min(s0);
        let days = (self.parameters.next_interval(stability, 0).round() as i64).max(1);
        let utc = ts.with_timezone(&Utc);
        card.card.stability = stability;
        card.card.last_review = utc;
        card.card.scheduled_days = days;
        card.card.due = utc + Duration::days(days);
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

    /// The crate's FSRS-4.5 forgetting curve, counted in whole days since the last rating.
    pub fn retrievability(&self, now: Time) -> f64 {
        self.card.get_retrievability(now.with_timezone(&Utc))
    }

    /// Credit from a node that covers this one: push the due date out to at least
    /// `ts + weight * interval`. Stability and difficulty stay as they are.
    pub fn credit(&mut self, ts: Time, weight: f64) {
        let seconds = (weight * self.card.scheduled_days as f64 * 86_400.0).round() as i64;
        let candidate = ts.with_timezone(&Utc) + Duration::seconds(seconds);
        if candidate > self.card.due {
            self.card.due = candidate;
        }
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
        };
        let utc = *at("2026-11-01T00:00:00+00:00").offset();
        assert_eq!(card.opens(utc), at("2026-11-05T00:00:00+00:00"));
    }

    #[test]
    fn credit_only_moves_the_due_date_later() {
        let scheduler = Scheduler::new(0.9);
        let mut card = scheduler.start(at("2026-11-01T10:00:00+00:00"));
        let stability = card.stability();
        card.credit(at("2026-11-03T10:00:00+00:00"), 0.5);
        assert_eq!(card.due(), at("2026-11-04T22:00:00+00:00"));
        card.credit(at("2026-11-03T10:00:00+00:00"), 0.1);
        assert_eq!(card.due(), at("2026-11-04T22:00:00+00:00"));
        assert_eq!(card.stability(), stability);
        assert_eq!(card.interval_days(), 3);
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
}
