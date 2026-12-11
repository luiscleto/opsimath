//! With the learner channel on, opsi knows what the learner sent each session: replies and
//! tells are in the message log with how their delivery went. These checks refuse what a
//! session could only write for a learner who said nothing. They go by the order of the
//! message log, never by the time of day, and count only the messages of the session's
//! current run. opsi knows that the learner spoke, not what they said.

use anyhow::{Result, bail};

use crate::channel::{self, Kind as MessageKind, Message};
use crate::evidence::{Grader, Kind, Record};
use crate::registry::Entry;
use crate::vault::Topic;

/// The learner's messages to `run`, as (position of their first line, message): replies and
/// tells, and pokes with `pokes`, that were delivered or whose delivery nobody saw end. A
/// send refused before it reached the session does not count.
fn spoken<'a>(log: &'a [Message], run: &Entry, pokes: bool) -> Vec<(usize, &'a Message)> {
    let mut found = Vec::new();
    for (index, first) in log.iter().enumerate() {
        let from_learner = matches!(first.kind, MessageKind::Reply | MessageKind::Tell)
            || (pokes && first.kind == MessageKind::Poke);
        let first_line = !log[..index].iter().any(|line| line.id == first.id);
        if !from_learner || !first_line || !channel::in_run(first, run) {
            continue;
        }
        let last = log[index..]
            .iter()
            .rfind(|line| line.id == first.id)
            .unwrap_or(first);
        if last.delivered != Some(false) {
            found.push((index, first));
        }
    }
    found
}

/// The run's latest question, as (position, message).
fn last_ask<'a>(log: &'a [Message], run: &Entry) -> Option<(usize, &'a Message)> {
    log.iter()
        .enumerate()
        .rfind(|(_, message)| message.kind == MessageKind::Ask && channel::in_run(message, run))
}

/// A session that asked the learner something posts again only once the learner has
/// said something to it since: an answer, a tell or a poke. Until then its turn is over.
pub fn check_post(log: &[Message], run: &Entry) -> Result<()> {
    let Some((index, ask)) = last_ask(log, run) else {
        return Ok(());
    };
    if spoken(log, run, true).iter().any(|(at, _)| *at > index) {
        return Ok(());
    }
    bail!(
        "the learner has not answered your question {} yet. End your turn and wait: their \
         answer arrives as your next message, starting with [{}]",
        ask.id,
        ask.id
    );
}

/// The learner's latest message to the run, once they have spoken and while no question of
/// the run is open, that is, asked with no message from them after it.
fn latest_answer<'a>(log: &'a [Message], run: &Entry, what: &str) -> Result<(usize, &'a Message)> {
    let spoken = spoken(log, run, false);
    let Some(&(at, latest)) = spoken.last() else {
        bail!(
            "the learner has said nothing to this session since it began, so there is nothing \
             of theirs to {what}. End your turn and wait for their reply; never write or grade \
             an answer you did not receive"
        );
    };
    if let Some((index, ask)) = last_ask(log, run)
        && index > at
    {
        bail!(
            "your question {} is still open: the learner has not answered it, so there is \
             nothing of theirs to {what}. End your turn and wait for their answer, which \
             starts with [{}]; never write or grade one you did not receive",
            ask.id,
            ask.id
        );
    }
    Ok((at, latest))
}

fn position(log: &[Message], id: &str) -> Option<usize> {
    log.iter().position(|message| message.id == id)
}

/// A grade: practice, a lab graded by hand, a review, an exam or a teach-back.
fn is_grade(record: &Record) -> bool {
    match record.kind {
        Kind::Practice | Kind::Review | Kind::Gate | Kind::Teach => true,
        Kind::Lab => record.grader != Grader::Machine,
        _ => false,
    }
}

