//! What the window shows, worked out from the views: who the reply box writes to, the
//! thread's rows, and the day's steps. No GPUI here, so all of it is tested directly.

use std::collections::HashSet;

use chrono::{DateTime, Local, NaiveDate};

use crate::views::{
    Delivery, Evidence, Focus, Focused, Graded, GradedResult, Kind, Lab, LastCheck, LogEntry,
    MapNode, MapTopic, Message, NextExam, PastRun, Resume, Role, Session, Started, Step, StepKind,
    StepStatus, Takes, Time, Today, Unrecorded, Upcoming, UpcomingKind, find_node,
};

/// Who the reply box writes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Recipient {
    Session(Session),
    /// No dean is open: sending starts one first.
    NewDean,
    /// The session the learner was writing to has closed. Nothing is sent until they
    /// choose again.
    Closed(Role),
}

impl Recipient {
    pub fn role(&self) -> Role {
        match self {
            Recipient::Session(session) => session.role,
            Recipient::NewDean => Role::Dean,
            Recipient::Closed(role) => *role,
        }
    }

    pub fn session(&self) -> Option<&Session> {
        match self {
            Recipient::Session(session) => Some(session),
            Recipient::NewDean | Recipient::Closed(_) => None,
        }
    }

    /// The run the box writes to, by session id and start: a host gives ids again.
    pub fn run(&self) -> Option<(String, Time)> {
        self.session().map(|s| (s.id.clone(), s.run))
    }
}

/// Whom the box wrote to when the learner began typing. It holds until the box is empty
/// again, so a session that asks or closes meanwhile does not take their text.
#[derive(Debug, Clone, PartialEq)]
pub enum Pin {
    Run { id: String, run: Time, role: Role },
    NewDean,
}

impl Pin {
    /// None for a recipient that has closed: there is nothing to hold to.
    pub fn from(recipient: &Recipient) -> Option<Pin> {
        match recipient {
            Recipient::Session(session) => Some(Pin::Run {
                id: session.id.clone(),
                run: session.run,
                role: session.role,
            }),
            Recipient::NewDean => Some(Pin::NewDean),
            Recipient::Closed(_) => None,
        }
    }
}

/// The learner's own choice of recipient: "Ask the dean".
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub role: Role,
    /// The session chosen, when the learner chose one, such as one of two tutors open;
    /// otherwise the open session of the role.
    pub session: Option<String>,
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

/// The session the box writes to. While the box has text, the one it named when the
/// learner began typing, or none if that one has closed. The learner's pick holds while
/// no other session has spoken since. An examiner that is `examining`, by id, is written to
/// only in its room, so the box never takes it on its own. Otherwise: the session whose question waits, else the one that spoke
/// last, else the newest. With no session open, the dean.
pub fn recipient(
    sessions: &[Session],
    messages: &[Message],
    pick: Option<&Pick>,
    pin: Option<&Pin>,
    examining: Option<&str>,
) -> Recipient {
    let speakers: Vec<&Session> = sessions.iter().filter(|s| s.role.speaks()).collect();
    match pin {
        Some(Pin::Run { id, run, role }) => {
            return match speakers.iter().find(|s| s.id == *id && s.run == *run) {
                Some(session) => Recipient::Session((*session).clone()),
                None => Recipient::Closed(*role),
            };
        }
        Some(Pin::NewDean) => {
            return match speakers.iter().find(|s| s.role == Role::Dean) {
                Some(dean) => Recipient::Session((*dean).clone()),
                None => Recipient::NewDean,
            };
        }
        None => {}
    }
    let speakers: Vec<&Session> = speakers
        .into_iter()
        .filter(|s| Some(s.id.as_str()) != examining)
        .collect();
    if let Some(pick) = pick.filter(|pick| !lapsed(pick, messages)) {
        let chosen = |s: &&&Session| match &pick.session {
            Some(id) => &s.id == id,
            None => s.role == pick.role,
        };
        return match speakers.iter().find(chosen) {
            Some(session) => Recipient::Session((*session).clone()),
            None if pick.role == Role::Dean => Recipient::NewDean,
            None => fallback(&speakers, messages),
        };
    }
    fallback(&speakers, messages)
}

/// What the line above the reply box says: whom it writes to, naming the subject when
/// another session of the same role is open, and the one state the box is in.
pub fn to_line(
    recipient: &Recipient,
    question: bool,
    fresh: bool,
    subject: Option<&str>,
) -> (String, Option<&'static str>) {
    let who = match subject {
        Some(subject) => format!("the {} ({subject})", recipient.role().name()),
        None => format!("the {}", recipient.role().name()),
    };
    let note = match (recipient, question, fresh) {
        (Recipient::Closed(_), _, _) => {
            Some("closed. Your message stays here: clear the box, or ask the dean.")
        }
        (Recipient::NewDean, _, _) => Some("the dean starts when you send"),
        (Recipient::Session(session), _, _) if session.blocked() => {
            Some("waiting on a prompt in its own terminal")
        }
        (Recipient::Session(_), true, false) => Some("answering the question above"),
        (Recipient::Session(_), true, true) => {
            Some("open now, answering its question, not the conversation above")
        }
        (Recipient::Session(_), false, true) => {
            Some("open now; a new message, not a reply to the conversation above")
        }
        (Recipient::Session(_), false, false) => None,
    };
    (who, note)
}

/// The subject to name beside the session the box writes to, when another open session
/// has its role, as two tutors of different subjects do.
pub fn twin_subject(
    recipient: &Recipient,
    sessions: &[Session],
    today: Option<&Today>,
) -> Option<String> {
    let session = recipient.session()?;
    let twins = sessions
        .iter()
        .filter(|s| s.role == session.role && s.id != session.id)
        .count();
    if twins == 0 {
        return None;
    }
    let topic = session.topic.as_deref()?;
    Some(
        today
            .and_then(|t| t.topic_titles.get(topic).cloned())
            .unwrap_or_else(|| topic.to_string()),
    )
}

/// The question a send from the thread's box answers: the open question of the session it
/// writes to, except an examiner's while it examines, which only the room answers, and
/// never for an appeal.
pub fn answers(recipient: &Recipient, examining: Option<&str>, appeal: bool) -> Option<String> {
    let session = recipient.session()?;
    if appeal || Some(session.id.as_str()) == examining {
        return None;
    }
    session.question.clone()
}

/// What came of `opsi start`: the role of the session it started, showed or found open,
/// else why nothing started.
pub fn start_outcome(started: &Started) -> Result<Option<Role>, String> {
    match &started.reason {
        Some(reason) => Err(reason.clone()),
        None if started.started || started.shown || started.id.is_some() => Ok(started.role),
        None => Err("opsi did not say why".into()),
    }
}

/// Another session has spoken since the learner picked, so the pick no longer holds.
pub fn lapsed(pick: &Pick, messages: &[Message]) -> bool {
    let other = |m: &Message| match &pick.session {
        Some(id) => &m.session != id,
        None => m.role != pick.role,
    };
    messages
        .get(pick.after..)
        .unwrap_or_default()
        .iter()
        .any(|m| other(m) && !m.struck && matches!(m.kind, Kind::Say | Kind::Ask))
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

/// The reply or tell of `text` the log holds for a send opsi gave no answer to, with its
/// outcome. Only what came after `after`, the newest message read before sending, counts.
pub fn logged(messages: &[Message], sent: &Sent) -> Option<Delivery> {
    let start = match sent.after {
        Some(id) => messages.iter().position(|m| m.id == id)? + 1,
        None => 0,
    };
    let found = messages[start..].iter().rev().find(|m| {
        m.kind == sent.kind
            && m.session == sent.session
            && m.ts >= sent.since
            && (sent.run.is_none() || m.run.is_none() || m.run == sent.run)
            && m.answers.as_deref() == sent.question
            && m.text.trim() == sent.text.trim()
    })?;
    Some(Delivery {
        delivered: found.delivered?,
        reason: found.reason.clone(),
    })
}

/// A message on its way, for finding it in the log when opsi did not answer.
#[derive(Debug, Clone)]
pub struct Sent<'a> {
    /// The last message the window had read before sending.
    pub after: Option<&'a str>,
    /// When the send began, to the second, as the log records it.
    pub since: Time,
    pub session: &'a str,
    pub run: Option<Time>,
    /// The question it answers, for a reply.
    pub question: Option<&'a str>,
    pub kind: Kind,
    pub text: &'a str,
}

/// What the box holds once `sent` has arrived: empty, or what the learner added after it
/// while it was on its way. None when they changed the text itself, which then stays.
pub fn after_send(current: &str, sent: &str) -> Option<String> {
    let rest = current.trim_start().strip_prefix(sent.trim())?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim().to_string())
}

/// What the box holds after "Appeal this result": the appeal's first words, after an
/// appeal already there. None when it holds a draft to someone else, which stays as it
/// is.
/// `files`: files wait in the box, which are someone else's too unless it holds an
/// appeal already.
pub fn appeal_text(typed: &str, files: bool, draft: &str, appealing: bool) -> Option<String> {
    let typed = typed.trim();
    match (appealing, typed.is_empty()) {
        (true, true) => Some(draft.to_string()),
        (true, false) => Some(format!("{typed}\n\n{draft}")),
        (false, true) if !files => Some(draft.to_string()),
        (false, _) => None,
    }
}

/// The box still holds the appeal it was given: its first words are still in it.
pub fn still_appealing(text: &str, draft: &str) -> bool {
    text.contains(draft.trim())
}

/// Whom the box stays pinned to once a send arrived: no one when it is empty, else the
/// session the rest was typed or the files attached for.
pub fn pin_after_send(rest: &str, files: bool, pin: Option<Pin>) -> Option<Pin> {
    if rest.trim().is_empty() && !files {
        None
    } else {
        pin
    }
}

/// A session waiting on a prompt in its own terminal, such as a permission question or a
/// login. Nothing the learner writes here reaches it until they answer there.
#[derive(Debug, Clone, PartialEq)]
pub struct Blocked {
    pub id: String,
    pub role: Role,
}

impl Blocked {
    pub fn of(session: &Session) -> Option<Blocked> {
        session.blocked().then(|| Blocked {
            id: session.id.clone(),
            role: session.role,
        })
    }

    pub fn words(&self) -> String {
        format!(
            "The {} is waiting on a prompt in its own terminal, such as a permission \
             question or a login. Answer it there; nothing you write here reaches it until then.",
            self.role.name()
        )
    }
}

/// What started to wait for the learner between two reads of the sessions, as a
/// notification's summary: a question that opened, or a session blocked on its own
/// terminal. The first read gives none, since what waits then is already on screen.
pub fn alerts(before: Option<&[Session]>, after: &[Session]) -> Vec<String> {
    let Some(before) = before else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for session in after.iter().filter(|s| s.role.speaks()) {
        // A host gives ids again: the same session is the same id and the same run.
        let was = before
            .iter()
            .find(|s| s.id == session.id && s.run == session.run);
        let who = session.role.name();
        if session.blocked() {
            if !was.is_some_and(Session::blocked) {
                out.push(format!("The {who} needs you in its terminal"));
            }
            // Its question waits behind the prompt: nothing written here reaches it.
            continue;
        }
        let asked = session.question.is_some()
            && was.and_then(|s| s.question.as_ref()) != session.question.as_ref();
        if asked {
            out.push(format!("The {who} is waiting for your answer"));
        }
    }
    out
}

/// The notifications to send after a read of the sessions: none while the learner turned
/// them off or the window is the one in use, where what waits shows.
pub fn to_notify(
    before: Option<&[Session]>,
    after: &[Session],
    on: bool,
    in_use: bool,
) -> Vec<String> {
    match on && !in_use {
        true => alerts(before, after),
        false => Vec::new(),
    }
}

/// What came of asking to show a blocked session's terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum Terminal {
    /// opsi is asked.
    Asking,
    /// The host brought its window forward.
    Shown,
    /// A terminal opened on the session through the system's terminal.
    Opened,
    /// Open a terminal on it with this command, through the system's terminal.
    Open(Vec<String>),
    /// No terminal can be opened from here: the learner runs this in one.
    Command(String),
    /// Why it cannot be reached, in opsi's words.
    Failed(String),
}

/// What follows `opsi sessions focus`: the window it brought forward, else a terminal on
/// the command opsi gives, opened when `can_open` a terminal, else shown to run by hand.
pub fn after_focus(focused: &Focused, can_open: bool) -> Terminal {
    if focused.shown {
        return Terminal::Shown;
    }
    match &focused.attach {
        Some(argv) if !argv.is_empty() && can_open => Terminal::Open(argv.clone()),
        Some(argv) if !argv.is_empty() => Terminal::Command(shell_line(argv)),
        _ => Terminal::Failed(
            focused
                .reason
                .clone()
                .unwrap_or_else(|| "opsi did not say why it could not show it".into()),
        ),
    }
}

/// A command's words as a shell reads them back: each word that holds anything but
/// letters, digits and `-_./=:,@+%` is put in single quotes.
pub fn shell_line(argv: &[String]) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./=:,@+%".contains(c);
    argv.iter()
        .map(|word| match !word.is_empty() && word.chars().all(plain) {
            true => word.clone(),
            false => format!("'{}'", word.replace('\'', "'\\''")),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// One row of the thread.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// The next earlier day, not yet shown: reaching it shows it.
    Earlier(NaiveDate),
    /// An earlier day begins, or today, under earlier days.
    Date(NaiveDate),
    /// A chapter's head: a row that folds and opens, or, for the chapter the box writes
    /// to, a divider.
    Chapter(Head),
    /// A chapter struck from the record: one quiet line that shows it on request.
    Struck(Head),
    Message(Message),
    /// The session the box writes to is working.
    Writing(Role),
    /// A session waits on a prompt in its own terminal, after its chapter: the notice in
    /// full, with its button, for the session the box writes to, else one line.
    Blocked {
        blocked: Blocked,
        full: bool,
    },
    /// A finished chapter that graded nothing ends on this line.
    Ended(String),
    /// The step to take next, under the end line of the chapter that has just ended.
    Next(Next),
    /// What an examiner's run graded, after its last message.
    Results(Results),
}

/// The head of one session's run in the thread.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    /// Names the run, for remembering whether the learner opened it.
    pub key: String,
    /// "Lesson: Lifetime annotations".
    pub what: String,
    pub role: Role,
    /// When its run began; none for a dean the box starts when the learner sends.
    pub at: Option<Time>,
    /// The day, for a chapter of an earlier day.
    pub day: Option<NaiveDate>,
    pub count: usize,
    pub open: bool,
    /// The chapter the box writes to: always open.
    pub current: bool,
    /// Its session is open now.
    pub live: bool,
    /// When a closed chapter ended.
    pub until: Option<Time>,
    /// When the conversation it continues began.
    pub follows: Option<Time>,
}

impl Head {
    /// "the tutor · 13:05 · now", "the dean · 09:50 to 14:30 · ended", with the day for
    /// an earlier one.
    pub fn who(&self) -> String {
        let Some(at) = self.at else {
            return format!("the {}", self.role.name());
        };
        let local = at.with_timezone(&Local);
        let when = match self.day {
            Some(_) => local.format("%a %-d %b, %H:%M").to_string(),
            None => local.format("%H:%M").to_string(),
        };
        let span = match (self.live, self.until) {
            (true, _) => format!("{when} · now"),
            (false, Some(until)) => {
                let end = until.with_timezone(&Local);
                let end = if end.date_naive() == local.date_naive() {
                    end.format("%H:%M").to_string()
                } else {
                    end.format("%a %-d %b, %H:%M").to_string()
                };
                format!("{when} to {end} · ended")
            }
            (false, None) => when,
        };
        format!("the {} · {span}", self.role.name())
    }

    /// "continues the conversation from 09:50", for a session that continues another.
    pub fn continues(&self) -> Option<String> {
        let from = self.follows?.with_timezone(&Local);
        let same_day = self
            .at
            .is_some_and(|at| at.with_timezone(&Local).date_naive() == from.date_naive());
        let when = if same_day {
            from.format("%H:%M").to_string()
        } else {
            from.format("%a %-d %b, %H:%M").to_string()
        };
        Some(format!("continues the conversation from {when}"))
    }
}

/// Whether what the learner types now is a new message rather than a reply to what they
/// read: the list is scrolled up and the chapter at its top is not the box's.
pub fn new_message(rows: &[Row], top: usize, scrolled_up: bool) -> bool {
    scrolled_up && heading(rows, top).is_some_and(|head| !head.current)
}

/// "Where you left off" on the home page: the resume note of the next step's subject
/// first, then the other subjects' notes, each under its subject's name.
#[derive(Debug, Clone, PartialEq)]
pub struct LeftOff {
    /// The next step's subject's note; none when that subject has none.
    pub first: Option<Note>,
    pub others: Vec<Note>,
}

/// One subject's resume note.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub topic: String,
    pub subject: String,
    /// "from the tutor, yesterday at 14:13".
    pub from: Option<String>,
    pub lines: Vec<String>,
}

/// The step a card proposes.
#[derive(Debug, Clone, PartialEq)]
pub struct Next {
    pub step: DayStep,
    /// Nothing is left within today's time; this is the first step beyond it.
    pub beyond: bool,
}

/// The views the thread and the exam room are worked out from.
#[derive(Debug, Clone, Copy)]
pub struct Views<'a> {
    pub messages: &'a [Message],
    pub sessions: &'a [Session],
    pub today: Option<&'a Today>,
    pub map: &'a [MapTopic],
    pub past: &'a [PastRun],
}

/// How the thread is shown: to whom the box writes, and what the learner opened.
#[derive(Debug, Clone, Copy)]
pub struct Show<'a> {
    pub recipient: &'a Recipient,
    pub sending: bool,
    /// Chapters the learner opened or folded, against how each starts.
    pub toggled: &'a HashSet<String>,
    /// How many earlier days the thread reaches back.
    pub days: usize,
    pub now: DateTime<Local>,
}

/// The thread's rows, and how many earlier days it could reach back to.
#[derive(Debug, Clone, PartialEq)]
pub struct Thread {
    pub rows: Vec<Row>,
    pub earlier: usize,
}

/// One session's run: what it said and what the learner said to it.
#[derive(Debug, Clone)]
struct Chapter<'a> {
    session: &'a str,
    run: Option<Time>,
    first: Time,
    role: Role,
    topic: Option<&'a str>,
    node: Option<&'a str>,
    messages: Vec<&'a Message>,
    struck: bool,
}

impl Chapter<'_> {
    fn last(&self) -> Time {
        self.messages.last().map_or(self.first, |m| m.ts)
    }

    fn start(&self) -> Time {
        self.run.unwrap_or(self.first)
    }

    fn key(&self) -> String {
        chapter_key(self.session, self.start(), self.struck)
    }

    /// The run `session` is, open or closed.
    fn is_run(&self, id: &str, run: Time) -> bool {
        self.session == id && self.run.map_or(self.first >= run, |own| own == run)
    }
}

