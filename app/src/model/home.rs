//! The home page: where the learner left off in each subject, and the conversations open
//! now.

use std::collections::HashSet;

use chrono::{DateTime, Local};

use crate::views::{PastRun, Resume, Role, Session, Time, Today};

use super::Views;
use super::alerts::Blocked;
use super::chapters::{Chapter, Head, chapter_key, chapters, what_it_was};
use super::day::next_step;
use super::recipient::{Pin, Recipient};
use super::rows::{Place, Show};
use super::words::when_words;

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

/// A subject's resume note, with who wrote it and when, and its lines without list marks.
pub(super) fn note(resume: &Resume, now: DateTime<Local>) -> Note {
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
    /// The learner left words or files for it in the thread's box, not sent yet.
    pub draft: bool,
}

impl Conversation {
    /// How much was said: "nothing said yet" while it is open, and "nothing said" once it
    /// has `ended`.
    pub fn said(&self, ended: bool) -> String {
        match self.count {
            0 if ended => "nothing said".to_string(),
            0 => "nothing said yet".to_string(),
            n => super::words::message_count(n),
        }
    }
}

/// How many more ended conversations the home page lists at a time.
pub const ENDED_AT_ONCE: usize = 8;

/// The conversations the home page lists, and the ended ones behind a row.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversations {
    pub open: Vec<Conversation>,
    /// Some conversation has ended.
    pub earlier: bool,
    /// The newest of the ended ones, as many as were asked for.
    pub ended: Vec<Conversation>,
    /// More ended before the last of `ended`.
    pub older: bool,
    /// When the oldest run in `ended` began: the past runs read must reach it to name and
    /// date every one.
    pub reaches: Option<Time>,
    /// The ended ones are unfolded.
    pub unfolded: bool,
}

/// The sessions open now, the one that waits for the learner first, then the latest to
/// start or speak; and the `ended` newest of the runs that have ended, a dean's too, the
/// latest to end first. Only those listed are worked out.
pub fn conversations(views: Views, now: DateTime<Local>, ended: usize) -> Conversations {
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
            stay: None,
            on_the_way: None,
        },
        all: &all,
        offer: false,
        way_key: None,
    };
    let mut open: Vec<(bool, Time, Conversation)> = views
        .sessions
        .iter()
        .filter(|s| s.role.speaks())
        .map(|session| {
            let chapter = all.iter().find(|c| c.is_run(&session.id, session.run));
            let results = chapter.and_then(|c| place.results(c, true));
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
            let urgent = session.question.is_some() || blocked.is_some();
            let conversation = Conversation {
                key: head.key.clone(),
                what: what_it_was(&views, session.role, topic, node, results.as_ref(), true),
                who: head.who(),
                count: head.count,
                waiting: session.question.is_some() && blocked.is_none(),
                blocked,
                draft: false,
            };
            (urgent, latest, conversation)
        })
        .collect();
    open.sort_by_key(|(waiting, latest, _)| std::cmp::Reverse((*waiting, *latest)));
    let live = |c: &Chapter| {
        views
            .sessions
            .iter()
            .any(|s| s.role.speaks() && c.is_run(&s.id, s.run))
    };
    let open = open.into_iter().map(|(_, _, c)| c).collect();
    if ended == 0 {
        return Conversations {
            open,
            earlier: all.iter().any(|c| !live(c)),
            ended: vec![],
            older: false,
            reaches: None,
            unfolded: false,
        };
    }
    let mut closed: Vec<(Time, &Chapter)> = all
        .iter()
        .filter(|c| !live(c))
        .map(|c| (place.closed_at(c), c))
        .collect();
    closed.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let listed: Vec<(Time, &Chapter)> = closed.iter().take(ended).copied().collect();
    let reaches = listed.iter().map(|(_, chapter)| chapter.start()).min();
    let listed = listed
        .into_iter()
        .map(|(until, chapter)| {
            let results = place.results(chapter, false);
            let started = chapter.start().with_timezone(&Local).date_naive();
            let head = Head {
                key: chapter.key(),
                what: String::new(),
                role: chapter.role,
                at: Some(chapter.start()),
                day: (started < today).then_some(started),
                count: chapter.messages.len(),
                open: false,
                current: false,
                live: false,
                until: Some(until),
                follows: None,
            };
            Conversation {
                what: what_it_was(
                    &views,
                    chapter.role,
                    chapter.topic,
                    chapter.node,
                    results.as_ref(),
                    false,
                ),
                who: head.who(),
                count: head.count,
                key: head.key,
                waiting: false,
                blocked: None,
                draft: false,
            }
        })
        .collect();
    Conversations {
        open,
        earlier: !closed.is_empty(),
        ended: listed,
        older: closed.len() > ended,
        reaches,
        unfolded: true,
    }
}