/// What rests on a message from the learner: a grade, a placement or an appeal. `opsi check`
/// and `opsi note session` need none: the checker grades the learner's files, and a session
/// note says what the session did, not what the learner said.
pub fn rests_on_the_learner(record: &Record) -> bool {
    is_grade(record) || matches!(record.kind, Kind::Diagnostic | Kind::Appeal)
}

/// Checks a record that rests on the learner, from a registered run with the channel on,
/// and returns the id of the message it rests on: the learner's latest to the run.
///
/// - Nothing rests on a message while a question of the run is open.
/// - A grade needs a message that no earlier grade of the run rests on, so one reply
///   carries one grade.
/// - Placements in a row share one message; once the dean has posted since, or filed an
///   appeal on it, the next placement needs a newer one.
/// - Appeals share one message, which must come after the result each contests.
pub fn check_record(
    log: &[Message],
    topics: &[Topic],
    topic: &str,
    record: &Record,
    run: &Entry,
    has_card: bool,
) -> Result<Option<String>> {
    if record.kind == Kind::Lesson && has_card {
        let (_, latest) = latest_answer(log, run, "record a recap")?;
        return Ok(Some(latest.id.clone()));
    }
    if !rests_on_the_learner(record) {
        return Ok(None);
    }
    let what = match record.kind {
        Kind::Appeal => "appeal",
        Kind::Diagnostic => "place",
        _ => "grade",
    };
    let (at, latest) = latest_answer(log, run, what)?;
    let mine: Vec<(&str, &Record)> = topics
        .iter()
        .flat_map(|t| t.records.iter().map(move |r| (t.name.as_str(), r)))
        .filter(|(_, earlier)| {
            // A record of the run's whose clock stepped back before its start still names
            // a message of the run.
            let names_one_of_ours = earlier
                .message
                .as_deref()
                .and_then(|id| position(log, id))
                .is_some_and(|at| channel::in_run(&log[at], run));
            earlier.session == run.id
                && match earlier.run {
                    Some(start) => start == run.started,
                    None => earlier.ts >= run.started || names_one_of_ours,
                }
        })
        .collect();
    // Whether an earlier record rests on the latest message or a later one. A record with
    // no message, or one the log does not hold, is compared by time, strictly: the learner's
    // message must come after it, so a doubt refuses.
    let rests_here =
        |earlier: &Record| match earlier.message.as_deref().and_then(|id| position(log, id)) {
            Some(earlier_at) => earlier_at >= at,
            None => latest.ts <= earlier.ts,
        };
    match record.kind {
        Kind::Diagnostic => {
            let posted = log[at..].iter().any(|message| {
                matches!(message.kind, MessageKind::Say | MessageKind::Ask)
                    && channel::in_run(message, run)
            });
            let appealed = mine
                .iter()
                .any(|(_, earlier)| earlier.kind == Kind::Appeal && rests_here(earlier));
            if posted {
                bail!(
                    "the learner has not answered since your last message, so a placement \
                     needs a newer answer: ask, end your turn and wait"
                );
            }
            if appealed {
                bail!(
                    "that message carried an appeal, so a placement needs a newer answer: ask, \
                     end your turn and wait"
                );
            }
        }
        Kind::Appeal => {
            let contested = topics
                .iter()
                .find(|candidate| candidate.name == topic)
                .and_then(|topic| {
                    topic.records.iter().find(|exam| {
                        exam.kind.is_exam()
                            && exam.node == record.node
                            && Some(exam.ts) == record.of
                    })
                });
            let after = match contested {
                Some(exam) => match exam.message.as_deref().and_then(|id| position(log, id)) {
                    Some(graded_on) => at > graded_on,
                    None => latest.ts > exam.ts,
                },
                None => true,
            };
            if !after {
                bail!(
                    "the learner has said nothing since that result was graded, so there is no \
                     objection of theirs to file. Wait until they contest it"
                );
            }
        }
        Kind::Review if run.role == "tutor" => {
            // A tutor's warm-up reply can carry several cold review checks on distinct nodes,
            // never after teaching has begun, never two on the same node, and never sharing a
            // reply with another grade kind.
            let taught_already = mine.iter().any(|(earlier_topic, earlier)| {
                matches!(earlier.kind, Kind::Lesson | Kind::Practice | Kind::Lab)
                    && (run.node.is_some()
                        || (*earlier_topic == topic && earlier.node == record.node))
            });
            if taught_already {
                bail!("a tutor's cold review check comes before teaching in the sitting");
            }
            let clash = mine.iter().any(|(earlier_topic, earlier)| {
                is_grade(earlier)
                    && rests_here(earlier)
                    && (earlier.kind != Kind::Review
                        || (*earlier_topic == topic && earlier.node == record.node))
            });
            if clash {
                bail!(
                    "the learner's message {} already carries a grade for that lesson or another \
                     grade kind: ask one graded question at a time, end your turn and wait for \
                     the answer",
                    latest.id
                );
            }
        }
        _ => {
            // Every grade of the run, not the latest by the clock, which can step back.
            let taken = mine
                .iter()
                .any(|(_, earlier)| is_grade(earlier) && rests_here(earlier));
            if taken {
                bail!(
                    "the learner's message {} already carries a grade: ask one graded question \
                     at a time, end your turn and wait for the answer",
                    latest.id
                );
            }
        }
    }
    Ok(Some(latest.id.clone()))
}

