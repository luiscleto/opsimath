//! What the window shows, worked out from the views: who the reply box writes to, the
//! thread's rows, and the day's steps. No GPUI here, so all of it is tested directly.

use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeZone};

use crate::views::{
    Delivery, Evidence, Focus, Graded, GradedResult, Kind, LogEntry, MapNode, MapTopic, Message,
    Role, Session, Step, StepKind, StepStatus, Time, Today, Upcoming, UpcomingKind, find_node,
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
    /// What an examiner's run graded, after its last message.
    Results(Results),
}

/// The card shown when no session is open: the latest resume note and the next step.
#[derive(Debug, Clone, PartialEq)]
pub struct LeftOff {
    pub subject: Option<String>,
    pub notes: Vec<String>,
    pub next: Option<DayStep>,
}

/// The views the thread and the exam room are worked out from.
#[derive(Debug, Clone, Copy)]
pub struct Views<'a> {
    pub messages: &'a [Message],
    pub sessions: &'a [Session],
    pub today: Option<&'a Today>,
    pub map: &'a [MapTopic],
    pub log: &'a [LogEntry],
}

/// Today's thread: what was said since midnight, and all of every open session's run.
/// Struck messages and what builders and scouts said stay out. A handoff line marks
/// where another role takes over. An examiner's run that has stopped examining ends on
/// its results card.
pub fn thread(
    views: Views,
    recipient: &Recipient,
    sending: bool,
    now: DateTime<Local>,
) -> Vec<Row> {
    let midnight = start_of_day(now);
    let shown: Vec<&Message> = views
        .messages
        .iter()
        .filter(|m| {
            !m.struck
                && m.role.speaks()
                && (m.ts >= midnight || views.sessions.iter().any(|s| own(m, s)))
        })
        .collect();
    let mut cards = results_cards(views, &shown, now);
    let mut rows = Vec::new();
    let mut speaker: Option<Role> = None;
    for (index, message) in shown.iter().enumerate() {
        said(&mut rows, &mut speaker, message);
        if let Some(at) = cards.iter().position(|(after, _)| *after == index) {
            rows.push(Row::Results(cards.remove(at).1));
        }
    }
    let working = recipient.session().is_some_and(Session::working);
    if sending || working {
        rows.push(Row::Writing(recipient.role()));
    }
    let open = views.sessions.iter().any(|s| s.role.speaks());
    let ends_on_results = matches!(rows.last(), Some(Row::Results(_)));
    if let (false, false, Some(today)) = (open, ends_on_results, views.today)
        && let Some(card) = left_off(today, views.sessions)
    {
        rows.push(Row::LeftOff(card));
    }
    rows
}

fn said(rows: &mut Vec<Row>, speaker: &mut Option<Role>, message: &Message) {
    if message.kind != Kind::Poke {
        if speaker.is_some_and(|role| role != message.role) {
            rows.push(Row::Handoff(message.role));
        }
        *speaker = Some(message.role);
    }
    rows.push(Row::Message(message.clone()));
}

/// The days before today that the thread holds messages for, newest first.
pub fn days(messages: &[Message], now: DateTime<Local>) -> Vec<NaiveDate> {
    let today = now.date_naive();
    let mut days: Vec<NaiveDate> = messages
        .iter()
        .filter(|m| !m.struck && m.role.speaks())
        .map(|m| m.ts.with_timezone(&Local).date_naive())
        .filter(|day| *day < today)
        .collect();
    days.sort_unstable_by(|a, b| b.cmp(a));
    days.dedup();
    days
}

/// What was said on an earlier day, as the thread showed it.
pub fn history(messages: &[Message], day: NaiveDate) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut speaker = None;
    for message in messages {
        let on_day = message.ts.with_timezone(&Local).date_naive() == day;
        if on_day && !message.struck && message.role.speaks() {
            said(&mut rows, &mut speaker, message);
        }
    }
    rows
}

/// Whether the examiner still has work in today's plan: an examined step not done.
fn examining(today: &Today) -> bool {
    today
        .agenda
        .iter()
        .any(|s| s.kind.examined() && s.status != StepStatus::Done && !s.daily_limit)
}

/// The exam room: the open examiner's current question, the learner's answer to it, and
/// what was said about it since.
#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub examiner: Session,
    /// The question's number in this run; 0 before the first.
    pub number: usize,
    pub question: Option<Message>,
    pub answer: Option<Message>,
    /// The examiner's words and the learner's since the question, or before the first one.
    pub aside: Vec<Message>,
}

