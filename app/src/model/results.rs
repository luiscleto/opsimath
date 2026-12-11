//! The results card of an examiner's run: what passed, how each level moved, what
//! examines it next, and where each result stands on appeal.

use chrono::{DateTime, Local};

use crate::views::{Graded, GradedResult, MapModule, MapNode, NextExam, Role, Time};

use super::Views;
use super::chapters::{lesson_title, subject_title};
use super::words::{examined_counts_title, join_and, level_words, on_day};

/// What kind of examiner sitting produced a results card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultsKind {
    Walkthrough,
    ConfirmPart,
    QuickCheck,
    Exam,
}

/// The results card of an examiner's run.
#[derive(Debug, Clone, PartialEq)]
pub struct Results {
    /// "Part project walkthrough", "Confirming the part", "Quick check", "Exam and a quick check".
    pub title: String,
    pub kind: ResultsKind,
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
    /// This outcome is for a part capstone.
    pub capstone: bool,
    /// Every lesson of the part is confirmed by this capstone walkthrough.
    pub part_confirmed: bool,
    /// "part project walkthrough · Rust", "quick check · Rust", or "exam · Rust".
    pub detail: String,
    /// The examiner's note on a miss, when it left one.
    pub reason: Option<String>,
    /// The lesson's standing when it moved up, or what a walkthrough confirmed and left for recap.
    pub level: Option<String>,
    /// What examines it next, or what it waits for.
    pub then: Option<String>,
    pub appeal: Appeal,
}

impl Outcome {
    pub fn verdict(&self) -> &'static str {
        match (
            self.passed,
            self.set_aside,
            self.capstone,
            self.part_confirmed,
        ) {
            (true, _, true, true) => "Part confirmed",
            (true, _, true, false) => "Walkthrough passed",
            (true, _, false, _) => "Confirmed",
            (false, true, _, _) => "Set aside",
            (false, false, _, _) => "Needs another look",
        }
    }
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

/// The part and capstone node in `views.map` if `key` (`topic/node`) is a capstone.
pub(super) fn capstone_part<'a>(
    views: &'a Views,
    key: &str,
) -> Option<(&'a MapModule, &'a MapNode)> {
    let (topic_name, id) = key.split_once('/')?;
    let topic = views.map.iter().find(|t| t.name == topic_name)?;
    topic.modules.iter().find_map(|module| {
        module
            .nodes
            .iter()
            .find(|node| node.id == id && node.capstone)
            .map(|node| (module, node))
    })
}

/// Whether `key` (`topic/node`) belongs to a part that also has a capstone gate in `graded`.
fn in_walkthrough_part(views: &Views, graded: &[&GradedResult], key: &str) -> bool {
    let Some((topic, id)) = key.split_once('/') else {
        return false;
    };
    graded.iter().any(|other| {
        other.kind == Graded::Gate
            && other.node.split_once('/').map(|(t, _)| t) == Some(topic)
            && capstone_part(views, &other.node).is_some_and(|(module, cap)| {
                cap.id != id && module.nodes.iter().any(|n| n.id == id)
            })
    })
}

/// Whether `result` is a part-confirming review for a lesson left unconfirmed (`level_before == 3`)
/// in a module whose part project walkthrough already passed (`capstone.level >= 4`), outside the
/// walkthrough sitting itself.
pub(super) fn part_confirm_module<'a>(
    views: &'a Views,
    graded: &[&GradedResult],
    result: &GradedResult,
) -> Option<&'a MapModule> {
    if result.kind != Graded::Review
        || result.level_before != Some(3)
        || in_walkthrough_part(views, graded, &result.node)
    {
        return None;
    }
    let (topic_name, id) = result.node.split_once('/')?;
    let topic = views.map.iter().find(|t| t.name == topic_name)?;
    topic.modules.iter().find(|module| {
        module.nodes.iter().any(|n| n.id == id && !n.capstone)
            && module.nodes.iter().any(|n| n.capstone && n.level >= 4)
    })
}

/// Splits the non-capstone lessons of `module` into `(confirmed, unconfirmed)` for a
/// walkthrough run, counting any lesson missed in `graded` as unconfirmed even if a later
/// confirming check confirmed it in the live map.
pub(super) fn walkthrough_confirmed(
    topic: &str,
    module: &MapModule,
    cap_node: &MapNode,
    graded: &[&GradedResult],
) -> (Vec<String>, Vec<String>) {
    let mut confirmed = Vec::new();
    let mut unconfirmed = Vec::new();
    for other in &module.nodes {
        if other.id == cap_node.id {
            continue;
        }
        let key = format!("{topic}/{}", other.id);
        let missed_in_run = graded
            .iter()
            .any(|r| r.node == key && matches!(counts_as(r), (false, false)));
        if !missed_in_run && other.level >= 4 {
            confirmed.push(other.title.clone());
        } else {
            unconfirmed.push(other.title.clone());
        }
    }
    (confirmed, unconfirmed)
}

