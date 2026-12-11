//! The Subjects sheet: a subject's lessons by part with what each waits for, and an open
//! lesson with the evidence behind its level.

use chrono::{DateTime, Local};

use crate::views::{
    Evidence, LogEntry, MapNode, MapTopic, Role, Session, StepKind, Today, find_node,
};

use super::Views;
use super::alerts::Blocked;
use super::home::{Note, note};
use super::results::ruling_words;
use super::words::{join_and, level_words, on_day};

/// Below this sheet width, Subjects shows one column at a time (list or lesson).
pub const ONE_COLUMN_BELOW: f32 = 900.;

/// The Subjects sheet covers the full window, inset on left and right.
pub fn sheet_width(viewport: f32, inset: f32) -> f32 {
    (viewport - 2. * inset).max(0.)
}

pub fn single_column(sheet_width: f32) -> bool {
    sheet_width < ONE_COLUMN_BELOW
}

/// The Subjects sheet for a subject with no lessons: the note from its last session, when
/// it has one.
#[derive(Debug, Clone, PartialEq)]
pub struct NoLessons {
    pub note: Option<Note>,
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
    Some(NoLessons { note })
}

/// One part of a subject on the Subjects sheet, with its lessons.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub title: String,
    pub lessons: Vec<Lesson>,
}

/// Steps one item backward (`delta < 0`) or forward (`delta >= 0`) in a list of `len`
/// items, wrapping around at either end.
pub fn step_list(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let step = if delta < 0 { len - 1 } else { 1 };
    Some(match current {
        Some(i) if i < len => (i + step) % len,
        _ if delta < 0 => len - 1,
        _ => 0,
    })
}

/// Starting a lesson's tutor from a row in Subjects or Home, or going to one already open.
#[derive(Debug, Clone, PartialEq)]
pub struct LessonStart {
    /// Arguments of `opsi start`: `["tutor", topic, node]`.
    pub args: Vec<String>,
    /// The lesson is already under way: its tutor is open or it was begun today.
    pub underway: bool,
    /// The id of a live tutor session already open on this lesson, if any.
    pub session: Option<String>,
    /// That live session waits on a prompt in its own terminal.
    pub blocked: Option<Blocked>,
}

/// The live tutor session already open for `args` (`["tutor", topic, node]`), if any.
pub fn open_lesson_session<'a>(sessions: &'a [Session], args: &[String]) -> Option<&'a Session> {
    let [role, topic, node] = args else {
        return None;
    };
    if role != "tutor" {
        return None;
    }
    sessions.iter().find(|s| {
        s.role == Role::Tutor
            && s.topic.as_deref() == Some(topic.as_str())
            && s.node.as_deref() == Some(node.as_str())
    })
}

