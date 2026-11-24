//! What the window shows, worked out from the views: who the reply box writes to, the
//! thread's rows, and the day's steps. No GPUI here, so all of it is tested directly.

use chrono::{DateTime, Local, NaiveTime, TimeZone};

use crate::views::{
    Delivery, Focus, Kind, Message, Role, Session, Step, StepKind, StepStatus, Time, Today,
    Upcoming, UpcomingKind,
};

/// Who the reply box writes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Recipient {
    Session(Session),
    /// No dean is open: sending starts one first.
    NewDean,
}

impl Recipient {
    pub fn role(&self) -> Role {
        match self {
            Recipient::Session(session) => session.role,
            Recipient::NewDean => Role::Dean,
        }
    }

    pub fn session(&self) -> Option<&Session> {
        match self {
            Recipient::Session(session) => Some(session),
            Recipient::NewDean => None,
        }
    }
}

/// The learner's own choice of recipient: "Ask the dean".
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub role: Role,
    /// How many messages the log held when the learner chose.
    pub after: usize,
}

fn own(message: &Message, session: &Session) -> bool {
    message.session == session.id
        && !message.struck
        && match message.run {
            Some(run) => run == session.run,
            None => message.ts >= session.run,
        }
}

/// The session the box writes to. The learner's pick holds while no other session has
/// spoken since, or while the box has text, so what they type goes where they meant.
/// Otherwise: the session whose question waits, else the one that spoke last, else the
/// newest. With no session open, the dean.
pub fn recipient(
    sessions: &[Session],
    messages: &[Message],
    pick: Option<&Pick>,
    typing: bool,
) -> Recipient {
    let speakers: Vec<&Session> = sessions.iter().filter(|s| s.role.speaks()).collect();
    if let Some(pick) = pick {
        let since = messages.get(pick.after..).unwrap_or_default();
        let interrupted = since
            .iter()
            .any(|m| m.role != pick.role && !m.struck && matches!(m.kind, Kind::Say | Kind::Ask));
        if !interrupted || typing {
            return match speakers.iter().find(|s| s.role == pick.role) {
                Some(session) => Recipient::Session((*session).clone()),
                None if pick.role == Role::Dean => Recipient::NewDean,
                None => fallback(&speakers, messages),
            };
        }
    }
    fallback(&speakers, messages)
}

fn fallback(speakers: &[&Session], messages: &[Message]) -> Recipient {
    let rank = |session: &Session| {
        let last = messages.iter().rposition(|m| own(m, session));
        (session.question.is_some(), last, session.started)
    };
    speakers
        .iter()
        .max_by_key(|session| rank(session))
        .map(|session| Recipient::Session((*session).clone()))
        .unwrap_or(Recipient::NewDean)
}

/// The text of the reply or tell the log holds for a send opsi gave no answer to, if it
/// logged one, with its outcome.
pub fn logged(messages: &[Message], before: usize, session: &str, text: &str) -> Option<Delivery> {
    let found =
        messages.get(before..)?.iter().rev().find(|m| {
            m.kind.by_learner() && m.session == session && m.text.trim() == text.trim()
        })?;
    Some(Delivery {
        delivered: found.delivered?,
        reason: found.reason.clone(),
    })
}

/// One row of the thread.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// A different session speaks from here on.
    Handoff(Role),
    Message(Message),
    /// The session the box writes to is working.
    Writing(Role),
    LeftOff(LeftOff),
}

/// The card shown when no session is open: the latest resume note and the next step.
#[derive(Debug, Clone, PartialEq)]
pub struct LeftOff {
    pub subject: Option<String>,
    pub notes: Vec<String>,
    pub next: Option<DayStep>,
}

