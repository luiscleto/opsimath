//! The thread's rows: which chapters fold and which stay open, earlier days above today,
//! what a chapter that has just ended proposes, and where the thread lands.

use std::collections::HashSet;

use chrono::{DateTime, Local, NaiveDate};

use crate::views::{GradedResult, Message, Role, Session, Time};

use super::Views;
use super::alerts::Blocked;
use super::aside::{OnTheWay, conversation, same};
use super::chapters::{
    Chapter, Head, Row, chapter_key, chapters, head_key, struck_key, what_it_was,
};
use super::day::next_step;
use super::recipient::{Pin, Recipient, Stay};
use super::results::{Results, results};
use super::room::{Room, examining, room};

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
    /// The stay: its run's chapter stays open as the one that has just ended, whatever
    /// came after it, and proposes nothing, since the box's place offers the way on.
    pub stay: Option<&'a Stay>,
    /// The thread box's send currently on its way, placed in the same pass as its chapter.
    pub on_the_way: Option<&'a OnTheWay>,
}

/// The thread's rows, and how many earlier days it could reach back to.
#[derive(Debug, Clone, PartialEq)]
pub struct Thread {
    pub rows: Vec<Row>,
    pub earlier: usize,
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
    let way_key = show
        .on_the_way
        .and_then(|way| match conversation(&way.to, views.sessions) {
            Pin::Run { id, run, .. } => Some(chapter_key(&id, run, false)),
            Pin::NewDean => None,
        });
    let way_chapter_present = way_key
        .as_deref()
        .is_some_and(|key| all.iter().any(|c| !c.struck && c.key() == key));
    let live = |c: &Chapter| is_live(&views, c);
    let day_of = |c: &Chapter| day_of(&views, c, today);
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
    let held = show.stay.and_then(|stay| {
        all.iter()
            .position(|c| !c.struck && c.is_run(&stay.id, stay.run))
    });
    let ended = held.or(ended).filter(|index| Some(*index) != current);
    let studying = views
        .sessions
        .iter()
        .any(|s| matches!(s.role, Role::Tutor | Role::Examiner));

    let earlier = earlier_days(&views, &all, today);