fn results_kind_and_title(views: &Views, graded: &[&GradedResult]) -> (ResultsKind, String) {
    let capstones = graded
        .iter()
        .filter(|r| r.kind == Graded::Gate && capstone_part(views, &r.node).is_some())
        .count();
    let exams = graded
        .iter()
        .filter(|r| r.kind == Graded::Gate && capstone_part(views, &r.node).is_none())
        .count();
    let teach = graded.iter().filter(|r| r.kind == Graded::Teach).count();
    let part_confirms = graded
        .iter()
        .filter(|r| part_confirm_module(views, graded, r).is_some())
        .count();
    let reviews = graded
        .iter()
        .filter(|r| {
            r.kind == Graded::Review
                && !in_walkthrough_part(views, graded, &r.node)
                && part_confirm_module(views, graded, r).is_none()
        })
        .count();
    let kind = if capstones > 0 && exams == 0 && teach == 0 && part_confirms == 0 && reviews == 0 {
        ResultsKind::Walkthrough
    } else if part_confirms > 0 && capstones == 0 && exams == 0 && teach == 0 && reviews == 0 {
        ResultsKind::ConfirmPart
    } else if reviews > 0 && capstones == 0 && exams == 0 && teach == 0 && part_confirms == 0 {
        ResultsKind::QuickCheck
    } else {
        ResultsKind::Exam
    };
    let title = examined_counts_title(capstones, exams, teach, part_confirms, reviews);
    (kind, title)
}

/// The heading for an examiner run's graded results: "Part project walkthrough", "Confirming the
/// part", "Quick check", "Exam", or their plain combination without review counts.
pub(super) fn results_title(views: &Views, graded: &[&GradedResult]) -> String {
    results_kind_and_title(views, graded).1
}

/// The results card of `graded`.
pub(super) fn results(views: &Views, graded: &[&GradedResult], now: DateTime<Local>) -> Results {
    let (kind, title) = results_kind_and_title(views, graded);
    let outcomes = graded
        .iter()
        .map(|result| {
            let walkthrough_review =
                result.kind == Graded::Review && in_walkthrough_part(views, graded, &result.node);
            let confirm_part = part_confirm_module(views, graded, result);
            outcome_in(views, graded, result, walkthrough_review, confirm_part, now)
        })
        .collect();
    Results {
        title,
        kind,
        at: graded
            .iter()
            .map(|r| r.at)
            .max()
            .unwrap_or(now.fixed_offset()),
        outcomes,
    }
}

/// One graded lesson on the card, with where it stands on appeal.
#[cfg(test)]
pub(super) fn outcome(views: &Views, result: &GradedResult, now: DateTime<Local>) -> Outcome {
    outcome_in(views, &[result], result, false, None, now)
}

fn outcome_in(
    views: &Views,
    graded: &[&GradedResult],
    result: &GradedResult,
    walkthrough_review: bool,
    confirm_part: Option<&MapModule>,
    now: DateTime<Local>,
) -> Outcome {
    let title = lesson_title(views, &result.node);
    let topic = result.node.split('/').next().unwrap_or("");
    let cap = (result.kind == Graded::Gate)
        .then(|| capstone_part(views, &result.node))
        .flatten();
    let capstone = cap.is_some();
    let kind_word = if capstone || walkthrough_review {
        "part project walkthrough"
    } else if confirm_part.is_some() {
        "confirming check"
    } else if result.kind == Graded::Review {
        "quick check"
    } else {
        result.kind.name()
    };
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
            draft: format!("I want to appeal the result of the {kind_word} on {title}: "),
        },
        None => Appeal::None,
    };
    let (passed, set_aside) = counts_as(result);
    let (level, part_confirmed) = match (passed, cap, confirm_part) {
        (true, Some((module, node)), _) => {
            let (confirmed, unconfirmed) = walkthrough_confirmed(topic, module, node, graded);
            if unconfirmed.is_empty() {
                let line = if confirmed.is_empty() {
                    format!("Part “{}” confirmed.", module.title)
                } else {
                    format!(
                        "Part “{}” confirmed: {}.",
                        module.title,
                        join_and(&confirmed)
                    )
                };
                (Some(line), true)
            } else {
                let mut sentences = Vec::new();
                if !confirmed.is_empty() {
                    sentences.push(format!("Confirmed: {}.", join_and(&confirmed)));
                }
                sentences.push(format!(
                    "Still worked through for a short recap: {}.",
                    join_and(&unconfirmed)
                ));
                (Some(sentences.join(" ")), false)
            }
        }
        (true, None, Some(module)) => {
            let all_confirmed = module.nodes.iter().all(|n| n.level >= 4);
            if all_confirmed {
                (Some(format!("Part “{}” confirmed.", module.title)), true)
            } else {
                (level_moved(result), false)
            }
        }
        (false, _, _) if !set_aside && result.kind == Graded::Review => {
            let line = result.level_after.filter(|&after| after >= 3).map(|after| {
                format!(
                    "Still {}; a short recap is on your plan.",
                    level_words(after)
                )
            });
            (line, false)
        }
        _ => (level_moved(result), false),
    };
    Outcome {
        detail: format!("{kind_word} · {}", subject_title(views, topic)),
        passed,
        set_aside,
        capstone: capstone || part_confirmed,
        part_confirmed,
        reason: result.note.clone().filter(|_| !passed && !set_aside),
        level,
        then: result
            .next
            .as_ref()
            .and_then(|next| next_words(next, result, capstone, now)),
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
        "upheld" => "Appeal decided: the result stands.",
        "regraded" => "Appeal decided: confirmed.",
        "set-aside" => "Set aside: it counts for nothing.",
        _ => "The dean has ruled.",
    }
}