/// How to start `topic/node_id` as a tutor lesson, noting if one is already under way.
pub(super) fn lesson_start(
    topic: &str,
    node_id: &str,
    today: Option<&Today>,
    sessions: &[Session],
) -> LessonStart {
    let key = format!("{topic}/{node_id}");
    let live = sessions.iter().find(|s| {
        s.role == Role::Tutor
            && s.topic.as_deref() == Some(topic)
            && s.node.as_deref() == Some(node_id)
    });
    let started_today = today.is_some_and(|t| {
        t.agenda.iter().any(|step| {
            step.kind == StepKind::Lesson
                && step.started
                && step.nodes.first().map(String::as_str) == Some(key.as_str())
        })
    });
    LessonStart {
        args: vec!["tutor".into(), topic.into(), node_id.into()],
        underway: live.is_some() || started_today,
        session: live.map(|s| s.id.clone()),
        blocked: live.and_then(Blocked::of),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lesson {
    pub key: String,
    pub title: String,
    pub level: u8,
    /// Its level in words: "can do alone · fading".
    pub standing: String,
    pub fading: bool,
    /// What it waits for or builds on: "review due", "exam opens Tue 24 Nov", "builds on ...".
    pub waits: String,
    /// It is the learner's to do now.
    pub now: bool,
    /// How to start this lesson from its row; none when the subject is on hold.
    pub start: Option<LessonStart>,
}

impl Lesson {
    /// Short statuses sit beside `standing`; longer lines take the full row width below.
    pub fn waits_inline(&self) -> bool {
        !self.waits.is_empty()
            && self.waits.chars().count() <= 16
            && !self.waits.starts_with("builds on ")
            && !self.waits.contains(" · ")
    }
}

/// A subject's parts, each with its lessons.
pub fn parts(topic: &MapTopic, views: &Views, now: DateTime<Local>) -> Vec<Part> {
    let held = views
        .today
        .is_some_and(|t| t.held.iter().any(|h| h.topic == topic.name));
    topic
        .modules
        .iter()
        .map(|module| Part {
            title: module.title.clone(),
            lessons: module
                .nodes
                .iter()
                .map(|node| lesson(topic, node, views, held, now))
                .collect(),
        })
        .collect()
}

fn lesson(
    topic: &MapTopic,
    node: &MapNode,
    views: &Views,
    held: bool,
    now: DateTime<Local>,
) -> Lesson {
    let mut standing = if node.provisional {
        format!("{} · placed, unconfirmed", level_words(node.level))
    } else {
        level_words(node.level).to_string()
    };
    if node.stale {
        standing.push_str(" · fading");
    }
    let (waits, urgent) = waits(topic, node, views.map, now);
    Lesson {
        key: format!("{}/{}", topic.name, node.id),
        title: node.title.clone(),
        level: node.level,
        standing,
        fading: node.stale,
        waits,
        now: urgent,
        start: (!held).then(|| lesson_start(&topic.name, &node.id, views.today, views.sessions)),
    }
}

/// The level the subject aims for, and the lesson is at or past it.
pub(super) fn at_target(topic: &MapTopic, node: &MapNode) -> bool {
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
    let unmet: Vec<String> = if !node.waits_for.is_empty() {
        node.waits_for.clone()
    } else if node.level == 0 {
        node.requires
            .iter()
            .filter(|req| find_node(map, req).is_none_or(|n| n.level < 3))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    if !unmet.is_empty() {
        return (format!("builds on {}", titles(map, &unmet)), false);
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

/// The lesson `key` opened on the sheet, with its evidence from `log`.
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
    let outcome = |what: &str, positive: &str| match (set_aside, passed) {
        (true, _) => format!("{what} set aside"),
        (false, true) => format!("{what} {positive}{help}"),
        (false, false) => format!("{what}: needs another look{help}"),
    };
    let grader = entry.by.split(',').next().unwrap_or("").trim();
    let who = match grader {
        "learner" => "recorded by you".to_string(),
        "tutor" => "in a lesson".to_string(),
        "examiner" => "independent check".to_string(),
        other if !other.is_empty() => format!("with the {other}"),
        _ => String::new(),
    };
    let on_appeal = match entry.appeal.as_deref() {
        Some("open") => ", under appeal",
        Some("regraded") => ", confirmed on appeal",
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
        Evidence::Diagnostic => ("Placement check".to_string(), who),
        Evidence::Lesson if grader == "learner" => ("Lesson".to_string(), who),
        Evidence::Lesson => (format!("Lesson with the {grader}"), String::new()),
        Evidence::Practice if entry.assisted => (outcome("Practice", "done"), who),
        Evidence::Practice => (outcome("Practice", "done"), format!("{who}, without help")),
        Evidence::Lab if entry.by.contains("machine") => {
            (outcome("Lab", "done"), checked.to_string())
        }
        Evidence::Lab => (outcome("Lab", "done"), who),
        Evidence::Review => (outcome("Review", "confirmed"), format!("{who}{on_appeal}")),
        Evidence::Gate => (outcome("Exam", "confirmed"), format!("{who}{on_appeal}")),
        Evidence::Teach => (
            outcome("Teach-back", "confirmed"),
            format!("{who}{on_appeal}"),
        ),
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
            "{how}. Counts toward “{}”, not “{}”.",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{at, map_node, now, resume, rust_map, today, views};
    use crate::model::{Views, day};
    use crate::views::Role;
    use chrono::NaiveDate;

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

    #[test]
    fn a_subject_with_no_lessons_shows_its_note_instead_of_a_list() {
        let empty = MapTopic {
            name: "chem".into(),
            title: "Chemistry".into(),
            modules: vec![],
            target_level: Some(4),
        };
        let mut plan = today(vec![]);
        assert_eq!(
            no_lessons(&empty, Some(&plan), now()),
            Some(NoLessons { note: None })
        );
        plan.resumes = vec![resume(
            "chem",
            "Chemistry",
            "2026-11-24T09:00:00Z",
            Role::Dean,
        )];
        let shown = no_lessons(&empty, Some(&plan), now()).unwrap();
        let note = shown.note.unwrap();
        assert_eq!(note.lines, ["Where Chemistry stands."]);
        assert!(
            note.from.as_deref().unwrap().starts_with("from the dean, "),
            "{:?}",
            note.from
        );
        assert_eq!(
            no_lessons(&empty, None, now()),
            Some(NoLessons { note: None }),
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
        let seen = Views {
            map: &map,
            ..views(&[], &[], None)
        };
        let parts = parts(&map[0], &seen, now());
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
            ("not started", "")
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
                ("today", "Exam confirmed", "independent check"),
                ("Wed 4 Nov", "Lab done", "the checker's tests passed"),
                (
                    "Mon 2 Nov",
                    "Practice done, with help",
                    "in a lesson. Counts toward “can follow along”, not “can do with help”."
                ),
                ("Sun 1 Nov", "Placement check", "with the dean"),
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
                "Lab done, with help".into(),
                "the checker's tests passed. Counts toward “can follow along”, not “can do with help”.".into(),
                true
            )
        );
        assert_eq!(
            said(&failed),
            (
                "Practice: needs another look, with help".into(),
                "in a lesson".into(),
                true
            )
        );
        assert_eq!(
            said(&regraded),
            (
                "Exam confirmed".into(),
                "independent check, confirmed on appeal".into(),
                true
            )
        );
        assert_eq!(
            said(&aside),
            (
                "Review set aside".into(),
                "independent check, set aside on appeal".into(),
                false
            )
        );
        assert_eq!(
            said(&open),
            (
                "Exam: needs another look".into(),
                "independent check, under appeal".into(),
                true
            )
        );
        assert_eq!(
            said(&by_hand),
            (
                "Practice done".into(),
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
        let seen = Views {
            map: &map,
            ..views(&[], &[], None)
        };
        let lessons = &parts(&map[0], &seen, now())[0].lessons;
        assert_eq!(lessons[1].waits, "builds on Recoverable errors with Result");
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
        let seen = Views {
            map: &map,
            ..views(&[], &[], None)
        };
        assert_eq!(
            parts(&map[0], &seen, now())[0].lessons[0].waits,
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
    fn long_waits_lines_take_full_width_and_step_list_wraps() {
        let with_waits = |waits: &str| Lesson {
            key: "rust/r9.1".into(),
            title: "Result".into(),
            level: 0,
            standing: "not started".into(),
            fading: false,
            waits: waits.into(),
            now: false,
            start: None,
        };
        assert!(!with_waits("").waits_inline());
        assert!(with_waits("next").waits_inline());
        assert!(with_waits("exam open").waits_inline());
        assert!(with_waits("review due").waits_inline());
        assert!(with_waits("under appeal").waits_inline());
        assert!(with_waits("at your target").waits_inline());
        assert!(
            with_waits("at your target…").waits_inline(),
            "15 characters (17 bytes in UTF-8) still fits inline"
        );
        assert!(!with_waits("exam opens Thu 26 Nov").waits_inline());
        assert!(!with_waits("review opens Tue 1 Dec").waits_inline());
        assert!(!with_waits("at your target · review opens Tue 1 Dec").waits_inline());
        assert!(!with_waits("builds on Recoverable errors with Result").waits_inline());
        assert!(!with_waits("builds on X").waits_inline());

        assert_eq!(step_list(None, 0, 1), None);
        assert_eq!(step_list(None, 3, 1), Some(0));
        assert_eq!(step_list(None, 3, -1), Some(2));
        assert_eq!(step_list(Some(0), 3, -1), Some(2));
        assert_eq!(step_list(Some(2), 3, 1), Some(0));
        assert_eq!(step_list(Some(1), 3, 1), Some(2));
    }

    #[test]
    fn subjects_sheet_width_comes_from_the_window_alone() {
        assert_eq!(sheet_width(1280., 14.), 1252.);
        assert!(!single_column(sheet_width(1280., 14.)));
        assert_eq!(sheet_width(900., 14.), 872.);
        assert!(single_column(sheet_width(900., 14.)));
        assert!(single_column(899.));
        assert!(!single_column(900.));
        assert_eq!(sheet_width(20., 14.), 0.);
    }

    #[test]
    fn every_lesson_of_an_unheld_subject_can_be_started_and_nothing_says_locked() {
        let mut first = map_node("r9.1", "Shared and mutable references", 2);
        first.due = None;
        let mut second = map_node("r9.2", "Result and the ? operator", 0);
        second.unlocked = false;
        second.requires = vec!["rust/r9.1".into()];
        second.waits_for = vec!["rust/r9.1".into()];
        let mut third = map_node("r9.3", "Custom error types", 4);
        third.unlocked = false;
        let map = rust_map(vec![first, second, third]);
        let mut step = crate::model::fixtures::lesson_step();
        step.started = true;
        let plan = today(vec![step]);
        let mut open_tutor = crate::model::fixtures::tutor("t4", "2026-11-24T17:00:00Z");
        open_tutor.node = Some("r9.1".into());
        open_tutor.status = Some(crate::views::Status::Blocked);
        let sessions = [open_tutor.clone()];
        let seen = Views {
            map: &map,
            ..views(&[], &sessions, Some(&plan))
        };
        let lessons = &parts(&map[0], &seen, now())[0].lessons;

        // Lesson with a live tutor session is under way, names the session, and carries its blocked mark.
        let s0 = lessons[0].start.as_ref().unwrap();
        assert_eq!(s0.args, ["tutor", "rust", "r9.1"]);
        assert!(s0.underway);
        assert_eq!(s0.session.as_deref(), Some("t4"));
        assert!(s0.blocked.is_some());

        // Lesson whose earlier lessons are not done shows "builds on ..." and can still be started.
        assert_eq!(lessons[1].waits, "builds on Shared and mutable references");
        assert!(!lessons[1].waits_inline());
        let s1 = lessons[1].start.as_ref().unwrap();
        assert_eq!(s1.args, ["tutor", "rust", "r9.2"]);
        assert!(s1.underway, "started today in the plan");
        assert_eq!(s1.session, None);

        // Lesson marked !unlocked with no waits_for never says "locked" and can still be started.
        assert_ne!(lessons[2].waits, "locked");
        let s2 = lessons[2].start.as_ref().unwrap();
        assert_eq!(s2.args, ["tutor", "rust", "r9.3"]);
        assert!(!s2.underway);

        // open_lesson_session finds the live tutor for its lesson args and ignores other roles.
        assert_eq!(
            open_lesson_session(&sessions, &s0.args).map(|s| s.id.as_str()),
            Some("t4")
        );
        assert_eq!(open_lesson_session(&sessions, &s1.args), None);
        assert_eq!(
            open_lesson_session(&sessions, &["dean".into(), "rust".into(), "r9.1".into()]),
            None
        );

        // A held subject offers no Start on any lesson row.
        let mut held_plan = plan.clone();
        held_plan.held.push(crate::views::Held {
            topic: "rust".into(),
            until: None,
        });
        let held_seen = Views {
            map: &map,
            ..views(&[], &sessions, Some(&held_plan))
        };
        assert!(
            parts(&map[0], &held_seen, now())[0]
                .lessons
                .iter()
                .all(|l| l.start.is_none())
        );
    }
}
