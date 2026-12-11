//! The thread's chapters: what each session's run said, grouped by run, the rows they
//! become, and the head that names each one.

use chrono::{Local, NaiveDate};

use crate::views::{Kind, Message, Role, Time, find_node};

use super::Views;
use super::alerts::Blocked;
use super::day::Next;
use super::results::Results;

/// Fallback shown when an operation fails without giving a reason.
pub const NO_REASON: &str = "no reason given";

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
    /// What the learner sent, on its way: its words and the names of its files.
    OnTheWay {
        text: String,
        files: Vec<String>,
    },
    /// A session waits on a prompt in its own terminal, after its chapter: the notice in
    /// full, with its button, for the session the box writes to, else one line.
    Blocked {
        blocked: Blocked,
        full: bool,
    },
    /// A finished chapter ends on this line.
    Ended(String),
    /// The step to take next, under the end line of the chapter that has just ended.
    Next(Next),
    /// What an examiner's run graded, after its last message.
    Results(Results),
    /// An exam is open and the learner is outside its room.
    Exam {
        /// Names the open exam in the top bar when no open chapter is in view.
        head: Head,
        /// Which question waits, or where the exam stands.
        status: String,
        /// The examiner is blocked on a prompt in its own terminal.
        blocked: bool,
    },
}

/// What the thread does with keyboard focus for a row whose primary button can take keys
/// (the "Exam in progress" card or a full blocked-session notice).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowFocus {
    Focus,
    RestoreBox,
    Keep,
}

/// Inputs for deciding whether a thread row's primary button takes or restores focus.
#[derive(Debug, Clone, Copy, Default)]
pub struct RowFocusState {
    pub present: bool,
    pub first: bool,
    pub covered: bool,
    pub typing: bool,
    pub elsewhere: bool,
    pub in_view: bool,
    pub focused: bool,
    pub lost_focus: bool,
}

impl Row {
    /// Whether a thread row's primary button ("Show its terminal" or "Go to the exam")
    /// takes the keyboard: only when nothing covers the thread, the box holds no draft
    /// or files, focus is in the box or nowhere, and the row is in view.
    pub fn takes_keys(covered: bool, typing: bool, elsewhere: bool, in_view: bool) -> bool {
        !covered && !typing && !elsewhere && in_view
    }

    /// Decides whether to auto-focus a thread row's primary button, restore focus to the
    /// reply box after the row leaves while focused, or leave focus alone.
    pub fn auto_focus(state: RowFocusState) -> RowFocus {
        if state.present {
            if state.first
                && Self::takes_keys(state.covered, state.typing, state.elsewhere, state.in_view)
                && !state.focused
            {
                RowFocus::Focus
            } else {
                RowFocus::Keep
            }
        } else if state.lost_focus && !state.covered {
            RowFocus::RestoreBox
        } else {
            RowFocus::Keep
        }
    }

    /// Whether `current` continues the same speaker's turn from `previous` within ten minutes.
    pub fn continues(previous: Option<&Row>, current: &Row) -> bool {
        match (previous, current) {
            (Some(Row::Message(before)), Row::Message(message)) => {
                before.session == message.session
                    && matches!(before.kind, Kind::Say | Kind::Ask)
                    && matches!(message.kind, Kind::Say | Kind::Ask)
                    && (message.ts - before.ts).num_minutes() < 10
            }
            _ => false,
        }
    }

    /// The id of the learner's latest message whose undelivered note is already shown by
    /// `notice` under the reply box, so the thread says it once.
    pub fn covered_by_notice(rows: &[Row], notice: Option<&crate::send::Notice>) -> Option<String> {
        let notice = notice?;
        let last = rows.iter().rev().find_map(|row| match row {
            Row::Message(m) if m.kind.by_learner() => Some(m),
            _ => None,
        })?;
        let same = match notice {
            crate::send::Notice::Refused { role, reason } => {
                last.role == *role
                    && last.delivered == Some(false)
                    && last.reason.as_deref().unwrap_or(NO_REASON) == reason.as_str()
            }
            crate::send::Notice::Unconfirmed(role) => {
                last.role == *role && last.delivered.is_none()
            }
            _ => false,
        };
        same.then(|| last.id.clone())
    }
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