/// The room, while an examiner is open and today's plan still holds examined work. Its
/// last words, the feedback and the next step, then belong to the thread.
pub fn room(views: Views) -> Option<Room> {
    let examiner = views.sessions.iter().find(|s| s.role == Role::Examiner)?;
    if !examining(views.today?) {
        return None;
    }
    let run: Vec<&Message> = views.messages.iter().filter(|m| own(m, examiner)).collect();
    let asked = run.iter().rposition(|m| m.kind == Kind::Ask);
    let number = run.iter().filter(|m| m.kind == Kind::Ask).count();
    let after = asked.map_or(0, |index| index + 1);
    let question = asked.map(|index| run[index].clone());
    let answer = question.as_ref().and_then(|question| {
        run[after..]
            .iter()
            .rfind(|m| m.kind == Kind::Reply && m.delivered != Some(false))
            .filter(|_| !question.is_open_question())
            .map(|m| (*m).clone())
    });
    let aside = run[after..]
        .iter()
        .filter(|m| matches!(m.kind, Kind::Say | Kind::Tell))
        .map(|m| (*m).clone())
        .collect();
    Some(Room {
        examiner: examiner.clone(),
        number,
        question,
        answer,
        aside,
    })
}

/// The results card of an examiner's run.
#[derive(Debug, Clone, PartialEq)]
pub struct Results {
    /// "Exam and two reviews".
    pub title: String,
    pub outcomes: Vec<Outcome>,
    pub next: Option<DayStep>,
}

/// One graded lesson on the results card.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub title: String,
    pub passed: bool,
    /// "exam · Rust".
    pub detail: String,
    /// The examiner's note on the grade, when it left one.
    pub reason: Option<String>,
    /// Its level now and when it next opens.
    pub standing: String,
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

/// The examiner runs among `shown` that have stopped examining and graded something,
/// each with the index of its last message.
fn results_cards(views: Views, shown: &[&Message], now: DateTime<Local>) -> Vec<(usize, Results)> {
    let Some(today) = views.today else {
        return Vec::new();
    };
    let mut runs: Vec<(&str, Option<Time>, Time, usize)> = Vec::new();
    for (index, message) in shown.iter().enumerate() {
        if message.role != Role::Examiner {
            continue;
        }
        match runs
            .iter_mut()
            .find(|(id, run, _, _)| *id == message.session && *run == message.run)
        {
            Some(found) => found.3 = index,
            None => runs.push((
                &message.session,
                message.run,
                message.run.unwrap_or(message.ts),
                index,
            )),
        }
    }
    let mut cards = Vec::new();
    for (position, &(id, run, start, last)) in runs.iter().enumerate() {
        let end = runs[position + 1..]
            .iter()
            .filter(|(other, ..)| *other == id)
            .map(|(_, _, start, _)| *start)
            .min();
        let open = views
            .sessions
            .iter()
            .any(|s| s.id == id && run.is_none_or(|run| run == s.run));
        if open && examining(today) {
            continue;
        }
        let graded: Vec<&GradedResult> = today
            .results
            .iter()
            .filter(|r| r.session == id && r.at >= start && end.is_none_or(|end| r.at < end))
            .collect();
        if graded.is_empty() {
            continue;
        }
        cards.push((last, results(views, today, &graded, now)));
    }
    cards
}

fn results(views: Views, today: &Today, graded: &[&GradedResult], now: DateTime<Local>) -> Results {
    let count = |kind: Graded| graded.iter().filter(|r| r.kind == kind).count();
    let mut parts = Vec::new();
    for (kind, one, many) in [
        (Graded::Gate, "an exam", "exams"),
        (Graded::Teach, "a teach-back", "teach-backs"),
        (Graded::Review, "a review", "reviews"),
    ] {
        match count(kind) {
            0 => {}
            1 => parts.push(one.to_string()),
            n => parts.push(format!("{} {many}", number(n))),
        }
    }
    let outcomes = graded
        .iter()
        .map(|result| outcome(views, today, result, now))
        .collect();
    let next = day(today, views.sessions)
        .steps
        .into_iter()
        .find(|step| step.state != StepState::Done && step.start.is_some());
    Results {
        title: capitalise(&join_and(&parts)),
        outcomes,
        next,
    }
}