/// Names a run whatever offset its time was written in.
fn chapter_key(session: &str, start: Time, struck: bool) -> String {
    let struck = if struck { "/struck" } else { "" };
    format!("{session}@{}{struck}", start.timestamp())
}

/// What was said, by run. A message without a run joins the latest run opsi knows of its
/// session that began before it. Struck messages are chapters of their own.
fn chapters<'a>(views: &Views<'a>) -> Vec<Chapter<'a>> {
    let mut out: Vec<Chapter<'a>> = Vec::new();
    for message in views
        .messages
        .iter()
        .filter(|m| m.role.speaks() && m.kind != Kind::Other)
    {
        let run = message.run.or_else(|| {
            let live = views.sessions.iter().map(|s| (&s.id, s.run));
            let past = views.past.iter().map(|p| (&p.id, p.run));
            live.chain(past)
                .filter(|(id, run)| **id == message.session && *run <= message.ts)
                .map(|(_, run)| run)
                .max()
        });
        let day = |at: Time| at.with_timezone(&Local).date_naive();
        let found = out.iter_mut().rev().find(|c| {
            c.session == message.session
                && c.run == run
                && c.struck == message.struck
                && c.role == message.role
                && (run.is_some() || day(c.last()) == day(message.ts))
        });
        match found {
            Some(chapter) => {
                chapter.topic = chapter.topic.or(message.topic.as_deref());
                chapter.node = chapter.node.or(message.node.as_deref());
                chapter.messages.push(message);
            }
            None => out.push(Chapter {
                session: &message.session,
                run,
                first: message.ts,
                role: message.role,
                topic: message.topic.as_deref(),
                node: message.node.as_deref(),
                messages: vec![message],
                struck: message.struck,
            }),
        }
    }
    out
}

/// The thread, as chapters. Each run of a session is one, under a head that says what it
/// was, who with and when. The last is the one the box writes to; with no session open,
/// the dean's, even before the dean has said anything. A chapter that has just ended stays
/// open above it until the learner writes to someone else or starts a step; every other
/// chapter folds to its head, and a struck one to one quiet line. Earlier days come above
/// today's, `show.days` of them, each under its date. The chapter that has just ended
/// proposes the next step, when no lesson or exam is open; the box's chapter ends on its
/// latest message.
pub fn thread(views: Views, show: Show) -> Thread {
    let today = show.now.date_naive();
    let all = chapters(&views);
    let live = |c: &Chapter| {
        !c.struck
            && views
                .sessions
                .iter()
                .any(|s| s.role.speaks() && c.is_run(&s.id, s.run))
    };
    let day_of = |c: &Chapter| {
        if live(c) {
            today
        } else {
            c.last().with_timezone(&Local).date_naive().min(today)
        }
    };
    let current = show.recipient.session().and_then(|session| {
        all.iter()
            .position(|c| !c.struck && c.is_run(&session.id, session.run))
    });
    let latest = all.iter().filter(|c| !c.struck).map(Chapter::last).max();
    let ended = all.iter().position(|c| {
        !c.struck
            && !live(c)
            && day_of(c) == today
            && Some(c.last()) == latest
            && !views
                .sessions
                .iter()
                .any(|s| s.role.speaks() && s.run > c.last())
    });
    let ended = ended.filter(|index| Some(*index) != current);
    let studying = views
        .sessions
        .iter()
        .any(|s| matches!(s.role, Role::Tutor | Role::Examiner));

    let mut earlier: Vec<NaiveDate> = all.iter().map(day_of).filter(|day| *day < today).collect();
    earlier.sort_unstable_by(|a, b| b.cmp(a));
    earlier.dedup();

    let mut rows = Vec::new();
    if let Some(day) = earlier.get(show.days) {
        rows.push(Row::Earlier(*day));
    }
    let place = Place {
        views: &views,
        show: &show,
        all: &all,
        offer: !studying,
    };
    for day in earlier.iter().take(show.days).rev() {
        rows.push(Row::Date(*day));
        let mut order: Vec<(usize, How)> = all
            .iter()
            .enumerate()
            .filter(|(_, c)| !live(c) && day_of(c) == *day)
            .map(|(index, _)| (index, How::Folded))
            .collect();
        place.keep_together(&mut order);
        for (index, how) in order {
            place.chapter(&mut rows, &all[index], Some(*day), how);
        }
    }
    if show.days > 0 && !earlier.is_empty() {
        rows.push(Row::Date(today));
    }
    let mut order: Vec<(usize, How)> = all
        .iter()
        .enumerate()
        .filter(|(index, c)| day_of(c) == today && Some(*index) != current && Some(*index) != ended)
        .map(|(index, _)| (index, How::Folded))
        .collect();
    order.extend(ended.map(|index| (index, How::Ended)));
    order.extend(current.map(|index| (index, How::Box)));
    place.keep_together(&mut order);
    for (index, how) in order {
        place.chapter(&mut rows, &all[index], None, how);
    }
    // A session the box held to that has closed has its own chapter, which ended; there
    // is no one new to write to.
    if current.is_none() && !matches!(show.recipient, Recipient::Closed(_)) {
        rows.push(Row::Chapter(empty_head(&views, show.recipient)));
    }
    let working = show.recipient.session().is_some_and(Session::working);
    if show.sending || working {
        rows.push(Row::Writing(show.recipient.role()));
    }
    for session in views.sessions.iter().filter(|s| s.role.speaks()) {
        if let Some(blocked) = Blocked::of(session) {
            let key = chapter_key(&session.id, session.run, false);
            let head = rows
                .iter()
                .position(|row| matches!(row, Row::Chapter(head) if head.key == key));
            if let Some(head) = head {
                let end = rows[head + 1..]
                    .iter()
                    .position(|row| {
                        matches!(
                            row,
                            Row::Chapter(_) | Row::Struck(_) | Row::Date(_) | Row::Earlier(_)
                        )
                    })
                    .map_or(rows.len(), |after| head + 1 + after);
                let full = show.recipient.session().is_some_and(|s| s.id == blocked.id);
                rows.insert(end, Row::Blocked { blocked, full });
            }
        }
    }
    Thread {
        rows,
        earlier: earlier.len(),
    }
}

/// The head of the chapter the box writes to before its session has said anything.
fn empty_head(views: &Views, recipient: &Recipient) -> Head {
    let (what, at, key) = match recipient.session() {
        Some(session) => (
            what_it_was(
                views,
                session.role,
                session.topic.as_deref(),
                session.node.as_deref(),
                None,
            ),
            Some(session.run),
            chapter_key(&session.id, session.run, false),
        ),
        None => (
            what_it_was(views, Role::Dean, None, None, None),
            None,
            "new-dean".to_string(),
        ),
    };
    Head {
        key,
        what,
        role: recipient.role(),
        at,
        day: None,
        count: 0,
        open: true,
        current: true,
        live: recipient.session().is_some(),
        until: None,
        follows: None,
    }
}

/// "Lesson: Result and the ? operator", "Exam and a review", "Planning".
fn what_it_was(
    views: &Views,
    role: Role,
    topic: Option<&str>,
    node: Option<&str>,
    results: Option<&Results>,
) -> String {
    match role {
        Role::Tutor => match (topic, node) {
            (Some(topic), Some(node)) => {
                format!(
                    "Lesson: {}",
                    lesson_title(views, &format!("{topic}/{node}"))
                )
            }
            (Some(topic), None) => format!("Lesson: {}", subject_title(views, topic)),
            _ => "Lesson".to_string(),
        },
        Role::Examiner => results
            .filter(|r| !r.title.is_empty())
            .map_or_else(|| "Exam".to_string(), |r| r.title.clone()),
        Role::Dean => "Planning".to_string(),
        Role::Other => "Session".to_string(),
    }
}

fn lesson_title(views: &Views, key: &str) -> String {
    match find_node(views.map, key) {
        Some(node) => node.title.clone(),
        None => views
            .today
            .map_or(key, |today| today.title(key))
            .to_string(),
    }
}

fn subject_title(views: &Views, topic: &str) -> String {
    match views.map.iter().find(|t| t.name == topic) {
        Some(found) => found.title.clone(),
        None => views
            .today
            .map_or(topic, |today| today.subject(topic))
            .to_string(),
    }
}

/// How a chapter is placed: folded until the learner opens it, open because it has just
/// ended, or open as the one the box writes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Folded,
    Ended,
    Box,
}

/// What places chapters in the thread needs.
struct Place<'a, 'b> {
    views: &'b Views<'a>,
    show: &'b Show<'a>,
    all: &'b [Chapter<'a>],
    /// The chapter that has just ended proposes the next step.
    offer: bool,
}

impl Place<'_, '_> {
    /// The run a chapter's session continues, by its chapter, when opsi says.
    fn follows(&self, chapter: &Chapter) -> Option<usize> {
        let views = self.views;
        let live = views
            .sessions
            .iter()
            .filter(|s| chapter.is_run(&s.id, s.run))
            .filter_map(|s| s.follows.as_ref());
        let past = views
            .past
            .iter()
            .filter(|p| chapter.is_run(&p.id, p.run))
            .filter_map(|p| p.follows.as_ref());
        let follows = live.chain(past).next()?;
        self.all
            .iter()
            .position(|c| !c.struck && c.is_run(&follows.id, follows.run))
    }

    /// Moves each chapter a later one continues to just above it, when both are in
    /// `order`.
    fn keep_together(&self, order: &mut Vec<(usize, How)>) {
        let pairs: Vec<(usize, usize)> = order
            .iter()
            .filter_map(|(index, _)| Some((*index, self.follows(&self.all[*index])?)))
            .collect();
        for (later, earlier) in pairs {
            let Some(from) = order.iter().position(|(index, _)| *index == earlier) else {
                continue;
            };
            let moved = order.remove(from);
            let to = order
                .iter()
                .position(|(index, _)| *index == later)
                .unwrap_or(order.len());
            order.insert(to, moved);
        }
    }

    /// Puts a chapter's head and, when it is open, what was said and how it closed. A
    /// chapter that has just ended proposes the next step after its end line or in its
    /// results card. In the box's chapter the results card comes where the grades fell,
    /// and never after the latest message, which stays next to the box.
    fn chapter(&self, rows: &mut Vec<Row>, chapter: &Chapter, day: Option<NaiveDate>, how: How) {
        let views = self.views;
        let live = views
            .sessions
            .iter()
            .any(|s| s.role.speaks() && chapter.is_run(&s.id, s.run));
        let key = chapter.key();
        let toggled = self.show.toggled.contains(&key);
        let begun = chapter.start().with_timezone(&Local).date_naive();
        let day = day.or_else(|| (begun < self.show.now.date_naive()).then_some(begun));
        let open = match how {
            How::Folded => toggled,
            How::Ended => !toggled,
            How::Box => true,
        };
        let offer = how == How::Ended && self.offer;
        let results = self.results(chapter, live, offer);
        let head = Head {
            what: what_it_was(
                views,
                chapter.role,
                chapter.topic,
                chapter.node,
                results.as_ref(),
            ),
            key,
            role: chapter.role,
            at: Some(chapter.start()),
            day,
            count: chapter.messages.len(),
            open,
            current: how == How::Box,
            live,
            until: (!live).then(|| self.closed_at(chapter)),
            follows: self.follows(chapter).map(|index| self.all[index].start()),
        };
        if chapter.struck {
            rows.push(Row::Struck(head));
            if open {
                rows.extend(chapter.messages.iter().map(|m| Row::Message((*m).clone())));
            }
            return;
        }
        rows.push(Row::Chapter(head));
        if !open {
            return;
        }
        let mut said: Vec<Row> = chapter
            .messages
            .iter()
            .map(|m| Row::Message((*m).clone()))
            .collect();
        match results {
            Some(results) if how == How::Box => {
                let graded = results.at;
                let after = chapter.messages.iter().position(|m| m.ts > graded);
                let at = after
                    .unwrap_or(said.len())
                    .min(said.len().saturating_sub(1));
                said.insert(at, Row::Results(results));
                rows.extend(said);
            }
            Some(results) => {
                rows.extend(said);
                rows.push(Row::Results(results));
                if !live {
                    rows.push(Row::Ended(self.ended(chapter)));
                }
            }
            None if !live => {
                rows.extend(said);
                rows.push(Row::Ended(self.ended(chapter)));
                if offer
                    && let Some(today) = views.today
                    && let Some(next) = next_step(today, views, self.show.now)
                {
                    rows.push(Row::Next(next));
                }
            }
            None => rows.extend(said),
        }
    }

    /// The results card of an examiner's run that has stopped examining and graded
    /// something. `latest` gives it the next step.
    fn results(&self, chapter: &Chapter, live: bool, latest: bool) -> Option<Results> {
        let views = self.views;
        if chapter.role != Role::Examiner {
            return None;
        }
        let examiner = views.sessions.iter().find(|s| chapter.is_run(&s.id, s.run));
        if live && examiner.is_none_or(|e| examining(views.today, e) != Some(false)) {
            return None;
        }
        let past = views.past.iter().find(|p| chapter.is_run(&p.id, p.run));
        let graded: Vec<&GradedResult> = match past.and_then(|p| p.results.as_ref()) {
            Some(results) => results.iter().collect(),
            None => {
                let start = chapter.start();
                let chapters = self
                    .all
                    .iter()
                    .filter(|c| c.session == chapter.session)
                    .map(Chapter::start);
                let runs = views
                    .past
                    .iter()
                    .map(|p| (&p.id, p.run))
                    .chain(views.sessions.iter().map(|s| (&s.id, s.run)))
                    .filter(|(id, _)| **id == chapter.session)
                    .map(|(_, run)| run);
                let end = chapters
                    .chain(runs)
                    .filter(|at| *at > start)
                    .chain(past.and_then(|p| p.closed))
                    .min();
                views
                    .today
                    .map(|today| today.results.as_slice())
                    .unwrap_or_default()
                    .iter()
                    .filter(|r| {
                        r.session == chapter.session
                            && r.at >= start
                            && end.is_none_or(|end| r.at < end)
                    })
                    .collect()
            }
        };
        if graded.is_empty() {
            return None;
        }
        Some(results(views, &graded, latest, self.show.now))
    }

    /// When a closed chapter ended: when its run closed, else its last message.
    fn closed_at(&self, chapter: &Chapter) -> Time {
        self.views
            .past
            .iter()
            .find(|p| chapter.is_run(&p.id, p.run))
            .and_then(|p| p.closed)
            .filter(|closed| *closed >= chapter.last())
            .unwrap_or_else(|| chapter.last())
    }

    /// "The lesson ended at 13:42."
    fn ended(&self, chapter: &Chapter) -> String {
        let closed = self.closed_at(chapter);
        let what = match chapter.role {
            Role::Tutor => "The lesson",
            Role::Examiner => "The exam",
            Role::Dean => "The session with the dean",
            Role::Other => "The session",
        };
        format!(
            "{what} ended at {}.",
            closed.with_timezone(&Local).format("%H:%M")
        )
    }
}

/// The head that names the part of the thread at `index`: the chapter it is in, else
/// the first one after it. A struck chapter names it only while it is shown.
pub fn heading(rows: &[Row], index: usize) -> Option<&Head> {
    fn head(row: &Row) -> Option<&Head> {
        match row {
            Row::Chapter(head) => Some(head),
            Row::Struck(head) if head.open => Some(head),
            _ => None,
        }
    }
    let index = index.min(rows.len().checked_sub(1)?);
    for row in rows[..=index].iter().rev() {
        if matches!(row, Row::Date(_) | Row::Earlier(_)) {
            break;
        }
        if let Some(found) = head(row) {
            return Some(found);
        }
    }
    rows[index..].iter().find_map(head)
}

/// An open conversation on the home page: a session that is live, and its chapter.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    pub key: String,
    /// "Lesson: Result and the ? operator".
    pub what: String,
    /// "the tutor · 13:05", with the day for an earlier one.
    pub who: String,
    pub count: usize,
    /// Its session waits for the learner's answer.
    pub waiting: bool,
    /// Its session waits on a prompt in its own terminal.
    pub blocked: Option<Blocked>,
}

/// The conversations the home page lists, and whether closed ones lie behind them.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversations {
    pub open: Vec<Conversation>,
    pub earlier: bool,
}

/// The sessions open now, the one that waits for the learner first, then the latest to
/// start or speak. Closed chapters stay in the thread, behind one row.
pub fn conversations(views: Views, now: DateTime<Local>) -> Conversations {
    let today = now.date_naive();
    let all: Vec<Chapter> = chapters(&views).into_iter().filter(|c| !c.struck).collect();
    let place = Place {
        views: &views,
        show: &Show {
            recipient: &Recipient::NewDean,
            sending: false,
            toggled: &HashSet::new(),
            days: 0,
            now,
        },
        all: &all,
        offer: false,
    };
    let mut open: Vec<(bool, Time, Conversation)> = views
        .sessions
        .iter()
        .filter(|s| s.role.speaks())
        .map(|session| {
            let chapter = all.iter().find(|c| c.is_run(&session.id, session.run));
            let results = chapter.and_then(|c| place.results(c, true, false));
            let (topic, node) = match chapter {
                Some(c) => (c.topic, c.node),
                None => (session.topic.as_deref(), session.node.as_deref()),
            };
            let started = session.run.with_timezone(&Local).date_naive();
            let head = Head {
                key: chapter_key(&session.id, session.run, false),
                what: String::new(),
                role: session.role,
                at: Some(session.run),
                day: (started < today).then_some(started),
                count: chapter.map_or(0, |c| c.messages.len()),
                open: false,
                current: false,
                live: false,
                until: None,
                follows: None,
            };
            let latest = chapter.map_or(session.run, |c| c.last().max(session.run));
            let blocked = Blocked::of(session);
            let waiting = session.question.is_some() || blocked.is_some();
            let conversation = Conversation {
                key: head.key.clone(),
                what: what_it_was(&views, session.role, topic, node, results.as_ref()),
                who: head.who(),
                count: head.count,
                waiting: session.question.is_some(),
                blocked,
            };
            (waiting, latest, conversation)
        })
        .collect();
    open.sort_by_key(|(waiting, latest, _)| std::cmp::Reverse((*waiting, *latest)));
    let live = |c: &Chapter| {
        views
            .sessions
            .iter()
            .any(|s| s.role.speaks() && c.is_run(&s.id, s.run))
    };
    Conversations {
        open: open.into_iter().map(|(_, _, c)| c).collect(),
        earlier: all.iter().any(|c| !live(c)),
    }
}

/// Where the thread lands when it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// The newest row, just above the box.
    End,
    Row(usize),
}