/// The lesson's standing when this check moved it to a new state, in plain words.
fn level_moved(result: &GradedResult) -> Option<String> {
    let (Some(before), Some(after)) = (result.level_before, result.level_after) else {
        return None;
    };
    let word = level_words(after);
    (after > before && word != level_words(before)).then(|| format!("Now: {word}."))
}

/// What examines the lesson next, in words. Scheduled review dates are omitted because
/// there is no review queue.
fn next_words(
    next: &NextExam,
    result: &GradedResult,
    capstone: bool,
    now: DateTime<Local>,
) -> Option<String> {
    if next.after == "ruling" {
        return Some("It waits for the dean's ruling on the appeal.".into());
    }
    let kind = match next.kind.as_deref()? {
        "gate" => Graded::Gate,
        "teach" => Graded::Teach,
        _ => return None,
    };
    let name = if capstone && kind == Graded::Gate {
        "part project walkthrough"
    } else {
        kind.name()
    };
    let again = kind == result.kind;
    match next.after.as_str() {
        "date" => {
            let opens = next.opens?.with_timezone(&Local);
            if opens <= now {
                return Some(if again {
                    format!("The {name} is open again now.")
                } else {
                    format!("The {name} is open now.")
                });
            }
            let day = on_day(opens.date_naive(), now);
            Some(if again {
                format!("The {name} opens again {day}.")
            } else {
                format!("The {name} opens {day}.")
            })
        }
        "level" => {
            let level = level_words(next.level?);
            Some(format!("The {name} opens once it is “{level}”."))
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
                "== Exam and a quick check",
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
        assert_eq!(card.title, "Exam and a quick check");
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
        assert_eq!(shown[0], "v Quick check");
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
        assert_eq!(card.outcomes[0].verdict(), "Confirmed");
        assert_eq!(card.outcomes[0].level.as_deref(), Some("Now: confirmed."));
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
            next_words(&opened("review"), &review, false, now()),
            None,
            "scheduled review dates are omitted"
        );
        assert_eq!(
            next_words(&opened("gate"), &gate, false, now()).as_deref(),
            Some("The exam is open again now.")
        );
        assert_eq!(
            next_words(&opened("gate"), &gate, true, now()).as_deref(),
            Some("The part project walkthrough is open again now.")
        );
        assert_eq!(
            next_words(&opened("teach"), &teach, false, now()).as_deref(),
            Some("The teach-back is open again now.")
        );
        assert_eq!(
            next_words(&opened("gate"), &review, false, now()).as_deref(),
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
        assert_eq!(shown.verdict(), "Confirmed");
        assert_eq!(shown.reason, None, "the old reason for not passing goes");
        assert_eq!(shown.level.as_deref(), Some("Now: confirmed."));
        assert_eq!(
            shown.appeal,
            Appeal::Filed {
                status: "Appeal decided: confirmed.".into(),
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
        let verdicts: Vec<&str> = card.outcomes.iter().map(Outcome::verdict).collect();
        assert_eq!(
            verdicts,
            [
                "Confirmed",
                "Needs another look",
                "Needs another look",
                "Confirmed",
            ]
        );
        let level: Vec<Option<&str>> = card.outcomes.iter().map(|o| o.level.as_deref()).collect();
        assert_eq!(
            level,
            [None, None, None, None],
            "only a move up states the lesson's standing"
        );
        let then: Vec<Option<&str>> = card.outcomes.iter().map(|o| o.then.as_deref()).collect();
        assert_eq!(
            then,
            [
                None,
                Some("The exam opens once it is “worked through”."),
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
                status: "Appeal decided: the result stands.".into(),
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
            kind: ResultsKind::Exam,
            at: at(when),
            outcomes: Vec::new(),
        };
        let earlier = card("2026-11-24T17:20:00Z");
        let later = card("2026-11-25T09:40:00Z");
        assert_ne!(earlier.reason_id(0), later.reason_id(0));
        assert_ne!(earlier.reason_id(0), earlier.reason_id(1));
    }

    #[test]
    fn standing_is_shown_only_when_the_lesson_moved_up() {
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
            moved("rust/r9.3", 4, 4),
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
                Some("Still worked through; a short recap is on your plan.".into()),
                Some("Now: confirmed.".into()),
                None,
                None,
            ]
        );
    }

    #[test]
    fn a_capstone_result_confirms_its_part_and_lists_confirmed_lessons() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut cap = map_node("r9.3", "Errors part project", 4);
        cap.capstone = true;
        let map = rust_map(vec![
            map_node("r9.1", "Recoverable errors with Result", 4),
            map_node("r9.2", "Result and the ? operator", 4),
            cap,
        ]);
        let mut passed = graded(
            "rust/r9.3",
            Graded::Gate,
            true,
            "2026-11-24T17:06:30Z",
            "t2",
        );
        passed.level_before = Some(0);
        passed.level_after = Some(4);
        passed.next = Some(NextExam {
            after: "date".into(),
            kind: Some("review".into()),
            opens: Some(at("2026-12-01T00:00:00Z")),
            level: None,
        });
        let mut plan = today(vec![]);
        plan.results = vec![passed];
        let seen = Views {
            map: &map,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        assert_eq!(labels(&rows)[0], "v Part project walkthrough");
        let card = results_card(&rows);
        assert_eq!(card.title, "Part project walkthrough");
        assert_eq!(card.outcomes[0].verdict(), "Part confirmed");
        assert_eq!(card.outcomes[0].detail, "part project walkthrough · Rust");
        assert_eq!(
            card.outcomes[0].level.as_deref(),
            Some(
                "Part “Errors” confirmed: Recoverable errors with Result and Result and the ? operator."
            )
        );
        assert_eq!(card.outcomes[0].then, None);

        // A missed capstone uses walkthrough wording in its appeal draft and next line.
        let mut missed = graded(
            "rust/r9.3",
            Graded::Gate,
            false,
            "2026-11-24T17:06:30Z",
            "t2",
        );
        missed.next = Some(NextExam {
            after: "date".into(),
            kind: Some("gate".into()),
            opens: Some(at("2026-11-25T17:00:00Z")),
            level: None,
        });
        let out = outcome(&seen, &missed, now());
        assert_eq!(out.verdict(), "Needs another look");
        assert_eq!(out.detail, "part project walkthrough · Rust");
        assert_eq!(
            out.then.as_deref(),
            Some("The part project walkthrough opens again Wed 25 Nov.")
        );
        assert_eq!(
            out.appeal,
            Appeal::Open {
                draft: "I want to appeal the result of the part project walkthrough on Errors part project: "
                    .into()
            }
        );
    }

    #[test]
    fn a_passing_walkthrough_with_one_missed_idea_says_so_plainly() {
        let mut r1 = map_node("r9.1", "Recoverable errors with Result", 4);
        r1.level = 4;
        let mut r2 = map_node("r9.2", "Result and the ? operator", 3);
        r2.freshness = Some(crate::views::Freshness::Faded);
        let mut cap = map_node("r9.3", "Errors part project", 4);
        cap.capstone = true;
        let map = rust_map(vec![r1, r2, cap]);

        let exam = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut feedback = message("m2", &exam, Kind::Say, "2026-11-24T17:07:00Z");
        feedback.results = true;
        let messages = vec![feedback];

        let mut missed_idea = graded(
            "rust/r9.2",
            Graded::Review,
            false,
            "2026-11-24T17:04:00Z",
            "t2",
        );
        missed_idea.level_before = Some(3);
        missed_idea.level_after = Some(3);
        missed_idea.note = Some("Needed a hint on From conversions.".into());
        let mut passed_cap = graded(
            "rust/r9.3",
            Graded::Gate,
            true,
            "2026-11-24T17:06:00Z",
            "t2",
        );
        passed_cap.level_before = Some(3);
        passed_cap.level_after = Some(4);

        let mut plan = today(vec![]);
        plan.results = vec![missed_idea, passed_cap];
        let seen = Views {
            map: &map,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        assert_eq!(labels(&rows)[0], "v Part project walkthrough");
        let card = results_card(&rows);
        assert_eq!(card.title, "Part project walkthrough");
        assert_eq!(card.outcomes.len(), 2);

        assert_eq!(card.outcomes[0].title, "Result and the ? operator");
        assert_eq!(card.outcomes[0].verdict(), "Needs another look");
        assert_eq!(card.outcomes[0].detail, "part project walkthrough · Rust");
        assert_eq!(
            card.outcomes[0].level.as_deref(),
            Some("Still worked through; a short recap is on your plan.")
        );

        assert_eq!(card.outcomes[1].title, "Errors part project");
        assert_eq!(card.outcomes[1].verdict(), "Walkthrough passed");
        assert_eq!(card.outcomes[1].detail, "part project walkthrough · Rust");
        assert_eq!(
            card.outcomes[1].level.as_deref(),
            Some(
                "Confirmed: Recoverable errors with Result. Still worked through for a short recap: Result and the ? operator."
            )
        );

        // Even once a later confirming check raises r9.2 to level 4 in the live map,
        // the earlier partial walkthrough card does not retroactively flip to "Part confirmed".
        let mut later_map = map;
        later_map[0].modules[0].nodes[1].level = 4;
        let later_seen = Views {
            map: &later_map,
            ..views(&messages, &[], Some(&plan))
        };
        let later_rows = rows_of(later_seen, &Recipient::NewDean, &HashSet::new(), 0);
        let later_card = results_card(&later_rows);
        assert_eq!(later_card.outcomes[1].verdict(), "Walkthrough passed");
        assert_eq!(
            later_card.outcomes[1].level.as_deref(),
            Some(
                "Confirmed: Recoverable errors with Result. Still worked through for a short recap: Result and the ? operator."
            )
        );
    }

    #[test]
    fn a_part_confirming_check_reads_as_finishing_the_part_not_a_quick_check() {
        let r1 = map_node("r9.1", "Recoverable errors with Result", 4);
        let r2 = map_node("r9.2", "Result and the ? operator", 4);
        let mut cap = map_node("r9.3", "Errors part project", 4);
        cap.capstone = true;
        let map = rust_map(vec![r1, r2, cap]);

        let exam = session("t3", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut feedback = message("m2", &exam, Kind::Say, "2026-11-24T17:05:00Z");
        feedback.results = true;
        let messages = vec![feedback];

        let mut confirmed = graded(
            "rust/r9.2",
            Graded::Review,
            true,
            "2026-11-24T17:04:00Z",
            "t3",
        );
        confirmed.level_before = Some(3);
        confirmed.level_after = Some(4);

        let mut plan = today(vec![]);
        plan.results = vec![confirmed];
        let seen = Views {
            map: &map,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        assert_eq!(labels(&rows)[0], "v Confirming the part");
        let card = results_card(&rows);
        assert_eq!(card.title, "Confirming the part");
        assert_eq!(card.outcomes[0].title, "Result and the ? operator");
        assert_eq!(card.outcomes[0].verdict(), "Part confirmed");
        assert_eq!(card.outcomes[0].detail, "confirming check · Rust");
        assert_eq!(
            card.outcomes[0].level.as_deref(),
            Some("Part “Errors” confirmed.")
        );
        assert!(rows.iter().any(|row| matches!(
            row,
            Row::Ended(line) if line.starts_with("The confirming check ended at ")
        )));

        // A miss on that check also stays labelled as a confirming check, not a quick check.
        let mut missed = graded(
            "rust/r9.2",
            Graded::Review,
            false,
            "2026-11-24T17:04:00Z",
            "t3",
        );
        missed.level_before = Some(3);
        missed.level_after = Some(3);
        missed.appealable = true;
        plan.results = vec![missed];
        let seen = Views {
            map: &map,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        let card = results_card(&rows);
        assert_eq!(card.title, "Confirming the part");
        assert_eq!(card.outcomes[0].verdict(), "Needs another look");
        assert_eq!(card.outcomes[0].detail, "confirming check · Rust");
        assert_eq!(
            card.outcomes[0].level.as_deref(),
            Some("Still worked through; a short recap is on your plan.")
        );
        assert_eq!(
            card.outcomes[0].appeal,
            Appeal::Open {
                draft: "I want to appeal the result of the confirming check on Result and the ? operator: ".into()
            }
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
                on_the_way: None,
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
