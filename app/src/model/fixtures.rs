//! What the model's tests are built from: times in the zone they run in, sessions,
//! messages, plans, maps and the thread's rows.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Local, TimeZone as _};

use crate::views::{
    AskState, Focus, Graded, GradedResult, Kind, MapModule, MapNode, MapTopic, Message, PastRun,
    Resume, Role, Session, Status, Step, StepKind, StepStatus, Time, Today,
};

use super::{Recipient, Row, Show, Views, thread};

pub(super) const LESSON: &str = "Lesson: Result and the ? operator";

/// A wall-clock time in the zone the tests run in: the tests write times as the
/// learner reads them, and the app shows them in local time, so they agree in any
/// zone.
pub(super) fn at(text: &str) -> Time {
    let written = DateTime::parse_from_rfc3339(text).unwrap().naive_utc();
    Local
        .from_local_datetime(&written)
        .earliest()
        .unwrap()
        .fixed_offset()
}

pub(super) fn session(id: &str, role: Role, started: &str) -> Session {
    Session {
        id: id.into(),
        role,
        topic: None,
        node: None,
        started: at(started),
        status: Some(Status::Idle),
        question: None,
        run: at(started),
        follows: None,
        examining: None,
        attach: None,
    }
}

pub(super) fn tutor(id: &str, started: &str) -> Session {
    Session {
        topic: Some("rust".into()),
        node: Some("r9.2".into()),
        ..session(id, Role::Tutor, started)
    }
}

pub(super) fn message(id: &str, session: &Session, kind: Kind, ts: &str) -> Message {
    Message {
        id: id.into(),
        ts: at(ts),
        session: session.id.clone(),
        role: session.role,
        topic: session.topic.clone(),
        node: session.node.clone(),
        kind,
        text: format!("text of {id}"),
        delivered: kind.by_learner().then_some(true),
        reason: None,
        state: (kind == Kind::Ask).then_some(AskState::Answered),
        run: Some(session.run),
        struck: false,
        answers: None,
        attachments: vec![],
        results: false,
        blocks: None,
    }
}

pub(super) fn now() -> DateTime<Local> {
    at("2026-11-24T18:00:00+00:00").with_timezone(&Local)
}

pub(super) fn today(agenda: Vec<Step>) -> Today {
    Today {
        budget_minutes: 45,
        resumes: vec![],
        focus: vec![Focus::Continue {
            node: "rust/r9.2".into(),
        }],
        upcoming: vec![],
        coming_next: vec![],
        reentry: vec![],
        agenda,
        titles: BTreeMap::from([("rust/r9.2".into(), "Result and the ? operator".into())]),
        topic_titles: BTreeMap::from([("go".into(), "Go".into()), ("rust".into(), "Rust".into())]),
        held: vec![],
        channel: true,
        new_today: 0,
        results: vec![],
    }
}

pub(super) fn views<'a>(
    messages: &'a [Message],
    sessions: &'a [Session],
    today: Option<&'a Today>,
) -> Views<'a> {
    static MAP: std::sync::OnceLock<Vec<MapTopic>> = std::sync::OnceLock::new();
    let map = MAP.get_or_init(|| rust_map(vec![map_node("r9.2", "Result and the ? operator", 0)]));
    Views {
        messages,
        sessions,
        today,
        map,
        past: &[],
    }
}

pub(super) fn step(
    kind: StepKind,
    status: StepStatus,
    nodes: &[&str],
    start: Option<&[&str]>,
) -> Step {
    Step {
        kind,
        status,
        minutes: 5 * nodes.len() as u32,
        nodes: nodes.iter().map(|n| n.to_string()).collect(),
        topic: nodes
            .first()
            .and_then(|n| n.split('/').next())
            .map(str::to_string),
        start: start.map(|args| args.iter().map(|a| a.to_string()).collect()),
        started: false,
        daily_limit: false,
        takes: None,
        recap: false,
        absorbed: 0,
        optional: false,
        capstone: false,
        sources: None,
        has_lab: None,
    }
}

pub(super) fn lesson_step() -> Step {
    step(
        StepKind::Lesson,
        StepStatus::Today,
        &["rust/r9.2"],
        Some(&["tutor", "rust", "r9.2"]),
    )
}