fn outcome(views: Views, today: &Today, result: &GradedResult, now: DateTime<Local>) -> Outcome {
    let title = today.title(&result.node).to_string();
    let topic = result.node.split('/').next().unwrap_or("");
    let reason = views
        .log
        .iter()
        .find(|entry| entry.node == result.node && entry.ts == result.at)
        .and_then(|entry| entry.note.clone());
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
    Outcome {
        detail: format!("{} · {}", result.kind.name(), today.subject(topic)),
        passed: result.passed,
        reason: reason.filter(|_| !result.passed),
        standing: find_node(views.map, &result.node)
            .map(|node| standing(node, result, now))
            .unwrap_or_default(),
        appeal,
        title,
    }
}

fn ruling_words(ruling: &str) -> &'static str {
    match ruling {
        "upheld" => "Appeal upheld: the grade stands.",
        "regraded" => "Regraded: it counts as passed.",
        "set-aside" => "Set aside: it counts for nothing.",
        _ => "The dean has ruled.",
    }
}

/// "Now at 'can do alone'. The next review opens Sun 13 Dec."
fn standing(node: &MapNode, result: &GradedResult, now: DateTime<Local>) -> String {
    let now_at = format!("Now at '{}'.", level_words(node.level));
    let review = node
        .due
        .map(|due| format!("The next review opens {}.", on_day(due, now)));
    let then = match (result.passed, result.kind) {
        (false, Graded::Gate) => Some(match node.gate_opens {
            Some(opens) => format!(
                "The exam opens again {}.",
                on_day(opens.with_timezone(&Local).date_naive(), now)
            ),
            None => format!(
                "The exam opens again once it is back at '{}'.",
                level_words(3)
            ),
        }),
        _ => review,
    };
    match then {
        Some(then) => format!("{now_at} {then}"),
        None => now_at,
    }
}

/// "today", or "Sun 13 Dec".
fn on_day(date: NaiveDate, now: DateTime<Local>) -> String {
    if date <= now.date_naive() {
        "today".to_string()
    } else {
        date.format("%a %-d %b").to_string()
    }
}

/// A level in the learner's words.
pub fn level_words(level: u8) -> &'static str {
    match level {
        0 => "not started",
        1 => "heard of it",
        2 => "can follow along",
        3 => "can do with help",
        4 => "can do alone",
        _ => "can teach it",
    }
}

/// Some session is working, so its status is worth asking for often.
pub fn busy(sessions: &[Session]) -> bool {
    sessions.iter().any(|s| s.role.speaks() && s.working())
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
    pub topic: String,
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
    let detail = match state {
        StepState::Done => done_detail(today, group),
        _ => detail,
    };
    DayStep {
        title,
        detail,
        state,
        start: first.start.clone().filter(|_| state != StepState::Done),
    }
}

/// "done", and how many of its results today did not pass.
fn done_detail(today: &Today, group: &[&Step]) -> String {
    let failed = today
        .results
        .iter()
        .filter(|r| !r.passed && group.iter().any(|s| s.nodes.contains(&r.node)))
        .filter(|r| {
            group.iter().any(|s| {
                matches!(
                    (s.kind, r.kind),
                    (StepKind::Reviews, Graded::Review)
                        | (StepKind::Gate, Graded::Gate)
                        | (StepKind::Teach, Graded::Teach)
                )
            })
        })
        .count();
    match failed {
        0 => "done".to_string(),
        1 => "done · one result did not pass".to_string(),
        n => format!("done · {} results did not pass", number(n)),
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
                topic: topic.clone(),
                title: title.clone(),
                next,
            }
        })
        .collect()
}

/// One part of a subject on the Subjects sheet, with its lessons.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub title: String,
    pub lessons: Vec<Lesson>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lesson {
    pub key: String,
    pub title: String,
    pub level: u8,
    /// Its level in words: "can do alone · fading".
    pub standing: String,
    pub fading: bool,
    /// What it waits for: "review due", "exam opens Tue 24 Nov".
    pub waits: String,
    /// It is the learner's to do now.
    pub now: bool,
}

pub fn parts(topic: &MapTopic, now: DateTime<Local>) -> Vec<Part> {
    topic
        .modules
        .iter()
        .map(|module| Part {
            title: module.title.clone(),
            lessons: module
                .nodes
                .iter()
                .map(|node| lesson(&topic.name, node, now))
                .collect(),
        })
        .collect()
}

