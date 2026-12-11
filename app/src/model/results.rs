//! The results card of an examiner's run: what passed, how each level moved, what
//! examines it next, and where each result stands on appeal.

use chrono::{DateTime, Local};

use crate::views::{Graded, GradedResult, MapNode, NextExam, Role, Time, find_node};

use super::Views;
use super::chapters::{lesson_title, subject_title};
use super::words::{examined_title, level_words, on_day};

/// The results card of an examiner's run.
#[derive(Debug, Clone, PartialEq)]
pub struct Results {
    /// "Exam and two reviews".
    pub title: String,
    /// When its last grade was given.
    pub at: Time,
    pub outcomes: Vec<Outcome>,
}

impl Results {
    /// The id of the text that gives the reason of outcome `index`, apart from any other
    /// card's in the thread.
    pub fn reason_id(&self, index: usize) -> String {
        format!("result-{}-{index}", self.at.to_rfc3339())
    }

    /// What the box says once the learner starts one or more appeals there.
    pub fn appeal_drafted(count: usize, role: Role) -> Option<String> {
        match count {
            0 => None,
            1 => Some(format!(
                "Appeal drafted to the {}. Add your reason and press Enter to send.",
                role.name()
            )),
            n => Some(format!(
                "{n} appeals drafted to the {}. Add your reasons and press Enter to send.",
                role.name()
            )),
        }
    }
}

/// One graded lesson on the results card.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub title: String,
    /// It counts as passed, as graded or regraded on appeal.
    pub passed: bool,
    /// The dean set it aside on appeal: it counts for nothing.
    pub set_aside: bool,
    /// "exam · Rust".
    pub detail: String,
    /// The examiner's note on a grade that did not pass, when it left one.
    pub reason: Option<String>,
    /// How its level moved, said so a drop reads as plainly as a rise: "Down a level: from
    /// 4, can do alone, to 3, can do with help."
    pub level: Option<String>,
    /// What examines it next, or what it waits for.
    pub then: Option<String>,
    pub appeal: Appeal,
}

/// Where a result stands on appeal.
#[derive(Debug, Clone, PartialEq)]
pub enum Appeal {
    /// A pass, or a result that can no longer be appealed.
    None,
    /// It can be appealed: the words that start the appeal in the box.
    Open { draft: String },
    /// The dean has not ruled yet, or has, with the ruling in words and the reason.
    Filed {
        status: String,
        reason: Option<String>,
    },
}

/// The results card of `graded`.
pub(super) fn results(views: &Views, graded: &[&GradedResult], now: DateTime<Local>) -> Results {
    let count = |kind: Graded| graded.iter().filter(|r| r.kind == kind).count();
    let title = examined_title(
        count(Graded::Gate),
        count(Graded::Teach),
        count(Graded::Review),
    );
    let outcomes = graded
        .iter()
        .map(|result| outcome(views, result, now))
        .collect();
    Results {
        title,
        at: graded
            .iter()
            .map(|r| r.at)
            .max()
            .unwrap_or(now.fixed_offset()),
        outcomes,
    }
}

/// One graded lesson on the card, with where it stands on appeal.
pub(super) fn outcome(views: &Views, result: &GradedResult, now: DateTime<Local>) -> Outcome {
    let title = lesson_title(views, &result.node);
    let topic = result.node.split('/').next().unwrap_or("");
    let appeal = match result.appeal.as_deref() {
        Some("open") => Appeal::Filed {
            status: "Under appeal. The dean rules on it.".into(),
            reason: None,
        },
        Some(ruling) => Appeal::Filed {
            status: ruling_words(ruling).into(),
            reason: result.reason.clone(),
        },
        None if !result.passed && result.appealable => Appeal::Open {
            draft: format!(
                "I want to appeal the result of the {} on {title}: ",
                result.kind.name()
            ),
        },
        None => Appeal::None,
    };
    let (passed, set_aside) = counts_as(result);
    Outcome {
        detail: format!("{} · {}", result.kind.name(), subject_title(views, topic)),
        passed,
        set_aside,
        reason: result.note.clone().filter(|_| !passed && !set_aside),
        level: level_moved(result, find_node(views.map, &result.node)),
        then: result
            .next
            .as_ref()
            .and_then(|next| next_words(next, result, now)),
        appeal,
        title,
    }
}