impl Conversations {
    /// The list with each conversation whose key is in `keys` marked as holding a draft.
    pub fn with_drafts(mut self, keys: &[String]) -> Self {
        for c in self.open.iter_mut().chain(self.ended.iter_mut()) {
            c.draft = keys.contains(&c.key);
        }
        self
    }

    /// The list with the conversations `unsaid` gives first among the ended ones, while
    /// those are unfolded.
    pub fn with_unsaid(mut self, unsaid: Vec<Conversation>) -> Self {
        if unsaid.is_empty() {
            return self;
        }
        self.earlier = true;
        if self.unfolded {
            self.ended.splice(0..0, unsaid);
        }
        self
    }
}

/// The conversations that ended with nothing said, so no chapter lists them, but hold a
/// draft, `drafted`: listed, so their drafts can be opened.
pub fn unsaid(views: Views, drafted: &[Pin], now: DateTime<Local>) -> Vec<Conversation> {
    let all = chapters(&views);
    let today = now.date_naive();
    let unsaid = drafted.iter().filter_map(|pin| match pin {
        Pin::Run { id, run, role } => {
            let open = views.sessions.iter().any(|s| s.id == *id && s.run == *run);
            let said = all.iter().any(|c| c.is_run(id, *run));
            (!open && !said).then_some((id, *run, *role))
        }
        Pin::NewDean => None,
    });
    unsaid
        .map(|(id, run, role)| {
            let started = run.with_timezone(&Local).date_naive();
            let head = Head {
                key: chapter_key(id, run, false),
                what: String::new(),
                role,
                at: Some(run),
                day: (started < today).then_some(started),
                count: 0,
                open: false,
                current: false,
                live: false,
                until: None,
                follows: None,
            };
            Conversation {
                what: what_it_was(&views, role, None, None, None, false),
                who: format!("{} · ended", head.who()),
                count: 0,
                key: head.key,
                waiting: false,
                blocked: None,
                draft: true,
            }
        })
        .collect()
}

/// Whether a read of past runs names and dates every ended conversation listed: it reaches
/// back to `reaches`, or it came back short of `full`, so it holds every run there is.
pub fn past_covers(reaches: Option<Time>, past: &[PastRun], full: bool) -> bool {
    let Some(reaches) = reaches else {
        return true;
    };
    !full || past.iter().any(|run| run.run <= reaches)
}