fn lesson(topic: &str, node: &MapNode, now: DateTime<Local>) -> Lesson {
    let mut standing = if node.provisional {
        format!("{} · placed, unconfirmed", level_words(node.level))
    } else {
        level_words(node.level).to_string()
    };
    if node.stale {
        standing.push_str(" · fading");
    }
    let (waits, urgent) = waits(node, now);
    Lesson {
        key: format!("{topic}/{}", node.id),
        title: node.title.clone(),
        level: node.level,
        standing,
        fading: node.stale,
        waits,
        now: urgent,
    }
}

fn waits(node: &MapNode, now: DateTime<Local>) -> (String, bool) {
    if node.appeal_open {
        return ("under appeal".into(), false);
    }
    if node.focus {
        return ("next".into(), true);
    }
    if node.gate_ready {
        return ("exam open".into(), true);
    }
    if node.review_due {
        return ("review due".into(), true);
    }
    if let (3, Some(opens)) = (node.level, node.gate_opens) {
        let day = opens.with_timezone(&Local).date_naive();
        return (format!("exam opens {}", on_day(day, now)), false);
    }
    if let (1.., Some(due)) = (node.level, node.due) {
        return (format!("review opens {}", on_day(due, now)), false);
    }
    if !node.unlocked {
        return ("locked".into(), false);
    }
    (String::new(), false)
}

/// An open lesson on the Subjects sheet: its level, why, and how well it is recalled.
#[derive(Debug, Clone, PartialEq)]
pub struct LessonDetail {
    pub title: String,
    /// "Ownership · review due · recall about 70%".
    pub summary: String,
    pub level: u8,
    pub evidence: Vec<Line>,
}

/// One record behind a lesson's level, newest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub date: String,
    pub what: String,
    pub how: String,
    /// The level it set, when it set one.
    pub level: String,
    /// It counted toward the level.
    pub counted: bool,
}

pub fn detail(
    topic: &MapTopic,
    key: &str,
    log: &[LogEntry],
    now: DateTime<Local>,
) -> Option<LessonDetail> {
    let module = topic
        .modules
        .iter()
        .find(|module| module.nodes.iter().any(|n| topic.node(key) == Some(n)))?;
    let node = topic.node(key)?;
    let (waiting, _) = waits(node, now);
    let recall = node
        .retrievability
        .map(|r| format!("recall about {}%", ((r * 10.).round() * 10.) as u32));
    let summary = [Some(module.title.clone()), Some(waiting), recall]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let mut evidence: Vec<Line> = log
        .iter()
        .filter(|entry| entry.node == key && !entry.struck && !entry.void)
        .filter_map(|entry| line(entry, now))
        .collect();
    evidence.reverse();
    Some(LessonDetail {
        title: node.title.clone(),
        summary,
        level: node.level,
        evidence,
    })
}