/// Today's thread: what was said since midnight, and all of every open session's run.
/// Struck messages and what builders and scouts said stay out. A handoff line marks
/// where another role takes over.
pub fn thread(
    messages: &[Message],
    sessions: &[Session],
    today: Option<&Today>,
    recipient: &Recipient,
    sending: bool,
    now: DateTime<Local>,
) -> Vec<Row> {
    let midnight = start_of_day(now);
    let mut rows = Vec::new();
    let mut speaker: Option<Role> = None;
    for message in messages {
        let shown = !message.struck
            && message.role.speaks()
            && (message.ts >= midnight || sessions.iter().any(|s| own(message, s)));
        if !shown {
            continue;
        }
        if message.kind != Kind::Poke {
            if speaker.is_some_and(|role| role != message.role) {
                rows.push(Row::Handoff(message.role));
            }
            speaker = Some(message.role);
        }
        rows.push(Row::Message(message.clone()));
    }
    let working = recipient.session().is_some_and(Session::working);
    if sending || working {
        rows.push(Row::Writing(recipient.role()));
    }
    let open = sessions.iter().any(|s| s.role.speaks());
    if let (false, Some(today)) = (open, today)
        && let Some(card) = left_off(today, sessions)
    {
        rows.push(Row::LeftOff(card));
    }
    rows
}

fn start_of_day(now: DateTime<Local>) -> Time {
    let midnight = now.date_naive().and_time(NaiveTime::MIN);
    Local
        .from_local_datetime(&midnight)
        .earliest()
        .unwrap_or(now)
        .fixed_offset()
}