/// Where the thread lands: at a done examined step's results card when `results_of` names
/// that run's chapter, else at that chapter's head; everywhere else, and when the chapter
/// is not in the thread, at its end.
pub fn landing(rows: &[Row], results_of: Option<&str>) -> Landing {
    let Some(head) =
        results_of.and_then(|key| rows.iter().position(|row| head_key(row) == Some(key)))
    else {
        return Landing::End;
    };
    let card = rows
        .iter()
        .enumerate()
        .skip(head + 1)
        .take_while(|(_, row)| {
            !matches!(
                row,
                Row::Chapter(_) | Row::Struck(_) | Row::Date(_) | Row::Earlier(_)
            )
        })
        .find(|(_, row)| matches!(row, Row::Results(_)))
        .map_or(head, |(index, _)| index);
    Landing::Row(card)
}

/// The open session whose chapter `key` names, for pointing the box at it.
pub fn conversation_session<'a>(sessions: &'a [Session], key: &str) -> Option<&'a Session> {
    sessions
        .iter()
        .find(|s| s.role.speaks() && chapter_key(&s.id, s.run, false) == key)
}

/// The thread shows a chapter that has closed, folded or open, above the box's.
pub fn shows_past(rows: &[Row]) -> bool {
    rows.iter()
        .any(|row| matches!(row, Row::Chapter(head) if !head.current))
}

/// The key of the chapter a head row names.
pub fn head_key(row: &Row) -> Option<&str> {
    match row {
        Row::Chapter(head) | Row::Struck(head) => Some(&head.key),
        _ => None,
    }
}

/// Whether an examiner's run is still examining: what opsi says, which is true until the
/// run posts its results. An opsi that does not say leaves it to the plan; with no plan
/// read yet, none.
fn examining(today: Option<&Today>, examiner: &Session) -> Option<bool> {
    examiner
        .examining
        .or_else(|| today.map(|today| examined_work_open(today, examiner)))
}

/// The examiner still has examined work open: a step of its subject with a lesson this
/// run has not graded yet. What lies beyond today's time counts only for a run that has
/// graded nothing, which was started on it.
fn examined_work_open(today: &Today, examiner: &Session) -> bool {
    let graded: Vec<&str> = today
        .results
        .iter()
        .filter(|r| r.session == examiner.id && r.at >= examiner.run)
        .map(|r| r.node.as_str())
        .collect();
    let ours = |step: &Step| match examiner.topic.as_deref() {
        Some(topic) => step
            .nodes
            .iter()
            .any(|n| n.split('/').next() == Some(topic)),
        None => true,
    };
    today.agenda.iter().any(|step| {
        step.kind.examined()
            && step.status != StepStatus::Done
            && !step.daily_limit
            && ours(step)
            && step.nodes.iter().any(|n| !graded.contains(&n.as_str()))
            && (step.status != StepStatus::Beyond || graded.is_empty())
    })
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
    /// opsi confirmed the answer arrived.
    pub confirmed: bool,
    /// The examiner's words and the learner's since the question, or before the first one.
    pub aside: Vec<Message>,
}

/// The room, while an examiner is open and today's plan still holds examined work. Its
/// last words, the feedback and the next step, then belong to the thread.
pub fn room(views: Views) -> Option<Room> {
    let examiner = views.sessions.iter().find(|s| s.role == Role::Examiner)?;
    if examining(views.today, examiner) != Some(true) {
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
            .rfind(|m| {
                m.kind == Kind::Reply
                    && m.delivered != Some(false)
                    && m.answers.as_deref() == Some(question.id.as_str())
            })
            .filter(|_| !question.is_open_question())
            .map(|m| (*m).clone())
    });
    let confirmed = answer.as_ref().is_some_and(|m| m.delivered == Some(true));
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
        confirmed,
        aside,
    })
}

/// The results card of an examiner's run.
#[derive(Debug, Clone, PartialEq)]
pub struct Results {
    /// "Exam and two reviews".
    pub title: String,
    /// When its last grade was given.
    pub at: Time,
    pub outcomes: Vec<Outcome>,
    /// The card of the latest chapter proposes the next step; others propose nothing.
    pub latest: bool,
    pub next: Option<Next>,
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
    /// How its level moved and what examines it next.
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

fn results(views: &Views, graded: &[&GradedResult], latest: bool, now: DateTime<Local>) -> Results {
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
    let next = match (latest, views.today) {
        (true, Some(today)) => next_step(today, views, now),
        _ => None,
    };
    Results {
        title,
        at: graded
            .iter()
            .map(|r| r.at)
            .max()
            .unwrap_or(now.fixed_offset()),
        outcomes,
        latest,
        next,
    }
}

/// "Exam and two reviews".
fn examined_title(gates: usize, teach: usize, reviews: usize) -> String {
    let mut parts = Vec::new();
    for (count, one, many) in [
        (gates, "an exam", "exams"),
        (teach, "a teach-back", "teach-backs"),
        (reviews, "a review", "reviews"),
    ] {
        match count {
            0 => {}
            1 => parts.push(one.to_string()),
            n => parts.push(format!("{} {many}", number(n))),
        }
    }
    capitalise(&join_and(&parts))
}

fn outcome(views: &Views, result: &GradedResult, now: DateTime<Local>) -> Outcome {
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
        standing: standing(result, find_node(views.map, &result.node), now),
        appeal,
        title,
    }
}

/// Whether a result counts as passed, and whether it was set aside, after any ruling.
fn counts_as(result: &GradedResult) -> (bool, bool) {
    match result.appeal.as_deref() {
        Some("regraded") => (true, false),
        Some("set-aside") => (false, true),
        _ => (result.passed, false),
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

/// "Down to 'can follow along' from 'can do with help'. The exam opens again once it is
/// back at 'can do with help'." Without the engine's levels, the map's level now.
fn standing(result: &GradedResult, node: Option<&MapNode>, now: DateTime<Local>) -> String {
    let after = result.level_after.or(node.map(|n| n.level));
    let moved = match (result.level_before, after) {
        (Some(before), Some(after)) if after > before => Some(format!(
            "Up to '{}' from '{}'.",
            level_words(after),
            level_words(before)
        )),
        (Some(before), Some(after)) if after < before => Some(format!(
            "Down to '{}' from '{}'.",
            level_words(after),
            level_words(before)
        )),
        (_, Some(after)) => Some(format!("Now at '{}'.", level_words(after))),
        _ => None,
    };
    let then = result
        .next
        .as_ref()
        .and_then(|next| next_words(next, result, now));
    [moved, then]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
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
            let day = on_day(next.opens?.with_timezone(&Local).date_naive(), now);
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
                    "The {} opens again once it is back at '{level}'.",
                    kind.name()
                )
            } else {
                format!("The {} opens once it is at '{level}'.", kind.name())
            })
        }
        _ => None,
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