fn line(entry: &LogEntry, now: DateTime<Local>) -> Option<Line> {
    let passed = entry.passed();
    let outcome = |what: &str| {
        if passed {
            format!("{what} passed")
        } else {
            format!("{what} did not pass")
        }
    };
    let grader = entry.by.split(',').next().unwrap_or("").trim();
    let graded = format!("graded by the {grader}");
    let (what, how) = match entry.kind {
        Evidence::Diagnostic => ("Placement check".to_string(), graded),
        Evidence::Lesson => (format!("Lesson with the {grader}"), String::new()),
        Evidence::Practice if entry.assisted => (
            "Practice, with help".to_string(),
            format!("does not count toward '{}'", level_words(3)),
        ),
        Evidence::Practice => (outcome("Practice"), format!("{graded}, without help")),
        Evidence::Lab if entry.by.contains("machine") => (
            outcome("Lab"),
            if passed {
                "the checker's tests passed".to_string()
            } else {
                "the checker's tests failed".to_string()
            },
        ),
        Evidence::Lab => (outcome("Lab"), graded),
        Evidence::Review => (outcome("Review"), graded),
        Evidence::Gate => (outcome("Exam"), graded),
        Evidence::Teach => (outcome("Teach-back"), graded),
        Evidence::Override => (
            "Level set by hand".to_string(),
            entry.note.clone().unwrap_or_default(),
        ),
        Evidence::Appeal => (
            "Appealed".to_string(),
            entry.note.clone().unwrap_or_default(),
        ),
        Evidence::Ruling => (
            ruling_words(entry.ruling.as_deref().unwrap_or("")).to_string(),
            entry.note.clone().unwrap_or_default(),
        ),
        Evidence::Other => return None,
    };
    let day = entry.ts.with_timezone(&Local).date_naive();
    Some(Line {
        date: if day == now.date_naive() {
            "today".to_string()
        } else {
            day.format("%a %-d %b").to_string()
        },
        what,
        how,
        level: entry.level.map(level_words).unwrap_or("").to_string(),
        counted: !(entry.kind == Evidence::Practice && entry.assisted),
    })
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
            results: vec![],
        }
    }

    fn views<'a>(
        messages: &'a [Message],
        sessions: &'a [Session],
        today: Option<&'a Today>,
    ) -> Views<'a> {
        Views {
            messages,
            sessions,
            today,
            map: &[],
            log: &[],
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
        let rows = thread(
            views(&messages, &[], None),
            &Recipient::NewDean,
            false,
            now(),
        );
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
            views(&messages, std::slice::from_ref(&tutor), None),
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
            views(&messages, std::slice::from_ref(&tutor), Some(&day)),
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
        let rows = thread(
            views(&[], &[], Some(&day)),
            &Recipient::NewDean,
            false,
            now(),
        );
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

    fn graded(node: &str, kind: Graded, passed: bool, when: &str, by: &str) -> GradedResult {
        GradedResult {
            node: node.into(),
            kind,
            passed,
            at: at(when),
            session: by.into(),
            appeal: None,
            reason: None,
            appealable: !passed,
        }
    }

    fn map_node(id: &str, title: &str, level: u8) -> MapNode {
        MapNode {
            id: id.into(),
            title: title.into(),
            level,
            provisional: false,
            due: None,
            review_due: false,
            retrievability: None,
            stale: false,
            gate_opens: None,
            gate_ready: false,
            unlocked: true,
            focus: false,
            appeal_open: false,
        }
    }

    fn rust_map(nodes: Vec<MapNode>) -> Vec<MapTopic> {
        vec![MapTopic {
            name: "rust".into(),
            title: "Rust".into(),
            modules: vec![crate::views::MapModule {
                id: "r9".into(),
                title: "Errors".into(),
                nodes,
            }],
        }]
    }

    fn entry(node: &str, kind: Evidence, grade: Option<&str>, ts: &str, by: &str) -> LogEntry {
        LogEntry {
            ts: at(ts),
            node: node.into(),
            kind,
            grade: grade.map(str::to_string),
            level: None,
            assisted: false,
            by: by.into(),
            session: "t2".into(),
            note: None,
            ruling: None,
            struck: false,
            void: false,
        }
    }

    /// An examiner run: a question answered, a second one open.
    fn exam_run(examiner: &Session) -> Vec<Message> {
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

    #[test]
    fn the_room_holds_the_open_question_and_what_was_said_about_it() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            Some(&["examiner"]),
        )]);
        let sessions = [examiner.clone()];
        let room = room(views(&messages, &sessions, Some(&plan))).unwrap();
        assert_eq!(room.number, 2);
        assert_eq!(room.question.as_ref().unwrap().id, "m3");
        assert_eq!(room.answer, None, "the question is still open");
        let aside: Vec<&str> = room.aside.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(aside, ["m4", "m5"]);
    }

    #[test]
    fn an_answered_question_shows_its_answer_until_the_next_one() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut messages = exam_run(&examiner);
        messages[3].state = Some(AskState::Answered);
        let mut reply = message("m6", &examiner, Kind::Reply, "2026-11-24T17:10:00Z");
        reply.text = "my answer".into();
        messages.push(reply);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner];
        let room = room(views(&messages, &sessions, Some(&plan))).unwrap();
        assert_eq!(room.answer.unwrap().text, "my answer");
    }

    #[test]
    fn before_the_first_question_the_room_shows_what_the_examiner_said() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = vec![message("m0", &examiner, Kind::Say, "2026-11-24T17:04:00Z")];
        let plan = today(vec![step(
            StepKind::Reviews,
            StepStatus::Today,
            &["go/g1.1"],
            None,
        )]);
        let sessions = [examiner];
        let room = room(views(&messages, &sessions, Some(&plan))).unwrap();
        assert_eq!((room.number, room.question), (0, None));
        assert_eq!(room.aside[0].id, "m0");
    }

    #[test]
    fn there_is_no_room_once_the_examined_work_is_done_or_without_an_examiner() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let done = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);
        let open = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner];
        assert_eq!(room(views(&messages, &sessions, Some(&done))), None);
        assert_eq!(room(views(&messages, &[tutor], Some(&open))), None);
        assert_eq!(room(views(&messages, &sessions, None)), None);
    }

    #[test]
    fn a_run_that_stopped_examining_ends_on_its_results() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut plan = today(vec![
            step(StepKind::Reviews, StepStatus::Done, &["go/g1.1"], None),
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(
                StepKind::Lesson,
                StepStatus::Today,
                &["rust/r9.2"],
                Some(&["tutor", "rust", "r9.2"]),
            ),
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
        let rows = thread(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(examiner.clone()),
            false,
            now(),
        );
        let Some(Row::Results(card)) = rows.last() else {
            panic!("no results card in {rows:?}");
        };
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
        assert_eq!(
            card.next.as_ref().unwrap().title,
            "Result and the ? operator"
        );

        let examining = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let rows = thread(
            views(&messages, &sessions, Some(&examining)),
            &Recipient::Session(examiner),
            false,
            now(),
        );
        assert!(!rows.iter().any(|r| matches!(r, Row::Results(_))));
    }

    #[test]
    fn a_closed_examiners_results_replace_the_left_off_card() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut plan = today(vec![step(
            StepKind::Lesson,
            StepStatus::Today,
            &["rust/r9.2"],
            Some(&["tutor", "rust", "r9.2"]),
        )]);
        plan.results = vec![graded(
            "go/g1.1",
            Graded::Review,
            true,
            "2026-11-24T17:06:30Z",
            "t2",
        )];
        let rows = thread(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            false,
            now(),
        );
        assert!(matches!(rows.last(), Some(Row::Results(_))));
        assert!(!rows.iter().any(|r| matches!(r, Row::LeftOff(_))));
    }

    #[test]
    fn a_result_says_the_level_now_and_what_brings_it_back() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let mut plan = today(vec![]);
        plan.results = vec![
            graded(
                "rust/r4.1",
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
        ];
        plan.results[1].appeal = Some("upheld".into());
        plan.results[1].reason = Some("The transfer answer missed From.".into());
        let mut passed = map_node("r4.1", "Moves and copies", 4);
        passed.due = NaiveDate::from_ymd_opt(2026, 12, 13);
        let failed = map_node("r9.1", "Recoverable errors with Result", 2);
        let map = rust_map(vec![passed, failed]);
        let mut log = vec![entry(
            "rust/r9.1",
            Evidence::Gate,
            Some("again"),
            "2026-11-24T17:11:00Z",
            "examiner",
        )];
        log[0].note = Some("Recall was right; the problem was not.".into());
        let seen = Views {
            map: &map,
            log: &log,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = thread(seen, &Recipient::NewDean, false, now());
        let Some(Row::Results(card)) = rows.last() else {
            panic!("no card");
        };
        assert_eq!(
            card.outcomes[0].standing,
            "Now at 'can do alone'. The next review opens Sun 13 Dec."
        );
        assert_eq!(card.outcomes[0].reason, None);
        assert_eq!(
            card.outcomes[1].standing,
            "Now at 'can follow along'. The exam opens again once it is back at 'can do with help'."
        );
        assert_eq!(
            card.outcomes[1].reason.as_deref(),
            Some("Recall was right; the problem was not.")
        );
        assert_eq!(
            card.outcomes[1].appeal,
            Appeal::Filed {
                status: "Appeal upheld: the grade stands.".into(),
                reason: Some("The transfer answer missed From.".into())
            }
        );
    }

    #[test]
    fn a_done_examined_step_counts_the_results_that_did_not_pass() {
        let mut plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);
        plan.results = vec![graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-24T17:11:00Z",
            "t2",
        )];
        assert_eq!(
            day(&plan, &[]).steps[0].detail,
            "done · one result did not pass"
        );
    }

    #[test]
    fn history_lists_earlier_days_and_shows_one_of_them() {
        let dean = session("t5", Role::Dean, "2026-11-20T08:00:00Z");
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-20T09:00:00Z"),
            message("m2", &dean, Kind::Say, "2026-11-22T09:00:00Z"),
            message("m3", &dean, Kind::Tell, "2026-11-22T09:05:00Z"),
            message("m4", &dean, Kind::Say, "2026-11-24T09:00:00Z"),
        ];
        let found = days(&messages, now());
        assert_eq!(
            found,
            [
                NaiveDate::from_ymd_opt(2026, 11, 22).unwrap(),
                NaiveDate::from_ymd_opt(2026, 11, 20).unwrap()
            ]
        );
        let rows = history(&messages, found[0]);
        let ids: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Message(m) => Some(m.id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(ids, ["m2", "m3"]);
    }

    #[test]
    fn only_a_working_session_that_speaks_is_busy() {
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:00:00Z");
        let mut builder = session("t3", Role::Other, "2026-11-24T17:00:00Z");
        builder.status = Some(Status::Working);
        assert!(!busy(&[tutor.clone(), builder]));
        tutor.status = Some(Status::Working);
        assert!(busy(&[tutor]));
    }

    #[test]
    fn subjects_list_each_lesson_with_what_it_waits_for() {
        let mut due = map_node("r9.1", "Recoverable errors with Result", 4);
        due.review_due = true;
        due.stale = true;
        let mut gate = map_node("r9.2", "Result and the ? operator", 3);
        gate.gate_opens = Some(at("2026-11-26T10:00:00Z"));
        let mut later = map_node("r9.3", "Custom error types", 4);
        later.due = NaiveDate::from_ymd_opt(2026, 12, 1);
        let mut locked = map_node("r9.4", "Errors in main", 0);
        locked.unlocked = false;
        let map = rust_map(vec![due, gate, later, locked]);
        let parts = parts(&map[0], now());
        assert_eq!(parts[0].title, "Errors");
        let lessons = &parts[0].lessons;
        assert_eq!(lessons[0].standing, "can do alone · fading");
        assert!(lessons[0].fading);
        assert_eq!(
            (lessons[0].waits.as_str(), lessons[0].now),
            ("review due", true)
        );
        assert_eq!(lessons[1].waits, "exam opens Thu 26 Nov");
        assert_eq!(lessons[2].waits, "review opens Tue 1 Dec");
        assert_eq!(
            (lessons[3].standing.as_str(), lessons[3].waits.as_str()),
            ("not started", "locked")
        );
    }

    #[test]
    fn an_open_lesson_lists_the_evidence_for_its_level_newest_first() {
        let mut node = map_node("r9.1", "Recoverable errors with Result", 4);
        node.retrievability = Some(0.72);
        node.review_due = true;
        let map = rust_map(vec![node]);
        let mut help = entry(
            "rust/r9.1",
            Evidence::Practice,
            Some("good"),
            "2026-11-02T10:00:00Z",
            "tutor",
        );
        help.assisted = true;
        let mut placed = entry(
            "rust/r9.1",
            Evidence::Diagnostic,
            None,
            "2026-11-01T10:00:00Z",
            "dean",
        );
        placed.level = Some(2);
        let mut struck = entry(
            "rust/r9.1",
            Evidence::Gate,
            Some("good"),
            "2026-11-05T10:00:00Z",
            "examiner",
        );
        struck.struck = true;
        let log = vec![
            placed,
            help,
            entry(
                "rust/r9.1",
                Evidence::Lab,
                Some("good"),
                "2026-11-04T10:00:00Z",
                "tutor, machine-checked",
            ),
            struck,
            entry(
                "rust/r9.1",
                Evidence::Gate,
                Some("good"),
                "2026-11-24T10:00:00Z",
                "examiner",
            ),
            entry(
                "go/g1.1",
                Evidence::Review,
                Some("good"),
                "2026-11-24T10:00:00Z",
                "examiner",
            ),
        ];
        let detail = detail(&map[0], "rust/r9.1", &log, now()).unwrap();
        assert_eq!(detail.summary, "Errors · review due · recall about 70%");
        let lines: Vec<(&str, &str, &str)> = detail
            .evidence
            .iter()
            .map(|l| (l.date.as_str(), l.what.as_str(), l.how.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("today", "Exam passed", "graded by the examiner"),
                ("Wed 4 Nov", "Lab passed", "the checker's tests passed"),
                (
                    "Mon 2 Nov",
                    "Practice, with help",
                    "does not count toward 'can do with help'"
                ),
                ("Sun 1 Nov", "Placement check", "graded by the dean"),
            ]
        );
        assert!(!detail.evidence[2].counted);
        assert_eq!(detail.evidence[3].level, "can follow along");
        assert!(super::detail(&map[0], "rust/r1.1", &log, now()).is_none());
    }
}