    /// "A lesson today at 14:15 was struck from the record."
    pub fn struck_line(&self) -> String {
        let when = match (self.day, self.at) {
            (Some(day), Some(at)) => format!(
                "on {} at {}",
                day.format("%a %-d %b"),
                at.with_timezone(&Local).format("%H:%M")
            ),
            (Some(day), None) => format!("on {}", day.format("%a %-d %b")),
            (None, Some(at)) => format!("today at {}", at.with_timezone(&Local).format("%H:%M")),
            (None, None) => "today".to_string(),
        };
        let what = match self.role {
            Role::Tutor => "A lesson",
            Role::Examiner => "An exam",
            Role::Dean => "A conversation with the dean",
            Role::Other => "A conversation",
        };
        format!("{what} {when} was struck from the record.")
    }
}

/// One session's run: what it said and what the learner said to it.
#[derive(Debug, Clone)]
pub(super) struct Chapter<'a> {
    pub(super) session: &'a str,
    pub(super) run: Option<Time>,
    first: Time,
    pub(super) role: Role,
    pub(super) topic: Option<&'a str>,
    pub(super) node: Option<&'a str>,
    pub(super) messages: Vec<&'a Message>,
    pub(super) struck: bool,
}

impl Chapter<'_> {
    pub(super) fn last(&self) -> Time {
        self.messages.last().map_or(self.first, |m| m.ts)
    }

    pub(super) fn start(&self) -> Time {
        self.run.unwrap_or(self.first)
    }

    pub(super) fn key(&self) -> String {
        chapter_key(self.session, self.start(), self.struck)
    }

    /// The run `session` is, open or closed. A chapter of messages without a run is no
    /// run's.
    pub(super) fn is_run(&self, id: &str, run: Time) -> bool {
        self.session == id && self.run == Some(run)
    }
}

/// Names a run whatever offset its time was written in.
pub(super) fn chapter_key(session: &str, start: Time, struck: bool) -> String {
    let key = format!("{session}@{}", start.timestamp());
    if struck { struck_key(&key) } else { key }
}

/// The key of the chapter `key` names once its run is struck.
pub(super) fn struck_key(key: &str) -> String {
    format!("{key}/struck")
}

