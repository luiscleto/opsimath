//! Review cards: the one place that talks to the FSRS crate.

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveTime, Utc};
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
    start_s: f64,
    start_lr: DateTime<Utc>,
    rem: f64,
}

#[derive(Debug, Clone)]
pub struct ReviewCard {
    card: Card,
    day_credit: Option<DayCredit>,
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
        let utc = ts.with_timezone(&Utc);
        card.card = self.fsrs.next(card.card.clone(), utc, rating).card;
        card.day_credit = None;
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
        card.day_credit = None;
    }

    /// Weighted credit from a covering node: updates stability geometrically and
    /// `last_review` linearly toward a direct `good` pass, combining same-day credits
    /// via probabilistic union from the day's starting card state. Difficulty stays
    /// untouched, and `due` never moves earlier.
    pub fn credit(&self, card: &mut ReviewCard, ts: Time, weight: f64) {
        let w = weight.clamp(0.0, 1.0);
        if w <= 0.0 {
            return;
        }
        let utc = ts.with_timezone(&Utc);
        let day = ts.date_naive();
        let same_day = card.day_credit.as_ref().is_some_and(|c| c.day == day);
        let start_lr = if same_day {
            card.day_credit
                .as_ref()
                .map_or(card.card.last_review, |c| c.start_lr)
        } else {
            card.card.last_review
        };
        if utc <= start_lr {
            return;
        }
        let state = match &mut card.day_credit {
            Some(existing) if existing.day == day => existing,
            slot => slot.insert(DayCredit {
                day,
                start_s: card.card.stability,
                start_lr: card.card.last_review,
                rem: 1.0,
            }),
        };
        state.rem *= 1.0 - w;
        let w_eff = 1.0 - state.rem;
        let elapsed_secs = (utc - state.start_lr).num_seconds() as f64;
        let t_days = elapsed_secs / 86_400.0;
        let r = Parameters::forgetting_curve(t_days, state.start_s);
        let s_direct = self.parameters.next_recall_stability(
            card.card.difficulty,
            state.start_s,
            r,
            Rating::Good,
        );
        let s_new = state.start_s * (s_direct / state.start_s).powf(w_eff);
        let lr_new = state.start_lr + Duration::seconds((w_eff * elapsed_secs).round() as i64);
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
}