/// Whether a result counts as passed, and whether it was set aside, after any ruling.
pub(super) fn counts_as(result: &GradedResult) -> (bool, bool) {
    match result.appeal.as_deref() {
        Some("regraded") => (true, false),
        Some("set-aside") => (false, true),
        _ => (result.passed, false),
    }
}

/// The dean's ruling on an appeal, in words.
pub(super) fn ruling_words(ruling: &str) -> &'static str {
    match ruling {
        "upheld" => "Appeal decided: the grade stands.",
        "regraded" => "Regraded: it counts as passed.",
        "set-aside" => "Set aside: it counts for nothing.",
        _ => "The dean has ruled.",
    }
}

/// How the lesson's level moved, by the engine's levels before and after, or the map's
/// level now without them. A level reads as its number and its words, as the learner
/// knows them.
fn level_moved(result: &GradedResult, node: Option<&MapNode>) -> Option<String> {
    let named = |level: u8| format!("{level}, {}", level_words(level));
    let after = result.level_after.or(node.map(|n| n.level))?;
    let Some(before) = result.level_before else {
        return Some(format!("Now at {}.", named(after)));
    };
    let steps = |by: u8| match by {
        1 => "a level".to_string(),
        2 => "two levels".to_string(),
        3 => "three levels".to_string(),
        _ => format!("{by} levels"),
    };
    Some(if after > before {
        format!(
            "Up {}: from {}, to {}.",
            steps(after - before),
            named(before),
            named(after)
        )
    } else if after < before {
        format!(
            "Down {}: from {}, to {}.",
            steps(before - after),
            named(before),
            named(after)
        )
    } else {
        format!("Still at {}.", named(after))
    })
}