fn left_off(today: &Today, sessions: &[Session]) -> Option<LeftOff> {
    let resume = today.resumes.first();
    let notes: Vec<String> = resume
        .map(|r| {
            r.lines
                .iter()
                .map(|line| line.trim().trim_start_matches(['-', '*']).trim())
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let next = day(today, sessions)
        .steps
        .into_iter()
        .find(|step| step.state != StepState::Done && step.start.is_some());
    if notes.is_empty() && next.is_none() {
        return None;
    }
    Some(LeftOff {
        subject: resume.map(|r| r.title.clone()),
        notes,
        next,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    /// Its session is open, or it was begun today.
    Now,
    Waiting,
}

/// One row of the day column. Examined steps that one examiner session takes together
/// are one row.
#[derive(Debug, Clone, PartialEq)]
pub struct DayStep {
    pub title: String,
    pub detail: String,
    pub state: StepState,
    pub start: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub budget_minutes: u32,
    /// What fits the day's minutes, and what was done.
    pub steps: Vec<DayStep>,
    pub more: Vec<DayStep>,
    pub coming: Vec<Coming>,
    pub subjects: Vec<Subject>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Coming {
    pub date: chrono::NaiveDate,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub title: String,
    pub next: String,
}

pub fn day(today: &Today, sessions: &[Session]) -> Day {
    let mut steps = Vec::new();
    let mut more = Vec::new();
    let mut agenda = today.agenda.iter().filter(|s| !s.daily_limit).peekable();
    while let Some(first) = agenda.next() {
        let mut group = vec![first];
        while first.kind.examined()
            && first.status != StepStatus::Done
            && let Some(next) = agenda
                .next_if(|s| s.kind.examined() && s.start.is_none() && s.status == first.status)
        {
            group.push(next);
        }
        let step = day_step(today, sessions, &group);
        match first.status {
            StepStatus::Beyond => more.push(step),
            _ => steps.push(step),
        }
    }
    Day {
        budget_minutes: today.budget_minutes,
        steps,
        more,
        coming: coming(today, &today.upcoming),
        subjects: subjects(today),
    }
}

fn day_step(today: &Today, sessions: &[Session], group: &[&Step]) -> DayStep {
    let first = group[0];
    let minutes: u32 = group.iter().map(|s| s.minutes).sum();
    let open = |role: Role, node: Option<&str>| {
        sessions.iter().any(|s| {
            s.role == role
                && node.is_none_or(|node| {
                    s.topic
                        .as_deref()
                        .zip(s.node.as_deref())
                        .map(|(t, n)| format!("{t}/{n}"))
                        == Some(node.to_string())
                })
        })
    };
    let subject = first.topic.as_deref().map(|t| today.subject(t).to_string());
    let (title, detail, live) = match first.kind {
        StepKind::Lesson => {
            let node = first.nodes.first().map(String::as_str).unwrap_or("");
            let detail = ["lesson".to_string()]
                .into_iter()
                .chain(subject)
                .chain([format!("{minutes} min")])
                .collect::<Vec<_>>()
                .join(" · ");
            (
                today.title(node).to_string(),
                detail,
                open(Role::Tutor, Some(node)),
            )
        }
        StepKind::Diagnostic => {
            let detail = subject
                .into_iter()
                .chain([format!("{minutes} min")])
                .collect::<Vec<_>>()
                .join(" · ");
            ("Placement check".to_string(), detail, false)
        }
        _ => {
            let parts: Vec<String> = group.iter().map(|s| examined_name(s)).collect();
            (
                capitalise(&join_and(&parts)),
                format!("about {minutes} min"),
                open(Role::Examiner, None),
            )
        }
    };
    let state = match first.status {
        StepStatus::Done => StepState::Done,
        _ if live || first.started => StepState::Now,
        _ => StepState::Waiting,
    };
    DayStep {
        title,
        detail,
        state,
        start: first.start.clone().filter(|_| state != StepState::Done),
    }
}

fn examined_name(step: &Step) -> String {
    let count = step.nodes.len().max(1);
    match (step.kind, count) {
        (StepKind::Gate, 1) => "an exam".to_string(),
        (StepKind::Gate, n) => format!("{} exams", number(n)),
        (StepKind::Teach, 1) => "a teach-back".to_string(),
        (StepKind::Teach, n) => format!("{} teach-backs", number(n)),
        (_, 1) => "a review".to_string(),
        (_, n) => format!("{} reviews", number(n)),
    }
}

fn number(n: usize) -> String {
    const WORDS: [&str; 11] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    WORDS
        .get(n)
        .map(|w| w.to_string())
        .unwrap_or_else(|| n.to_string())
}

fn join_and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// "an exam and two reviews" reads "Exam and two reviews" at the head of a step.
fn capitalise(text: &str) -> String {
    let text = text
        .strip_prefix("an ")
        .or_else(|| text.strip_prefix("a "))
        .unwrap_or(text);
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Dated work by the day it opens, with the subjects it belongs to.
fn coming(today: &Today, upcoming: &[Upcoming]) -> Vec<Coming> {
    let mut days: Vec<(chrono::NaiveDate, Vec<&Upcoming>)> = Vec::new();
    for item in upcoming {
        let date = item.opens.with_timezone(&Local).date_naive();
        match days.last_mut() {
            Some((day, items)) if *day == date => items.push(item),
            _ => days.push((date, vec![item])),
        }
    }
    days.into_iter()
        .map(|(date, items)| {
            let count = |kind: UpcomingKind| items.iter().filter(|i| i.kind == kind).count();
            let mut parts = Vec::new();
            for (kind, one, many) in [
                (UpcomingKind::Gate, "an exam", "exams"),
                (UpcomingKind::Teach, "a teach-back", "teach-backs"),
                (UpcomingKind::Review, "a review", "reviews"),
            ] {
                match count(kind) {
                    0 => {}
                    1 => parts.push(one.to_string()),
                    n => parts.push(format!("{} {many}", number(n))),
                }
            }
            let verb = if items.len() == 1 { "opens" } else { "open" };
            let mut subjects: Vec<&str> = Vec::new();
            for item in &items {
                let topic = item.node.split('/').next().unwrap_or("");
                let subject = today.subject(topic);
                if !subjects.contains(&subject) {
                    subjects.push(subject);
                }
            }
            let what = capitalise_keep_article(&join_and(&parts));
            Coming {
                date,
                text: format!("{what} {verb} · {}", subjects.join(", ")),
            }
        })
        .collect()
}

fn capitalise_keep_article(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn subjects(today: &Today) -> Vec<Subject> {
    today
        .topic_titles
        .iter()
        .map(|(topic, title)| {
            let held = today.held.iter().any(|h| &h.topic == topic);
            let focus = today
                .focus
                .iter()
                .find(|f| f.node().split('/').next() == Some(topic.as_str()));
            let next = match (held, focus) {
                (true, _) => "on hold".to_string(),
                (false, Some(Focus::Continue { node })) => format!("next: {}", today.title(node)),
                (false, Some(Focus::Diagnostic { .. })) => "next: a placement check".to_string(),
                (false, None) => "nothing open".to_string(),
            };
            Subject {
                title: title.clone(),
                next,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{AskState, Resume, Status};
    use std::collections::BTreeMap;

    fn at(text: &str) -> Time {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn session(id: &str, role: Role, started: &str) -> Session {
        Session {
            id: id.into(),
            role,
            topic: None,
            node: None,
            started: at(started),
            status: Some(Status::Idle),
            question: None,
            run: at(started),
        }
    }

    fn message(id: &str, session: &Session, kind: Kind, ts: &str) -> Message {
        Message {
            id: id.into(),
            ts: at(ts),
            session: session.id.clone(),
            role: session.role,
            kind,
            text: format!("text of {id}"),
            delivered: kind.by_learner().then_some(true),
            reason: None,
            state: (kind == Kind::Ask).then_some(AskState::Answered),
            run: Some(session.run),
            struck: false,
        }
    }

    fn now() -> DateTime<Local> {
        at("2026-11-24T18:00:00+00:00").with_timezone(&Local)
    }

    fn today(agenda: Vec<Step>) -> Today {
        Today {
            budget_minutes: 45,
            resumes: vec![],
            focus: vec![Focus::Continue {
                node: "rust/r9.2".into(),
            }],
            upcoming: vec![],
            agenda,
            titles: BTreeMap::from([("rust/r9.2".into(), "Result and the ? operator".into())]),
            topic_titles: BTreeMap::from([
                ("go".into(), "Go".into()),
                ("rust".into(), "Rust".into()),
            ]),
            held: vec![],
            channel: true,
        }
    }

    fn step(kind: StepKind, status: StepStatus, nodes: &[&str], start: Option<&[&str]>) -> Step {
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
        }
    }

    #[test]
    fn the_box_writes_to_the_session_whose_question_waits() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let messages = vec![
            message("m1", &tutor, Kind::Ask, "2026-11-24T17:20:00Z"),
            message("m2", &dean, Kind::Say, "2026-11-24T17:30:00Z"),
        ];
        tutor.question = Some("m1".into());
        let chosen = recipient(&[dean.clone(), tutor.clone()], &messages, None, false);
        assert_eq!(chosen, Recipient::Session(tutor.clone()));

        tutor.question = None;
        let chosen = recipient(&[dean.clone(), tutor], &messages, None, false);
        assert_eq!(
            chosen,
            Recipient::Session(dean),
            "else the one that spoke last"
        );
    }

    #[test]
    fn with_no_session_open_the_box_writes_to_a_new_dean() {
        let builder = session("t3", Role::Other, "2026-11-24T17:00:00Z");
        assert_eq!(recipient(&[builder], &[], None, false), Recipient::NewDean);
    }

    #[test]
    fn what_an_earlier_run_said_does_not_count_as_the_session_speaking() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:40:00Z");
        let earlier = Session {
            run: at("2026-11-24T16:00:00Z"),
            ..tutor.clone()
        };
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T17:20:00Z"),
            message("m2", &earlier, Kind::Say, "2026-11-24T17:30:00Z"),
        ];
        let chosen = recipient(&[dean.clone(), tutor], &messages, None, false);
        assert_eq!(chosen, Recipient::Session(dean));
    }

    #[test]
    fn asking_the_dean_holds_until_another_session_speaks() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        tutor.question = Some("m1".into());
        let mut messages = vec![message("m1", &tutor, Kind::Ask, "2026-11-24T17:20:00Z")];
        let pick = Pick {
            role: Role::Dean,
            after: messages.len(),
        };
        let sessions = [dean.clone(), tutor.clone()];
        let chosen = recipient(&sessions, &messages, Some(&pick), false);
        assert_eq!(chosen, Recipient::Session(dean.clone()));

        messages.push(message("m2", &tutor, Kind::Say, "2026-11-24T17:25:00Z"));
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), false),
            Recipient::Session(tutor),
            "the tutor spoke since"
        );
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), true),
            Recipient::Session(dean),
            "text in the box keeps the pick"
        );
        assert_eq!(
            recipient(&[], &messages, Some(&pick), false),
            Recipient::NewDean
        );
    }

    #[test]
    fn a_send_without_an_answer_reads_its_outcome_from_the_log() {
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let mut refused = message("m2", &tutor, Kind::Tell, "2026-11-24T17:20:00Z");
        refused.text = "my answer".into();
        refused.delivered = Some(false);
        refused.reason = Some("the tutor is still working".into());
        let log = vec![
            message("m1", &tutor, Kind::Say, "2026-11-24T17:00:00Z"),
            refused,
        ];
        let outcome = logged(&log, 1, "t1", "my answer\n").unwrap();
        assert!(!outcome.delivered);
        assert_eq!(
            outcome.reason.as_deref(),
            Some("the tutor is still working")
        );
        assert_eq!(
            logged(&log, 2, "t1", "my answer"),
            None,
            "only what came after"
        );
        assert_eq!(logged(&log, 1, "t9", "my answer"), None);
    }

    #[test]
    fn the_thread_opens_on_today_and_marks_each_handoff() {
        let dean = session("t5", Role::Dean, "2026-11-23T08:00:00Z");
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:00:00Z");
        let new_dean = session("t6", Role::Dean, "2026-11-24T17:20:00Z");
        let later_dean = session("t7", Role::Dean, "2026-11-24T17:35:00Z");
        let mut struck = message("m4", &tutor, Kind::Say, "2026-11-24T17:06:00Z");
        struck.struck = true;
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-23T08:10:00Z"),
            message("m2", &dean, Kind::Say, "2026-11-24T09:00:00Z"),
            message("m3", &tutor, Kind::Say, "2026-11-24T17:05:00Z"),
            struck,
            message("m5", &tutor, Kind::Tell, "2026-11-24T17:07:00Z"),
            message("m6", &new_dean, Kind::Say, "2026-11-24T17:30:00Z"),
            message("m7", &later_dean, Kind::Say, "2026-11-24T17:40:00Z"),
        ];
        let rows = thread(&messages, &[], None, &Recipient::NewDean, false, now());
        let shown: Vec<String> = rows
            .iter()
            .map(|row| match row {
                Row::Message(m) => m.id.clone(),
                Row::Handoff(role) => format!("to {}", role.name()),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(shown, ["m2", "to tutor", "m3", "m5", "to dean", "m6", "m7"]);
    }

    #[test]
    fn an_open_session_keeps_its_whole_run_in_the_thread() {
        let tutor = session("t1", Role::Tutor, "2026-11-23T23:30:00Z");
        let messages = vec![message("m1", &tutor, Kind::Say, "2026-11-23T23:40:00Z")];
        let rows = thread(
            &messages,
            std::slice::from_ref(&tutor),
            None,
            &Recipient::Session(tutor.clone()),
            false,
            now(),
        );
        assert!(matches!(&rows[..], [Row::Message(m)] if m.id == "m1"));
    }

    #[test]
    fn a_working_recipient_adds_one_quiet_row_and_no_card() {
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:00:00Z");
        tutor.status = Some(Status::Working);
        let messages = vec![message("m1", &tutor, Kind::Tell, "2026-11-24T17:05:00Z")];
        let day = today(vec![step(
            StepKind::Lesson,
            StepStatus::Today,
            &["rust/r9.2"],
            Some(&["tutor", "rust", "r9.2"]),
        )]);
        let rows = thread(
            &messages,
            std::slice::from_ref(&tutor),
            Some(&day),
            &Recipient::Session(tutor.clone()),
            false,
            now(),
        );
        assert_eq!(rows.last(), Some(&Row::Writing(Role::Tutor)));
        assert!(!rows.iter().any(|r| matches!(r, Row::LeftOff(_))));
    }

    #[test]
    fn with_no_session_open_the_thread_ends_on_the_left_off_card() {
        let mut day = today(vec![
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(
                StepKind::Lesson,
                StepStatus::Today,
                &["rust/r9.2"],
                Some(&["tutor", "rust", "r9.2"]),
            ),
        ]);
        day.resumes = vec![Resume {
            topic: "rust".into(),
            title: "Rust".into(),
            lines: vec![
                "# Resume".into(),
                "- Reached 'can follow along'.".into(),
                "".into(),
            ],
        }];
        let rows = thread(&[], &[], Some(&day), &Recipient::NewDean, false, now());
        let Some(Row::LeftOff(card)) = rows.last() else {
            panic!("no card in {rows:?}");
        };
        assert_eq!(card.subject.as_deref(), Some("Rust"));
        assert_eq!(card.notes, ["Reached 'can follow along'."]);
        let next = card.next.as_ref().unwrap();
        assert_eq!(next.title, "Result and the ? operator");
        assert_eq!(next.start.as_deref().unwrap(), ["tutor", "rust", "r9.2"]);
    }

    #[test]
    fn examined_steps_one_session_takes_are_one_row_without_lesson_names() {
        let day = day(
            &today(vec![
                step(
                    StepKind::Gate,
                    StepStatus::Today,
                    &["rust/r9.1"],
                    Some(&["examiner"]),
                ),
                step(
                    StepKind::Reviews,
                    StepStatus::Today,
                    &["rust/r8.1", "go/g1.1"],
                    None,
                ),
                step(
                    StepKind::Lesson,
                    StepStatus::Today,
                    &["rust/r9.2"],
                    Some(&["tutor", "rust", "r9.2"]),
                ),
                step(
                    StepKind::Lesson,
                    StepStatus::Beyond,
                    &["go/g3.1"],
                    Some(&["tutor", "go", "g3.1"]),
                ),
            ]),
            &[],
        );
        let titles: Vec<&str> = day.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Exam and two reviews", "Result and the ? operator"]
        );
        assert_eq!(day.steps[0].detail, "about 15 min");
        assert_eq!(day.steps[1].detail, "lesson · Rust · 5 min");
        assert_eq!(day.more[0].title, "go/g3.1");
        assert_eq!(day.subjects[1].next, "next: Result and the ? operator");
        assert_eq!(day.subjects[0].next, "nothing open");
    }

    #[test]
    fn the_step_whose_session_is_open_is_now() {
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:00:00Z");
        tutor.topic = Some("rust".into());
        tutor.node = Some("r9.2".into());
        let day = day(
            &today(vec![
                step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
                step(
                    StepKind::Lesson,
                    StepStatus::Today,
                    &["rust/r9.2"],
                    Some(&["tutor", "rust", "r9.2"]),
                ),
            ]),
            &[tutor],
        );
        let states: Vec<StepState> = day.steps.iter().map(|s| s.state).collect();
        assert_eq!(states, [StepState::Done, StepState::Now]);
        assert_eq!(day.steps[0].title, "Exam");
    }

    #[test]
    fn dates_coming_up_group_by_day() {
        let mut day_view = today(vec![]);
        day_view.upcoming = vec![
            Upcoming {
                node: "rust/r9.1".into(),
                kind: UpcomingKind::Gate,
                opens: at("2026-11-26T12:00:00Z"),
            },
            Upcoming {
                node: "rust/r8.1".into(),
                kind: UpcomingKind::Review,
                opens: at("2026-12-01T12:00:00Z"),
            },
            Upcoming {
                node: "go/g1.1".into(),
                kind: UpcomingKind::Review,
                opens: at("2026-12-01T12:30:00Z"),
            },
        ];
        let coming = day(&day_view, &[]).coming;
        let texts: Vec<&str> = coming.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            ["An exam opens · Rust", "Two reviews open · Rust, Go"]
        );
    }
}