/// A misconception note quotes the learner, so it needs them to have spoken to the run and
/// no question of it to be open. Notes may share a message: a note moves no level, and one
/// reply can show two wrong models.
pub fn check_misconception(log: &[Message], run: &Entry) -> Result<()> {
    latest_answer(log, run, "note").map(|_| ())
}

/// The resume note of a tutor or examiner says where the learner stands, so it waits until
/// the learner has spoken to the run. The dean's, after a ruling or a strike, does not.
pub fn check_resume(log: &[Message], run: &Entry) -> Result<()> {
    if run.role == "dean" || !spoken(log, run, false).is_empty() {
        return Ok(());
    }
    bail!(
        "the learner has said nothing to this session yet, so there is nothing to sum up in \
         the resume note. Write it once they have answered"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Time;
    use chrono::DateTime;

    fn at(minute: u32) -> Time {
        DateTime::parse_from_rfc3339(&format!("2026-11-14T19:{minute:02}:00+00:00")).unwrap()
    }

    fn run() -> Entry {
        Entry {
            id: "t1".to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-rust".to_string(),
            role: "tutor".to_string(),
            topic: Some("rust".to_string()),
            node: Some("r1.1".to_string()),
            started: at(0),
            instance: None,
            claimed: false,
        }
    }

    fn msg(id: &str, minute: u32, kind: MessageKind) -> Message {
        Message {
            id: id.to_string(),
            ts: at(minute),
            session: "t1".to_string(),
            role: "tutor".to_string(),
            topic: Some("rust".to_string()),
            node: Some("r1.1".to_string()),
            kind,
            text: "hi".to_string(),
            answers: None,
            delivered: Some(true),
            reason: None,
            pending: false,
            results: false,
            attachments: Vec::new(),
            run: Some(at(0)),
        }
    }

    fn lesson() -> Record {
        Record {
            ts: at(5),
            node: "r1.1".to_string(),
            kind: Kind::Lesson,
            grade: None,
            level: None,
            assisted: false,
            grader: Grader::Tutor,
            session: "t1".to_string(),
            role: Some("tutor".to_string()),
            question: None,
            note: None,
            of: None,
            ruling: None,
            struck: None,
            message: None,
            since: None,
            until: None,
            run: Some(at(0)),
        }
    }

    #[test]
    fn a_lesson_on_a_card_bearing_node_waits_for_a_learner_reply() {
        let run = run();
        let record = lesson();
        // Without a card, a startup lesson needs no reply.
        assert_eq!(
            check_record(&[], &[], "rust", &record, &run, false).unwrap(),
            None
        );
        // With a card, refused before the learner speaks and while an ask is open.
        assert!(check_record(&[], &[], "rust", &record, &run, true).is_err());
        let asked = vec![msg("m1", 1, MessageKind::Ask)];
        assert!(check_record(&asked, &[], "rust", &record, &run, true).is_err());
        // Accepted once the learner replies.
        let replied = vec![
            msg("m1", 1, MessageKind::Ask),
            msg("m2", 2, MessageKind::Reply),
        ];
        assert_eq!(
            check_record(&replied, &[], "rust", &record, &run, true).unwrap(),
            Some("m2".to_string())
        );
    }

    #[test]
    fn tutor_reviews_on_distinct_nodes_share_one_learner_reply() {
        let tutor = run();
        let replied = vec![
            msg("m1", 1, MessageKind::Ask),
            msg("m2", 2, MessageKind::Reply),
        ];
        let review = |node: &str| {
            let mut r = lesson();
            r.node = node.to_string();
            r.kind = Kind::Review;
            r.grade = Some(crate::evidence::Grade::Good);
            r.message = Some("m2".to_string());
            r
        };
        let mut first = review("r1.0");
        first.message = None;
        assert_eq!(
            check_record(&replied, &[], "rust", &first, &tutor, true).unwrap(),
            Some("m2".to_string())
        );
        let topics = vec![Topic {
            name: "rust".to_string(),
            dir: std::path::PathBuf::from("rust"),
            graph: crate::graph::Graph::default(),
            records: vec![review("r1.0")],
            log: vec![review("r1.0")],
        }];
        // Distinct foundation node shares m2.
        let mut second = review("r1.2");
        second.message = None;
        assert_eq!(
            check_record(&replied, &topics, "rust", &second, &tutor, true).unwrap(),
            Some("m2".to_string())
        );
        // Same node on m2 is refused.
        assert!(check_record(&replied, &topics, "rust", &first, &tutor, true).is_err());
        // Practice on m2 after a review is refused.
        let mut pr = lesson();
        pr.kind = Kind::Practice;
        pr.grade = Some(crate::evidence::Grade::Good);
        assert!(check_record(&replied, &topics, "rust", &pr, &tutor, true).is_err());
        // An examiner still grades only one review per learner reply.
        let mut examiner = tutor;
        examiner.role = "examiner".to_string();
        assert!(check_record(&replied, &topics, "rust", &second, &examiner, true).is_err());
    }

    #[test]
    fn tutor_multi_review_reply_is_refused_after_teaching_begins() {
        let tutor = run();
        let replied = vec![
            msg("m1", 1, MessageKind::Ask),
            msg("m2", 2, MessageKind::Reply),
            msg("m3", 3, MessageKind::Ask),
            msg("m4", 4, MessageKind::Reply),
        ];
        let mut taught = lesson();
        taught.node = "r1.1".to_string();
        taught.kind = Kind::Lesson;
        let topics = vec![Topic {
            name: "rust".to_string(),
            dir: std::path::PathBuf::from("rust"),
            graph: crate::graph::Graph::default(),
            records: vec![taught.clone()],
            log: vec![taught],
        }];
        let mut rev = lesson();
        rev.node = "r1.0".to_string();
        rev.kind = Kind::Review;
        rev.grade = Some(crate::evidence::Grade::Good);
        assert!(check_record(&replied, &topics, "rust", &rev, &tutor, true).is_err());

        // Review tutor (run.node = None): teaching r1.1 blocks review on r1.1, not on r1.0.
        let mut review_tutor = tutor;
        review_tutor.node = None;
        assert!(check_record(&replied, &topics, "rust", &rev, &review_tutor, true).is_ok());
        rev.node = "r1.1".to_string();
        assert!(check_record(&replied, &topics, "rust", &rev, &review_tutor, true).is_err());
    }
}
