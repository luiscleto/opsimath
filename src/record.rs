//! The rules a new evidence record must pass before it is appended.

use anyhow::{Result, bail};
use chrono::Duration;

use crate::clock::Time;
use crate::config::Config;
use crate::evidence::{self, Grade, Grader, Kind, Record};
use crate::graph::node_key;
use crate::session;
use crate::state::{self, State};
use crate::vault::{Topic, Vault};

/// Who is recording: from `OPSI_SESSION` or `HC_TERMINAL_ID`, and `OPSI_ROLE`.
pub struct Source {
    pub session: String,
    pub role: Option<String>,
}

impl Source {
    pub fn from_env() -> Source {
        Source::resolve(
            std::env::var("OPSI_SESSION").ok(),
            std::env::var("OPSI_ROLE").ok(),
            std::env::var("HC_TERMINAL_ID").ok(),
            session::hc_terminal_role,
        )
    }

    /// The role is `OPSI_ROLE`, else the `opsi_role` label of the hc terminal; the session is
    /// `OPSI_SESSION`, else the hc terminal id, else "manual".
    pub fn resolve(
        opsi_session: Option<String>,
        opsi_role: Option<String>,
        hc_terminal: Option<String>,
        terminal_role: fn(&str) -> Option<String>,
    ) -> Source {
        let role = match opsi_role {
            Some(role) => Some(role),
            None => match &hc_terminal {
                Some(terminal) => terminal_role(terminal),
                None => None,
            },
        };
        let session = match (opsi_session, hc_terminal) {
            (Some(session), _) => session,
            (None, Some(terminal)) => terminal,
            (None, None) => MANUAL_SESSION.to_string(),
        };
        Source { session, role }
    }
}

pub struct Request {
    pub topic: String,
    pub node: String,
    pub kind: Kind,
    pub grade: Option<Grade>,
    pub level: Option<u8>,
    pub assisted: bool,
    pub grader: Option<Grader>,
    pub question: Option<String>,
    pub note: Option<String>,
}

pub fn default_grader(kind: Kind) -> Grader {
    match kind {
        Kind::Review | Kind::Gate | Kind::Teach => Grader::Examiner,
        Kind::Lab => Grader::Machine,
        Kind::Override => Grader::Learner,
        Kind::Lesson | Kind::Practice | Kind::Diagnostic => Grader::Tutor,
    }
}

pub fn build(request: Request, source: &Source, now: Time) -> Record {
    let grader = match request.grader {
        Some(grader) => grader,
        None => default_grader(request.kind),
    };
    Record {
        ts: now,
        node: request.node,
        kind: request.kind,
        grade: request.grade,
        level: request.level,
        assisted: request.assisted,
        grader,
        session: source.session.clone(),
        role: source.role.clone(),
        question: request.question,
        note: request.note,
    }
}

pub const MANUAL_SESSION: &str = "manual";