/// What was said, by run. opsi gives each message the run that held it, so a message
/// with a run belongs to that run, and one without belongs to none: it joins the runless
/// chapter of its session on its day. Struck messages are chapters of their own.
pub(super) fn chapters<'a>(views: &Views<'a>) -> Vec<Chapter<'a>> {
    let mut out: Vec<Chapter<'a>> = Vec::new();
    for message in views
        .messages
        .iter()
        .filter(|m| m.role.speaks() && m.kind != Kind::Other)
    {
        let run = message.run;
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

/// "Lesson: Result and the ? operator", "Part project: Ownership", "Exam and a quick check", "Planning".
pub(super) fn what_it_was(
    views: &Views,
    role: Role,
    topic: Option<&str>,
    node: Option<&str>,
    results: Option<&Results>,
    live: bool,
) -> String {
    match role {
        Role::Tutor => match (topic, node) {
            (Some(topic), Some(node)) => {
                let key = format!("{topic}/{node}");
                let prefix = if crate::views::find_node(views.map, &key).is_some_and(|n| n.capstone)
                {
                    "Part project"
                } else {
                    "Lesson"
                };
                format!("{prefix}: {}", lesson_title(views, &key))
            }
            (Some(topic), None) => format!("Lesson: {}", subject_title(views, topic)),
            _ => "Lesson".to_string(),
        },
        Role::Examiner => results
            .filter(|r| !r.title.is_empty())
            .map(|r| r.title.clone())
            .unwrap_or_else(|| {
                if live {
                    super::room::RoomKind::of(views.today).title().to_string()
                } else {
                    "Exam".to_string()
                }
            }),
        Role::Dean => "Planning".to_string(),
        Role::Other => "Conversation".to_string(),
    }
}

/// A lesson's title by `topic/node`, from the map, else from today's view.
pub(super) fn lesson_title(views: &Views, key: &str) -> String {
    match find_node(views.map, key) {
        Some(node) => node.title.clone(),
        None => views
            .today
            .map_or(key, |today| today.title(key))
            .to_string(),
    }
}

/// A subject's title, from the map, else from today's view.
pub(super) fn subject_title(views: &Views, topic: &str) -> String {
    match views.map.iter().find(|t| t.name == topic) {
        Some(found) => found.title.clone(),
        None => views
            .today
            .map_or(topic, |today| today.subject(topic))
            .to_string(),
    }
}

/// The key of the chapter a head row names.
pub fn head_key(row: &Row) -> Option<&str> {
    match row {
        Row::Chapter(head) | Row::Struck(head) => Some(&head.key),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Recipient;
    use crate::model::fixtures::{
        LESSON, at, exam_run, graded, labels, lesson_step, message, past, rows_of, session, shown,
        today, tutor, views,
    };
    use crate::views::{Follows, Graded, Session};
    use std::collections::HashSet;

    fn head_of<'a>(rows: &'a [Row], key: &str) -> &'a Head {
        rows.iter()
            .find_map(|r| match r {
                Row::Chapter(h) if h.key == key => Some(h),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no head {key} in {:?}", labels(rows)))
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
            shown[shown.len() - 4..],
            ["results", "ended", "next", "== Planning"],
            "a closed chapter's end line comes after its results, then the next step follows"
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
    fn a_message_without_a_run_belongs_to_no_run() {
        let lesson = tutor("t2", "2026-11-21T09:00:00Z");
        let review = tutor("t3", "2026-11-21T09:00:00Z");
        let mut ended = past("t2", Role::Tutor, "2026-11-21T09:00:00Z", vec![]);
        ended.closed = Some(at("2026-11-21T09:30:00Z"));
        let unended = past("t3", Role::Tutor, "2026-11-21T09:00:00Z", vec![]);
        let mut messages = vec![
            message("m1", &lesson, Kind::Say, "2026-11-21T09:10:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-21T09:20:00Z"),
            message("m3", &lesson, Kind::Say, "2026-11-21T09:25:00Z"),
            message("m4", &lesson, Kind::Say, "2026-11-22T09:10:00Z"),
            message("m5", &review, Kind::Say, "2026-11-22T09:30:00Z"),
        ];
        // opsi found no run that held these, though runs of their sessions began before.
        for m in &mut messages[1..] {
            m.run = None;
        }
        let runs = [ended, unended];
        let sessions = [review.clone()];
        let mut views = views(&messages, &sessions, None);
        views.past = &runs;
        let all = chapters(&views);
        let grouped: Vec<(&str, Option<Time>, Vec<&str>)> = all
            .iter()
            .map(|c| {
                (
                    c.session,
                    c.run,
                    c.messages.iter().map(|m| m.id.as_str()).collect(),
                )
            })
            .collect();
        let start = Some(at("2026-11-21T09:00:00Z"));
        assert_eq!(
            grouped,
            [
                ("t2", start, vec!["m1"]),
                ("t2", None, vec!["m2", "m3"]),
                ("t2", None, vec!["m4"]),
                ("t3", None, vec!["m5"]),
            ]
        );
        let run = at("2026-11-21T09:00:00Z");
        assert!(all[0].is_run("t2", run));
        assert!(
            all[1..].iter().all(|c| !c.is_run(c.session, run)),
            "a runless chapter is no run's, the live one's included"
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
    fn a_refusal_notice_under_the_box_covers_only_the_matching_latest_send() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let mut refused = message("m2", &lesson, Kind::Reply, "2026-11-24T10:06:00Z");
        refused.delivered = Some(false);
        refused.reason = Some("the tutor could not be reached".into());
        let rows = vec![
            Row::Message(message("m1", &lesson, Kind::Ask, "2026-11-24T10:05:00Z")),
            Row::Message(refused),
        ];
        let notice = crate::send::Notice::Refused {
            role: Role::Tutor,
            reason: "the tutor could not be reached".into(),
        };
        assert_eq!(
            Row::covered_by_notice(&rows, Some(&notice)).as_deref(),
            Some("m2")
        );
        assert_eq!(Row::covered_by_notice(&rows, None), None);
        let other = crate::send::Notice::Refused {
            role: Role::Tutor,
            reason: "another reason".into(),
        };
        assert_eq!(Row::covered_by_notice(&rows, Some(&other)), None);
        let mut unconfirmed = message("m3", &lesson, Kind::Reply, "2026-11-24T10:07:00Z");
        unconfirmed.delivered = None;
        let rows = vec![Row::Message(unconfirmed)];
        let unsure = crate::send::Notice::Unconfirmed(Role::Tutor);
        assert_eq!(
            Row::covered_by_notice(&rows, Some(&unsure)).as_deref(),
            Some("m3")
        );
        let mut no_reason = message("m4", &lesson, Kind::Reply, "2026-11-24T10:08:00Z");
        no_reason.delivered = Some(false);
        no_reason.reason = None;
        let rows = vec![Row::Message(no_reason)];
        let fallback = crate::send::Notice::Refused {
            role: Role::Tutor,
            reason: NO_REASON.into(),
        };
        assert_eq!(
            Row::covered_by_notice(&rows, Some(&fallback)).as_deref(),
            Some("m4")
        );
    }

    #[test]
    fn a_rows_primary_button_takes_keys_only_when_the_box_is_free_and_in_view() {
        assert!(Row::takes_keys(false, false, false, true));
        assert!(!Row::takes_keys(true, false, false, true));
        assert!(!Row::takes_keys(false, true, false, true));
        assert!(!Row::takes_keys(false, false, true, true));
        assert!(!Row::takes_keys(false, false, false, false));

        let ready = RowFocusState {
            present: true,
            first: true,
            in_view: true,
            ..RowFocusState::default()
        };
        assert_eq!(Row::auto_focus(ready), RowFocus::Focus);
        assert_eq!(
            Row::auto_focus(RowFocusState {
                first: false,
                ..ready
            }),
            RowFocus::Keep
        );
        assert_eq!(
            Row::auto_focus(RowFocusState {
                focused: true,
                ..ready
            }),
            RowFocus::Keep
        );
        assert_eq!(
            Row::auto_focus(RowFocusState {
                typing: true,
                ..ready
            }),
            RowFocus::Keep
        );
        assert_eq!(
            Row::auto_focus(RowFocusState {
                present: false,
                lost_focus: true,
                covered: false,
                ..RowFocusState::default()
            }),
            RowFocus::RestoreBox
        );
        assert_eq!(
            Row::auto_focus(RowFocusState {
                present: false,
                lost_focus: true,
                covered: true,
                ..RowFocusState::default()
            }),
            RowFocus::Keep
        );
    }

    #[test]
    fn consecutive_session_messages_within_ten_minutes_continue_one_block() {
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let dean = crate::model::fixtures::session("t5", Role::Dean, "2026-11-24T10:00:00Z");
        let m1 = Row::Message(message("m1", &lesson, Kind::Say, "2026-11-24T10:00:00Z"));
        let m2 = Row::Message(message("m2", &lesson, Kind::Ask, "2026-11-24T10:09:00Z"));
        let m3 = Row::Message(message("m3", &lesson, Kind::Say, "2026-11-24T10:19:00Z"));
        let reply = Row::Message(message("m4", &lesson, Kind::Reply, "2026-11-24T10:02:00Z"));
        let poke = Row::Message(message("m7", &lesson, Kind::Poke, "2026-11-24T10:03:00Z"));
        let after_reply = Row::Message(message("m5", &lesson, Kind::Say, "2026-11-24T10:04:00Z"));
        let other = Row::Message(message("m6", &dean, Kind::Say, "2026-11-24T10:01:00Z"));

        assert!(!Row::continues(None, &m1));
        assert!(Row::continues(Some(&m1), &m2));
        assert!(
            !Row::continues(Some(&m2), &m3),
            "ten minutes starts a new speaker block"
        );
        assert!(
            !Row::continues(Some(&m1), &reply),
            "a learner reply never continues the session's block"
        );
        assert!(
            !Row::continues(Some(&m1), &poke),
            "a poke never continues the session's block"
        );
        assert!(
            !Row::continues(Some(&reply), &after_reply),
            "a learner reply breaks the session's block"
        );
        assert!(
            !Row::continues(Some(&m1), &other),
            "another session starts a new speaker block"
        );
    }

    #[test]
    fn struck_line_names_the_role_and_time() {
        let at: Time = "2026-11-24T14:15:00Z".parse().unwrap();
        let clock = at.with_timezone(&chrono::Local).format("%H:%M").to_string();
        let head = |role, at, day| Head {
            key: "k".into(),
            what: "Lesson".into(),
            role,
            at,
            day,
            count: 1,
            open: false,
            current: false,
            live: false,
            until: None,
            follows: None,
        };
        assert_eq!(
            head(Role::Tutor, Some(at), None).struck_line(),
            format!("A lesson today at {clock} was struck from the record.")
        );
        assert_eq!(
            head(Role::Examiner, Some(at), None).struck_line(),
            format!("An exam today at {clock} was struck from the record.")
        );
        assert_eq!(
            head(Role::Dean, Some(at), None).struck_line(),
            format!("A conversation with the dean today at {clock} was struck from the record.")
        );
        let earlier = chrono::NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();
        assert_eq!(
            head(Role::Other, Some(at), Some(earlier)).struck_line(),
            format!("A conversation on Sun 22 Nov at {clock} was struck from the record.")
        );
        assert_eq!(
            head(Role::Tutor, None, None).struck_line(),
            "A lesson today was struck from the record."
        );
        assert_eq!(
            head(Role::Other, None, Some(earlier)).struck_line(),
            "A conversation on Sun 22 Nov was struck from the record."
        );
    }
}