    let mut rows = Vec::new();
    if let Some(day) = earlier.get(show.days) {
        rows.push(Row::Earlier(*day));
    }
    let place = Place {
        views: &views,
        show: &show,
        all: &all,
        offer: !studying && show.stay.is_none(),
        way_key: way_key.as_deref(),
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
    let open_exam = room(views);
    let working = show.recipient.session().is_some_and(Session::working);
    let recipient_blocked = show.recipient.session().is_some_and(Session::blocked);
    // A session the box held to that has closed has its own chapter, which ended; there
    // is no one new to write to. While an exam is open and the dean has said nothing, the
    // exam card takes the thread instead of an empty dean divider, unless the dean is
    // actively sending, working, or blocked on its own terminal.
    if current.is_none()
        && !matches!(show.recipient, Recipient::Closed(_))
        && (open_exam.is_none() || show.sending || working || recipient_blocked)
    {
        rows.push(Row::Chapter(empty_head(&views, show.recipient)));
    }
    if let Some(way) = show.on_the_way
        && !way_chapter_present
        && Pin::from(show.recipient).is_some_and(|pin| same(&pin, &way.to, views.sessions))
    {
        rows.push(on_the_way_row(way));
    }
    if show.sending || working {
        rows.push(Row::Writing(show.recipient.role()));
    }
    if let Some(exam) = &open_exam
        && show.stay.is_none()
    {
        rows.push(exam_row(exam));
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
                            Row::Chapter(_)
                                | Row::Struck(_)
                                | Row::Date(_)
                                | Row::Earlier(_)
                                | Row::Exam { .. }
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

/// How many earlier days the thread must reach back for the chapter `key` names to be in
/// it: none for today's; no number when no chapter has that key.
pub fn days_to(views: Views, key: &str, now: DateTime<Local>) -> Option<usize> {
    let today = now.date_naive();
    let all = chapters(&views);
    let chapter = all.iter().find(|c| c.key() == key)?;
    let day = day_of(&views, chapter, today);
    if day == today {
        return Some(0);
    }
    let earlier = earlier_days(&views, &all, today);
    earlier
        .iter()
        .position(|other| *other == day)
        .map(|index| index + 1)
}

/// A chapter whose session's run is open now.
fn is_live(views: &Views, chapter: &Chapter) -> bool {
    !chapter.struck
        && views
            .sessions
            .iter()
            .any(|s| s.role.speaks() && chapter.is_run(&s.id, s.run))
}

/// The day a chapter shows on: today while its session is open, else the day of its last
/// words.
fn day_of(views: &Views, chapter: &Chapter, today: NaiveDate) -> NaiveDate {
    if is_live(views, chapter) {
        today
    } else {
        chapter.last().with_timezone(&Local).date_naive().min(today)
    }
}

/// The days before today that hold a chapter, the latest first.
fn earlier_days(views: &Views, all: &[Chapter], today: NaiveDate) -> Vec<NaiveDate> {
    let mut earlier: Vec<NaiveDate> = all
        .iter()
        .map(|c| day_of(views, c, today))
        .filter(|day| *day < today)
        .collect();
    earlier.sort_unstable_by(|a, b| b.cmp(a));
    earlier.dedup();
    earlier
}

/// The card row for an exam that is open while the learner is outside its room.
fn exam_row(exam: &Room) -> Row {
    let status = if exam
        .question
        .as_ref()
        .is_some_and(Message::is_open_question)
        && exam.number > 0
    {
        format!("Question {} is waiting for your answer.", exam.number)
    } else if exam.answer.is_some() && exam.number > 0 {
        format!(
            "Question {} answered. Waiting for the examiner.",
            exam.number
        )
    } else if exam.number == 0 {
        "The examiner is starting the first question.".to_string()
    } else {
        format!("Question {} is in progress.", exam.number)
    };
    Row::Exam {
        head: Head {
            key: chapter_key(&exam.examiner.id, exam.examiner.run, false),
            what: exam.kind.in_progress().to_string(),
            role: Role::Examiner,
            at: Some(exam.examiner.run),
            day: None,
            count: 0,
            open: true,
            current: false,
            live: true,
            until: None,
            follows: None,
        },
        status,
        blocked: exam.examiner.blocked(),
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
                true,
            ),
            Some(session.run),
            chapter_key(&session.id, session.run, false),
        ),
        None => (
            what_it_was(views, Role::Dean, None, None, None, false),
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

/// How a chapter is placed: folded until the learner opens it, open because it has just
/// ended, or open as the one the box writes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Folded,
    Ended,
    Box,
}

/// What places chapters in the thread needs.
pub(super) struct Place<'a, 'b> {
    pub(super) views: &'b Views<'a>,
    pub(super) show: &'b Show<'a>,
    pub(super) all: &'b [Chapter<'a>],
    /// The chapter that has just ended proposes the next step.
    pub(super) offer: bool,
    /// The chapter key that holds `show.on_the_way`, when its conversation is a run.
    pub(super) way_key: Option<&'b str>,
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
    /// chapter that has just ended proposes the next step after its end line. The results
    /// card comes right after the examiner's feedback; without one, where the grades fell,
    /// or at the end of a chapter that has closed. In the box's chapter it never comes
    /// after the latest message, which stays next to the box.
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
        let results = self.results(chapter, live);
        let head = Head {
            what: what_it_was(
                views,
                chapter.role,
                chapter.topic,
                chapter.node,
                results.as_ref(),
                live,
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
        let way = self
            .show
            .on_the_way
            .filter(|_| self.way_key == Some(chapter.key().as_str()));
        // The card follows the examiner's feedback, the message that ended its exam, so
        // what the learner reads last of the exam says how each level moved.
        let feedback = chapter
            .messages
            .iter()
            .rposition(|m| m.results)
            .map(|index| index + 1);
        match results {
            Some(results) if how == How::Box => {
                let graded = results.at;
                let after = chapter.messages.iter().position(|m| m.ts > graded);
                let at = feedback.unwrap_or_else(|| {
                    after
                        .unwrap_or(said.len())
                        .min(said.len().saturating_sub(1))
                });
                said.insert(at, Row::Results(results));
                insert_on_the_way(&mut said, way);
                rows.extend(said);
            }
            Some(results) => {
                let ended = self.ended(chapter, Some(&results));
                said.insert(feedback.unwrap_or(said.len()), Row::Results(results));
                insert_on_the_way(&mut said, way);
                rows.extend(said);
                if !live {
                    rows.push(Row::Ended(ended));
                    if offer
                        && let Some(today) = views.today
                        && let Some(next) = next_step(today, views, self.show.now)
                    {
                        rows.push(Row::Next(next));
                    }
                }
            }
            None if !live => {
                insert_on_the_way(&mut said, way);
                rows.extend(said);
                rows.push(Row::Ended(self.ended(chapter, None)));
                if offer
                    && let Some(today) = views.today
                    && let Some(next) = next_step(today, views, self.show.now)
                {
                    rows.push(Row::Next(next));
                }
            }
            None => {
                insert_on_the_way(&mut said, way);
                rows.extend(said);
            }
        }
    }

    /// The results card of an examiner's run that has stopped examining and graded
    /// something. Messages without a run belong to none, so their chapter takes no results.
    pub(super) fn results(&self, chapter: &Chapter, live: bool) -> Option<Results> {
        let views = self.views;
        if chapter.role != Role::Examiner || chapter.run.is_none() {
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
        Some(results(views, &graded, self.show.now))
    }

    /// When a closed chapter ended: when its run closed, else its last message.
    pub(super) fn closed_at(&self, chapter: &Chapter) -> Time {
        self.views
            .past
            .iter()
            .find(|p| chapter.is_run(&p.id, p.run))
            .and_then(|p| p.closed)
            .filter(|closed| *closed >= chapter.last())
            .unwrap_or_else(|| chapter.last())
    }

    /// "The lesson ended at 13:42.", "The part project walkthrough ended at 14:28."
    fn ended(&self, chapter: &Chapter, results: Option<&Results>) -> String {
        let closed = self.closed_at(chapter);
        let what = match chapter.role {
            Role::Tutor => {
                let is_part_project = match (chapter.topic, chapter.node) {
                    (Some(topic), Some(node)) => {
                        crate::views::find_node(self.views.map, &format!("{topic}/{node}"))
                            .is_some_and(|n| n.capstone)
                    }
                    _ => false,
                };
                if is_part_project {
                    "The part project sitting"
                } else {
                    "The lesson"
                }
            }
            Role::Examiner => match results.map(|r| r.kind) {
                Some(super::results::ResultsKind::Walkthrough) => "The part project walkthrough",
                Some(super::results::ResultsKind::ConfirmPart) => "The confirming check",
                Some(super::results::ResultsKind::QuickCheck) => "The quick check",
                _ => "The exam",
            },
            Role::Dean => "The conversation with the dean",
            Role::Other => "The conversation",
        };
        format!(
            "{what} ended at {}.",
            closed.with_timezone(&Local).format("%H:%M")
        )
    }
}

fn on_the_way_row(way: &OnTheWay) -> Row {
    let files = way
        .sent
        .draft
        .files
        .iter()
        .map(|file| {
            let name = file.path.file_name().unwrap_or(file.path.as_os_str());
            name.to_string_lossy().into_owned()
        })
        .collect();
    Row::OnTheWay {
        text: way.sent.text.trim().to_string(),
        files,
    }
}

fn insert_on_the_way(said: &mut Vec<Row>, way: Option<&OnTheWay>) {
    let Some(way) = way else { return };
    let at = said
        .iter()
        .rposition(|row| matches!(row, Row::Message(_)))
        .map_or(0, |last| last + 1);
    said.insert(at, on_the_way_row(way));
}

/// The head that names the first open chapter in view at `index`: never a folded row or
/// a struck chapter while it is closed, and an ended one-line row gives way to an open
/// chapter below it.
pub fn heading(rows: &[Row], index: usize) -> Option<&Head> {
    fn open_head(row: &Row) -> Option<&Head> {
        match row {
            Row::Chapter(head) | Row::Struck(head) if head.open => Some(head),
            _ => None,
        }
    }
    fn folded(row: &Row) -> bool {
        matches!(row, Row::Chapter(head) | Row::Struck(head) if !head.open)
    }
    let index = index.min(rows.len().checked_sub(1)?);
    if matches!(rows[index], Row::Ended(_) | Row::Next(_))
        && let Some(next) = rows[index + 1..].iter().find_map(open_head)
    {
        return Some(next);
    }
    if !folded(&rows[index]) {
        for row in rows[..=index].iter().rev() {
            if matches!(row, Row::Date(_) | Row::Earlier(_)) || folded(row) {
                break;
            }
            if let Some(found) = open_head(row) {
                return Some(found);
            }
        }
    }
    rows[index..].iter().find_map(open_head).or_else(|| {
        rows[index..].iter().find_map(|row| match row {
            Row::Exam { head, .. } => Some(head),
            _ => None,
        })
    })
}

/// Whether the learner reads the thread's end: the thread is on screen, `in_thread`, and
/// the list is at its end or scrolled up within the box's chapter.
pub fn at_thread_end(in_thread: bool, rows: &[Row], top: usize, scrolled_up: bool) -> bool {
    in_thread && !new_message(rows, top, scrolled_up)
}

/// Whether what the learner types now is a new message rather than a reply to what they
/// read: the list is scrolled up and the chapter they read is not the box's. A folded
/// chapter at the top is one line with nothing to read, so they read what is under it.
pub fn new_message(rows: &[Row], top: usize, scrolled_up: bool) -> bool {
    let folded = |row: &Row| matches!(row, Row::Chapter(head) | Row::Struck(head) if !head.open);
    let read = rows
        .iter()
        .enumerate()
        .skip(top)
        .find(|(_, row)| !folded(row))
        .map_or(top, |(index, _)| index);
    scrolled_up && heading(rows, read).is_some_and(|head| !head.current)
}

/// Where the row the learner was at, `old[top]`, is in `new`: the same message or the head
/// of the same chapter; for any other row of a chapter that changed or went, the same kind
/// of row in that chapter, else the chapter's head; a date line by its date. The row that
/// reached back a day gives way to that day's date, and a chapter struck since to its
/// struck head.
pub fn same_place(old: &[Row], new: &[Row], top: usize) -> Option<Kept> {
    let was = old.get(top)?;
    let same = |index| Kept {
        index,
        same_row: true,
    };
    let instead = |index| Kept {
        index,
        same_row: false,
    };
    let found = |row: &Row| new.iter().position(|r| r == row);
    match was {
        Row::Chapter(head) | Row::Struck(head) => {
            return chapter_at(new, &head.key)
                .map(|(index, kept)| if kept { same(index) } else { instead(index) });
        }
        Row::Date(_) => return found(was).map(same),
        Row::Earlier(day) => {
            return found(was)
                .map(same)
                .or_else(|| found(&Row::Date(*day)).map(instead));
        }
        Row::Exam { .. } => {
            return new
                .iter()
                .position(|row| matches!(row, Row::Exam { .. }))
                .map(same);
        }
        Row::Message(said) => {
            let kept = new
                .iter()
                .position(|row| matches!(row, Row::Message(m) if m.id == said.id));
            if let Some(index) = kept {
                return Some(same(index));
            }
        }
        _ => {}
    }
    let key = old[..top].iter().rev().find_map(|row| match row {
        Row::Chapter(head) | Row::Struck(head) => Some(Some(&head.key)),
        Row::Date(_) | Row::Earlier(_) => Some(None),
        _ => None,
    })??;
    let (head, kept) = chapter_at(new, key)?;
    if !kept {
        return Some(instead(head));
    }
    let kind = std::mem::discriminant(was);
    let like = new[head + 1..]
        .iter()
        .take_while(|row| !starts_part(row))
        .position(|row| !matches!(row, Row::Message(_)) && std::mem::discriminant(row) == kind);
    Some(like.map_or(instead(head), |after| {
        let index = head + 1 + after;
        // A terminal's notice drawn whole and as one line are rows of different heights.
        let reshaped = matches!(
            (was, &new[index]),
            (Row::Blocked { full: a, .. }, Row::Blocked { full: b, .. }) if a != b
        );
        if reshaped {
            instead(index)
        } else {
            same(index)
        }
    }))
}

/// Where the row the learner was at is now, and whether it is that row itself rather than
/// the one in its place, so how far into it they had scrolled still holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub index: usize,
    pub same_row: bool,
}

/// The head of the chapter `key` names, and whether it still has that key: a chapter
/// struck since has a key of its own.
fn chapter_at(rows: &[Row], key: &str) -> Option<(usize, bool)> {
    head_at(rows, key)
        .map(|index| (index, true))
        .or_else(|| head_at(rows, &struck_key(key)).map(|index| (index, false)))
}

fn head_at(rows: &[Row], key: &str) -> Option<usize> {
    rows.iter().position(|row| head_key(row) == Some(key))
}

/// A row that begins a part of the thread: a chapter's head, a day's date, the next earlier day.
fn starts_part(row: &Row) -> bool {
    matches!(
        row,
        Row::Chapter(_) | Row::Struck(_) | Row::Date(_) | Row::Earlier(_)
    )
}

/// Where the thread lands when it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// The newest row, just above the box.
    End,
    Row(usize),
}

/// Where the thread lands: at a done examined step's results card when `results_of` names
/// that run's chapter, else at that chapter's head; when `results_of` is none, at the
/// results card of an open ended exam chapter if nothing has spoken after it; everywhere
/// else, at its end.
pub fn landing(rows: &[Row], results_of: Option<&str>) -> Landing {
    if let Some(key) = results_of {
        let Some(head) = rows.iter().position(|row| head_key(row) == Some(key)) else {
            return Landing::End;
        };
        let card = rows
            .iter()
            .enumerate()
            .skip(head + 1)
            .take_while(|(_, row)| !starts_part(row))
            .find(|(_, row)| matches!(row, Row::Results(_)))
            .map_or(head, |(index, _)| index);
        return Landing::Row(card);
    }
    ended_results(rows).map_or(Landing::End, Landing::Row)
}

/// The results card of an open ended exam chapter of today when nothing has spoken after it.
fn ended_results(rows: &[Row]) -> Option<usize> {
    let card = rows
        .iter()
        .rposition(|row| matches!(row, Row::Results(_)))?;
    let head = rows[..card].iter().rposition(starts_part)?;
    let Row::Chapter(head_row) = &rows[head] else {
        return None;
    };
    if !head_row.open || head_row.live || head_row.current || head_row.day.is_some() {
        return None;
    }
    let after = rows[card + 1..]
        .iter()
        .position(starts_part)
        .map_or(rows.len(), |offset| card + 1 + offset);
    let exam_last = rows[head + 1..after]
        .iter()
        .filter_map(|row| match row {
            Row::Message(m) => Some(m.ts),
            _ => None,
        })
        .chain(head_row.until)
        .chain(head_row.at)
        .max();
    let spoke_after = rows[after..].iter().any(|row| match row {
        Row::Message(m) => exam_last.is_none_or(|t| m.ts > t),
        Row::OnTheWay { .. } | Row::Writing(_) | Row::Exam { .. } => true,
        _ => false,
    });
    (!spoke_after).then_some(card)
}

/// Where the thread lands to show the chapter `key` names: at its last message, at its
/// head while it is folded, and at the end when it is not in the thread.
pub fn last_said(rows: &[Row], key: &str) -> Landing {
    let Some(head) = rows.iter().position(|row| head_key(row) == Some(key)) else {
        return Landing::End;
    };
    let last = rows
        .iter()
        .enumerate()
        .skip(head + 1)
        .take_while(|(_, row)| {
            !matches!(
                row,
                Row::Chapter(_) | Row::Struck(_) | Row::Date(_) | Row::Earlier(_)
            )
        })
        .filter(|(_, row)| matches!(row, Row::Message(_)))
        .last()
        .map_or(head, |(index, _)| index);
    Landing::Row(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{
        LESSON, at, exam_run, graded, labels, lesson_step, message, now, resume, rows_of, session,
        shown, step, today, tutor, views,
    };
    use crate::model::recipient;
    use crate::model::recipient::Pick;
    use crate::model::recipient::Stay;
    use crate::views::{AskState, Graded, Kind, Status, StepKind, StepStatus};
    use crate::views::{Message, Session};
    use std::collections::HashSet;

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
                stay: None,
                on_the_way: None,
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
                stay: None,
                on_the_way: None,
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
                stay: None,
                on_the_way: None,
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
                stay: None,
                on_the_way: None,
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
            "a date line skips folded chapters to the first open chapter in view"
        );
        assert_eq!(heading(rows, 0).unwrap().who(), "the tutor · 10:00 · now");
        assert_eq!(heading(rows, 999).unwrap().what, LESSON);
        assert!(heading(&[], 0).is_none());
    }

    #[test]
    fn heading_skips_folded_chapters_and_ended_one_line_rows() {
        let old = tutor("t1", "2026-11-24T09:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T10:00:00Z");
        let messages = vec![
            message("m1", &old, Kind::Say, "2026-11-24T09:05:00Z"),
            message("m2", &dean, Kind::Say, "2026-11-24T10:05:00Z"),
        ];
        let sessions = [dean.clone()];
        let folded_rows = rows_of(
            views(&messages, &sessions, None),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&folded_rows),
            [&format!("> {LESSON}"), "== Planning", "m2"]
        );
        assert_eq!(
            heading(&folded_rows, 0).unwrap().what,
            "Planning",
            "a folded ended row at the top never names the bar"
        );
        assert_eq!(
            heading(&folded_rows, 0).unwrap().who(),
            "the dean · 10:00 · now"
        );

        let opened = HashSet::from([chapter_key("t1", old.run, false)]);
        let open_rows = rows_of(
            views(&messages, &sessions, None),
            &Recipient::Session(dean),
            &opened,
            0,
        );
        assert_eq!(
            labels(&open_rows),
            [&format!("v {LESSON}"), "m1", "ended", "== Planning", "m2"]
        );
        assert_eq!(
            heading(&open_rows, 0).unwrap().what,
            LESSON,
            "an unfolded chapter names the bar while it is read"
        );
        assert_eq!(heading(&open_rows, 1).unwrap().what, LESSON);
        assert_eq!(
            heading(&open_rows, 2).unwrap().what,
            "Planning",
            "an ended one-line row at the top gives way to the open chapter below"
        );
        assert_eq!(heading(&open_rows, 3).unwrap().what, "Planning");

        let only_ended = rows_of(
            views(&messages[..1], &[], None),
            &Recipient::Closed(Role::Tutor),
            &HashSet::new(),
            0,
        );
        assert_eq!(labels(&only_ended), [&format!("v {LESSON}"), "m1", "ended"]);
        assert_eq!(
            heading(&only_ended, 2).unwrap().what,
            LESSON,
            "an ended line with no open chapter below still names its own open chapter"
        );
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
            Landing::Row(card),
            "an ended, graded exam with nothing spoken after it lands at its results card"
        );
        let dean_now = session("t6", Role::Dean, "2026-11-24T17:30:00Z");
        let mut with_reply = all.clone();
        with_reply.push(message("d2", &dean_now, Kind::Say, "2026-11-24T17:31:00Z"));
        let after_reply = rows_of(
            views(&with_reply, std::slice::from_ref(&dean_now), Some(&plan)),
            &Recipient::Session(dean_now.clone()),
            &HashSet::from([exam_key]),
            0,
        );
        assert_eq!(
            landing(&after_reply, None),
            Landing::End,
            "once a later conversation has spoken, landing goes to the end"
        );
        assert_eq!(landing(&rows, Some("t9@0")), Landing::End);
    }

    #[test]
    fn an_earlier_conversation_opens_at_its_last_message() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let lesson = tutor("t1", "2026-11-24T10:00:00Z");
        let messages = vec![
            message("d1", &dean, Kind::Say, "2026-11-24T08:05:00Z"),
            message("d2", &dean, Kind::Say, "2026-11-24T08:10:00Z"),
            message("l1", &lesson, Kind::Say, "2026-11-24T10:05:00Z"),
        ];
        let planning = chapter_key("t5", dean.run, false);
        let rows_with = |toggled: HashSet<String>| {
            rows_of(
                views(&messages, &[], None),
                &Recipient::NewDean,
                &toggled,
                0,
            )
        };
        let open = rows_with(HashSet::from([planning.clone()]));
        let last = open
            .iter()
            .position(|r| matches!(r, Row::Message(m) if m.id == "d2"))
            .unwrap();
        assert_eq!(last_said(&open, &planning), Landing::Row(last));
        let folded = rows_with(HashSet::new());
        let head = folded
            .iter()
            .position(|r| head_key(r) == Some(&planning))
            .unwrap();
        assert_eq!(
            last_said(&folded, &planning),
            Landing::Row(head),
            "folded, at its head"
        );
        assert_eq!(last_said(&open, "t9@0"), Landing::End);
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
    fn while_a_stay_holds_nothing_opens_folds_or_moves_whatever_the_others_do() {
        let lesson = tutor("t1", "2026-11-24T16:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:40:00Z");
        let early = message("m1", &dean, Kind::Say, "2026-11-24T08:05:00Z");
        let taught = message("m2", &lesson, Kind::Say, "2026-11-24T17:20:00Z");
        let stay = Stay {
            id: "t1".into(),
            run: lesson.run,
            role: Role::Tutor,
            topic: Some("rust".into()),
            began: now(),
        };
        let plan = today(vec![lesson_step()]);
        let none = HashSet::new();
        let show = |messages: &[Message], sessions: &[Session], stay: Option<&Stay>| {
            let recipient = recipient::while_staying(
                recipient::recipient(sessions, messages, None, None, None),
                stay,
                false,
            );
            labels(
                &thread(
                    views(messages, sessions, Some(&plan)),
                    Show {
                        recipient: &recipient,
                        sending: false,
                        toggled: &none,
                        days: 0,
                        now: now(),
                        stay,
                        on_the_way: None,
                    },
                )
                .rows,
            )
        };
        let held = [
            "> Planning".to_string(),
            format!("v {LESSON}"),
            "m2".into(),
            "ended".into(),
        ];
        let said = [early.clone(), taught.clone()];
        assert_eq!(
            show(&said, std::slice::from_ref(&dean), Some(&stay)),
            held,
            "the dean is open"
        );
        let wrote = [
            early.clone(),
            taught.clone(),
            message("m3", &dean, Kind::Say, "2026-11-24T17:25:00Z"),
        ];
        let mut asked = wrote.to_vec();
        asked.push(Message {
            state: Some(AskState::Open),
            ..message("m4", &dean, Kind::Ask, "2026-11-24T17:26:00Z")
        });
        let mut both = said.to_vec();
        both.push(message("m5", &examiner, Kind::Say, "2026-11-24T17:45:00Z"));
        for (messages, sessions, what) in [
            (&wrote[..], &[dean.clone()][..], "the dean wrote"),
            (&asked[..], &[dean.clone()][..], "the dean asked"),
            (&wrote[..], &[][..], "the dean wrote and closed too"),
            (&said[..], &[][..], "the dean closed with nothing to add"),
            (&both[..], &[][..], "an examiner opened, spoke and closed"),
        ] {
            let rows = show(messages, sessions, Some(&stay));
            assert_eq!(rows[rows.len() - 3..], held[1..], "{what}");
            assert!(
                rows[..rows.len() - 3]
                    .iter()
                    .all(|row| row.starts_with("> ")),
                "{what}: everything else stays folded, {rows:?}"
            );
        }
        assert_eq!(
            show(&wrote, &[dean], None),
            [&format!("> {LESSON}"), "== Planning", "m1", "m3"],
            "after the stay ends, the thread is as it would be without one"
        );
    }

    #[test]
    fn the_learner_reads_the_end_only_on_the_thread_and_in_the_box_chapter() {
        let tutor = tutor("t1", "2026-11-24T08:30:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T08:05:00Z"),
            message("m2", &tutor, Kind::Say, "2026-11-24T09:00:00Z"),
            message("m3", &tutor, Kind::Say, "2026-11-24T09:10:00Z"),
        ];
        let mut toggled = HashSet::new();
        toggled.insert(chapter_key("t5", dean.run, false));
        let thread = thread(
            views(&messages, &[dean, tutor.clone()], None),
            Show {
                recipient: &Recipient::Session(tutor),
                sending: false,
                toggled: &toggled,
                days: 0,
                now: now(),
                stay: None,
                on_the_way: None,
            },
        );
        let rows = thread.rows;
        assert_eq!(
            labels(&rows),
            ["v Planning", "m1", &format!("== {LESSON}"), "m2", "m3"]
        );
        assert!(at_thread_end(true, &rows, 4, false), "at the bottom");
        assert!(
            at_thread_end(true, &rows, 3, true),
            "scrolled up in the box's chapter"
        );
        assert!(
            !at_thread_end(true, &rows, 1, true),
            "scrolled up into the dean's chapter"
        );
        assert!(
            !at_thread_end(false, &rows, 4, false),
            "on Home or Subjects"
        );
        let folded = shown_rows(&messages, &HashSet::new());
        assert_eq!(
            labels(&folded),
            ["> Planning", &format!("== {LESSON}"), "m2", "m3"]
        );
        assert!(
            at_thread_end(true, &folded, 0, true),
            "a folded chapter's one line at the top, the box's chapter under it"
        );
    }

    fn shown_rows(messages: &[Message], toggled: &HashSet<String>) -> Vec<Row> {
        let tutor = tutor("t1", "2026-11-24T08:30:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        rows_of(
            views(messages, &[dean, tutor.clone()], None),
            &Recipient::Session(tutor),
            toggled,
            0,
        )
    }

    fn head_row(key: &str, open: bool) -> Row {
        Row::Chapter(Head {
            key: key.into(),
            what: String::new(),
            role: Role::Tutor,
            at: None,
            day: None,
            count: 1,
            open,
            current: false,
            live: false,
            until: None,
            follows: None,
        })
    }

    #[test]
    fn a_row_that_changed_or_went_is_kept_in_its_own_chapter() {
        let lesson = tutor("t1", "2026-11-24T08:30:00Z");
        let said = |id: &str| Row::Message(message(id, &lesson, Kind::Say, "2026-11-24T09:00:00Z"));
        let ended = |at: &str| Row::Ended(format!("The lesson ended at {at}."));
        let old = vec![
            head_row("a", true),
            said("a1"),
            ended("10:00"),
            head_row("b", true),
            said("b1"),
            ended("10:00"),
            head_row("c", true),
        ];
        let later = vec![
            head_row("a", true),
            said("a1"),
            ended("10:00"),
            head_row("b", true),
            said("b1"),
            ended("10:02"),
            head_row("c", true),
        ];
        assert_eq!(
            same_place(&old, &later, 5),
            Some(Kept {
                index: 5,
                same_row: true
            }),
            "an end line is its chapter's, whatever another one says"
        );
        let folded = vec![
            head_row("a", true),
            said("a1"),
            ended("10:00"),
            head_row("b", false),
            head_row("c", true),
        ];
        assert_eq!(
            same_place(&old, &folded, 4),
            Some(Kept {
                index: 3,
                same_row: false
            }),
            "a message gone with its folded chapter: that chapter's head, from its top"
        );
        let gone = vec![head_row("a", true), said("a1"), ended("10:00")];
        assert_eq!(same_place(&old, &gone, 4), None, "its chapter is gone too");
    }

    #[test]
    fn a_results_card_that_changed_at_the_top_stays_at_the_top() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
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
        all.extend(exam_run(&examiner));
        let old = rows_of(
            views(&all, &[], Some(&plan)),
            &Recipient::NewDean,
            &HashSet::from([chapter_key("t5", dean.run, false)]),
            0,
        );
        let card = old
            .iter()
            .position(|row| matches!(row, Row::Results(_)))
            .unwrap();
        let mut new = old.clone();
        if let Row::Results(results) = &mut new[card] {
            results.title.push_str(" (updated)");
        }
        assert_eq!(
            same_place(&old, &new, card),
            Some(Kept {
                index: card,
                same_row: true
            })
        );
    }

    #[test]
    fn a_chapter_days_back_is_reached_in_one_step() {
        let old = session("t4", Role::Dean, "2026-11-20T09:00:00Z");
        let lesson = tutor("t1", "2026-11-22T10:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let messages = vec![
            message("m1", &old, Kind::Say, "2026-11-20T09:05:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-22T10:05:00Z"),
            message("m3", &dean, Kind::Say, "2026-11-24T09:05:00Z"),
        ];
        let sessions = [dean.clone()];
        let seen = views(&messages, &sessions, None);
        let days = |key: &str| days_to(seen, key, now());
        assert_eq!(days(&chapter_key("t5", dean.run, false)), Some(0), "today");
        assert_eq!(days(&chapter_key("t1", lesson.run, false)), Some(1));
        let oldest = chapter_key("t4", old.run, false);
        assert_eq!(days(&oldest), Some(2), "two days with words back");
        assert_eq!(days("t9@0"), None, "gone: no day to load");
        let rows = rows_of(seen, &Recipient::Session(dean), &HashSet::new(), 2);
        assert!(
            rows.iter()
                .any(|row| head_key(row) == Some(oldest.as_str())),
            "the thread that far back shows it"
        );
    }

    #[test]
    fn reaching_back_a_day_puts_its_date_where_the_row_that_reached_was() {
        let oldest = session("t7", Role::Dean, "2026-11-21T08:00:00Z");
        let old = session("t6", Role::Dean, "2026-11-22T08:00:00Z");
        let lesson = tutor("t1", "2026-11-23T10:00:00Z");
        let messages = vec![
            message("m1", &oldest, Kind::Say, "2026-11-21T08:05:00Z"),
            message("m2", &old, Kind::Say, "2026-11-22T08:05:00Z"),
            message("m3", &lesson, Kind::Say, "2026-11-23T10:05:00Z"),
        ];
        let none = HashSet::new();
        let at = |days| {
            rows_of(
                views(&messages, &[], None),
                &Recipient::NewDean,
                &none,
                days,
            )
        };
        let day = |day| NaiveDate::from_ymd_opt(2026, 11, day).unwrap();
        let (one, two, three) = (at(1), at(2), at(3));
        assert_eq!(one[0], Row::Earlier(day(22)));
        assert_eq!(
            same_place(&one, &two, 0),
            Some(Kept {
                index: 1,
                same_row: false
            }),
            "the day it reached, from its date"
        );
        assert_eq!(two[1], Row::Date(day(22)));
        assert_eq!(
            two[0],
            Row::Earlier(day(21)),
            "the next day back waits above, out of view, until the learner scrolls to it"
        );
        assert_eq!(
            same_place(&two, &three, 0),
            Some(Kept {
                index: 0,
                same_row: false
            }),
            "the last day back has nothing above its date"
        );
        assert_eq!(
            same_place(&one, &one, 0),
            Some(Kept {
                index: 0,
                same_row: true
            }),
            "nothing reached back: the same row"
        );
    }

    #[test]
    fn what_is_on_its_way_shows_at_the_end_of_its_conversations_chapter() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let lesson = tutor("t1", "2026-11-24T08:30:00Z");
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T08:05:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-24T09:00:00Z"),
        ];
        let toggled = HashSet::from([chapter_key("t5", dean.run, false)]);
        let way = OnTheWay {
            to: Pin::from(&Recipient::Session(dean.clone())).unwrap(),
            sent: crate::model::Boxed {
                text: "Can we move the exam?".into(),
                ..Default::default()
            },
            new_dean: false,
        };
        let sessions = [dean.clone(), lesson.clone()];
        let rows = thread(
            views(&messages, &sessions, None),
            Show {
                recipient: &Recipient::Session(lesson.clone()),
                sending: false,
                toggled: &toggled,
                days: 0,
                now: now(),
                stay: None,
                on_the_way: Some(&way),
            },
        )
        .rows;
        assert_eq!(
            labels(&rows),
            [
                "v Planning",
                "m1",
                "on the way: Can we move the exam?",
                &format!("== {LESSON}"),
                "m2"
            ]
        );
        let seen = views(&messages, &[], None);
        let folded = thread(
            seen,
            Show {
                recipient: &Recipient::Session(lesson.clone()),
                sending: false,
                toggled: &HashSet::new(),
                days: 0,
                now: now(),
                stay: None,
                on_the_way: Some(&way),
            },
        )
        .rows;
        assert_eq!(
            folded,
            rows_of(
                seen,
                &Recipient::Session(lesson.clone()),
                &HashSet::new(),
                0
            ),
            "not under a folded chapter"
        );
        let to_new_dean = OnTheWay {
            to: Pin::NewDean,
            ..way
        };
        let other_rows = thread(
            seen,
            Show {
                recipient: &Recipient::Session(lesson.clone()),
                sending: false,
                toggled: &toggled,
                days: 0,
                now: now(),
                stay: None,
                on_the_way: Some(&to_new_dean),
            },
        )
        .rows;
        assert_eq!(
            other_rows,
            rows_of(seen, &Recipient::Session(lesson), &toggled, 0),
            "not in another conversation's chapter"
        );
        let dean_rows = thread(
            seen,
            Show {
                recipient: &Recipient::NewDean,
                sending: false,
                toggled: &toggled,
                days: 0,
                now: now(),
                stay: None,
                on_the_way: Some(&to_new_dean),
            },
        )
        .rows;
        assert_eq!(
            labels(&dean_rows).last().unwrap(),
            "on the way: Can we move the exam?"
        );
    }

    #[test]
    fn a_terminal_notice_that_shrinks_to_one_line_is_read_from_its_top() {
        let dean = session("t5", Role::Dean, "2026-11-24T16:00:00Z");
        let mut lesson = tutor("t1", "2026-11-24T17:00:00Z");
        lesson.status = Some(Status::Blocked);
        let messages = vec![
            message("m0", &dean, Kind::Say, "2026-11-24T16:05:00Z"),
            message("m1", &lesson, Kind::Say, "2026-11-24T17:05:00Z"),
        ];
        let sessions = [dean.clone(), lesson.clone()];
        let rows = |to: &Session| {
            rows_of(
                views(&messages, &sessions, None),
                &Recipient::Session(to.clone()),
                &HashSet::new(),
                0,
            )
        };
        let (full, short) = (rows(&lesson), rows(&dean));
        let notice = |rows: &[Row]| {
            rows.iter()
                .position(|row| matches!(row, Row::Blocked { .. }))
                .unwrap()
        };
        assert_eq!(
            same_place(&full, &short, notice(&full)),
            Some(Kept {
                index: notice(&short),
                same_row: false
            })
        );
    }

    #[test]
    fn a_chapter_struck_while_read_keeps_the_reader_at_its_struck_head() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let lesson = tutor("t1", "2026-11-24T08:30:00Z");
        let mut messages = vec![
            message("m1", &lesson, Kind::Say, "2026-11-24T09:00:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-24T09:10:00Z"),
            message("m3", &dean, Kind::Say, "2026-11-24T09:20:00Z"),
        ];
        let open = HashSet::from([chapter_key("t1", lesson.run, false)]);
        let rows = |messages: &[Message]| {
            rows_of(
                views(messages, std::slice::from_ref(&dean), None),
                &Recipient::Session(dean.clone()),
                &open,
                0,
            )
        };
        let before = rows(&messages);
        assert_eq!(
            labels(&before),
            [
                &format!("v {LESSON}"),
                "m1",
                "m2",
                "ended",
                "== Planning",
                "m3"
            ]
        );
        for said in &mut messages[..2] {
            said.struck = true;
        }
        let after = rows(&messages);
        assert_eq!(labels(&after), ["struck", "== Planning", "m3"]);
        let head = Some(Kept {
            index: 0,
            same_row: false,
        });
        assert_eq!(same_place(&before, &after, 2), head, "a message it held");
        assert_eq!(same_place(&before, &after, 0), head, "its head");
    }

    #[test]
    fn the_row_the_learner_was_at_is_found_where_the_rows_put_it_now() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let lesson = tutor("t1", "2026-11-24T08:30:00Z");
        let mut messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T08:05:00Z"),
            message("m2", &lesson, Kind::Say, "2026-11-24T09:00:00Z"),
            message("m3", &lesson, Kind::Say, "2026-11-24T09:10:00Z"),
        ];
        let before = rows_of(
            views(&messages, &[dean.clone(), lesson.clone()], None),
            &Recipient::Session(lesson.clone()),
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&before),
            ["> Planning", &format!("== {LESSON}"), "m2", "m3"]
        );
        messages.push(message("m4", &lesson, Kind::Say, "2026-11-24T09:20:00Z"));
        let stay = Stay {
            id: "t1".into(),
            run: lesson.run,
            role: Role::Tutor,
            topic: lesson.topic.clone(),
            began: now(),
        };
        let toggled = HashSet::new();
        let after = thread(
            views(&messages, std::slice::from_ref(&dean), None),
            Show {
                recipient: &Recipient::Closed(Role::Tutor),
                sending: false,
                toggled: &toggled,
                days: 0,
                now: now(),
                stay: Some(&stay),
                on_the_way: None,
            },
        )
        .rows;
        assert_eq!(
            labels(&after),
            [
                "> Planning",
                &format!("v {LESSON}"),
                "m2",
                "m3",
                "m4",
                "ended"
            ],
            "the lesson ends: its head changes, so every row under it is new to the list"
        );
        let kept = |index| {
            Some(Kept {
                index,
                same_row: true,
            })
        };
        assert_eq!(same_place(&before, &after, 2), kept(2), "the same message");
        assert_eq!(
            same_place(&before, &after, 1),
            kept(1),
            "the head of the same chapter, now ended"
        );
        assert_eq!(
            same_place(&before, &after[1..], 3),
            kept(2),
            "found by what it is, wherever it moved"
        );
        assert_eq!(same_place(&before, &after, 9), None);
    }

    #[test]
    fn an_open_exam_outside_the_room_shows_its_card_without_an_empty_dean_divider() {
        let dean = session("t5", Role::Dean, "2026-11-24T16:45:00Z");
        let examiner = Session {
            examining: Some(true),
            ..session("t2", Role::Examiner, "2026-11-24T17:00:00Z")
        };
        let messages = exam_run(&examiner);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [dean.clone(), examiner.clone()];
        let rows = rows_of(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&rows),
            ["> Exam", "exam"],
            "no empty Planning divider behind an open exam"
        );
        let Row::Exam {
            head,
            status,
            blocked,
        } = &rows[1]
        else {
            panic!("expected exam card row: {:?}", labels(&rows));
        };
        assert_eq!(head.what, "Exam in progress");
        assert_eq!(status, "Question 2 is waiting for your answer.");
        assert!(!blocked);
        assert_eq!(
            heading(&rows, 0).map(|h| h.what.as_str()),
            Some("Exam in progress"),
            "the top bar names the open exam when no open chapter is in view"
        );

        let mut with_dean = messages.clone();
        with_dean.push(message("d1", &dean, Kind::Say, "2026-11-24T16:50:00Z"));
        let rows_with_dean = rows_of(
            views(&with_dean, &sessions, Some(&plan)),
            &Recipient::Session(dean),
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&rows_with_dean),
            ["> Exam", "== Planning", "d1", "exam"],
            "a dean conversation with words stays, with the exam card below it"
        );
        assert_eq!(
            heading(&rows_with_dean, 0).map(|h| h.what.as_str()),
            Some("Planning")
        );
    }

    #[test]
    fn silent_blocked_dean_and_messages_on_the_way_stay_above_the_exam_card() {
        let mut dean = session("t5", Role::Dean, "2026-11-24T16:45:00Z");
        dean.status = Some(Status::Blocked);
        let examiner = Session {
            examining: Some(true),
            ..session("t2", Role::Examiner, "2026-11-24T17:00:00Z")
        };
        let messages = exam_run(&examiner);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [dean.clone(), examiner.clone()];
        let rows = rows_of(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        assert_eq!(
            labels(&rows),
            ["> Exam", "== Planning", "blocked t5", "exam"],
            "a silent blocked dean keeps its divider and full blocked notice above the exam card"
        );
        assert!(matches!(
            rows[2],
            Row::Blocked {
                full: true,
                ref blocked
            } if blocked.id == "t5"
        ));

        // Sending to a new dean while an exam is open keeps OnTheWay and Writing above the card.
        let sessions = [examiner.clone()];
        let v = views(&messages, &sessions, Some(&plan));
        let way = OnTheWay {
            to: Pin::NewDean,
            new_dean: true,
            sent: crate::model::Boxed {
                text: "Can we reschedule?".into(),
                draft: crate::drafts::Draft::default(),
                appealing: Vec::new(),
            },
        };
        let sending_rows = thread(
            v,
            Show {
                recipient: &Recipient::NewDean,
                toggled: &HashSet::new(),
                stay: None,
                sending: true,
                days: 0,
                now: now(),
                on_the_way: Some(&way),
            },
        )
        .rows;
        assert_eq!(
            labels(&sending_rows),
            [
                "> Exam",
                "== Planning",
                "on the way: Can we reschedule?",
                "writing",
                "exam"
            ],
            "sending to a silent dean stays above the exam card so nothing jumps across it"
        );
    }

    #[test]
    fn exam_card_status_stay_suppression_and_same_place() {
        let dean = session("t5", Role::Dean, "2026-11-24T16:45:00Z");
        let mut examiner = Session {
            examining: Some(true),
            status: Some(Status::Blocked),
            ..session("t2", Role::Examiner, "2026-11-24T17:00:00Z")
        };
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);

        // Question 0 (before the first question is asked) and blocked examiner.
        let no_q_messages = vec![message("e0", &examiner, Kind::Say, "2026-11-24T17:00:10Z")];
        let sessions = [dean.clone(), examiner.clone()];
        let rows_start = rows_of(
            views(&no_q_messages, &sessions, Some(&plan)),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        assert!(matches!(
            rows_start.last(),
            Some(Row::Exam { status, blocked: true, .. })
                if status == "The examiner is starting the first question."
        ));

        // Answered question: examiner is moving on.
        examiner.status = Some(Status::Working);
        let mut answered = exam_run(&examiner);
        answered[3].state = Some(AskState::Answered);
        let mut reply = message("a2", &examiner, Kind::Reply, "2026-11-24T17:10:00Z");
        reply.answers = Some("m3".into());
        answered.push(reply);
        let sessions_answered = [dean.clone(), examiner.clone()];
        let rows_answered = rows_of(
            views(&answered, &sessions_answered, Some(&plan)),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        assert!(matches!(
            rows_answered.last(),
            Some(Row::Exam { status, blocked: false, .. })
                if status == "Question 2 answered. Waiting for the examiner."
        ));

        // same_place keeps the exam card when rows shift above it, and returns None when it ends.
        let old = vec![rows_start.last().unwrap().clone()];
        assert_eq!(
            same_place(&old, &rows_answered, 0),
            Some(Kept {
                index: rows_answered.len() - 1,
                same_row: true,
            })
        );
        let ended_rows = vec![Row::Ended("The exam ended at 17:10.".into())];
        assert_eq!(same_place(&old, &ended_rows, 0), None);

        // Suppressed while staying on a closed session (hand-off panel owns the way on).
        let stay = Stay {
            id: "t1".into(),
            run: dean.run,
            role: Role::Tutor,
            topic: Some("rust/r9.1".into()),
            began: now(),
        };
        let stayed = thread(
            views(&answered, &sessions_answered, Some(&plan)),
            Show {
                recipient: &Recipient::Closed(Role::Tutor),
                toggled: &HashSet::new(),
                stay: Some(&stay),
                sending: false,
                days: 0,
                now: now(),
                on_the_way: None,
            },
        )
        .rows;
        assert!(
            !stayed.iter().any(|r| matches!(r, Row::Exam { .. })),
            "exam card does not double up with a hand-off stay: {:?}",
            labels(&stayed)
        );
    }

    #[test]
    fn ended_exam_landing_ignores_earlier_dean_messages_and_past_day_exams() {
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let examiner = session("t2", Role::Examiner, "2026-11-24T16:20:00Z");
        let mut messages = vec![
            message("d1", &dean, Kind::Say, "2026-11-24T09:05:00Z"),
            message("e1", &examiner, Kind::Say, "2026-11-24T16:40:00Z"),
        ];
        let mut plan = today(vec![lesson_step()]);
        plan.results.push(graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-24T16:38:00Z",
            &examiner.id,
        ));
        let sessions = [dean.clone()];
        let rows = rows_of(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        let card = rows
            .iter()
            .position(|r| matches!(r, Row::Results(_)))
            .expect("results card in ended exam");
        assert_eq!(
            landing(&rows, None),
            Landing::Row(card),
            "a morning dean message spoken before the exam does not chop off the results card"
        );

        // Once someone speaks after the exam ended, land at the end again.
        messages.push(message("d2", &dean, Kind::Say, "2026-11-24T16:45:00Z"));
        let after_rows = rows_of(
            views(&messages, &sessions, Some(&plan)),
            &Recipient::Session(dean.clone()),
            &HashSet::new(),
            0,
        );
        assert_eq!(
            landing(&after_rows, None),
            Landing::End,
            "a message after the exam ended moves landing to the end"
        );

        // Unfolding a yesterday's graded exam above an empty dean does not hijack landing.
        let yesterday_exam = session("t2", Role::Examiner, "2026-11-23T16:20:00Z");
        let past_messages = vec![message(
            "y1",
            &yesterday_exam,
            Kind::Say,
            "2026-11-23T16:40:00Z",
        )];
        let mut past_plan = today(vec![lesson_step()]);
        past_plan.results.push(graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-23T16:38:00Z",
            &yesterday_exam.id,
        ));
        let mut toggled = HashSet::new();
        toggled.insert(chapter_key(&yesterday_exam.id, yesterday_exam.run, false));
        let past_rows = rows_of(
            views(&past_messages, &sessions, Some(&past_plan)),
            &Recipient::Session(dean),
            &toggled,
            1,
        );
        assert!(
            past_rows.iter().any(|r| matches!(r, Row::Results(_))),
            "yesterday's unfolded exam shows its results card"
        );
        assert_eq!(
            landing(&past_rows, None),
            Landing::End,
            "an unfolded past-day exam does not hijack default thread landing"
        );
    }

    #[test]
    fn a_reply_to_the_examiner_never_draws_twice_while_on_its_way() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        examiner.examining = Some(false);
        examiner.question = Some("m2".into());
        let mut results_msg = message("m1", &examiner, Kind::Say, "2026-11-24T17:10:00Z");
        results_msg.results = true;
        let mut ask = message("m2", &examiner, Kind::Ask, "2026-11-24T17:11:00Z");
        ask.state = Some(AskState::Open);
        ask.text = "Start those now, or stop for today?".into();

        let mut plan = today(vec![lesson_step()]);
        plan.results.push(graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-24T17:09:00Z",
            "t2",
        ));

        let sessions = [examiner.clone()];
        let recipient = Recipient::Session(examiner.clone());
        let toggled = HashSet::new();
        let way = OnTheWay {
            to: Pin::from(&recipient).unwrap(),
            sent: crate::model::Boxed::words("Stop for today"),
            new_dean: false,
        };
        let sent = crate::model::Sent {
            after: Some("m2".into()),
            since: at("2026-11-24T17:11:59Z"),
            to: Pin::from(&recipient).unwrap(),
            question: Some("m2".into()),
            kind: Kind::Reply,
            text: "Stop for today".into(),
            files: Vec::new(),
        };
        let build = |messages: &[Message], active: bool| {
            let shown =
                crate::model::without_in_flight(messages, &sessions, active.then_some(&sent));
            let v = views(&shown, &sessions, Some(&plan));
            thread(
                v,
                Show {
                    recipient: &recipient,
                    sending: active,
                    toggled: &toggled,
                    days: 0,
                    now: now(),
                    stay: None,
                    on_the_way: active.then_some(&way),
                },
            )
            .rows
        };

        // 1. Before opsi logs the pending line: only OnTheWay appears.
        let before = vec![results_msg.clone(), ask.clone()];
        let rows = build(&before, true);
        assert_eq!(
            labels(&rows),
            [
                "== Exam",
                "m1",
                "results",
                "m2",
                "on the way: Stop for today",
                "writing"
            ]
        );

        // 2. opsi wrote line 1 ("pending": true -> delivered: None): still one row, OnTheWay,
        //    and the chapter count stays at 2 while the reply is in flight.
        let mut pending = message("m3", &examiner, Kind::Reply, "2026-11-24T17:12:00Z");
        pending.answers = Some("m2".into());
        pending.text = "Stop for today".into();
        pending.delivered = None;
        let with_pending = vec![results_msg.clone(), ask.clone(), pending];
        let rows = build(&with_pending, true);
        assert_eq!(
            labels(&rows),
            [
                "== Exam",
                "m1",
                "results",
                "m2",
                "on the way: Stop for today",
                "writing"
            ],
            "a pending send in the log must not draw beside OnTheWay or as unconfirmed"
        );
        assert!(matches!(&rows[0], Row::Chapter(head) if head.count == 2));

        // 3. opsi wrote line 2 ("delivered": true) before Event::Landed: still one row (OnTheWay)
        //    until deliver() lands and transitions atomically to m3.
        let mut delivered = message("m3", &examiner, Kind::Reply, "2026-11-24T17:12:00Z");
        delivered.answers = Some("m2".into());
        delivered.text = "Stop for today".into();
        delivered.delivered = Some(true);
        let mut answered = ask.clone();
        answered.state = Some(AskState::Answered);
        let with_delivered = vec![results_msg.clone(), answered.clone(), delivered];
        assert_eq!(
            labels(&build(&with_delivered, true)),
            [
                "== Exam",
                "m1",
                "results",
                "m2",
                "on the way: Stop for today",
                "writing"
            ],
            "a delivered send logged before Event::Landed must not draw beside OnTheWay"
        );

        // 4. After Event::Landed clears sending and on_the_way: only m3 appears.
        let settled = build(&with_delivered, false);
        assert_eq!(labels(&settled), ["== Exam", "m1", "results", "m2", "m3"]);
        assert!(matches!(&settled[0], Row::Chapter(head) if head.count == 3));

        // 5. A refused send logged before Event::Landed never draws "writing" under "Not delivered";
        //    once Event::Landed clears sending, m3 shows alone without "writing".
        let mut refused = message("m3", &examiner, Kind::Reply, "2026-11-24T17:12:00Z");
        refused.answers = Some("m2".into());
        refused.text = "Stop for today".into();
        refused.delivered = Some(false);
        refused.reason = Some("the examiner is still working".into());
        let with_refused = vec![results_msg.clone(), ask.clone(), refused];
        assert_eq!(
            labels(&build(&with_refused, true)),
            [
                "== Exam",
                "m1",
                "results",
                "m2",
                "on the way: Stop for today",
                "writing"
            ]
        );
        assert_eq!(
            labels(&build(&with_refused, false)),
            ["== Exam", "m1", "results", "m2", "m3"]
        );

        // 6. If opsi stops while pending and Event::Landed clears sending, m3 shows unconfirmed.
        assert_eq!(
            labels(&build(&with_pending, false)),
            ["== Exam", "m1", "results", "m2", "m3"]
        );
    }

    #[test]
    fn sending_to_a_new_dean_or_from_home_hides_in_flight_until_landed() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let way = OnTheWay {
            to: Pin::NewDean,
            sent: crate::model::Boxed::words("Plan my week"),
            new_dean: true,
        };
        let sent = crate::model::Sent {
            after: None,
            since: at("2026-11-24T17:00:04Z"),
            to: Pin::NewDean,
            question: None,
            kind: Kind::Tell,
            text: "Plan my week".into(),
            files: Vec::new(),
        };
        let mut pending = message("m1", &dean, Kind::Tell, "2026-11-24T17:00:05Z");
        pending.text = "Plan my week".into();
        pending.delivered = None;

        // Pending first message to a newly opened dean: empty head + OnTheWay, never unconfirmed.
        let sessions = [dean.clone()];
        let recipient = Recipient::Session(dean.clone());
        let shown =
            crate::model::without_in_flight(std::slice::from_ref(&pending), &sessions, Some(&sent));
        let rows = thread(
            views(&shown, &sessions, None),
            Show {
                recipient: &recipient,
                sending: true,
                toggled: &HashSet::new(),
                days: 0,
                now: now(),
                stay: None,
                on_the_way: Some(&way),
            },
        )
        .rows;
        assert_eq!(
            labels(&rows),
            ["== Planning", "on the way: Plan my week", "writing"]
        );

        // Home's box (sending without OnTheWay) hides the message while pending and while
        // delivered-before-landing so text does not show in both the thread and the locked box.
        let mut delivered = pending.clone();
        delivered.delivered = Some(true);
        let shown = crate::model::without_in_flight(
            std::slice::from_ref(&delivered),
            &sessions,
            Some(&sent),
        );
        let rows = thread(
            views(&shown, &sessions, None),
            Show {
                recipient: &recipient,
                sending: true,
                toggled: &HashSet::new(),
                days: 0,
                now: now(),
                stay: None,
                on_the_way: None,
            },
        )
        .rows;
        assert_eq!(labels(&rows), ["== Planning", "writing"]);

        // Once sending clears, m1 appears once.
        let settled =
            crate::model::without_in_flight(std::slice::from_ref(&delivered), &sessions, None);
        let rows = thread(
            views(&settled, &sessions, None),
            Show {
                recipient: &recipient,
                sending: false,
                toggled: &HashSet::new(),
                days: 0,
                now: now(),
                stay: None,
                on_the_way: None,
            },
        )
        .rows;
        assert_eq!(labels(&rows), ["== Planning", "m1"]);
    }
}