/// Checks `record` for `topic` against the state the logs give before it. Returns notes for
/// the learner about checks that could not run.
pub fn validate(
    topics: &[Topic],
    state: &State,
    config: &Config,
    topic: &str,
    record: &Record,
) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let Some(topic_data) = topics.iter().find(|t| t.name == topic) else {
        bail!("no topic {topic:?} in this vault; `opsi map` lists the topics");
    };
    if topic_data.graph.node(&record.node).is_none() {
        bail!(
            "topic {topic} has no node {:?}; `opsi map {topic}` lists its nodes",
            record.node
        );
    }
    check_shape(record)?;

    let kind = record.kind.name();
    if record.kind.is_exam() && record.role.as_deref() == Some("tutor") {
        bail!(
            "a tutor cannot record a {kind}: the person who taught a subskill does not examine it. \
             Record a lesson or practice, or start the examiner with `opsi start examiner {topic} {}`",
            record.node
        );
    }
    if record.kind.is_exam() && record.assisted {
        bail!(
            "a {kind} cannot be assisted. If the learner needed help, record the grade `again` without --assisted"
        );
    }
    let separate_session = matches!(record.kind, Kind::Gate | Kind::Teach);
    if separate_session && record.session == MANUAL_SESSION {
        notes.push(format!(
            "session is \"{MANUAL_SESSION}\", so the {kind} was accepted without a session check"
        ));
    } else if separate_session {
        for earlier in &topic_data.records {
            let taught_here = matches!(earlier.kind, Kind::Lesson | Kind::Practice);
            if taught_here && earlier.node == record.node && earlier.session == record.session {
                bail!(
                    "session {} taught {} (a {} record), so it cannot also record its {kind}. \
                     Run the {kind} from a fresh examiner session",
                    record.session,
                    record.node,
                    earlier.kind.name()
                );
            }
        }
    }

    let key = node_key(topic, &record.node);
    let node = state.node(&key);
    let level = state.level(&key);
    match record.kind {
        Kind::Gate => {
            if level < 3 {
                bail!(
                    "{key} is at level {level}; a gate needs level 3. Keep practising until three \
                     unassisted passes in a row reach it"
                );
            }
            if let Some(reached) = node.and_then(|n| n.progress.reached_3_at) {
                let gap = Duration::hours(i64::from(config.gate_min_gap_hours));
                let ready_at = reached + gap;
                if record.ts < ready_at {
                    bail!(
                        "{key} reached level 3 at {}; its gate opens {} hours later, at {}. \
                         Spend the time on review or another node",
                        reached.format("%Y-%m-%d %H:%M"),
                        config.gate_min_gap_hours,
                        ready_at.format("%Y-%m-%d %H:%M")
                    );
                }
            }
        }
        Kind::Review => {
            if node.and_then(|n| n.card.as_ref()).is_none() {
                bail!(
                    "{key} has no review card yet; a card starts when the node reaches level 3. \
                     Record practice instead"
                );
            }
        }
        Kind::Teach if level < 4 => {
            bail!("{key} is at level {level}; teaching it back needs level 4, after its gate");
        }
        _ => {}
    }
    Ok(notes)
}

/// The grade and level a kind takes.
fn check_shape(record: &Record) -> Result<()> {
    let kind = record.kind.name();
    let takes_grade = !matches!(
        record.kind,
        Kind::Lesson | Kind::Override | Kind::Diagnostic
    );
    match (takes_grade, record.grade) {
        (false, Some(_)) => bail!("a {kind} takes no grade"),
        (true, None) => bail!("a {kind} needs a grade: again, hard, good or easy"),
        _ => {}
    }
    let takes_level = matches!(record.kind, Kind::Diagnostic | Kind::Override);
    match record.level {
        Some(_) if !takes_level => {
            bail!("only a diagnostic or override takes --level; a {kind} earns its level")
        }
        None if takes_level => bail!("a {kind} needs --level 0-5"),
        Some(level) if level > 5 => bail!("--level must be 0-5"),
        _ => {}
    }
    let can_be_assisted = matches!(record.kind, Kind::Practice | Kind::Lab);
    if record.assisted && !can_be_assisted && !record.kind.is_exam() {
        bail!("--assisted applies to practice and lab");
    }
    if record.kind == Kind::Override && record.note.as_deref().unwrap_or("").trim().is_empty() {
        bail!("an override needs --note saying why");
    }
    Ok(())
}

/// What the learner sees after a record is appended.
pub struct Outcome {
    pub key: String,
    pub level: u8,
    pub provisional: bool,
    pub next_review: Option<Time>,
    pub notes: Vec<String>,
}