/// What examines the lesson next, in words.
fn next_words(next: &NextExam, result: &GradedResult, now: DateTime<Local>) -> Option<String> {
    if next.after == "ruling" {
        return Some("It waits for the dean's ruling on the appeal.".into());
    }
    let kind = match next.kind.as_deref()? {
        "review" => Graded::Review,
        "gate" => Graded::Gate,
        "teach" => Graded::Teach,
        _ => return None,
    };
    let passed = counts_as(result).0;
    let again = kind == result.kind && !(kind == Graded::Review && passed);
    match next.after.as_str() {
        "date" => {
            let opens = next.opens?.with_timezone(&Local);
            if opens <= now {
                return Some(match (kind, again) {
                    (Graded::Review, false) => "The next review is open now.".to_string(),
                    (_, true) => format!("The {} is open again now.", kind.name()),
                    (_, false) => format!("The {} is open now.", kind.name()),
                });
            }
            let day = on_day(opens.date_naive(), now);
            Some(match (kind, again) {
                (Graded::Review, false) => format!("The next review opens {day}."),
                (_, true) => format!("The {} opens again {day}.", kind.name()),
                (_, false) => format!("The {} opens {day}.", kind.name()),
            })
        }
        "level" => {
            let level = level_words(next.level?);
            Some(if again {
                format!(
                    "The {} opens again once it is back at “{level}”.",
                    kind.name()
                )
            } else {
                format!("The {} opens once it is at “{level}”.", kind.name())
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chapters::chapter_key;
    use crate::model::fixtures::{
        at, exam_run, graded, labels, lesson_step, map_node, message, now, past, rows_of, rust_map,
        session, step, today, views,
    };
    use crate::model::rows::{Show, thread};
    use crate::model::{Landing, Recipient, Row, landing, recipient};
    use crate::views::{Kind, Message, Role, StepKind, StepStatus};
    use std::collections::HashSet;

    fn results_card(rows: &[Row]) -> Results {
        rows.iter()
            .rev()
            .find_map(|row| match row {
                Row::Results(card) => Some(card.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no results card in {:?}", labels(rows)))
    }

    #[test]
    fn a_run_that_stopped_examining_ends_on_its_results() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut plan = today(vec![
            step(StepKind::Reviews, StepStatus::Done, &["go/g1.1"], None),
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            lesson_step(),
        ]);
        plan.titles
            .insert("rust/r9.1".into(), "Recoverable errors with Result".into());
        plan.results = vec![
            graded(
                "go/g1.1",
                Graded::Review,
                true,
                "2026-11-24T17:06:30Z",
                "t2",
            ),
            graded(
                "rust/r9.1",
                Graded::Gate,
                false,
                "2026-11-24T17:11:00Z",
                "t2",
            ),
            graded(
                "rust/r9.1",
                Graded::Gate,
                false,
                "2026-11-24T09:00:00Z",
                "t9",
            ),
        ];
        let sessions = [examiner.clone()];
        let to = Recipient::Session(examiner.clone());
        let rows = rows_of(
            views(&messages, &sessions, Some(&plan)),
            &to,
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&rows),
            [
                "== Exam and a review",
                "m0",
                "m1",
                "m2",
                "m3",
                "m4",
                "results",
                "m5"
            ],
            "the card never comes between the latest message and the box"
        );
        let card = results_card(&rows);
        assert_eq!(card.title, "Exam and a review");
        assert_eq!(card.outcomes.len(), 2, "only this run's grades");
        assert!(card.outcomes[0].passed);
        assert_eq!(card.outcomes[1].detail, "exam · Rust");
        assert_eq!(
            card.outcomes[1].appeal,
            Appeal::Open {
                draft:
                    "I want to appeal the result of the exam on Recoverable errors with Result: "
                        .into()
            }
        );
        assert!(
            !rows.iter().any(|row| matches!(row, Row::Next(_))),
            "the box's chapter has not ended"
        );

        let late: Vec<Message> = messages
            .iter()
            .cloned()
            .map(|mut m| {
                m.ts += chrono::Duration::minutes(30);
                m
            })
            .collect();
        let late_rows = rows_of(
            views(&late, &sessions, Some(&plan)),
            &to,
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&late_rows)[1..4],
            ["results", "m0", "m1"],
            "graded before anything was said, the card comes first"
        );

        let examining = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let rows = rows_of(
            views(&messages, &sessions, Some(&examining)),
            &to,
            &HashSet::new(),
            0,
        );
        assert!(!rows.iter().any(|r| matches!(r, Row::Results(_))));
    }

    #[test]
    fn a_closed_examiners_results_close_its_chapter_in_place_of_the_card() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut plan = today(vec![lesson_step()]);
        plan.results = vec![graded(
            "go/g1.1",
            Graded::Review,
            true,
            "2026-11-24T17:06:30Z",
            "t2",
        )];
        let rows = rows_of(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        let shown = labels(&rows);
        assert_eq!(shown[0], "v Review");
        assert_eq!(
            shown[shown.len() - 4..],
            ["results", "ended", "next", "== Planning"],
            "the results card and end line close the chapter, then the next step follows"
        );
    }

    #[test]
    fn a_chapter_without_a_run_takes_no_results() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut messages = exam_run(&examiner);
        for message in &mut messages {
            message.run = None;
        }
        let mut plan = today(vec![lesson_step()]);
        plan.results = vec![graded(
            "go/g1.1",
            Graded::Review,
            true,
            "2026-11-24T17:06:30Z",
            "t2",
        )];
        let rows = rows_of(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        assert!(
            !rows.iter().any(|row| matches!(row, Row::Results(_))),
            "{:?}",
            labels(&rows)
        );
    }

    #[test]
    fn a_past_chapter_shows_the_results_of_its_run_and_proposes_nothing() {
        let examiner = session("t2", Role::Examiner, "2026-11-23T10:00:00Z");
        let messages = vec![message("m1", &examiner, Kind::Say, "2026-11-23T10:20:00Z")];
        let mut result = graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-23T10:15:00Z",
            "t2",
        );
        result.level_before = Some(3);
        result.level_after = Some(4);
        let runs = [past(
            "t2",
            Role::Examiner,
            "2026-11-23T10:00:00Z",
            vec![result],
        )];
        let plan = today(vec![lesson_step()]);
        let seen = Views {
            past: &runs,
            ..views(&messages, &[], Some(&plan))
        };
        let key = chapter_key("t2", at("2026-11-23T10:00:00Z"), false);
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::from([key]), 1);
        assert_eq!(
            labels(&rows)[..5],
            ["date 2026-11-23", "v Exam", "m1", "results", "ended"]
        );
        assert!(!rows.iter().any(|row| matches!(row, Row::Next(_))));
        let card = results_card(&rows[..4]);
        assert_eq!(
            card.outcomes[0].level.as_deref(),
            Some("Up a level: from 3, can do with help, to 4, can do alone.")
        );
    }

    #[test]
    fn a_next_step_that_has_opened_already_reads_as_open_now() {
        let opened = |kind: &str| NextExam {
            after: "date".into(),
            kind: Some(kind.into()),
            opens: Some(at("2026-11-23T07:00:00Z")),
            level: None,
        };
        let review = graded(
            "rust/r4.1",
            Graded::Review,
            true,
            "2026-11-22T17:00:00Z",
            "t2",
        );
        let gate = graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-22T17:00:00Z",
            "t2",
        );
        let teach = graded(
            "rust/r9.3",
            Graded::Teach,
            false,
            "2026-11-22T17:00:00Z",
            "t2",
        );
        assert_eq!(
            next_words(&opened("review"), &review, now()).as_deref(),
            Some("The next review is open now.")
        );
        assert_eq!(
            next_words(&opened("gate"), &gate, now()).as_deref(),
            Some("The exam is open again now.")
        );
        assert_eq!(
            next_words(&opened("teach"), &teach, now()).as_deref(),
            Some("The teach-back is open again now.")
        );
        assert_eq!(
            next_words(&opened("gate"), &review, now()).as_deref(),
            Some("The exam is open now.")
        );
    }

    #[test]
    fn a_result_regraded_on_appeal_reads_cleanly() {
        let mut regraded = graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-24T17:11:00Z",
            "t2",
        );
        regraded.appeal = Some("regraded".into());
        regraded.reason = Some("The transfer answer did use From.".into());
        regraded.note = Some("The problem was not answered.".into());
        regraded.level_before = Some(3);
        regraded.level_after = Some(4);
        let plan = today(vec![]);
        let shown = outcome(&views(&[], &[], Some(&plan)), &regraded, now());
        assert!(shown.passed);
        assert_eq!(shown.reason, None, "the old reason for not passing goes");
        assert_eq!(
            shown.level.as_deref(),
            Some("Up a level: from 3, can do with help, to 4, can do alone.")
        );
        assert_eq!(
            shown.appeal,
            Appeal::Filed {
                status: "Regraded: it counts as passed.".into(),
                reason: Some("The transfer answer did use From.".into()),
            }
        );
    }

    #[test]
    fn a_result_says_how_its_level_moved_and_what_brings_it_back() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut plan = today(vec![]);
        let mut passed = graded(
            "rust/r4.1",
            Graded::Review,
            true,
            "2026-11-24T17:06:30Z",
            "t2",
        );
        passed.level_before = Some(4);
        passed.level_after = Some(4);
        passed.next = Some(NextExam {
            after: "date".into(),
            kind: Some("review".into()),
            opens: Some(at("2027-01-12T00:00:00Z")),
            level: None,
        });
        let mut failed = graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-24T17:11:00Z",
            "t2",
        );
        failed.level_before = Some(3);
        failed.level_after = Some(2);
        failed.note = Some("Recall was right; the problem was not.".into());
        failed.next = Some(NextExam {
            after: "level".into(),
            kind: Some("gate".into()),
            opens: None,
            level: Some(3),
        });
        failed.appeal = Some("upheld".into());
        failed.reason = Some("The transfer answer missed From.".into());
        let mut ruled = graded(
            "rust/r9.3",
            Graded::Teach,
            false,
            "2026-11-24T17:12:00Z",
            "t2",
        );
        ruled.next = Some(NextExam {
            after: "ruling".into(),
            kind: None,
            opens: None,
            level: None,
        });
        let older = graded(
            "rust/r9.4",
            Graded::Review,
            true,
            "2026-11-24T17:13:00Z",
            "t2",
        );
        plan.results = vec![passed, failed, ruled, older];
        let map = rust_map(vec![map_node("r9.4", "Errors in main", 3)]);
        let seen = Views {
            map: &map,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        let card = results_card(&rows);
        let level: Vec<Option<&str>> = card.outcomes.iter().map(|o| o.level.as_deref()).collect();
        assert_eq!(
            level,
            [
                Some("Still at 4, can do alone."),
                Some("Down a level: from 3, can do with help, to 2, can follow along."),
                None,
                Some("Now at 3, can do with help."),
            ]
        );
        let then: Vec<Option<&str>> = card.outcomes.iter().map(|o| o.then.as_deref()).collect();
        assert_eq!(
            then,
            [
                Some("The next review opens Tue 12 Jan."),
                Some("The exam opens again once it is back at “can do with help”."),
                Some("It waits for the dean's ruling on the appeal."),
                None,
            ]
        );
        assert_eq!(card.outcomes[0].reason, None);
        assert_eq!(
            card.outcomes[1].reason.as_deref(),
            Some("Recall was right; the problem was not.")
        );
        assert_eq!(
            card.outcomes[1].appeal,
            Appeal::Filed {
                status: "Appeal decided: the grade stands.".into(),
                reason: Some("The transfer answer missed From.".into())
            }
        );
    }

    #[test]
    fn a_run_that_graded_nothing_does_not_take_a_later_runs_grades() {
        let first = session("t2", Role::Examiner, "2026-11-24T09:00:00Z");
        let messages = vec![message("m1", &first, Kind::Say, "2026-11-24T09:05:00Z")];
        let mut plan = today(vec![lesson_step()]);
        plan.results = vec![graded(
            "go/g1.1",
            Graded::Review,
            true,
            "2026-11-24T10:10:00Z",
            "t2",
        )];
        let mut runs = [
            past("t2", Role::Examiner, "2026-11-24T09:00:00Z", vec![]),
            past("t2", Role::Examiner, "2026-11-24T10:00:00Z", vec![]),
        ];
        runs[0].results = Some(vec![]);
        runs[0].closed = Some(at("2026-11-24T09:30:00Z"));
        let seen = Views {
            past: &runs,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        assert!(
            !rows.iter().any(|r| matches!(r, Row::Results(_))),
            "{:?}",
            labels(&rows)
        );
        runs[0].results = None;
        let seen = Views {
            past: &runs,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        assert!(
            !rows.iter().any(|r| matches!(r, Row::Results(_))),
            "without the run's own list, its close and the next run bound it"
        );
    }

    #[test]
    fn each_cards_reasons_are_named_apart_from_another_cards() {
        let card = |when: &str| Results {
            title: "Exam".into(),
            at: at(when),
            outcomes: Vec::new(),
        };
        let earlier = card("2026-11-24T17:20:00Z");
        let later = card("2026-11-25T09:40:00Z");
        assert_ne!(earlier.reason_id(0), later.reason_id(0));
        assert_ne!(earlier.reason_id(0), earlier.reason_id(1));
    }

    #[test]
    fn a_drop_reads_as_plainly_as_a_rise() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut plan = today(vec![]);
        let moved = |node: &str, before: u8, after: u8| {
            let mut result = graded(
                node,
                Graded::Review,
                after >= before,
                "2026-11-24T17:06:30Z",
                "t2",
            );
            result.level_before = Some(before);
            result.level_after = Some(after);
            result
        };
        plan.results = vec![
            moved("rust/r4.1", 4, 3),
            moved("rust/r9.1", 3, 4),
            moved("rust/r9.2", 4, 2),
        ];
        let rows = rows_of(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        let level: Vec<Option<String>> = results_card(&rows)
            .outcomes
            .iter()
            .map(|o| o.level.clone())
            .collect();
        assert_eq!(
            level,
            [
                Some("Down a level: from 4, can do alone, to 3, can do with help.".into()),
                Some("Up a level: from 3, can do with help, to 4, can do alone.".into()),
                Some("Down two levels: from 4, can do alone, to 2, can follow along.".into()),
            ]
        );
    }

    #[test]
    fn the_card_stands_after_the_examiners_results_message_open_or_closed() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut messages = exam_run(&examiner);
        let mut feedback = message("m6", &examiner, Kind::Say, "2026-11-24T17:20:00Z");
        feedback.results = true;
        messages.push(feedback);
        messages.push(message("m7", &examiner, Kind::Ask, "2026-11-24T17:21:00Z"));
        let mut plan = today(vec![lesson_step()]);
        plan.results = vec![graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-24T17:06:30Z",
            "t2",
        )];
        let sessions = [examiner.clone()];
        let open = rows_of(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(examiner.clone()),
            &HashSet::new(),
            0,
        );
        let open = labels(&open);
        assert_eq!(
            open[open.len() - 3..],
            ["m6", "results", "m7"],
            "graded early, the card still follows the feedback: {open:?}"
        );
        let closed = rows_of(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        let closed = labels(&closed);
        let at = closed.iter().position(|row| row == "m6").unwrap();
        assert_eq!(
            closed[at..at + 5],
            ["m6", "results", "m7", "ended", "next"],
            "the next step comes after the exam ended line, not inside the chapter"
        );
    }

    #[test]
    fn an_exam_that_ends_straight_into_a_new_dean_lands_open_at_its_results() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut messages = exam_run(&examiner);
        let mut feedback = message("m6", &examiner, Kind::Say, "2026-11-24T17:20:00Z");
        feedback.results = true;
        messages.push(feedback);
        let dean = session("t5", Role::Dean, "2026-11-24T17:20:30Z");
        let mut plan = today(vec![lesson_step()]);
        plan.results = vec![graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-24T17:06:30Z",
            "t2",
        )];
        let sessions = [dean.clone()];
        let stay = recipient::stay_after_exam(&examiner, &sessions, &messages, now());
        assert!(stay.is_some(), "the room closed under the learner");
        let rows = thread(
            views(&messages, &sessions, Some(&plan)),
            Show {
                recipient: &recipient::while_staying(
                    Recipient::Session(dean),
                    stay.as_ref(),
                    false,
                ),
                sending: false,
                toggled: &HashSet::new(),
                days: 0,
                now: now(),
                stay: stay.as_ref(),
                in_flight: None,
            },
        )
        .rows;
        let key = chapter_key("t2", examiner.run, false);
        let card = rows
            .iter()
            .position(|row| matches!(row, Row::Results(_)))
            .unwrap_or_else(|| panic!("folded: {:?}", labels(&rows)));
        assert_eq!(landing(&rows, Some(&key)), Landing::Row(card));
    }

    #[test]
    fn appeal_drafted_says_who_receives_the_appeal() {
        assert_eq!(Results::appeal_drafted(0, Role::Examiner), None);
        assert_eq!(
            Results::appeal_drafted(1, Role::Examiner).as_deref(),
            Some("Appeal drafted to the examiner. Add your reason and press Enter to send.")
        );
        assert_eq!(
            Results::appeal_drafted(1, Role::Dean).as_deref(),
            Some("Appeal drafted to the dean. Add your reason and press Enter to send.")
        );
        assert_eq!(
            Results::appeal_drafted(2, Role::Dean).as_deref(),
            Some("2 appeals drafted to the dean. Add your reasons and press Enter to send.")
        );
    }
}