/// "today at 14:13", "yesterday at 14:13", "on Sun 22 Nov".
fn when_words(at: Time, now: DateTime<Local>) -> String {
    let local = at.with_timezone(&Local);
    let day = local.date_naive();
    let today = now.date_naive();
    if day == today {
        format!("today at {}", local.format("%H:%M"))
    } else if today.pred_opt() == Some(day) {
        format!("yesterday at {}", local.format("%H:%M"))
    } else {
        format!("on {}", day.format("%a %-d %b"))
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

/// The resume notes, the next step's subject's first. A step that spans subjects
/// belongs to the one taught most recently. With no step to take, the latest note leads.
pub fn left_off(today: &Today, views: &Views, now: DateTime<Local>) -> Option<LeftOff> {
    let mut notes: Vec<Note> = today
        .resumes
        .iter()
        .map(|resume| note(resume, now))
        .filter(|note| !note.lines.is_empty())
        .collect();
    if notes.is_empty() {
        return None;
    }
    let lead = match next_step(today, views, now) {
        Some(next) => taught_last(today, views, &next.step.topics),
        None => notes.first().map(|n| n.topic.clone()),
    };
    let first = lead
        .and_then(|topic| notes.iter().position(|n| n.topic == topic))
        .map(|index| notes.remove(index));
    Some(LeftOff {
        first,
        others: notes,
    })
}

fn note(resume: &Resume, now: DateTime<Local>) -> Note {
    let from = resume.role.filter(|role| role.speaks()).map(|role| {
        let when = resume
            .written
            .map(|at| format!(", {}", when_words(at, now)))
            .unwrap_or_default();
        format!("from the {}{when}", role.name())
    });
    Note {
        topic: resume.topic.clone(),
        subject: resume.title.clone(),
        from,
        lines: resume
            .lines
            .iter()
            .map(|line| line.trim().trim_start_matches(['-', '*']).trim())
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_string)
            .collect(),
    }
}

/// Of `topics`, the one a tutor taught most recently, by what tutors said and the notes
/// they wrote; the first when none was taught.
fn taught_last(today: &Today, views: &Views, topics: &[String]) -> Option<String> {
    let said = views
        .messages
        .iter()
        .filter(|m| m.role == Role::Tutor && !m.struck)
        .filter_map(|m| Some((m.topic.as_deref()?, m.ts)));
    let live = views
        .sessions
        .iter()
        .filter(|s| s.role == Role::Tutor)
        .filter_map(|s| Some((s.topic.as_deref()?, s.run)));
    let noted = today
        .resumes
        .iter()
        .filter(|r| r.role == Some(Role::Tutor))
        .filter_map(|r| Some((r.topic.as_str(), r.written?)));
    said.chain(live)
        .chain(noted)
        .filter(|(topic, _)| topics.iter().any(|t| t == topic))
        .max_by_key(|(_, at)| *at)
        .map(|(topic, _)| topic.to_string())
        .or_else(|| topics.first().cloned())
}

/// The step a card proposes: today's next one that can be started, else the first beyond
/// today's time.
pub fn next_step(today: &Today, views: &Views, now: DateTime<Local>) -> Option<Next> {
    let day = day(today, views, now);
    let open = |step: &DayStep| step.state != StepState::Done && step.start.is_some();
    if let Some(step) = day.steps.iter().find(|s| open(s)) {
        return Some(Next {
            step: step.clone(),
            beyond: false,
        });
    }
    day.more.iter().find(|s| open(s)).map(|step| Next {
        step: step.clone(),
        beyond: true,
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
    /// The arguments of `opsi start`; none for a step done, held back, or taken by the
    /// session of the step above.
    pub start: Option<Vec<String>>,
    /// Its session is open.
    pub live: bool,
    /// Its session waits on a prompt in its own terminal.
    pub blocked: Option<Blocked>,
    /// Why it cannot be started today.
    pub held_back: Option<String>,
    /// The chapter of the examiner run that graded it, for a done examined step.
    pub chapter: Option<String>,
    /// The subjects it belongs to, in the plan's order.
    pub topics: Vec<String>,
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
    /// "2 of 5 lessons at your target".
    pub progress: String,
    /// How many of its lessons are at the target, of how many; none without a target or
    /// lessons.
    pub reached: Option<usize>,
    pub lessons: usize,
    pub held: bool,
}

pub fn day(today: &Today, views: &Views, now: DateTime<Local>) -> Day {
    let mut steps = Vec::new();
    let mut more = Vec::new();
    let mut waiting = Vec::new();
    let mut runs = Some(graded_runs(today, views, now));
    let mut agenda = today.agenda.iter().peekable();
    while let Some(first) = agenda.next() {
        if first.daily_limit {
            if first.status != StepStatus::Done {
                waiting.push(held_back(today, views, first));
            }
            continue;
        }
        if first.kind.examined() && first.status == StepStatus::Done {
            steps.extend(runs.take().into_iter().flatten());
            continue;
        }
        let mut group = vec![first];
        while first.kind.examined()
            && let Some(next) = agenda
                .next_if(|s| s.kind.examined() && s.start.is_none() && s.status == first.status)
        {
            group.push(next);
        }
        let step = day_step(today, views, &group);
        match first.status {
            StepStatus::Beyond => more.push(step),
            _ => steps.push(step),
        }
    }
    if let Some(runs) = runs {
        steps.splice(0..0, runs);
    }
    more.extend(waiting);
    Day {
        budget_minutes: today.budget_minutes,
        steps,
        more,
        coming: coming(today, &today.upcoming),
        subjects: subjects(today, views.map, now),
    }
}

/// Today's grades as done steps, one per examiner run that gave them: by the run each
/// fell in, not by the plan's order. One grade names its lesson, now that it is done.
fn graded_runs(today: &Today, views: &Views, now: DateTime<Local>) -> Vec<DayStep> {
    let mut runs: Vec<(&str, Option<Time>, Vec<&GradedResult>)> = Vec::new();
    let graded_today = today
        .results
        .iter()
        .filter(|r| r.at.with_timezone(&Local).date_naive() == now.date_naive());
    for result in graded_today {
        let live = views.sessions.iter().map(|s| (&s.id, s.run));
        let past = views.past.iter().map(|p| (&p.id, p.run));
        let run = live
            .chain(past)
            .filter(|(id, run)| **id == result.session && *run <= result.at)
            .map(|(_, run)| run)
            .max();
        match runs
            .iter_mut()
            .find(|(session, at, _)| *session == result.session && *at == run)
        {
            Some((_, _, results)) => results.push(result),
            None => runs.push((&result.session, run, vec![result])),
        }
    }
    runs.sort_by_key(|(_, _, results)| results.iter().map(|r| r.at).min());
    runs.into_iter()
        .map(|(session, run, results)| {
            let counted: Vec<(bool, bool)> = results.iter().map(|r| counts_as(r)).collect();
            let failed = counted.iter().filter(|(p, aside)| !p && !aside).count();
            let aside = counted.iter().filter(|(_, aside)| *aside).count();
            let (title, detail) = match results[..] {
                [one] => (
                    format!(
                        "{} · {}",
                        capitalise(one.kind.name()),
                        lesson_title(views, &one.node)
                    ),
                    match counted[0] {
                        (true, _) => "passed",
                        (false, true) => "set aside",
                        (false, false) => "did not pass",
                    }
                    .to_string(),
                ),
                _ => {
                    let count = |kind: Graded| results.iter().filter(|r| r.kind == kind).count();
                    let title = examined_title(
                        count(Graded::Gate),
                        count(Graded::Teach),
                        count(Graded::Review),
                    );
                    let mut parts = Vec::new();
                    if failed > 0 {
                        parts.push(format!("{} did not pass", number(failed)));
                    }
                    if aside > 0 {
                        parts.push(format!("{} set aside", number(aside)));
                    }
                    let detail = match parts.is_empty() {
                        true => "all passed".to_string(),
                        false => parts.join(", "),
                    };
                    (title, detail)
                }
            };
            DayStep {
                title,
                detail,
                state: StepState::Done,
                start: None,
                live: false,
                blocked: None,
                held_back: None,
                chapter: run.map(|run| chapter_key(session, run, false)),
                topics: topics_of(results.iter().map(|r| r.node.as_str())),
            }
        })
        .collect()
}

/// A new lesson past the day's limit of new lessons, which waits for tomorrow.
fn held_back(today: &Today, views: &Views, step: &Step) -> DayStep {
    let lessons = match today.new_today {
        1 => "one new lesson".to_string(),
        n => format!("{} new lessons", number(n as usize)),
    };
    DayStep {
        start: None,
        held_back: Some(format!(
            "You have started {lessons} today, your daily limit. This one waits for tomorrow."
        )),
        ..day_step(today, views, &[step])
    }
}

fn day_step(today: &Today, views: &Views, group: &[&Step]) -> DayStep {
    let first = group[0];
    let minutes: u32 = group.iter().map(|s| s.minutes).sum();
    let open = |role: Role, node: Option<&str>| {
        views.sessions.iter().find(|s| {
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
    let done = first.status == StepStatus::Done;
    let (title, detail, live) = match first.kind {
        StepKind::Lesson => {
            let node = first.nodes.first().map(String::as_str).unwrap_or("");
            let level = find_node(views.map, node).map(|n| level_words(n.level).to_string());
            let tail = match done {
                true => ["done".to_string()].into_iter().chain(level).collect(),
                false => vec![format!("{minutes} min")],
            };
            let detail = ["lesson".to_string()]
                .into_iter()
                .chain(subject)
                .chain(tail)
                .collect::<Vec<_>>()
                .join(" · ");
            (
                lesson_title(views, node),
                detail,
                open(Role::Tutor, Some(node)),
            )
        }
        StepKind::Diagnostic => {
            let tail = if done {
                "done".to_string()
            } else {
                format!("{minutes} min")
            };
            let detail = subject
                .into_iter()
                .chain([tail])
                .collect::<Vec<_>>()
                .join(" · ");
            ("Placement check".to_string(), detail, None)
        }
        _ => {
            let title = match first.takes {
                Some(Takes {
                    reviews,
                    gates,
                    teach_checks,
                }) => examined_title(gates, teach_checks, reviews),
                None => {
                    let parts: Vec<String> = group.iter().map(|s| examined_name(s)).collect();
                    capitalise(&join_and(&parts))
                }
            };
            (
                title,
                format!("about {minutes} min"),
                open(Role::Examiner, None),
            )
        }
    };
    let blocked = live.and_then(Blocked::of);
    let live = live.is_some();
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
        live,
        blocked,
        held_back: None,
        chapter: None,
        topics: topics_of(
            group
                .iter()
                .flat_map(|s| s.topic.iter().chain(&s.nodes))
                .map(String::as_str),
        ),
    }
}

/// The subjects of `topic/node` keys and bare topics, each once, in order.
fn topics_of<'a>(keys: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut topics: Vec<String> = Vec::new();
    for key in keys {
        let topic = key.split('/').next().unwrap_or(key);
        if !topic.is_empty() && !topics.iter().any(|t| t == topic) {
            topics.push(topic.to_string());
        }
    }
    topics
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

pub fn capitalise_keep_article(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn subjects(today: &Today, map: &[MapTopic], now: DateTime<Local>) -> Vec<Subject> {
    today
        .topic_titles
        .iter()
        .map(|(topic, title)| {
            let held = today.held.iter().find(|h| &h.topic == topic);
            let focus = today
                .focus
                .iter()
                .find(|f| f.node().split('/').next() == Some(topic.as_str()));
            let found = map.iter().find(|t| &t.name == topic);
            let (reached, lessons) = found.map_or((None, 0), counts);
            let next = match (held, focus) {
                (Some(held), _) => hold_words(held.until, now),
                (None, Some(Focus::Continue { node })) => format!("next: {}", today.title(node)),
                (None, Some(Focus::Diagnostic { .. })) => "next: a placement check".to_string(),
                (None, None) if lessons == 0 => "no lessons yet".to_string(),
                (None, None) => "nothing open".to_string(),
            };
            Subject {
                topic: topic.clone(),
                title: title.clone(),
                next,
                progress: found.map(progress).unwrap_or_default(),
                reached,
                lessons,
                held: held.is_some(),
            }
        })
        .collect()
}

/// How many of a subject's lessons are at the target, of how many.
fn counts(topic: &MapTopic) -> (Option<usize>, usize) {
    let nodes: Vec<&MapNode> = topic.modules.iter().flat_map(|m| &m.nodes).collect();
    let reached = topic
        .target_level
        .filter(|_| !nodes.is_empty())
        .map(|_| nodes.iter().filter(|n| at_target(topic, n)).count());
    (reached, nodes.len())
}

/// "2 of 5 lessons at your target"; without a target, only how many lessons.
fn progress(topic: &MapTopic) -> String {
    let (reached, total) = counts(topic);
    let lessons = match total {
        0 => return String::new(),
        1 => "1 lesson".to_string(),
        n => format!("{n} lessons"),
    };
    match reached {
        Some(reached) => format!("{reached} of {lessons} at your target"),
        None => lessons,
    }
}

/// A held subject in the learner's words. `until` is the day it comes back.
pub fn hold_words(until: Option<NaiveDate>, now: DateTime<Local>) -> String {
    match until {
        None => "On hold until you resume it".to_string(),
        Some(day) if now.date_naive().succ_opt() == Some(day) => {
            "Not today, back tomorrow".to_string()
        }
        Some(day) => format!("On hold until {}", day.format("%a %-d %b")),
    }
}

/// The days a subject can be put off until, for the choices: tomorrow on, four weeks.
pub fn hold_days(now: DateTime<Local>) -> Vec<NaiveDate> {
    now.date_naive().iter_days().skip(1).take(28).collect()
}

/// The Subjects sheet for a subject with no lessons: the note from its last session, and
/// how long it is put off, when it is.
#[derive(Debug, Clone, PartialEq)]
pub struct NoLessons {
    pub note: Option<Note>,
    /// "On hold until you resume it".
    pub held: Option<String>,
}

/// What the sheet shows in place of the lesson list for a subject that has no lessons;
/// none for a subject with lessons.
pub fn no_lessons(
    topic: &MapTopic,
    today: Option<&Today>,
    now: DateTime<Local>,
) -> Option<NoLessons> {
    if topic.modules.iter().any(|m| !m.nodes.is_empty()) {
        return None;
    }
    let note = today
        .and_then(|t| t.resumes.iter().find(|r| r.topic == topic.name))
        .map(|resume| note(resume, now))
        .filter(|note| !note.lines.is_empty());
    let held = today
        .and_then(|t| t.held.iter().find(|h| h.topic == topic.name))
        .map(|held| hold_words(held.until, now));
    Some(NoLessons { note, held })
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

pub fn parts(topic: &MapTopic, map: &[MapTopic], now: DateTime<Local>) -> Vec<Part> {
    topic
        .modules
        .iter()
        .map(|module| Part {
            title: module.title.clone(),
            lessons: module
                .nodes
                .iter()
                .map(|node| lesson(topic, node, map, now))
                .collect(),
        })
        .collect()
}

fn lesson(topic: &MapTopic, node: &MapNode, map: &[MapTopic], now: DateTime<Local>) -> Lesson {
    let mut standing = if node.provisional {
        format!("{} · placed, unconfirmed", level_words(node.level))
    } else {
        level_words(node.level).to_string()
    };
    if node.stale {
        standing.push_str(" · fading");
    }
    let (waits, urgent) = waits(topic, node, map, now);
    Lesson {
        key: format!("{}/{}", topic.name, node.id),
        title: node.title.clone(),
        level: node.level,
        standing,
        fading: node.stale,
        waits,
        now: urgent,
    }
}

/// The level the subject aims for, and the lesson is at or past it.
fn at_target(topic: &MapTopic, node: &MapNode) -> bool {
    topic
        .target_level
        .is_some_and(|target| node.level >= target)
}

/// "Recoverable errors with Result and Custom error types".
fn titles(map: &[MapTopic], keys: &[String]) -> String {
    let names: Vec<String> = keys
        .iter()
        .map(|key| find_node(map, key).map_or(key.clone(), |n| n.title.clone()))
        .collect();
    join_and(&names)
}

fn waits(
    topic: &MapTopic,
    node: &MapNode,
    map: &[MapTopic],
    now: DateTime<Local>,
) -> (String, bool) {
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
        if node.due.is_none_or(|due| due >= day) {
            return (format!("exam opens {}", on_day(day, now)), false);
        }
    }
    if let (1.., Some(due)) = (node.level, node.due) {
        let opens = format!("review opens {}", on_day(due, now));
        if at_target(topic, node) {
            return (format!("at your target · {opens}"), false);
        }
        return (opens, false);
    }
    if !node.unlocked && !node.waits_for.is_empty() {
        return (format!("waits for {}", titles(map, &node.waits_for)), false);
    }
    if !node.unlocked {
        return ("locked".into(), false);
    }
    if at_target(topic, node) {
        return ("at your target".into(), false);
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
    /// "At your target. Reviews keep it there."
    pub target: Option<String>,
    /// "Builds on Recoverable errors with Result."
    pub requires: Option<String>,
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
    map: &[MapTopic],
    key: &str,
    log: &[LogEntry],
    now: DateTime<Local>,
) -> Option<LessonDetail> {
    let node = topic.node(key)?;
    let module = topic
        .modules
        .iter()
        .find(|module| module.nodes.iter().any(|n| n.id == node.id))?;
    let (waiting, _) = waits(topic, node, map, now);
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
    let target =
        at_target(topic, node).then(|| "At your target. Reviews keep it there.".to_string());
    let requires =
        (!node.requires.is_empty()).then(|| format!("Builds on {}.", titles(map, &node.requires)));
    Some(LessonDetail {
        title: node.title.clone(),
        summary,
        level: node.level,
        target,
        requires,
        evidence,
    })
}

fn line(entry: &LogEntry, now: DateTime<Local>) -> Option<Line> {
    let set_aside = entry.appeal.as_deref() == Some("set-aside");
    let passed = entry.passed() || entry.appeal.as_deref() == Some("regraded");
    let help = if entry.assisted { ", with help" } else { "" };
    let outcome = |what: &str| match (set_aside, passed) {
        (true, _) => format!("{what} set aside"),
        (false, true) => format!("{what} passed{help}"),
        (false, false) => format!("{what} did not pass{help}"),
    };
    let grader = entry.by.split(',').next().unwrap_or("").trim();
    let graded = if grader == "learner" {
        "recorded by you".to_string()
    } else {
        format!("graded by the {grader}")
    };
    let on_appeal = match entry.appeal.as_deref() {
        Some("open") => ", under appeal",
        Some("regraded") => ", regraded on appeal",
        Some("set-aside") => ", set aside on appeal",
        Some("upheld") => ", upheld on appeal",
        _ => "",
    };
    let checked = if passed {
        "the checker's tests passed"
    } else {
        "the checker's tests failed"
    };
    let (what, mut how) = match entry.kind {
        Evidence::Diagnostic => ("Placement check".to_string(), graded),
        Evidence::Lesson if grader == "learner" => ("Lesson".to_string(), graded),
        Evidence::Lesson => (format!("Lesson with the {grader}"), String::new()),
        Evidence::Practice if entry.assisted => (outcome("Practice"), graded),
        Evidence::Practice => (outcome("Practice"), format!("{graded}, without help")),
        Evidence::Lab if entry.by.contains("machine") => (outcome("Lab"), checked.to_string()),
        Evidence::Lab => (outcome("Lab"), graded),
        Evidence::Review => (outcome("Review"), format!("{graded}{on_appeal}")),
        Evidence::Gate => (outcome("Exam"), format!("{graded}{on_appeal}")),
        Evidence::Teach => (outcome("Teach-back"), format!("{graded}{on_appeal}")),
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
    if entry.assisted && passed && matches!(entry.kind, Evidence::Practice | Evidence::Lab) {
        how = format!(
            "{how}. Counts toward '{}', not '{}'",
            level_words(2),
            level_words(3)
        );
    }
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
        counted: !set_aside,
    })
}

/// Where the lab drawer stands, and what becomes of the day column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// The day column stands beside the thread; otherwise it folds into the top bar's
    /// button.
    pub day_column: bool,
    pub drawer: Placement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Closed,
    /// On the right of the thread, which keeps its width.
    Beside,
    /// Over the thread, in a window too narrow for both.
    Sheet,
}

pub fn layout(narrow: bool, drawer_open: bool) -> Layout {
    let drawer = match (drawer_open, narrow) {
        (false, _) => Placement::Closed,
        (true, false) => Placement::Beside,
        (true, true) => Placement::Sheet,
    };
    Layout {
        day_column: !narrow && drawer == Placement::Closed,
        drawer,
    }
}

/// What the lab drawer shows of `opsi lab`.
#[derive(Debug, Clone, PartialEq)]
pub struct LabCard {
    /// The task's own heading, else the lesson's title.
    pub title: String,
    /// The task under its heading, in Markdown.
    pub task: Option<String>,
    /// Why there is no task, or no check, to work on yet.
    pub missing: Option<String>,
    pub folder: bool,
    pub can_check: bool,
    pub last: Option<CheckWords>,
    /// The worked example's heading and the rest of it.
    pub example: Option<(Option<String>, String)>,
}

/// The last check in words.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckWords {
    pub passed: bool,
    pub verdict: &'static str,
    pub when: String,
    pub how: &'static str,
    pub recorded: bool,
    pub output: String,
}

/// What opsi said of the check the learner ran last: why it did not finish, or its notes
/// and warnings. The words stay while the drawer shows that check, and go once a newer
/// one, such as the tutor's, takes its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub lines: Vec<String>,
    /// The check the words are about, as the first read of the lab after it shows it:
    /// none until then, and a check that never ran shows the one before it.
    about: Option<Option<Time>>,
}

impl Said {
    pub fn new(lines: Vec<String>) -> Said {
        Said { lines, about: None }
    }

    /// A read of the lab, begun after the check ended, shows the kept check of `at`.
    /// Says whether the words stay.
    pub fn read(&mut self, at: Option<Time>) -> bool {
        match self.about {
            None => {
                self.about = Some(at);
                true
            }
            Some(about) => about == at,
        }
    }
}

/// How the check stands in the record, in opsi's terms: recorded, recorded as assisted
/// work, or why not.
pub fn recorded_words(check: &LastCheck) -> &'static str {
    match (check.recorded, check.assisted, check.unrecorded) {
        (true, false, _) => "Recorded",
        (true, true, _) => "Recorded as assisted work",
        (false, _, Some(Unrecorded::Tutor)) => {
            "Not recorded: your tutor records your practice and labs, since only it knows \
             whether it helped. Tell it what you did."
        }
        (false, _, Some(Unrecorded::NoRecord)) => "Not recorded: run with --no-record.",
        (false, _, Some(Unrecorded::Refused)) => "Not recorded: the record was refused.",
        (false, _, Some(Unrecorded::Failed)) => "Not recorded: the record could not be written.",
        (false, _, Some(Unrecorded::CouldNotRun)) => "Not recorded: the checker did not run.",
        (false, _, Some(Unrecorded::Other) | None) => "Not recorded",
    }
}

pub fn lab_card(lab: &Lab, now: DateTime<Local>) -> LabCard {
    let task = lab.task.as_deref().map(split_title);
    let title = task
        .as_ref()
        .and_then(|(title, _)| title.clone())
        .unwrap_or_else(|| lab.title.clone());
    let task = task
        .map(|(_, body)| body)
        .filter(|body| !body.trim().is_empty());
    let missing = lab.waiting().or_else(|| {
        task.is_none()
            .then(|| "No task yet: the builder writes it in the lab folder.".to_string())
    });
    let last = lab.last_check.as_ref().map(|check| CheckWords {
        passed: check.passed,
        verdict: if check.passed {
            "Passed"
        } else {
            "Not passed yet"
        },
        when: format!("checked {}", clock_words(check.at, now)),
        how: recorded_words(check),
        recorded: check.recorded,
        output: check.output.trim_end().to_string(),
    });
    LabCard {
        title,
        task,
        missing,
        folder: lab.exists,
        can_check: lab.can_check(),
        last,
        example: lab
            .example
            .as_deref()
            .map(split_title)
            .filter(|(_, body)| !body.trim().is_empty()),
    }
}

/// "19:22" today, "Mon 23 Nov, 19:22" on another day.
fn clock_words(at: Time, now: DateTime<Local>) -> String {
    let local = at.with_timezone(&Local);
    if local.date_naive() == now.date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%a %-d %b, %H:%M").to_string()
    }
}

/// A Markdown text's opening `# ` heading, and the rest.
pub fn split_title(text: &str) -> (Option<String>, String) {
    let body = text.trim_start_matches(['\n', '\r']);
    let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
    match first.trim_end().strip_prefix("# ") {
        Some(title) if !title.trim().is_empty() => (
            Some(title.trim().to_string()),
            rest.trim_matches(['\n', '\r']).to_string(),
        ),
        _ => (None, body.trim_end().to_string()),
    }
}

/// A link the app may follow: a web address, `http` or `https`, with a site and nothing
/// that is not printable in it. Anything a session wrote can hold a link, and the
/// system's opener would run whatever another scheme or a file names.
pub fn web_link(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let printable = url.chars().all(|c| !c.is_whitespace() && !c.is_control());
    web && printable && site(url).is_some() && !rest.starts_with('/')
}

/// A link's site, as a reading's second line: "go.dev" for "https://go.dev/blog/x".
pub fn site(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{AskState, Follows, Held, MapModule, Resume, Status};
    use chrono::TimeZone as _;
    use std::collections::BTreeMap;

    /// A wall-clock time in the zone the tests run in: the tests write times as the
    /// learner reads them, and the app shows them in local time, so they agree in any
    /// zone.
    fn at(text: &str) -> Time {
        let written = DateTime::parse_from_rfc3339(text).unwrap().naive_utc();
        Local
            .from_local_datetime(&written)
            .earliest()
            .unwrap()
            .fixed_offset()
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
            follows: None,
            examining: None,
            attach: None,
        }
    }

    fn tutor(id: &str, started: &str) -> Session {
        Session {
            topic: Some("rust".into()),
            node: Some("r9.2".into()),
            ..session(id, Role::Tutor, started)
        }
    }

    fn message(id: &str, session: &Session, kind: Kind, ts: &str) -> Message {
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
            new_today: 0,
            results: vec![],
        }
    }

    fn views<'a>(
        messages: &'a [Message],
        sessions: &'a [Session],
        today: Option<&'a Today>,
    ) -> Views<'a> {
        let map = Box::leak(Box::new(rust_map(vec![map_node(
            "r9.2",
            "Result and the ? operator",
            0,
        )])));
        Views {
            messages,
            sessions,
            today,
            map,
            past: &[],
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
            takes: None,
        }
    }

    fn lesson_step() -> Step {
        step(
            StepKind::Lesson,
            StepStatus::Today,
            &["rust/r9.2"],
            Some(&["tutor", "rust", "r9.2"]),
        )
    }

    /// The thread's rows in short: a message by its id, a folded chapter as "> what", an
    /// open one as "v what", the box's as "== what", and the other rows by their kind.
    fn shown(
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
            },
        );
        labels(&thread.rows)
    }

    fn labels(rows: &[Row]) -> Vec<String> {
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
            })
            .collect()
    }

    const LESSON: &str = "Lesson: Result and the ? operator";

    #[test]
    fn with_no_session_open_the_last_chapter_is_the_deans_even_before_it_speaks() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:55:00Z");
        let old_tutor = tutor("t1", "2026-11-24T07:00:00Z");
        let messages = vec![
            message("m0", &old_tutor, Kind::Say, "2026-11-24T07:05:00Z"),
            message("m1", &dean, Kind::Say, "2026-11-24T09:00:00Z"),
            message("m2", &dean, Kind::Tell, "2026-11-24T09:01:00Z"),
        ];
        let plan = today(vec![lesson_step()]);
        let none = HashSet::new();
        let rows = shown(
            views(&messages[..1], &[], Some(&plan)),
            &Recipient::NewDean,
            &none,
            0,
        );
        assert_eq!(
            rows,
            [&format!("v {LESSON}"), "m0", "ended", "next", "== Planning"],
            "the lesson has just ended, so it stays open above the dean's divider"
        );
        let rows = shown(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            &none,
            0,
        );
        assert_eq!(
            rows,
            [
                &format!("> {LESSON}"),
                "v Planning",
                "m1",
                "m2",
                "ended",
                "next",
                "== Planning"
            ]
        );
    }

    #[test]
    fn a_chapter_that_just_ended_folds_once_the_learner_writes_to_someone_else() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let dean = session("t6", Role::Dean, "2026-11-24T10:40:00Z");
        let mut messages = vec![
            message("m1", &lesson, Kind::Say, "2026-11-24T10:05:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-24T10:20:00Z"),
        ];
        let plan = today(vec![lesson_step()]);
        let none = HashSet::new();
        let ended = shown(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            &none,
            0,
        );
        assert_eq!(
            ended,
            [
                &format!("v {LESSON}"),
                "m1",
                "m2",
                "ended",
                "next",
                "== Planning"
            ]
        );

        messages.push(message("m3", &dean, Kind::Tell, "2026-11-24T10:41:00Z"));
        let sessions = [dean.clone()];
        let wrote = shown(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(dean),
            &none,
            0,
        );
        assert_eq!(wrote, [&format!("> {LESSON}"), "== Planning", "m3"]);
    }

    #[test]
    fn a_chapter_that_just_ended_folds_once_the_next_step_starts() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let next = tutor("t7", "2026-11-24T10:40:00Z");
        let messages = vec![message("m1", &lesson, Kind::Say, "2026-11-24T10:05:00Z")];
        let sessions = [next.clone()];
        let plan = today(vec![lesson_step()]);
        let rows = shown(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(next),
            &HashSet::new(),
            0,
        );
        assert_eq!(rows, [format!("> {LESSON}"), format!("== {LESSON}")]);
    }

    #[test]
    fn a_handoff_folds_the_dean_and_ends_on_the_session_the_box_writes_to() {
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let mut lesson = tutor("t1", "2026-11-24T10:00:00Z");
        lesson.question = Some("m2".into());
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T09:05:00Z"),
            message("m2", &lesson, Kind::Ask, "2026-11-24T10:05:00Z"),
        ];
        let sessions = [dean.clone(), lesson.clone()];
        let to = recipient(&sessions, &messages, None, None, None);
        assert_eq!(to, Recipient::Session(lesson));
        let rows = shown(views(&messages, &sessions, None), &to, &HashSet::new(), 0);
        assert_eq!(rows, ["> Planning", &format!("== {LESSON}"), "m2"]);

        let pick = Pick {
            role: Role::Dean,
            session: None,
            after: messages.len(),
        };
        let to = recipient(&sessions, &messages, Some(&pick), None, None);
        let rows = shown(views(&messages, &sessions, None), &to, &HashSet::new(), 0);
        assert_eq!(
            rows,
            [&format!("> {LESSON}"), "== Planning", "m1"],
            "the dean's chapter moves to the bottom when the box writes to it"
        );
    }

    #[test]
    fn a_folded_chapter_opens_in_place_when_toggled() {
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T09:05:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-24T10:05:00Z"),
        ];
        let sessions = [lesson.clone()];
        let to = Recipient::Session(lesson);
        let thread = thread(
            views(&messages, &sessions, None),
            Show {
                recipient: &to,
                sending: false,
                toggled: &HashSet::new(),
                days: 0,
                now: now(),
            },
        );
        let key = head_key(&thread.rows[0]).unwrap().to_string();
        let opened = HashSet::from([key]);
        let rows = shown(views(&messages, &sessions, None), &to, &opened, 0);
        assert_eq!(
            rows,
            ["v Planning", "m1", "ended", &format!("== {LESSON}"), "m2"]
        );
    }

    #[test]
    fn a_struck_run_is_one_quiet_line_until_shown() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let mut struck = message("m1", &lesson, Kind::Say, "2026-11-24T10:05:00Z");
        struck.struck = true;
        let messages = vec![struck];
        let none = HashSet::new();
        let rows = shown(views(&messages, &[], None), &Recipient::NewDean, &none, 0);
        assert_eq!(rows, ["struck", "== Planning"]);
        let key = chapter_key("t1", lesson.run, true);
        let shown_rows = shown(
            views(&messages, &[], None),
            &Recipient::NewDean,
            &HashSet::from([key]),
            0,
        );
        assert_eq!(shown_rows, ["struck, shown", "m1", "== Planning"]);
    }

    #[test]
    fn earlier_days_come_above_today_one_at_a_time_with_their_chapters_folded() {
        let old_dean = session("t5", Role::Dean, "2026-11-22T08:00:00Z");
        let lesson = tutor("t1", "2026-11-23T10:00:00Z");
        let messages = vec![
            message("m1", &old_dean, Kind::Say, "2026-11-22T08:05:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-23T10:05:00Z"),
        ];
        let none = HashSet::new();
        let at_days = |days| {
            shown(
                views(&messages, &[], None),
                &Recipient::NewDean,
                &none,
                days,
            )
        };
        assert_eq!(at_days(0), ["earlier 2026-11-23", "== Planning"]);
        assert_eq!(
            at_days(1),
            [
                "earlier 2026-11-22",
                "date 2026-11-23",
                &format!("> {LESSON}"),
                "date 2026-11-24",
                "== Planning"
            ]
        );
        assert_eq!(
            at_days(2),
            [
                "date 2026-11-22",
                "> Planning",
                "date 2026-11-23",
                &format!("> {LESSON}"),
                "date 2026-11-24",
                "== Planning"
            ]
        );
        let thread = thread(
            views(&messages, &[], None),
            Show {
                recipient: &Recipient::NewDean,
                sending: false,
                toggled: &none,
                days: 0,
                now: now(),
            },
        );
        assert_eq!(thread.earlier, 2);
    }

    #[test]
    fn an_open_session_from_before_midnight_is_todays_last_chapter() {
        let lesson = tutor("t1", "2026-11-23T23:30:00Z");
        let messages = vec![message("m1", &lesson, Kind::Say, "2026-11-23T23:40:00Z")];
        let sessions = [lesson.clone()];
        let thread = thread(
            views(&messages, &sessions, None),
            Show {
                recipient: &Recipient::Session(lesson),
                sending: false,
                toggled: &HashSet::new(),
                days: 0,
                now: now(),
            },
        );
        assert_eq!(labels(&thread.rows), [&format!("== {LESSON}"), "m1"]);
        assert_eq!(thread.earlier, 0);
    }

    #[test]
    fn the_top_bar_names_the_chapter_in_view() {
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let old = tutor("t9", "2026-11-23T10:00:00Z");
        let messages = vec![
            message("m0", &old, Kind::Say, "2026-11-23T10:05:00Z"),
            message("m1", &dean, Kind::Say, "2026-11-24T09:05:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-24T10:05:00Z"),
            message("m3", &lesson, Kind::Say, "2026-11-24T10:06:00Z"),
        ];
        let sessions = [lesson.clone()];
        let thread = thread(
            views(&messages, &sessions, None),
            Show {
                recipient: &Recipient::Session(lesson),
                sending: false,
                toggled: &HashSet::new(),
                days: 1,
                now: now(),
            },
        );
        let rows = &thread.rows;
        let last = rows.len() - 1;
        assert_eq!(heading(rows, last).unwrap().what, LESSON);
        assert_eq!(
            heading(rows, last).unwrap().who(),
            "the tutor · 10:00 · now"
        );
        assert_eq!(
            heading(rows, 0).unwrap().what,
            LESSON,
            "a date line names what follows"
        );
        assert_eq!(
            heading(rows, 0).unwrap().who(),
            "the tutor · Mon 23 Nov, 10:00 to 10:05 · ended"
        );
        assert_eq!(heading(rows, 999).unwrap().what, LESSON);
        assert!(heading(&[], 0).is_none());
    }

    #[test]
    fn a_session_blocked_on_its_terminal_says_so_after_its_chapter() {
        let dean = session("t5", Role::Dean, "2026-11-24T16:00:00Z");
        let mut lesson = tutor("t1", "2026-11-24T17:00:00Z");
        lesson.status = Some(Status::Blocked);
        let messages = vec![
            message("m0", &dean, Kind::Say, "2026-11-24T16:05:00Z"),
            message("m1", &lesson, Kind::Say, "2026-11-24T17:05:00Z"),
        ];
        let plan = today(vec![lesson_step()]);
        let sessions = [dean.clone(), lesson.clone()];
        let to_lesson = shown(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(lesson.clone()),
            &HashSet::new(),
            0,
        );
        assert_eq!(to_lesson.last().unwrap(), "blocked t1", "{to_lesson:?}");
        assert!(!to_lesson.contains(&"writing".to_string()));

        let to_dean = shown(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        let head = to_dean
            .iter()
            .position(|r| r == &format!("> {LESSON}"))
            .unwrap();
        assert_eq!(
            to_dean[head + 1],
            "blocked t1, one line",
            "under its folded chapter, the box's notice being the dean's: {to_dean:?}"
        );
        assert_eq!(
            to_dean.iter().filter(|r| r.starts_with("blocked")).count(),
            1
        );

        let free = Session {
            status: Some(Status::Idle),
            ..lesson.clone()
        };
        let sessions = [dean, free.clone()];
        let rows = shown(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(free),
            &HashSet::new(),
            0,
        );
        assert!(
            !rows.iter().any(|r| r.starts_with("blocked")),
            "it answered"
        );
    }

    #[test]
    fn a_blocked_session_shows_on_the_home_page_and_above_the_box() {
        let mut lesson = tutor("t1", "2026-11-24T17:00:00Z");
        lesson.status = Some(Status::Blocked);
        let dean = session("t5", Role::Dean, "2026-11-24T17:30:00Z");
        let messages = vec![message("m1", &lesson, Kind::Say, "2026-11-24T17:05:00Z")];
        let plan = today(vec![lesson_step()]);
        let sessions = [dean, lesson.clone()];
        let list = conversations(views(&messages, &sessions, Some(&plan)), now());
        assert_eq!(
            list.open[0].blocked.as_ref().map(|b| b.id.as_str()),
            Some("t1"),
            "it comes first, as one waiting for the learner"
        );
        assert_eq!(list.open[1].blocked, None);
        let day = day(&plan, &views(&messages, &sessions, Some(&plan)), now());
        assert_eq!(
            day.steps[0].blocked.as_ref().map(|b| b.role),
            Some(Role::Tutor)
        );

        let (_, note) = to_line(&Recipient::Session(lesson.clone()), false, false, None);
        assert_eq!(note, Some("waiting on a prompt in its own terminal"));
        let blocked = Blocked::of(&lesson).unwrap();
        assert_eq!(
            blocked.words(),
            "The tutor is waiting on a prompt in its own terminal, such as a permission \
             question or a login. Answer it there; nothing you write here reaches it until then."
        );
    }

    #[test]
    fn a_notification_goes_once_when_a_session_starts_to_wait_for_the_learner() {
        let tutor = tutor("t1", "2026-11-24T17:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T16:00:00Z");
        let asking = Session {
            question: Some("m4".into()),
            ..tutor.clone()
        };
        let blocked = Session {
            status: Some(Status::Blocked),
            ..tutor.clone()
        };
        let quiet = [dean.clone(), tutor.clone()];
        assert_eq!(
            alerts(None, &[dean.clone(), asking.clone()]),
            Vec::<String>::new(),
            "what waited before the app read anything is on screen"
        );
        assert_eq!(
            alerts(Some(&quiet), &[dean.clone(), asking.clone()]),
            ["The tutor is waiting for your answer"]
        );
        let again = [dean.clone(), asking.clone()];
        assert_eq!(alerts(Some(&again), &again), Vec::<String>::new(), "once");
        let next = Session {
            question: Some("m6".into()),
            ..tutor.clone()
        };
        assert_eq!(
            alerts(Some(&again), &[dean.clone(), next]),
            ["The tutor is waiting for your answer"],
            "a new question is a new event"
        );
        assert_eq!(
            alerts(Some(&again), &quiet),
            Vec::<String>::new(),
            "the learner answered: their own doing"
        );
        assert_eq!(
            alerts(Some(&quiet), &[dean.clone(), blocked.clone()]),
            ["The tutor needs you in its terminal"]
        );
        let still = [dean.clone(), blocked.clone()];
        assert_eq!(alerts(Some(&still), &still), Vec::<String>::new());
        let opened = Session {
            question: Some("m1".into()),
            ..session("t2", Role::Examiner, "2026-11-24T18:00:00Z")
        };
        assert_eq!(
            alerts(Some(&quiet), &[dean, tutor, opened]),
            ["The examiner is waiting for your answer"],
            "a session that opened asking"
        );
        let reused = Session {
            run: at("2026-11-24T19:00:00Z"),
            ..blocked.clone()
        };
        assert_eq!(
            alerts(Some(&still), &[reused]),
            ["The tutor needs you in its terminal"],
            "a new run in an id the host gave again is a new session"
        );
        let both = Session {
            question: Some("m9".into()),
            ..blocked.clone()
        };
        assert_eq!(
            alerts(Some(&quiet), &[both]),
            ["The tutor needs you in its terminal"],
            "nothing written here reaches it until it is answered there"
        );
        let builder = Session {
            status: Some(Status::Blocked),
            ..session("t9", Role::Other, "2026-11-24T18:00:00Z")
        };
        assert_eq!(
            alerts(Some(&quiet), &[builder]),
            Vec::<String>::new(),
            "a session the learner does not talk to"
        );
    }

    #[test]
    fn a_notification_waits_for_the_window_to_be_elsewhere_and_for_the_setting() {
        let quiet = [tutor("t1", "2026-11-24T17:00:00Z")];
        let asking = [Session {
            question: Some("m4".into()),
            ..quiet[0].clone()
        }];
        let sent = |on, in_use| to_notify(Some(&quiet), &asking, on, in_use).len();
        assert_eq!(sent(true, false), 1);
        assert_eq!(sent(true, true), 0, "the window in use shows it");
        assert_eq!(sent(false, false), 0, "turned off");
        assert!(
            to_notify(None, &asking, true, false).is_empty(),
            "the first read"
        );
    }

    #[test]
    fn showing_a_blocked_sessions_terminal_brings_it_forward_or_opens_one() {
        let attach = vec!["hc".to_string(), "attach".to_string(), "t1".to_string()];
        let focused = |shown, attach: Option<Vec<String>>| Focused {
            shown,
            reason: Some("the tutor is not open in a tab of your window".into()),
            attach,
        };
        assert_eq!(after_focus(&focused(true, None), true), Terminal::Shown);
        assert_eq!(
            after_focus(&focused(false, Some(attach.clone())), true),
            Terminal::Open(attach.clone()),
            "through the system's terminal"
        );
        assert_eq!(
            after_focus(&focused(false, Some(attach.clone())), false),
            Terminal::Command("hc attach t1".into()),
            "no way to open one: the learner runs it"
        );
        assert_eq!(
            after_focus(&focused(false, None), true),
            Terminal::Failed("the tutor is not open in a tab of your window".into())
        );
        assert_eq!(
            after_focus(&focused(false, Some(Vec::new())), true),
            Terminal::Failed("the tutor is not open in a tab of your window".into())
        );
    }

    #[test]
    fn a_command_reads_back_as_the_shell_would_take_it() {
        let words = |w: &[&str]| shell_line(&w.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(words(&["hc", "attach", "t1"]), "hc attach t1");
        assert_eq!(
            words(&["tmux", "attach", "-t", "my studies"]),
            "tmux attach -t 'my studies'"
        );
        assert_eq!(words(&["echo", "it's"]), "echo 'it'\\''s'");
        assert_eq!(words(&["a", ""]), "a ''");
        assert_eq!(
            words(&["/usr/bin/x", "--flag=a,b"]),
            "/usr/bin/x --flag=a,b"
        );
    }

    #[test]
    fn a_working_recipient_adds_one_quiet_row_and_no_card() {
        let mut lesson = tutor("t1", "2026-11-24T17:00:00Z");
        lesson.status = Some(Status::Working);
        let messages = vec![message("m1", &lesson, Kind::Tell, "2026-11-24T17:05:00Z")];
        let plan = today(vec![lesson_step()]);
        let sessions = [lesson.clone()];
        let rows = shown(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(lesson),
            &HashSet::new(),
            0,
        );
        assert_eq!(rows, [&format!("== {LESSON}"), "m1", "writing"]);
    }

    #[test]
    fn a_question_waiting_in_the_last_chapter_is_the_last_thing_above_the_box() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let mut dean = session("t5", Role::Dean, "2026-11-24T11:00:00Z");
        dean.question = Some("q".into());
        let mut question = message("q", &dean, Kind::Ask, "2026-11-24T11:05:00Z");
        question.state = Some(AskState::Open);
        let messages = vec![
            message("m1", &lesson, Kind::Say, "2026-11-24T10:05:00Z"),
            message("m0", &dean, Kind::Say, "2026-11-24T11:01:00Z"),
            question,
        ];
        let mut plan = today(vec![lesson_step()]);
        plan.resumes = vec![resume("go", "Go", "2026-11-24T11:02:00Z", Role::Dean)];
        let sessions = [dean.clone()];
        let to = recipient(&sessions, &messages, None, None, None);
        let rows = shown(
            views(&messages, &sessions, Some(&plan)),
            &to,
            &HashSet::new(),
            0,
        );
        assert_eq!(rows, [&format!("> {LESSON}"), "== Planning", "m0", "q"]);
    }

    #[test]
    fn a_chapter_that_just_ended_proposes_the_next_step_under_its_end_line() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let messages = vec![message("m1", &lesson, Kind::Say, "2026-11-24T10:05:00Z")];
        let plan = today(vec![
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            lesson_step(),
        ]);
        let rows = rows_of(
            views(&messages, &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&rows),
            [&format!("v {LESSON}"), "m1", "ended", "next", "== Planning"]
        );
        let Row::Next(next) = &rows[3] else {
            unreachable!()
        };
        assert!(!next.beyond);
        assert_eq!(next.step.title, "Result and the ? operator");
        assert_eq!(
            next.step.start.as_deref().unwrap(),
            ["tutor", "rust", "r9.2"]
        );

        let done = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);
        let rows = shown(
            views(&messages, &[], Some(&done)),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        assert_eq!(
            rows,
            [&format!("v {LESSON}"), "m1", "ended", "== Planning"],
            "with nothing to start, the end line stands alone"
        );
        let rows = shown(
            views(&[], &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        assert_eq!(
            rows,
            ["== Planning"],
            "no chapter ended, so nothing proposes"
        );
    }

    fn resume(topic: &str, title: &str, written: &str, role: Role) -> Resume {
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

    #[test]
    fn the_home_page_shows_the_next_steps_subjects_note_first() {
        let mut plan = today(vec![lesson_step()]);
        plan.resumes = vec![
            resume("go", "Go", "2026-11-24T09:00:00Z", Role::Dean),
            resume("rust", "Rust", "2026-11-23T14:13:00Z", Role::Tutor),
        ];
        let card = left_off(&plan, &views(&[], &[], Some(&plan)), now()).unwrap();
        let first = card.first.unwrap();
        assert_eq!(first.subject, "Rust");
        assert_eq!(
            first.from.as_deref(),
            Some("from the tutor, yesterday at 14:13")
        );
        assert_eq!(first.lines, ["Where Rust stands."]);
        let others: Vec<&str> = card.others.iter().map(|n| n.subject.as_str()).collect();
        assert_eq!(others, ["Go"], "the other subjects' notes fold under it");

        let mut new_subject = today(vec![step(
            StepKind::Lesson,
            StepStatus::Today,
            &["go/g3.1"],
            Some(&["tutor", "go", "g3.1"]),
        )]);
        new_subject.resumes = vec![resume("rust", "Rust", "2026-11-23T14:13:00Z", Role::Tutor)];
        let seen = views(&[], &[], Some(&new_subject));
        let card = left_off(&new_subject, &seen, now()).unwrap();
        assert_eq!(card.first, None, "the next step's subject has no note");
        assert_eq!(card.others.len(), 1);
    }

    #[test]
    fn an_examined_step_across_subjects_shows_the_note_of_the_one_taught_last() {
        let mut exam = step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            Some(&["examiner"]),
        );
        exam.takes = Some(Takes {
            reviews: 1,
            gates: 1,
            teach_checks: 0,
        });
        let review = step(StepKind::Reviews, StepStatus::Today, &["go/g1.1"], None);
        let mut plan = today(vec![exam, review]);
        plan.resumes = vec![
            resume("rust", "Rust", "2026-11-24T09:00:00Z", Role::Dean),
            resume("go", "Go", "2026-11-22T09:00:00Z", Role::Dean),
        ];
        let go_tutor = Session {
            topic: Some("go".into()),
            node: Some("g1.1".into()),
            ..session("t3", Role::Tutor, "2026-11-23T10:00:00Z")
        };
        let rust_tutor = tutor("t1", "2026-11-22T10:00:00Z");
        let messages = vec![
            message("m1", &rust_tutor, Kind::Say, "2026-11-22T10:05:00Z"),
            message("m2", &go_tutor, Kind::Say, "2026-11-23T10:05:00Z"),
        ];
        let seen = views(&messages, &[], Some(&plan));
        let next = next_step(&plan, &seen, now()).unwrap();
        assert_eq!(next.step.topics, ["rust", "go"]);
        let card = left_off(&plan, &seen, now()).unwrap();
        assert_eq!(card.first.unwrap().subject, "Go");
        assert_eq!(card.others[0].subject, "Rust");
    }

    #[test]
    fn with_nothing_left_today_the_card_offers_the_first_step_beyond_it() {
        let plan = today(vec![
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(
                StepKind::Lesson,
                StepStatus::Beyond,
                &["go/g3.1"],
                Some(&["tutor", "go", "g3.1"]),
            ),
        ]);
        let next = next_step(&plan, &views(&[], &[], Some(&plan)), now()).unwrap();
        assert!(next.beyond);
        assert_eq!(next.step.start.as_deref().unwrap(), ["tutor", "go", "g3.1"]);
        let none = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);
        assert_eq!(next_step(&none, &views(&[], &[], Some(&none)), now()), None);
    }

    #[test]
    fn examined_steps_one_session_takes_are_one_row_without_lesson_names() {
        let plan = today(vec![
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
            lesson_step(),
            step(
                StepKind::Lesson,
                StepStatus::Beyond,
                &["go/g3.1"],
                Some(&["tutor", "go", "g3.1"]),
            ),
        ]);
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        let titles: Vec<&str> = day.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Exam and two reviews", "Result and the ? operator"]
        );
        assert_eq!(day.steps[0].detail, "about 15 min");
        assert_eq!(day.steps[1].detail, "lesson · Rust · 5 min");
        assert_eq!(day.more[0].title, "go/g3.1");
        assert_eq!(
            day.more[0].start.as_deref().unwrap(),
            ["tutor", "go", "g3.1"]
        );
        assert_eq!(day.subjects[1].next, "next: Result and the ? operator");
        assert_eq!(day.subjects[0].next, "no lessons yet");
    }

    #[test]
    fn what_one_examiner_session_takes_names_the_step() {
        let mut first = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r8.1"],
            Some(&["examiner"]),
        );
        first.takes = Some(Takes {
            reviews: 2,
            gates: 1,
            teach_checks: 0,
        });
        let plan = today(vec![first]);
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        assert_eq!(day.steps[0].title, "Exam and two reviews");
    }

    #[test]
    fn a_new_lesson_past_the_daily_limit_says_why_and_offers_no_start() {
        let mut held = step(
            StepKind::Lesson,
            StepStatus::Beyond,
            &["go/g3.1"],
            Some(&["tutor", "go", "g3.1"]),
        );
        held.daily_limit = true;
        let mut plan = today(vec![held]);
        plan.new_today = 4;
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        assert_eq!(day.more[0].start, None);
        assert_eq!(
            day.more[0].held_back.as_deref(),
            Some(
                "You have started four new lessons today, your daily limit. This one waits for tomorrow."
            )
        );
    }

    #[test]
    fn the_step_whose_session_is_open_is_now_and_offers_no_start() {
        let lesson = tutor("t1", "2026-11-24T17:00:00Z");
        let plan = today(vec![
            step(StepKind::Diagnostic, StepStatus::Done, &["go/g3.1"], None),
            lesson_step(),
        ]);
        let sessions = [lesson];
        let day = day(&plan, &views(&[], &sessions, Some(&plan)), now());
        let states: Vec<StepState> = day.steps.iter().map(|s| s.state).collect();
        assert_eq!(states, [StepState::Done, StepState::Now]);
        assert!(day.steps[1].live);
        assert_eq!(day.steps[0].detail, "Go · done");
    }

    #[test]
    fn a_placement_check_starts_the_dean_even_while_one_is_open() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let plan = today(vec![step(
            StepKind::Diagnostic,
            StepStatus::Today,
            &["go/g3.1"],
            Some(&["dean"]),
        )]);
        let sessions = [dean];
        let day = day(&plan, &views(&[], &sessions, Some(&plan)), now());
        assert_eq!(
            day.steps[0].start.as_deref(),
            Some(&["dean".to_string()][..]),
            "opsi hands back the dean that is open, which runs the check"
        );
    }

    #[test]
    fn an_examiner_still_examining_is_listed_as_the_exam_without_its_lessons() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        examiner.examining = Some(true);
        examiner.question = Some("m2".into());
        let messages = exam_run(&examiner);
        let mut plan = today(vec![lesson_step()]);
        plan.results = vec![graded(
            "go/g1.1",
            Graded::Review,
            true,
            "2026-11-24T17:06:30Z",
            "t2",
        )];
        let sessions = [examiner];
        let list = conversations(views(&messages, &sessions, Some(&plan)), now());
        assert_eq!(list.open.len(), 1);
        assert!(
            list.open[0].what.starts_with("Exam"),
            "{}",
            list.open[0].what
        );
        assert!(!list.open[0].what.contains("Go"), "{}", list.open[0].what);
        assert!(list.open[0].waiting);
    }

    #[test]
    fn dates_coming_up_group_by_day() {
        let mut plan = today(vec![]);
        plan.upcoming = vec![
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
        let coming = day(&plan, &views(&[], &[], Some(&plan)), now()).coming;
        let texts: Vec<&str> = coming.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            ["An exam opens · Rust", "Two reviews open · Rust, Go"]
        );
    }

    #[test]
    fn a_held_subject_says_until_when() {
        let mut plan = today(vec![]);
        plan.held = vec![Held {
            topic: "go".into(),
            until: NaiveDate::from_ymd_opt(2026, 11, 25),
        }];
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        assert!(day.subjects[0].held);
        assert_eq!(day.subjects[0].next, "Not today, back tomorrow");
        assert_eq!(
            hold_words(NaiveDate::from_ymd_opt(2026, 12, 1), now()),
            "On hold until Tue 1 Dec"
        );
        assert_eq!(hold_words(None, now()), "On hold until you resume it");
        let days = hold_days(now());
        assert_eq!(days.first(), NaiveDate::from_ymd_opt(2026, 11, 25).as_ref());
        assert_eq!(days.len(), 28);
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
            note: None,
            level_before: None,
            level_after: None,
            next: None,
        }
    }

    fn past(id: &str, role: Role, run: &str, results: Vec<GradedResult>) -> PastRun {
        PastRun {
            id: id.into(),
            role,
            run: at(run),
            closed: None,
            results: Some(results),
            follows: None,
        }
    }

    #[test]
    fn done_examined_steps_are_one_row_per_run_that_graded_them() {
        let mut plan = today(vec![
            step(StepKind::Reviews, StepStatus::Done, &["rust/r4.1"], None),
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(StepKind::Gate, StepStatus::Done, &["go/g1.1"], None),
            lesson_step(),
        ]);
        plan.titles
            .insert("go/g1.1".into(), "Errors as values".into());
        plan.results = vec![
            graded(
                "rust/r4.1",
                Graded::Review,
                true,
                "2026-11-24T09:05:00Z",
                "t2",
            ),
            graded("go/g1.1", Graded::Gate, true, "2026-11-24T15:05:00Z", "t2"),
            graded(
                "rust/r9.1",
                Graded::Gate,
                false,
                "2026-11-24T09:10:00Z",
                "t2",
            ),
            graded(
                "rust/r8.1",
                Graded::Review,
                true,
                "2026-11-20T09:10:00Z",
                "t2",
            ),
        ];
        let runs = [
            past("t2", Role::Examiner, "2026-11-24T09:00:00Z", vec![]),
            past("t2", Role::Examiner, "2026-11-24T15:00:00Z", vec![]),
        ];
        let seen = Views {
            past: &runs,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        let rows: Vec<(&str, &str)> = day
            .steps
            .iter()
            .map(|s| (s.title.as_str(), s.detail.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Exam and a review", "one did not pass"),
                ("Exam · Errors as values", "passed"),
                ("Result and the ? operator", "lesson · Rust · 5 min"),
            ]
        );
        assert_eq!(
            day.steps[0].chapter,
            Some(chapter_key("t2", at("2026-11-24T09:00:00Z"), false))
        );
        assert_eq!(
            day.steps[1].chapter,
            Some(chapter_key("t2", at("2026-11-24T15:00:00Z"), false))
        );
        assert!(day.steps[..2].iter().all(|s| s.state == StepState::Done));

        plan.results.truncate(1);
        plan.results.push(graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-24T09:10:00Z",
            "t2",
        ));
        let seen = Views {
            past: &runs,
            ..views(&[], &[], Some(&plan))
        };
        let day = super::day(&plan, &seen, now());
        assert_eq!(day.steps[0].title, "Exam and a review");
        assert_eq!(day.steps[0].detail, "all passed");
        assert_eq!(day.steps.len(), 2, "a run's grades are one row");
    }

    #[test]
    fn a_done_lesson_keeps_its_title_and_gives_its_level_now() {
        let plan = today(vec![step(
            StepKind::Lesson,
            StepStatus::Done,
            &["rust/r9.2"],
            Some(&["tutor", "rust", "r9.2"]),
        )]);
        let map = rust_map(vec![map_node("r9.2", "Result and the ? operator", 2)]);
        let seen = Views {
            map: &map,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        assert_eq!(day.steps[0].title, "Result and the ? operator");
        assert_eq!(
            day.steps[0].detail,
            "lesson · Rust · done · can follow along"
        );
        assert_eq!(day.steps[0].start, None);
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
            requires: vec![],
            waits_for: vec![],
        }
    }

    #[test]
    fn a_subject_with_no_lessons_shows_its_note_and_hold_instead_of_a_list() {
        let empty = MapTopic {
            name: "chem".into(),
            title: "Chemistry".into(),
            modules: vec![],
            target_level: Some(4),
        };
        let mut plan = today(vec![]);
        assert_eq!(
            no_lessons(&empty, Some(&plan), now()),
            Some(NoLessons {
                note: None,
                held: None
            })
        );
        plan.resumes = vec![resume(
            "chem",
            "Chemistry",
            "2026-11-24T09:00:00Z",
            Role::Dean,
        )];
        plan.held = vec![Held {
            topic: "chem".into(),
            until: None,
        }];
        let shown = no_lessons(&empty, Some(&plan), now()).unwrap();
        let note = shown.note.unwrap();
        assert_eq!(note.lines, ["Where Chemistry stands."]);
        assert!(
            note.from.as_deref().unwrap().starts_with("from the dean, "),
            "{:?}",
            note.from
        );
        assert_eq!(shown.held.as_deref(), Some("On hold until you resume it"));
        assert_eq!(
            no_lessons(&empty, None, now()),
            Some(NoLessons {
                note: None,
                held: None
            }),
            "before the plan is read"
        );

        let with_lessons = &rust_map(vec![])[0];
        assert!(
            no_lessons(with_lessons, Some(&plan), now()).is_some(),
            "a part without lessons is still no lessons"
        );
        let map = rust_map(vec![map_node("r9.1", "Recoverable errors", 2)]);
        assert_eq!(no_lessons(&map[0], Some(&plan), now()), None);
    }

    fn rust_map(nodes: Vec<MapNode>) -> Vec<MapTopic> {
        vec![MapTopic {
            name: "rust".into(),
            title: "Rust".into(),
            modules: vec![MapModule {
                id: "r9".into(),
                title: "Errors".into(),
                nodes,
            }],
            target_level: Some(4),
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
            appeal: None,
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

    fn results_card(rows: &[Row]) -> Results {
        rows.iter()
            .rev()
            .find_map(|row| match row {
                Row::Results(card) => Some(card.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no results card in {:?}", labels(rows)))
    }

    fn rows_of(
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
            },
        )
        .rows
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
        assert!(!card.latest);
        assert_eq!(card.next, None, "the box's chapter has not ended");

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
            shown[shown.len() - 3..],
            ["results", "ended", "== Planning"],
            "the results card and the end line close the chapter; the dean's divider follows"
        );
        assert!(results_card(&rows).next.is_some());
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
            labels(&rows)[..4],
            ["date 2026-11-23", "v Exam", "m1", "results"]
        );
        let card = results_card(&rows[..4]);
        assert!(!card.latest);
        assert_eq!(card.next, None);
        assert_eq!(
            card.outcomes[0].standing,
            "Up to 'can do alone' from 'can do with help'."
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
        let standing: Vec<&str> = card.outcomes.iter().map(|o| o.standing.as_str()).collect();
        assert_eq!(
            standing,
            [
                "Now at 'can do alone'. The next review opens Tue 12 Jan.",
                "Down to 'can follow along' from 'can do with help'. The exam opens again once it is back at 'can do with help'.",
                "It waits for the dean's ruling on the appeal.",
                "Now at 'can do with help'.",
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
                status: "Appeal upheld: the grade stands.".into(),
                reason: Some("The transfer answer missed From.".into())
            }
        );
    }

    #[test]
    fn the_home_page_lists_the_open_conversations_the_one_waiting_first() {
        let old = session("t4", Role::Dean, "2026-11-20T09:00:00Z");
        let closed = session("t6", Role::Dean, "2026-11-24T08:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let mut lesson = tutor("t1", "2026-11-24T10:00:00Z");
        lesson.question = Some("m4".into());
        let fresh = session("t2", Role::Examiner, "2026-11-24T11:00:00Z");
        let messages = vec![
            message("m1", &old, Kind::Say, "2026-11-20T09:05:00Z"),
            message("m2", &closed, Kind::Say, "2026-11-24T08:05:00Z"),
            message("m4", &lesson, Kind::Ask, "2026-11-24T10:05:00Z"),
            message("m3", &dean, Kind::Say, "2026-11-24T10:30:00Z"),
        ];
        let sessions = [dean, lesson, fresh];
        let list = conversations(views(&messages, &sessions, None), now());
        let shown: Vec<(&str, &str, bool, usize)> = list
            .open
            .iter()
            .map(|c| (c.what.as_str(), c.who.as_str(), c.waiting, c.count))
            .collect();
        assert_eq!(
            shown,
            [
                (LESSON, "the tutor · 10:00", true, 1),
                ("Exam", "the examiner · 11:00", false, 0),
                ("Planning", "the dean · 09:00", false, 1),
            ],
            "only open sessions; the one waiting first, then the latest to start or speak"
        );
        assert_eq!(
            list.open[0].key,
            chapter_key("t1", at("2026-11-24T10:00:00Z"), false)
        );
        assert!(list.earlier, "closed chapters are behind one row");

        let none = conversations(views(&messages[..1], &[], None), now());
        assert!(none.open.is_empty());
        assert!(none.earlier);
        let empty = conversations(views(&[], &[], None), now());
        assert!(!empty.earlier, "nothing was said yet");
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
        let chosen = recipient(&[dean.clone(), tutor.clone()], &messages, None, None, None);
        assert_eq!(chosen, Recipient::Session(tutor.clone()));

        tutor.question = None;
        let chosen = recipient(&[dean.clone(), tutor], &messages, None, None, None);
        assert_eq!(
            chosen,
            Recipient::Session(dean),
            "else the one that spoke last"
        );
    }

    #[test]
    fn with_no_session_open_the_box_writes_to_a_new_dean() {
        let builder = session("t3", Role::Other, "2026-11-24T17:00:00Z");
        assert_eq!(
            recipient(&[builder], &[], None, None, None),
            Recipient::NewDean
        );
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
        let chosen = recipient(&[dean.clone(), tutor], &messages, None, None, None);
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
            session: None,
            after: messages.len(),
        };
        let sessions = [dean.clone(), tutor.clone()];
        let chosen = recipient(&sessions, &messages, Some(&pick), None, None);
        assert_eq!(chosen, Recipient::Session(dean.clone()));

        messages.push(message("m2", &tutor, Kind::Say, "2026-11-24T17:25:00Z"));
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), None, None),
            Recipient::Session(tutor.clone()),
            "the tutor spoke since"
        );
        let pinned = Pin::from(&recipient(&sessions, &messages, Some(&pick), None, None)).unwrap();
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), Some(&pinned), None),
            Recipient::Session(tutor.clone()),
            "a pick that lapsed does not come back when the learner types"
        );
        assert_eq!(
            recipient(&[], &messages, Some(&pick), None, None),
            Recipient::NewDean
        );
    }

    #[test]
    fn what_the_learner_types_goes_to_whom_the_box_named_when_they_began() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let messages = vec![message("m1", &dean, Kind::Say, "2026-11-24T17:20:00Z")];
        let sessions = [dean.clone(), tutor.clone()];
        let began = recipient(&sessions, &messages, None, None, None);
        assert_eq!(began, Recipient::Session(dean.clone()));
        let pinned = Pin::from(&began).unwrap();

        tutor.question = Some("m2".into());
        let mut later = messages.clone();
        later.push(message("m2", &tutor, Kind::Ask, "2026-11-24T17:21:00Z"));
        let sessions = [dean.clone(), tutor.clone()];
        assert_eq!(
            recipient(&sessions, &later, None, Some(&pinned), None),
            Recipient::Session(dean.clone()),
            "a question asked while the learner types does not take their text"
        );
        assert_eq!(
            recipient(&sessions, &later, None, None, None),
            Recipient::Session(tutor.clone()),
            "an empty box follows the question"
        );
        assert_eq!(
            recipient(&[tutor.clone()], &later, None, Some(&pinned), None),
            Recipient::Closed(Role::Dean),
            "the dean closed: the text goes nowhere else"
        );
        let reopened = Session {
            run: at("2026-11-24T17:30:00Z"),
            ..dean.clone()
        };
        assert_eq!(
            recipient(
                std::slice::from_ref(&reopened),
                &later,
                None,
                Some(&pinned),
                None
            ),
            Recipient::Closed(Role::Dean),
            "a new run under the same id is another session"
        );
        assert_eq!(
            recipient(
                std::slice::from_ref(&reopened),
                &later,
                None,
                Some(&Pin::NewDean),
                None
            ),
            Recipient::Session(reopened),
            "a new dean the learner was writing to is the one that opened"
        );
        assert_eq!(
            recipient(&[], &later, None, Some(&Pin::NewDean), None),
            Recipient::NewDean
        );
    }

    #[test]
    fn outside_the_room_the_box_never_answers_an_exam_question() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:10:00Z");
        examiner.question = Some("q".into());
        let mut question = message("q", &examiner, Kind::Ask, "2026-11-24T17:20:00Z");
        question.state = Some(AskState::Open);
        let messages = vec![question];
        let sessions = [dean.clone(), examiner.clone()];
        let examining = Some(examiner.id.as_str());
        assert_eq!(
            recipient(&sessions, &messages, None, None, examining),
            Recipient::Session(dean.clone()),
            "stepping out of the room writes to the dean"
        );
        assert_eq!(
            recipient(
                std::slice::from_ref(&examiner),
                &messages,
                None,
                None,
                examining
            ),
            Recipient::NewDean
        );
        let pick = Pick {
            role: Role::Examiner,
            session: None,
            after: 0,
        };
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), None, examining),
            Recipient::Session(dean),
            "not even when picked"
        );
        let to_examiner = Recipient::Session(examiner.clone());
        assert_eq!(answers(&to_examiner, examining, false), None);
        assert_eq!(
            answers(&to_examiner, None, false).as_deref(),
            Some("q"),
            "once it stops examining, its question is the box's"
        );
        assert_eq!(
            answers(&to_examiner, None, true),
            None,
            "an appeal is never sent as an answer"
        );
    }

    #[test]
    fn a_ruling_on_appeal_changes_what_a_result_counts_as() {
        let mut regraded = graded(
            "rust/r4.1",
            Graded::Review,
            false,
            "2026-11-24T17:06:30Z",
            "t2",
        );
        regraded.appeal = Some("regraded".into());
        regraded.note = Some("the examiner's note".into());
        regraded.next = Some(NextExam {
            after: "date".into(),
            kind: Some("review".into()),
            opens: Some(at("2026-12-13T09:00:00Z")),
            level: None,
        });
        let mut set_aside = graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-24T17:11:00Z",
            "t2",
        );
        set_aside.appeal = Some("set-aside".into());
        let plan = Today {
            results: vec![regraded.clone(), set_aside.clone()],
            ..today(vec![])
        };
        let seen = views(&[], &[], Some(&plan));
        let first = outcome(&seen, &regraded, now());
        assert!(first.passed, "regraded counts as passed");
        assert!(!first.set_aside);
        assert_eq!(first.reason, None);
        assert!(
            first
                .standing
                .ends_with("The next review opens Sun 13 Dec."),
            "{}",
            first.standing
        );
        let second = outcome(&seen, &set_aside, now());
        assert!(!second.passed);
        assert!(second.set_aside, "set aside counts for nothing");

        let day = day(&plan, &seen, now());
        assert_eq!(day.steps[0].detail, "one set aside", "{:?}", day.steps);
        let one = Today {
            results: vec![regraded],
            ..today(vec![])
        };
        let day = super::day(&one, &views(&[], &[], Some(&one)), now());
        assert_eq!(day.steps[0].detail, "passed");
    }

    #[test]
    fn the_thread_lands_at_its_end_unless_a_done_exam_opens_its_results() {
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
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let mut all = vec![message("d1", &dean, Kind::Say, "2026-11-24T08:05:00Z")];
        all.extend(messages);
        let rows = rows_of(
            views(&all, &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::from([chapter_key("t5", dean.run, false)]),
            0,
        );
        let planning = rows
            .iter()
            .position(|r| head_key(r) == Some(&chapter_key("t5", dean.run, false)))
            .unwrap();
        let planning_key = chapter_key("t5", dean.run, false);
        assert_eq!(
            landing(&rows, Some(&planning_key)),
            Landing::Row(planning),
            "a chapter with no card opens at its head"
        );
        let exam_key = chapter_key("t2", examiner.run, false);
        let Landing::Row(card) = landing(&rows, Some(&exam_key)) else {
            panic!("a done exam opens at its results");
        };
        assert!(matches!(rows[card], Row::Results(_)));
        assert_eq!(
            landing(&rows, None),
            Landing::End,
            "a conversation, Earlier conversations, a start, a send and Back land at the end"
        );
        assert_eq!(landing(&rows, Some("t9@0")), Landing::End);
        assert!(shows_past(&rows), "the folded dean and examiner chapters");
    }

    #[test]
    fn opening_a_conversation_points_the_box_at_its_session() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let tutor = session("t1", Role::Tutor, "2026-11-24T09:00:00Z");
        let sessions = [dean.clone(), tutor.clone()];
        let id = |key: &str| conversation_session(&sessions, key).map(|s| s.id.clone());
        assert_eq!(id(&chapter_key("t5", dean.run, false)), Some("t5".into()));
        assert_eq!(id(&chapter_key("t1", tutor.run, false)), Some("t1".into()));
        assert_eq!(
            id(&chapter_key("t1", dean.run, false)),
            None,
            "an earlier run of the same session is closed"
        );
    }

    #[test]
    fn an_appeal_never_takes_up_a_draft_to_someone_else() {
        let draft = "I think the grade on Moves and copies is wrong because";
        assert_eq!(
            appeal_text("", false, draft, false),
            Some(draft.to_string())
        );
        assert_eq!(
            appeal_text("Yes, the second arm.", false, draft, false),
            None,
            "a reply to the tutor stays the tutor's, untouched"
        );
        assert_eq!(
            appeal_text("", true, draft, false),
            None,
            "a file waiting for the tutor is not sent with the appeal"
        );
        assert_eq!(
            appeal_text(
                "I think the grade on Moves is wrong because I",
                false,
                draft,
                true
            ),
            Some(format!(
                "I think the grade on Moves is wrong because I\n\n{draft}"
            )),
            "a second appeal joins the first"
        );
        assert!(still_appealing(&format!("{draft} I said Copy."), draft));
        assert!(
            !still_appealing("Actually, the second arm returns Err.", draft),
            "the appeal's words were replaced: the box answers again"
        );
    }

    #[test]
    fn a_send_that_leaves_text_keeps_its_pin() {
        let pin = Some(Pin::Run {
            id: "t1".into(),
            run: at("2026-11-24T09:00:00Z"),
            role: Role::Tutor,
        });
        assert_eq!(pin_after_send("", false, pin.clone()), None);
        assert_eq!(
            pin_after_send("Also about lifetimes", false, pin.clone()),
            pin,
            "what was typed during the send stays with the session it was typed for"
        );
        assert_eq!(
            pin_after_send("", true, pin.clone()),
            pin,
            "so does a file attached during the send"
        );
    }

    #[test]
    fn a_closed_session_the_box_held_to_gets_no_empty_planning_divider() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let messages = vec![message("m1", &lesson, Kind::Say, "2026-11-24T10:05:00Z")];
        let rows = shown(
            views(&messages, &[], None),
            &Recipient::Closed(Role::Tutor),
            &HashSet::new(),
            0,
        );
        assert!(
            !rows.iter().any(|row| row.starts_with("== Planning")),
            "{rows:?}"
        );
        assert_eq!(rows.last().map(String::as_str), Some("ended"));
    }

    #[test]
    fn the_line_above_the_box_says_one_state_at_a_time() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let open = Recipient::Session(tutor.clone());
        let words = |r: &Recipient, question, fresh| to_line(r, question, fresh, None).1;
        assert_eq!(words(&open, false, false), None);
        assert_eq!(
            words(&open, true, false),
            Some("answering the question above")
        );
        assert_eq!(
            words(&open, true, true),
            Some("open now, answering its question, not the conversation above")
        );
        assert_eq!(
            words(&open, false, true),
            Some("open now; a new message, not a reply to the conversation above")
        );
        assert_eq!(
            words(&Recipient::NewDean, false, true),
            Some("the dean starts when you send"),
            "nothing is open, so nothing reads as open now"
        );
        assert_eq!(
            words(&Recipient::Closed(Role::Tutor), true, true),
            Some("closed. Your message stays here: clear the box, or ask the dean."),
            "a closed session is never open now"
        );
        assert_eq!(
            to_line(&open, false, false, Some("Rust")).0,
            "the tutor (Rust)"
        );
        assert_eq!(to_line(&open, false, false, None).0, "the tutor");

        let other = Session {
            topic: Some("go".into()),
            ..crate::model::tests::tutor("t2", "2026-11-24T09:10:00Z")
        };
        let rust = Session {
            topic: Some("rust".into()),
            ..tutor.clone()
        };
        let mut plan = today(vec![]);
        plan.topic_titles.insert("rust".into(), "Rust".into());
        let to_rust = Recipient::Session(rust.clone());
        assert_eq!(
            twin_subject(&to_rust, &[rust.clone(), other], Some(&plan)),
            Some("Rust".into())
        );
        assert_eq!(twin_subject(&to_rust, &[rust], Some(&plan)), None);
    }

    #[test]
    fn with_two_tutors_open_the_box_writes_to_the_one_chosen() {
        let go = Session {
            topic: Some("go".into()),
            ..tutor("t1", "2026-11-24T09:00:00Z")
        };
        let rust = Session {
            topic: Some("rust".into()),
            question: Some("m2".into()),
            ..tutor("t2", "2026-11-24T09:30:00Z")
        };
        let messages = vec![
            message("m1", &go, Kind::Say, "2026-11-24T09:05:00Z"),
            message("m2", &rust, Kind::Ask, "2026-11-24T09:35:00Z"),
        ];
        let sessions = [go.clone(), rust.clone()];
        let pick = Pick {
            role: Role::Tutor,
            session: conversation_session(&sessions, &chapter_key("t2", rust.run, false))
                .map(|s| s.id.clone()),
            after: messages.len(),
        };
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), None, None),
            Recipient::Session(rust.clone()),
            "the Rust tutor, though the Go tutor comes first"
        );
        let mut later = messages.clone();
        later.push(message("m3", &rust, Kind::Say, "2026-11-24T09:40:00Z"));
        assert!(
            !lapsed(&pick, &later),
            "the chosen tutor speaking keeps the choice"
        );
        later.push(message("m4", &go, Kind::Say, "2026-11-24T09:41:00Z"));
        assert!(lapsed(&pick, &later), "the other tutor speaking ends it");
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

    fn head_of<'a>(rows: &'a [Row], key: &str) -> &'a Head {
        rows.iter()
            .find_map(|r| match r {
                Row::Chapter(h) if h.key == key => Some(h),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no head {key} in {:?}", labels(rows)))
    }

    #[test]
    fn a_closed_chapter_says_when_it_ran_and_ends_on_its_end_line() {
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
        let mut runs = [past("t2", Role::Examiner, "2026-11-24T17:00:00Z", vec![])];
        runs[0].results = None;
        runs[0].closed = Some(at("2026-11-24T17:30:00Z"));
        let seen = Views {
            past: &runs,
            ..views(&messages, &[], Some(&plan))
        };
        let rows = rows_of(seen, &Recipient::NewDean, &HashSet::new(), 0);
        let shown = labels(&rows);
        assert_eq!(
            shown[shown.len() - 3..],
            ["results", "ended", "== Planning"],
            "a closed chapter's last row is its end line, after its results"
        );
        let head = head_of(&rows, &chapter_key("t2", examiner.run, false));
        assert_eq!(head.who(), "the examiner · 17:00 to 17:30 · ended");
    }

    #[test]
    fn chapters_of_one_role_on_one_day_are_told_apart_and_the_open_one_says_now() {
        let morning = session("t5", Role::Dean, "2026-11-24T09:50:00Z");
        let noon = session("t6", Role::Dean, "2026-11-24T12:00:00Z");
        let now_dean = session("t7", Role::Dean, "2026-11-24T16:00:00Z");
        let messages = vec![
            message("a1", &morning, Kind::Say, "2026-11-24T09:55:00Z"),
            message("a2", &morning, Kind::Say, "2026-11-24T14:30:00Z"),
            message("b1", &noon, Kind::Say, "2026-11-24T12:05:00Z"),
            message("c1", &now_dean, Kind::Say, "2026-11-24T16:05:00Z"),
        ];
        let sessions = [now_dean.clone()];
        let rows = rows_of(
            views(&messages, &sessions, None),
            &Recipient::Session(now_dean.clone()),
            &HashSet::new(),
            0,
        );
        let who = |id: &str, s: &Session| head_of(&rows, &chapter_key(id, s.run, false)).who();
        assert_eq!(who("t5", &morning), "the dean · 09:50 to 14:30 · ended");
        assert_eq!(who("t6", &noon), "the dean · 12:00 to 12:05 · ended");
        assert_eq!(who("t7", &now_dean), "the dean · 16:00 · now");
        assert_eq!(
            head_of(&rows, &chapter_key("t5", morning.run, false)).count,
            2
        );
    }

    #[test]
    fn the_box_says_a_new_message_while_an_older_chapter_is_in_view() {
        let old = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let dean = session("t7", Role::Dean, "2026-11-24T16:00:00Z");
        let messages = vec![
            message("a1", &old, Kind::Say, "2026-11-24T09:05:00Z"),
            message("c1", &dean, Kind::Say, "2026-11-24T16:05:00Z"),
        ];
        let sessions = [dean.clone()];
        let opened = HashSet::from([chapter_key("t5", old.run, false)]);
        let rows = rows_of(
            views(&messages, &sessions, None),
            &Recipient::Session(dean),
            &opened,
            0,
        );
        assert_eq!(
            labels(&rows),
            ["v Planning", "a1", "ended", "== Planning", "c1"]
        );
        assert!(new_message(&rows, 1, true), "reading the old dean's words");
        assert!(!new_message(&rows, 4, true), "the box's chapter is in view");
        assert!(
            !new_message(&rows, 1, false),
            "at the bottom, the box's chapter shows"
        );
    }

    #[test]
    fn a_session_that_continues_another_says_so_and_stays_next_to_it() {
        let first = session("t5", Role::Dean, "2026-11-24T09:50:00Z");
        let lesson = tutor("t1", "2026-11-24T11:00:00Z");
        let mut later = session("t8", Role::Dean, "2026-11-24T16:00:00Z");
        later.follows = Some(Follows {
            id: "t5".into(),
            run: first.run,
        });
        let messages = vec![
            message("a1", &first, Kind::Say, "2026-11-24T09:55:00Z"),
            message("l1", &lesson, Kind::Say, "2026-11-24T11:05:00Z"),
            message("c1", &later, Kind::Say, "2026-11-24T16:05:00Z"),
        ];
        let sessions = [later.clone()];
        let rows = rows_of(
            views(&messages, &sessions, None),
            &Recipient::Session(later.clone()),
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&rows),
            [&format!("> {LESSON}"), "> Planning", "== Planning", "c1"],
            "the conversation it continues sits right above it"
        );
        let head = head_of(&rows, &chapter_key("t8", later.run, false));
        assert_eq!(
            head.continues().as_deref(),
            Some("continues the conversation from 09:50")
        );
        let none = head_of(&rows, &chapter_key("t5", first.run, false));
        assert_eq!(none.continues(), None);
    }

    #[test]
    fn messages_without_a_run_split_by_role_and_day() {
        let tutor = tutor("t1", "2026-11-22T10:00:00Z");
        let dean = session("t1", Role::Dean, "2026-11-23T10:00:00Z");
        let mut messages = vec![
            message("m1", &tutor, Kind::Say, "2026-11-22T10:05:00Z"),
            message("m2", &tutor, Kind::Say, "2026-11-23T09:05:00Z"),
            message("m3", &dean, Kind::Say, "2026-11-23T10:05:00Z"),
        ];
        for m in &mut messages {
            m.run = None;
        }
        let rows = shown(
            views(&messages, &[], None),
            &Recipient::NewDean,
            &HashSet::new(),
            2,
        );
        assert_eq!(
            rows,
            [
                "date 2026-11-22",
                &format!("> {LESSON}"),
                "date 2026-11-23",
                &format!("> {LESSON}"),
                "> Planning",
                "date 2026-11-24",
                "== Planning"
            ]
        );
    }

    #[test]
    fn a_chapter_begun_before_midnight_gives_its_day() {
        let lesson = tutor("t1", "2026-11-23T23:50:00Z");
        let messages = vec![message("m1", &lesson, Kind::Say, "2026-11-24T00:05:00Z")];
        let sessions = [lesson.clone()];
        let rows = rows_of(
            views(&messages, &sessions, None),
            &Recipient::Session(lesson.clone()),
            &HashSet::new(),
            0,
        );
        let head = head_of(&rows, &chapter_key("t1", lesson.run, false));
        assert!(
            head.who().contains("Mon 23 Nov"),
            "begun the evening before, in any zone: {}",
            head.who()
        );
    }

    #[test]
    fn a_clock_set_back_never_hides_a_chapter() {
        let dean = session("t5", Role::Dean, "2026-11-25T09:00:00Z");
        let messages = vec![message("m1", &dean, Kind::Say, "2026-11-25T09:05:00Z")];
        let rows = shown(
            views(&messages, &[], None),
            &Recipient::NewDean,
            &HashSet::new(),
            0,
        );
        assert_eq!(rows, ["v Planning", "m1", "ended", "== Planning"]);
    }

    #[test]
    fn a_start_that_finds_its_session_open_goes_to_it() {
        let open: Started = serde_json::from_str(
            r#"{"id": "t5", "name": "opsi-dean", "role": "dean", "title": "Dean",
                "started": false, "shown": false, "closed": [], "reason": null}"#,
        )
        .unwrap();
        assert_eq!(start_outcome(&open), Ok(Some(Role::Dean)));
        let refused = Started {
            id: None,
            role: None,
            started: false,
            shown: false,
            reason: Some("the day's limit of new lessons is reached".into()),
        };
        assert_eq!(
            start_outcome(&refused),
            Err("the day's limit of new lessons is reached".to_string())
        );
        let silent = Started {
            reason: None,
            ..refused
        };
        assert_eq!(
            start_outcome(&silent),
            Err("opsi did not say why".to_string())
        );
    }

    #[test]
    fn a_send_without_an_answer_reads_its_outcome_from_the_log() {
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let mut earlier = message("m1", &tutor, Kind::Tell, "2026-11-24T17:00:00Z");
        earlier.text = "yes".into();
        let mut refused = message("m3", &tutor, Kind::Tell, "2026-11-24T17:20:00Z");
        refused.text = "yes".into();
        refused.delivered = Some(false);
        refused.reason = Some("the tutor is still working".into());
        let log = vec![
            earlier,
            message("m2", &tutor, Kind::Say, "2026-11-24T17:05:00Z"),
            refused,
        ];
        let sent = Sent {
            after: Some("m2"),
            since: at("2026-11-24T17:19:59Z"),
            session: "t1",
            run: Some(tutor.run),
            question: None,
            kind: Kind::Tell,
            text: "yes\n",
        };
        let outcome = logged(&log, &sent).unwrap();
        assert!(!outcome.delivered);
        assert_eq!(
            outcome.reason.as_deref(),
            Some("the tutor is still working")
        );
        assert_eq!(
            logged(&log[..2], &sent),
            None,
            "the same words sent before do not count"
        );
        let reply = Sent {
            kind: Kind::Reply,
            ..sent.clone()
        };
        assert_eq!(logged(&log, &reply), None, "an answer is not a tell");
        let other = Sent {
            session: "t9",
            ..sent.clone()
        };
        assert_eq!(logged(&log, &other), None);
        let gone = Sent {
            after: Some("gone"),
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &gone),
            None,
            "a log that no longer holds the mark says nothing"
        );
        let unread = Sent {
            after: None,
            ..sent.clone()
        };
        assert!(
            logged(&log, &unread).is_some(),
            "with nothing read before, the whole log, from when it was sent"
        );
        let older = Sent {
            after: None,
            since: at("2026-11-24T17:30:00Z"),
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &older),
            None,
            "the same words logged before the send began are another message"
        );
        let other_run = Sent {
            run: Some(at("2026-11-24T18:00:00Z")),
            ..sent.clone()
        };
        assert_eq!(logged(&log, &other_run), None, "a later run of the session");

        let mut answer = message("m4", &tutor, Kind::Reply, "2026-11-24T17:21:00Z");
        answer.text = "B".into();
        answer.answers = Some("q7".into());
        let log = vec![answer];
        let to = |question| Sent {
            after: None,
            since: at("2026-11-24T17:20:00Z"),
            session: "t1",
            run: Some(tutor.run),
            question,
            kind: Kind::Reply,
            text: "B",
        };
        assert!(logged(&log, &to(Some("q7"))).is_some());
        assert_eq!(
            logged(&log, &to(Some("q8"))),
            None,
            "the same answer to another question"
        );
    }

    #[test]
    fn what_was_typed_during_a_send_stays_in_the_box() {
        assert_eq!(after_send("my answer", "my answer").as_deref(), Some(""));
        assert_eq!(
            after_send("  my answer\n", "my answer").as_deref(),
            Some("")
        );
        assert_eq!(
            after_send("my answer\nand more", "my answer").as_deref(),
            Some("and more"),
            "words added after it stay"
        );
        assert_eq!(
            after_send("my changed answer", "my answer"),
            None,
            "an edited text stays whole"
        );
        assert_eq!(after_send("my answers", "my answer"), None);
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
        reply.answers = Some("m3".into());
        messages.push(reply);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner];
        let shown = room(views(&messages, &sessions, Some(&plan))).unwrap();
        assert_eq!(shown.answer.unwrap().text, "my answer");
        assert!(shown.confirmed);

        let mut unsure = messages.clone();
        unsure[6].delivered = None;
        let shown = room(views(&unsure, &sessions, Some(&plan))).unwrap();
        assert!(
            !shown.confirmed,
            "a send opsi could not confirm is not 'sent'"
        );

        let mut other = messages.clone();
        other[6].answers = Some("m1".into());
        let shown = room(views(&other, &sessions, Some(&plan))).unwrap();
        assert_eq!(
            shown.answer, None,
            "a reply to an earlier question is not this answer"
        );
    }

    #[test]
    fn the_room_closes_once_the_examiner_has_graded_what_is_left_today() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let sessions = [examiner.clone()];
        let mut teach = today(vec![step(
            StepKind::Teach,
            StepStatus::Today,
            &["rust/r4.1"],
            Some(&["examiner"]),
        )]);
        teach.results = vec![graded(
            "rust/r4.1",
            Graded::Teach,
            false,
            "2026-11-24T17:08:00Z",
            "t2",
        )];
        assert_eq!(
            room(views(&messages, &sessions, Some(&teach))),
            None,
            "a failed teach-back stays on the plan, but this run graded it"
        );

        let mut beyond = today(vec![
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(
                StepKind::Reviews,
                StepStatus::Beyond,
                &["go/g1.1"],
                Some(&["examiner"]),
            ),
        ]);
        beyond.results = vec![graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-24T17:08:00Z",
            "t2",
        )];
        assert_eq!(
            room(views(&messages, &sessions, Some(&beyond))),
            None,
            "what lies beyond today's time is not this run's"
        );
        beyond.results.clear();
        beyond.agenda.remove(0);
        assert!(
            room(views(&messages, &sessions, Some(&beyond))).is_some(),
            "a run started on what lies beyond examines it"
        );

        let rust_only = Session {
            topic: Some("rust".into()),
            ..examiner
        };
        let go = today(vec![step(
            StepKind::Reviews,
            StepStatus::Today,
            &["go/g1.1"],
            Some(&["examiner"]),
        )]);
        let sessions = [rust_only];
        assert_eq!(
            room(views(&messages, &sessions, Some(&go))),
            None,
            "an examiner of one subject does not examine another"
        );
    }

    #[test]
    fn the_room_follows_opsis_mark_of_the_exam_over_the_plan() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let open = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let done = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);

        examiner.examining = Some(false);
        let sessions = [examiner.clone()];
        assert_eq!(
            room(views(&messages, &sessions, Some(&open))),
            None,
            "the examiner posted its results, though the plan still holds the exam"
        );

        examiner.examining = Some(true);
        let sessions = [examiner.clone()];
        assert!(
            room(views(&messages, &sessions, Some(&done))).is_some(),
            "no results posted yet, though the plan counts the exam done"
        );
        assert!(
            room(views(&messages, &sessions, None)).is_some(),
            "the mark needs no plan"
        );

        examiner.examining = None;
        let sessions = [examiner];
        assert!(room(views(&messages, &sessions, Some(&open))).is_some());
        assert_eq!(
            room(views(&messages, &sessions, Some(&done))),
            None,
            "an opsi that does not mark the exam leaves it to the plan"
        );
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
        let parts = parts(&map[0], &map, now());
        assert_eq!(parts[0].title, "Errors");
        let lessons = &parts[0].lessons;
        assert_eq!(lessons[0].standing, "can do alone · fading");
        assert!(lessons[0].fading);
        assert_eq!(
            (lessons[0].waits.as_str(), lessons[0].now),
            ("review due", true)
        );
        assert_eq!(lessons[1].waits, "exam opens Thu 26 Nov");
        assert_eq!(lessons[2].waits, "at your target · review opens Tue 1 Dec");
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
        let detail = detail(&map[0], &map, "rust/r9.1", &log, now()).unwrap();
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
                    "Practice passed, with help",
                    "graded by the tutor. Counts toward 'can follow along', not 'can do with help'"
                ),
                ("Sun 1 Nov", "Placement check", "graded by the dean"),
            ]
        );
        assert!(
            detail.evidence[2].counted,
            "a pass with help still counts toward level 2"
        );
        assert_eq!(detail.evidence[3].level, "can follow along");
        assert!(super::detail(&map[0], &map, "rust/r1.1", &log, now()).is_none());
    }

    #[test]
    fn evidence_says_what_help_rulings_and_the_learner_did() {
        let mut lab = entry(
            "rust/r9.1",
            Evidence::Lab,
            Some("good"),
            "2026-11-04T10:00:00Z",
            "tutor, machine-checked",
        );
        lab.assisted = true;
        let mut failed = entry(
            "rust/r9.1",
            Evidence::Practice,
            Some("again"),
            "2026-11-03T10:00:00Z",
            "tutor",
        );
        failed.assisted = true;
        let mut regraded = entry(
            "rust/r9.1",
            Evidence::Gate,
            Some("again"),
            "2026-11-06T10:00:00Z",
            "examiner",
        );
        regraded.appeal = Some("regraded".into());
        let mut aside = entry(
            "rust/r9.1",
            Evidence::Review,
            Some("again"),
            "2026-11-07T10:00:00Z",
            "examiner",
        );
        aside.appeal = Some("set-aside".into());
        let mut open = entry(
            "rust/r9.1",
            Evidence::Gate,
            Some("again"),
            "2026-11-08T10:00:00Z",
            "examiner",
        );
        open.appeal = Some("open".into());
        let by_hand = entry(
            "rust/r9.1",
            Evidence::Practice,
            Some("good"),
            "2026-11-09T10:00:00Z",
            "learner",
        );
        let lesson = entry(
            "rust/r9.1",
            Evidence::Lesson,
            None,
            "2026-11-10T10:00:00Z",
            "learner",
        );
        let said = |e: &LogEntry| {
            let l = line(e, now()).unwrap();
            (l.what, l.how, l.counted)
        };
        assert_eq!(
            said(&lab),
            (
                "Lab passed, with help".into(),
                "the checker's tests passed. Counts toward 'can follow along', not 'can do with help'".into(),
                true
            )
        );
        assert_eq!(
            said(&failed),
            (
                "Practice did not pass, with help".into(),
                "graded by the tutor".into(),
                true
            )
        );
        assert_eq!(
            said(&regraded),
            (
                "Exam passed".into(),
                "graded by the examiner, regraded on appeal".into(),
                true
            )
        );
        assert_eq!(
            said(&aside),
            (
                "Review set aside".into(),
                "graded by the examiner, set aside on appeal".into(),
                false
            )
        );
        assert_eq!(
            said(&open),
            (
                "Exam did not pass".into(),
                "graded by the examiner, under appeal".into(),
                true
            )
        );
        assert_eq!(
            said(&by_hand),
            (
                "Practice passed".into(),
                "recorded by you, without help".into(),
                true
            )
        );
        assert_eq!(
            said(&lesson),
            ("Lesson".into(), "recorded by you".into(), true)
        );
    }

    #[test]
    fn a_locked_lesson_names_what_it_waits_for_and_one_at_target_says_so() {
        let mut first = map_node("r9.1", "Recoverable errors with Result", 2);
        first.due = None;
        let mut second = map_node("r9.2", "Result and the ? operator", 0);
        second.unlocked = false;
        second.requires = vec!["rust/r9.1".into()];
        second.waits_for = vec!["rust/r9.1".into()];
        let mut done = map_node("r9.3", "Custom error types", 4);
        done.due = NaiveDate::from_ymd_opt(2026, 12, 1);
        done.provisional = true;
        let map = rust_map(vec![first, second, done]);
        let lessons = &parts(&map[0], &map, now())[0].lessons;
        assert_eq!(lessons[1].waits, "waits for Recoverable errors with Result");
        assert_eq!(
            lessons[2].waits, "at your target · review opens Tue 1 Dec",
            "a lesson at the target has a review card, and a provisional level counts"
        );
        let detail = detail(&map[0], &map, "rust/r9.2", &[], now()).unwrap();
        assert_eq!(
            detail.requires.as_deref(),
            Some("Builds on Recoverable errors with Result.")
        );
        assert_eq!(detail.target, None);
        let at_target = super::detail(&map[0], &map, "rust/r9.3", &[], now()).unwrap();
        assert_eq!(
            at_target.target.as_deref(),
            Some("At your target. Reviews keep it there.")
        );
    }

    #[test]
    fn at_level_three_the_review_shows_when_it_opens_before_the_exam() {
        let mut node = map_node("r9.2", "Result and the ? operator", 3);
        node.gate_opens = Some(at("2026-11-30T10:00:00Z"));
        node.due = NaiveDate::from_ymd_opt(2026, 11, 26);
        let map = rust_map(vec![node]);
        assert_eq!(
            parts(&map[0], &map, now())[0].lessons[0].waits,
            "review opens Thu 26 Nov"
        );
        let mut untargeted = map.clone();
        untargeted[0].target_level = None;
        let plan = today(vec![]);
        let seen = Views {
            map: &untargeted,
            ..views(&[], &[], Some(&plan))
        };
        let rust = &day(&plan, &seen, now()).subjects[1];
        assert_eq!(rust.progress, "1 lesson", "no target is made up");
        assert_eq!(rust.reached, None);
    }

    #[test]
    fn a_subject_counts_its_lessons_at_the_target() {
        let map = rust_map(vec![
            map_node("r9.1", "Recoverable errors with Result", 4),
            map_node("r9.2", "Result and the ? operator", 2),
        ]);
        let plan = today(vec![]);
        let seen = Views {
            map: &map,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        let rust = &day.subjects[1];
        assert_eq!(rust.progress, "1 of 2 lessons at your target");
        assert_eq!((rust.reached, rust.lessons), (Some(1), 2));
        let go = &day.subjects[0];
        assert_eq!((go.reached, go.lessons), (None, 0));
        assert_eq!(go.progress, "");
        assert_eq!(go.next, "no lessons yet", "not 'nothing open'");
    }

    fn lab(task: Option<&str>, example: Option<&str>, last: Option<LastCheck>) -> Lab {
        Lab {
            node: "go/g3.1".into(),
            title: "Errors as values".into(),
            folder: "/v/go/labs/g3.1".into(),
            exists: true,
            check: "code".into(),
            check_cmd: Some("go test ./...".into()),
            task: task.map(String::from),
            example: example.map(String::from),
            last_check: last,
            opsi_has_lab: None,
            opsi_can_check: None,
            opsi_waiting: None,
        }
    }

    #[test]
    fn the_drawer_folds_the_day_column_and_covers_the_thread_when_narrow() {
        let wide = layout(false, false);
        assert_eq!((wide.day_column, wide.drawer), (true, Placement::Closed));
        let open = layout(false, true);
        assert_eq!((open.day_column, open.drawer), (false, Placement::Beside));
        let narrow = layout(true, true);
        assert_eq!(
            (narrow.day_column, narrow.drawer),
            (false, Placement::Sheet)
        );
        assert!(!layout(true, false).day_column);
    }

    #[test]
    fn a_lab_card_takes_its_title_from_the_task_and_words_its_last_check() {
        let check = LastCheck {
            at: at("2026-11-24T19:22:00Z"),
            passed: false,
            exit: 1,
            output: "--- FAIL: TestMissingFile\n\n".into(),
            recorded: true,
            assisted: false,
            unrecorded: None,
        };
        let card = lab_card(
            &lab(
                Some("\n# Load the config\n\nMake `loadConfig` name the file.\n"),
                Some("# The caller's side\n\n```go\nif err != nil {}\n```\n"),
                Some(check.clone()),
            ),
            now(),
        );
        assert_eq!(card.title, "Load the config");
        assert_eq!(
            card.task.as_deref(),
            Some("Make `loadConfig` name the file.")
        );
        assert_eq!(card.missing, None);
        assert!(card.folder && card.can_check);
        let last = card.last.unwrap();
        assert_eq!(
            (last.verdict, last.how, last.output.as_str()),
            ("Not passed yet", "Recorded", "--- FAIL: TestMissingFile")
        );
        assert_eq!(last.when, "checked 19:22");
        let (title, body) = card.example.unwrap();
        assert_eq!(title.as_deref(), Some("The caller's side"));
        assert!(body.starts_with("```go"));

        let helped = LastCheck {
            passed: true,
            assisted: true,
            ..check.clone()
        };
        let last = lab_card(&lab(None, None, Some(helped)), now())
            .last
            .unwrap();
        assert_eq!(
            (last.verdict, last.how),
            ("Passed", "Recorded as assisted work")
        );
        let unrecorded = LastCheck {
            recorded: false,
            ..check
        };
        let last = lab_card(&lab(None, None, Some(unrecorded)), now())
            .last
            .unwrap();
        assert_eq!(last.how, "Not recorded");
    }

    #[test]
    fn opsis_words_on_a_check_go_once_a_newer_check_shows() {
        let stopped = at("2026-11-24T19:00:00Z");
        let mut said = Said::new(vec!["The check was stopped".into()]);
        assert!(said.read(Some(stopped)), "the first read names the check");
        assert!(
            said.read(Some(stopped)),
            "and the words stay while it shows"
        );
        assert!(
            !said.read(Some(at("2026-11-24T19:05:00Z"))),
            "the tutor checked since"
        );

        let mut refused = Said::new(vec!["The record was refused".into()]);
        assert!(refused.read(None), "no check kept yet");
        assert!(!refused.read(Some(stopped)));
    }

    #[test]
    fn a_check_not_recorded_says_why_in_opsis_terms() {
        let check = LastCheck {
            at: at("2026-11-24T19:22:00Z"),
            passed: true,
            exit: 0,
            output: String::new(),
            recorded: false,
            assisted: false,
            unrecorded: Some(Unrecorded::Tutor),
        };
        assert_eq!(
            recorded_words(&check),
            "Not recorded: your tutor records your practice and labs, since only it knows \
             whether it helped. Tell it what you did."
        );
        let why = |unrecorded| {
            recorded_words(&LastCheck {
                unrecorded,
                ..check.clone()
            })
        };
        assert_eq!(
            why(Some(Unrecorded::Refused)),
            "Not recorded: the record was refused."
        );
        assert_eq!(
            why(Some(Unrecorded::Failed)),
            "Not recorded: the record could not be written."
        );
        assert_eq!(
            why(Some(Unrecorded::NoRecord)),
            "Not recorded: run with --no-record."
        );
        assert_eq!(why(Some(Unrecorded::Other)), "Not recorded");
        assert_eq!(
            why(None),
            "Not recorded",
            "a check kept before opsi said why"
        );
        let recorded = LastCheck {
            recorded: true,
            unrecorded: None,
            ..check
        };
        assert_eq!(recorded_words(&recorded), "Recorded");
    }

    #[test]
    fn a_lab_says_what_it_still_waits_for() {
        let card = lab_card(&lab(Some("Write `loadConfig`."), None, None), now());
        assert_eq!(
            card.title, "Errors as values",
            "no heading: the lesson's title"
        );
        assert_eq!(card.task.as_deref(), Some("Write `loadConfig`."));
        assert_eq!(card.last, None);
        assert_eq!(card.example, None);

        let untasked = lab_card(&lab(Some("# Only a title\n"), None, None), now());
        assert_eq!(untasked.task, None);
        assert!(untasked.missing.unwrap().starts_with("No task yet"));

        let unbuilt = Lab {
            exists: false,
            ..lab(None, None, None)
        };
        let card = lab_card(&unbuilt, now());
        assert!(!card.folder && !card.can_check);
        assert!(card.missing.unwrap().starts_with("No lab yet"));

        let unchecked = Lab {
            check_cmd: None,
            ..lab(Some("Do it."), None, None)
        };
        let card = lab_card(&unchecked, now());
        assert!(!card.can_check && card.folder);
        assert!(card.missing.unwrap().contains("no check yet"));
    }

    #[test]
    fn a_heading_splits_off_only_when_it_opens_the_text() {
        assert_eq!(
            split_title("# Title\nbody"),
            (Some("Title".into()), "body".into())
        );
        assert_eq!(split_title("## Part\nbody"), (None, "## Part\nbody".into()));
        assert_eq!(split_title("text\n# Late"), (None, "text\n# Late".into()));
        assert_eq!(split_title("# \nbody"), (None, "# \nbody".into()));
        assert_eq!(
            split_title("# Alone"),
            (Some("Alone".into()), String::new())
        );
    }

    #[test]
    fn only_a_web_address_is_a_link_to_follow() {
        for url in [
            "https://doc.rust-lang.org/book/",
            "http://example.org",
            "HTTPS://go.dev/blog",
        ] {
            assert!(web_link(url), "{url}");
        }
        for url in [
            "file:///home/me/evil.desktop",
            "ssh://attacker",
            "javascript:alert(1)",
            "mailto:me@example.org",
            "/etc/passwd",
            "https://",
            "https:/example.org",
            "https://exa mple.org",
            "https://example.org/\nfile:///x",
            "https://example.org/\u{0}",
            "",
            "-x",
        ] {
            assert!(!web_link(url), "{url:?}");
        }
    }

    #[test]
    fn a_reading_names_its_site() {
        assert_eq!(site("https://go.dev/blog/go1.13-errors"), Some("go.dev"));
        assert_eq!(site("https://www.example.org?x=1"), Some("example.org"));
        assert_eq!(site("doc.rust-lang.org/book"), Some("doc.rust-lang.org"));
        assert_eq!(site("https://"), None);
    }
}