/// Validates, appends, and rewrites the state file.
pub fn append(vault: &Vault, topic: &str, record: &Record, now: Time) -> Result<Outcome> {
    let topics = vault.load_topics()?;
    let before = state::derive(&topics, &vault.config, now);
    let notes = validate(&topics, &before, &vault.config, topic, record)?;
    let log = vault.root.join(topic).join("log.jsonl");
    evidence::append(&log, record)?;

    let topics = vault.load_topics()?;
    let after = state::derive(&topics, &vault.config, now);
    crate::render::write_state(vault, &topics, &after, now)?;
    let key = node_key(topic, &record.node);
    let node = after.node(&key);
    Ok(Outcome {
        level: after.level(&key),
        provisional: node.is_some_and(|n| n.progress.provisional),
        next_review: node.and_then(|n| n.card.as_ref()).map(|card| card.due()),
        key,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use chrono::DateTime;

    const GRAPH: &str = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
"#;

    fn at(day: u32, hour: u32) -> Time {
        let text = format!("2026-11-{day:02}T{hour:02}:00:00+00:00");
        DateTime::parse_from_rfc3339(&text).unwrap()
    }

    fn rec(ts: Time, kind: Kind, grade: Option<Grade>, session: &str) -> Record {
        Record {
            ts,
            node: "a".to_string(),
            kind,
            grade,
            level: None,
            assisted: false,
            grader: default_grader(kind),
            session: session.to_string(),
            role: None,
            question: None,
            note: None,
        }
    }

    fn practice(day: u32, hour: u32) -> Record {
        rec(at(day, hour), Kind::Practice, Some(Grade::Good), "tutor-1")
    }

    fn level_3_on_day_1() -> Vec<Record> {
        vec![practice(1, 9), practice(1, 10), practice(1, 11)]
    }

    fn check(records: Vec<Record>, record: &Record) -> Result<Vec<String>> {
        let topic = Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::from("t"),
            graph: toml::from_str::<Graph>(GRAPH).unwrap(),
            records,
        };
        let config = Config::default();
        let topics = vec![topic];
        let state = state::derive(&topics, &config, record.ts);
        validate(&topics, &state, &config, "t", record)
    }

    fn refusal(records: Vec<Record>, record: &Record) -> String {
        format!("{:#}", check(records, record).unwrap_err())
    }

    fn examiner_label(_terminal: &str) -> Option<String> {
        Some("examiner".to_string())
    }

    fn no_label(_terminal: &str) -> Option<String> {
        None
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn source_prefers_env_then_the_hc_terminal() {
        let source = Source::resolve(some("s1"), some("tutor"), some("t7"), examiner_label);
        assert_eq!(source.session, "s1");
        assert_eq!(source.role.as_deref(), Some("tutor"));

        let source = Source::resolve(None, None, some("t7"), examiner_label);
        assert_eq!(source.session, "t7");
        assert_eq!(source.role.as_deref(), Some("examiner"));

        let source = Source::resolve(None, None, some("t7"), no_label);
        assert_eq!(source.session, "t7");
        assert_eq!(source.role, None);

        let source = Source::resolve(None, None, None, examiner_label);
        assert_eq!(source.session, MANUAL_SESSION);
        assert_eq!(source.role, None);
    }

    #[test]
    fn rule_1_unknown_topic_node_and_bad_shapes() {
        let ok = rec(at(1, 9), Kind::Lesson, None, "s");
        assert!(check(Vec::new(), &ok).is_ok());

        let topic = Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::from("t"),
            graph: toml::from_str::<Graph>(GRAPH).unwrap(),
            records: Vec::new(),
        };
        let config = Config::default();
        let topics = vec![topic];
        let state = state::derive(&topics, &config, at(1, 9));
        assert!(validate(&topics, &state, &config, "nope", &ok).is_err());

        let mut unknown = ok.clone();
        unknown.node = "zz".to_string();
        assert!(refusal(Vec::new(), &unknown).contains("has no node"));

        let graded_lesson = rec(at(1, 9), Kind::Lesson, Some(Grade::Good), "s");
        assert!(refusal(Vec::new(), &graded_lesson).contains("takes no grade"));
        let ungraded = rec(at(1, 9), Kind::Practice, None, "s");
        assert!(refusal(Vec::new(), &ungraded).contains("needs a grade"));
        let diagnostic = rec(at(1, 9), Kind::Diagnostic, None, "s");
        assert!(refusal(Vec::new(), &diagnostic).contains("needs --level"));
        let mut graded_diagnostic = rec(at(1, 9), Kind::Diagnostic, Some(Grade::Good), "s");
        graded_diagnostic.level = Some(2);
        assert!(refusal(Vec::new(), &graded_diagnostic).contains("takes no grade"));
        let mut leveled = practice(1, 9);
        leveled.level = Some(3);
        assert!(refusal(Vec::new(), &leveled).contains("only a diagnostic"));
        let mut placed = diagnostic.clone();
        placed.level = Some(2);
        assert!(check(Vec::new(), &placed).is_ok());
        placed.level = Some(6);
        assert!(refusal(Vec::new(), &placed).contains("0-5"));
        let mut override_record = rec(at(1, 9), Kind::Override, None, "s");
        override_record.level = Some(3);
        assert!(refusal(Vec::new(), &override_record).contains("--note"));
        override_record.note = Some("I know this".to_string());
        assert!(check(Vec::new(), &override_record).is_ok());
    }

    #[test]
    fn rule_2_tutor_cannot_examine() {
        let mut review = rec(at(5, 9), Kind::Review, Some(Grade::Good), "exam-1");
        assert!(check(level_3_on_day_1(), &review).is_ok());
        review.role = Some("tutor".to_string());
        assert!(refusal(level_3_on_day_1(), &review).contains("a tutor cannot record a review"));
        let mut lesson = rec(at(5, 9), Kind::Lesson, None, "exam-1");
        lesson.role = Some("tutor".to_string());
        assert!(check(level_3_on_day_1(), &lesson).is_ok());
    }

    #[test]
    fn rule_3_exams_cannot_be_assisted() {
        let mut review = rec(at(5, 9), Kind::Review, Some(Grade::Good), "exam-1");
        review.assisted = true;
        assert!(refusal(level_3_on_day_1(), &review).contains("cannot be assisted"));
        let mut practice = practice(5, 9);
        practice.assisted = true;
        assert!(check(level_3_on_day_1(), &practice).is_ok());
    }

    #[test]
    fn rule_4_no_gate_from_the_teaching_session() {
        let gate = rec(at(2, 9), Kind::Gate, Some(Grade::Good), "tutor-1");
        assert!(refusal(level_3_on_day_1(), &gate).contains("session tutor-1 taught a"));
        let gate = rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(check(level_3_on_day_1(), &gate).is_ok());

        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1"));
        let teach = rec(at(3, 9), Kind::Teach, Some(Grade::Good), "tutor-1");
        assert!(refusal(records.clone(), &teach).contains("session tutor-1 taught a"));
        let teach = rec(at(3, 9), Kind::Teach, Some(Grade::Good), "exam-2");
        assert_eq!(check(records, &teach).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn rule_4_is_skipped_for_manual_sessions_with_a_note() {
        let mut records = level_3_on_day_1();
        for record in &mut records {
            record.session = MANUAL_SESSION.to_string();
        }
        let gate = rec(at(2, 9), Kind::Gate, Some(Grade::Good), MANUAL_SESSION);
        let notes = check(records, &gate).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("without a session check"));
    }

    #[test]
    fn rule_5_gate_needs_level_3_and_the_gap() {
        let early = rec(at(1, 9), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(refusal(vec![practice(1, 8)], &early).contains("needs level 3"));
        let same_day = rec(at(1, 20), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(refusal(level_3_on_day_1(), &same_day).contains("its gate opens 20 hours later"));
        let next_day = rec(at(2, 7), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(check(level_3_on_day_1(), &next_day).is_ok());
    }

    #[test]
    fn rule_6_review_needs_a_card() {
        let review = rec(at(2, 9), Kind::Review, Some(Grade::Good), "exam-1");
        assert!(refusal(vec![practice(1, 8)], &review).contains("no review card"));
        assert!(check(level_3_on_day_1(), &review).is_ok());
    }

    #[test]
    fn rule_7_teach_needs_level_4() {
        let teach = rec(at(2, 9), Kind::Teach, Some(Grade::Good), "exam-1");
        assert!(refusal(level_3_on_day_1(), &teach).contains("needs level 4"));
        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1"));
        let teach = rec(at(3, 9), Kind::Teach, Some(Grade::Good), "exam-2");
        assert!(check(records, &teach).is_ok());
    }
}