/// The thread's rows in short: a message by its id, a folded chapter as "> what", an
/// open one as "v what", the box's as "== what", and the other rows by their kind.
pub(super) fn shown(
    views: Views,
    recipient: &Recipient,
    toggled: &HashSet<String>,
    days: usize,
) -> Vec<String> {
    let thread = thread(
        views,
        Show {
            recipient,
            sending: false,
            toggled,
            days,
            now: now(),
            stay: None,
            on_the_way: None,
        },
    );
    labels(&thread.rows)
}

pub(super) fn labels(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Earlier(day) => format!("earlier {day}"),
            Row::Date(day) => format!("date {day}"),
            Row::Chapter(head) if head.current => format!("== {}", head.what),
            Row::Chapter(head) if head.open => format!("v {}", head.what),
            Row::Chapter(head) => format!("> {}", head.what),
            Row::Struck(head) if head.open => "struck, shown".into(),
            Row::Struck(_) => "struck".into(),
            Row::Message(m) => m.id.clone(),
            Row::Writing(_) => "writing".into(),
            Row::OnTheWay { text, .. } => format!("on the way: {text}"),
            Row::Blocked {
                blocked,
                full: true,
            } => format!("blocked {}", blocked.id),
            Row::Blocked {
                blocked,
                full: false,
            } => format!("blocked {}, one line", blocked.id),
            Row::Ended(_) => "ended".into(),
            Row::Next(_) => "next".into(),
            Row::Results(_) => "results".into(),
            Row::Exam { .. } => "exam".into(),
        })
        .collect()
}

pub(super) fn resume(topic: &str, title: &str, written: &str, role: Role) -> Resume {
    Resume {
        topic: topic.into(),
        title: title.into(),
        lines: vec![
            "# Resume".into(),
            format!("- Where {title} stands."),
            "".into(),
        ],
        role: Some(role),
        written: Some(at(written)),
    }
}

pub(super) fn graded(node: &str, kind: Graded, passed: bool, when: &str, by: &str) -> GradedResult {
    GradedResult {
        node: node.into(),
        kind,
        passed,
        at: at(when),
        session: by.into(),
        appeal: None,
        reason: None,
        appealable: !passed,
        note: None,
        level_before: None,
        level_after: None,
        next: None,
    }
}

pub(super) fn past(id: &str, role: Role, run: &str, results: Vec<GradedResult>) -> PastRun {
    PastRun {
        id: id.into(),
        role,
        run: at(run),
        closed: None,
        results: Some(results),
        follows: None,
    }
}

pub(super) fn map_node(id: &str, title: &str, level: u8) -> MapNode {
    MapNode {
        id: id.into(),
        title: title.into(),
        capstone: false,
        level,
        provisional: false,
        due: None,
        review_due: false,
        retrievability: None,
        stale: false,
        freshness: None,
        gate_opens: None,
        gate_ready: false,
        unlocked: true,
        focus: false,
        appeal_open: false,
        annotation: None,
        requires: vec![],
        waits_for: vec![],
    }
}

pub(super) fn rust_map(nodes: Vec<MapNode>) -> Vec<MapTopic> {
    vec![MapTopic {
        name: "rust".into(),
        title: "Rust".into(),
        modules: vec![MapModule {
            id: "r9".into(),
            title: "Errors".into(),
            nodes,
        }],
        target_level: Some(4),
        keep_fresh: false,
    }]
}

/// An examiner run: a question answered, a second one open.
pub(super) fn exam_run(examiner: &Session) -> Vec<Message> {
    let mut first = message("m1", examiner, Kind::Ask, "2026-11-24T17:05:00Z");
    first.state = Some(AskState::Answered);
    let reply = message("m2", examiner, Kind::Reply, "2026-11-24T17:06:00Z");
    let mut second = message("m3", examiner, Kind::Ask, "2026-11-24T17:07:00Z");
    second.state = Some(AskState::Open);
    let tell = message("m4", examiner, Kind::Tell, "2026-11-24T17:08:00Z");
    let say = message("m5", examiner, Kind::Say, "2026-11-24T17:09:00Z");
    vec![
        message("m0", examiner, Kind::Say, "2026-11-24T17:04:00Z"),
        first,
        reply,
        second,
        tell,
        say,
    ]
}

pub(super) fn rows_of(
    views: Views,
    recipient: &Recipient,
    toggled: &HashSet<String>,
    days: usize,
) -> Vec<Row> {
    thread(
        views,
        Show {
            recipient,
            sending: false,
            toggled,
            days,
            now: now(),
            stay: None,
            on_the_way: None,
        },
    )
    .rows
}