/// The open session whose chapter `key` names, for pointing the box at it.
pub fn conversation_session<'a>(sessions: &'a [Session], key: &str) -> Option<&'a Session> {
    sessions
        .iter()
        .find(|s| s.role.speaks() && chapter_key(&s.id, s.run, false) == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{
        LESSON, at, exam_run, graded, lesson_step, message, now, past, resume, session, step,
        today, tutor, views,
    };
    use crate::views::{Graded, Kind, StepKind, StepStatus, Takes};

    #[test]
    fn a_conversation_that_ended_with_nothing_said_says_so_without_yet() {
        let tutor = tutor("t1", "2026-11-24T16:00:00Z");
        let drafted = [Pin::Run {
            id: tutor.id.clone(),
            run: tutor.run,
            role: Role::Tutor,
        }];
        let ended = unsaid(views(&[], &[], None), &drafted, now());
        let [ended] = ended.as_slice() else {
            panic!("{ended:?}");
        };
        assert_eq!(ended.said(true), "nothing said");
        assert_eq!(ended.said(false), "nothing said yet");
        let more = Conversation {
            count: 2,
            ..ended.clone()
        };
        assert_eq!(more.said(true), "2 messages");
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
            fading: 0,
            faded: 0,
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
        let list = conversations(views(&messages, &sessions, None), now(), 0);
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

        let lesson_key = list.open[0].key.clone();
        let marked = list.clone().with_drafts(std::slice::from_ref(&lesson_key));
        let drafts: Vec<bool> = marked.open.iter().map(|c| c.draft).collect();
        assert_eq!(drafts, [true, false, false], "the lesson holds a draft");

        let none = conversations(views(&messages[..1], &[], None), now(), 0);
        assert!(none.open.is_empty());
        assert!(none.earlier);
        let empty = conversations(views(&[], &[], None), now(), 0);
        assert!(!empty.earlier, "nothing was said yet");
    }

    #[test]
    fn the_earlier_conversations_are_the_ended_ones_newest_first_as_many_as_asked() {
        let old_dean = session("t4", Role::Dean, "2026-11-20T09:00:00Z");
        let lesson = tutor("t1", "2026-11-23T10:00:00Z");
        let exam = session("t2", Role::Examiner, "2026-11-24T08:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let mut struck = message("m6", &old_dean, Kind::Say, "2026-11-21T09:00:00Z");
        struck.struck = true;
        let messages = vec![
            message("m1", &old_dean, Kind::Say, "2026-11-20T09:05:00Z"),
            struck,
            message("m2", &lesson, Kind::Say, "2026-11-23T10:05:00Z"),
            message("m3", &lesson, Kind::Say, "2026-11-23T11:20:00Z"),
            message("m4", &exam, Kind::Say, "2026-11-24T08:30:00Z"),
            message("m5", &dean, Kind::Say, "2026-11-24T09:05:00Z"),
        ];
        let sessions = [dean];
        let seen = views(&messages, &sessions, None);
        let ended = |asked: usize| {
            let list = conversations(seen, now(), asked);
            let shown: Vec<(String, String, usize)> = list
                .ended
                .iter()
                .map(|c| (c.what.clone(), c.who.clone(), c.count))
                .collect();
            (shown, list.older)
        };
        let all = [
            ("Exam", "the examiner · 08:00 to 08:30 · ended", 1),
            (LESSON, "the tutor · Mon 23 Nov, 10:00 to 11:20 · ended", 2),
            (
                "Planning",
                "the dean · Fri 20 Nov, 09:00 to 09:05 · ended",
                1,
            ),
        ]
        .map(|(what, who, count)| (what.to_string(), who.to_string(), count));
        assert_eq!(
            ended(2),
            (all[..2].to_vec(), true),
            "the newest first, a dean's run among them; older ones behind a row"
        );
        assert_eq!(ended(10), (all.to_vec(), false), "struck words are not one");
        assert_eq!(ended(0), (vec![], false), "folded, nothing is worked out");
        assert_eq!(
            conversations(seen, now(), 10).ended[1].key,
            chapter_key("t1", at("2026-11-23T10:00:00Z"), false),
            "each opens its own chapter"
        );
        assert!(
            conversations(views(&messages[5..], &sessions, None), now(), 10)
                .ended
                .is_empty(),
            "the open dean is not an earlier conversation"
        );
    }

    #[test]
    fn listing_ended_conversations_asks_for_the_past_runs_that_name_them() {
        let old_dean = session("t4", Role::Dean, "2026-11-20T09:00:00Z");
        let exam = session("t2", Role::Examiner, "2026-11-24T08:00:00Z");
        let messages = vec![
            message("m1", &old_dean, Kind::Say, "2026-11-20T09:05:00Z"),
            message("m2", &exam, Kind::Say, "2026-11-24T08:30:00Z"),
        ];
        let seen = views(&messages, &[], None);
        assert_eq!(conversations(seen, now(), 1).reaches, Some(exam.run));
        let reaches = conversations(seen, now(), 10).reaches;
        assert_eq!(reaches, Some(old_dean.run), "the oldest run listed");
        assert_eq!(conversations(seen, now(), 0).reaches, None);
        let newest = [past("t2", Role::Examiner, "2026-11-24T08:00:00Z", vec![])];
        assert!(
            !past_covers(reaches, &newest, true),
            "a read that came back full and stops short of it"
        );
        assert!(
            past_covers(reaches, &newest, false),
            "a read that holds every run there is"
        );
        let both = [
            newest[0].clone(),
            past("t4", Role::Dean, "2026-11-20T09:00:00Z", vec![]),
        ];
        assert!(past_covers(reaches, &both, true));
        assert!(past_covers(None, &[], true), "nothing listed");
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
        let list = conversations(views(&messages, &sessions, Some(&plan)), now(), 0);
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
    fn a_blocked_conversation_quiets_its_waiting_accent_on_home() {
        let mut dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        dean.question = Some("m1".into());
        dean.status = Some(crate::views::Status::Blocked);
        let tutor = tutor("t1", "2026-11-24T10:00:00Z");
        let sessions = [tutor, dean];
        let list = conversations(views(&[], &sessions, None), now(), 0);
        assert_eq!(list.open[0].what, "Planning", "blocked still sorts first");
        assert!(list.open[0].blocked.is_some());
        assert!(
            !list.open[0].waiting,
            "the terminal notice owns the accent when blocked"
        );
    }

    #[test]
    fn home_conversation_count_excludes_a_pending_send_filtered_at_the_view_boundary() {
        use crate::model::recipient::{Pin, Recipient, Sent, without_in_flight};

        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        examiner.question = Some("m2".into());
        let results_msg = message("m1", &examiner, Kind::Say, "2026-11-24T17:10:00Z");
        let ask = message("m2", &examiner, Kind::Ask, "2026-11-24T17:11:00Z");
        let mut pending = message("m3", &examiner, Kind::Reply, "2026-11-24T17:12:00Z");
        pending.answers = Some("m2".into());
        pending.text = "Stop for today".into();
        pending.delivered = None;

        let sessions = [examiner.clone()];
        let raw = [results_msg, ask, pending];
        let sent = Sent {
            after: Some("m2".into()),
            since: at("2026-11-24T17:11:59Z"),
            to: Pin::from(&Recipient::Session(examiner)).unwrap(),
            question: Some("m2".into()),
            kind: Kind::Reply,
            text: "Stop for today".into(),
            files: Vec::new(),
        };
        let filtered = without_in_flight(&raw, &sessions, Some(&sent));
        let during = conversations(views(&filtered, &sessions, None), now(), 0);
        assert_eq!(during.open[0].count, 2);

        let settled = without_in_flight(&raw, &sessions, None);
        let after = conversations(views(&settled, &sessions, None), now(), 0);
        assert_eq!(after.open[0].count, 3);
    }

    #[test]
    fn live_examiner_conversation_uses_room_kind_instead_of_exam() {
        use crate::model::fixtures::{step, today};
        use crate::views::{StepKind, StepStatus};

        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let sessions = [examiner];

        let mut walk = step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r4.3"],
            Some(&["examiner"]),
        );
        walk.capstone = true;
        let walk_plan = today(vec![walk]);
        let list = conversations(views(&[], &sessions, Some(&walk_plan)), now(), 0);
        assert_eq!(list.open[0].what, "Part project walkthrough");

        let mut confirm = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.2"],
            Some(&["examiner"]),
        );
        confirm.capstone = true;
        let confirm_plan = today(vec![confirm]);
        let list = conversations(views(&[], &sessions, Some(&confirm_plan)), now(), 0);
        assert_eq!(list.open[0].what, "Finishing the part");

        let mut quick = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.1"],
            Some(&["examiner"]),
        );
        quick.optional = true;
        let quick_plan = today(vec![quick]);
        let list = conversations(views(&[], &sessions, Some(&quick_plan)), now(), 0);
        assert_eq!(list.open[0].what, "Quick check");
    }
}
