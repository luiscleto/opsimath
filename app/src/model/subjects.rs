//! The Subjects sheet: a subject's lessons by part with what each waits for, and an open
//! lesson with the evidence behind its level.

use chrono::{DateTime, Local};

use crate::views::{
    Evidence, Freshness, LogEntry, MapNode, MapTopic, Role, Session, StepKind, Today, find_node,
};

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

/// Starting a lesson's tutor from Home's subjects list, or going to one already open.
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

/// The live tutor session already open for `args`: a lesson tutor for
/// `["tutor", topic, node]`, or a subject-scoped tutor for `["tutor", topic]` or
/// `["tutor", topic, "--about", ...]`.
pub fn open_lesson_session<'a>(sessions: &'a [Session], args: &[String]) -> Option<&'a Session> {
    let (topic, node) = match args {
        [role, topic, node] if role == "tutor" && node != "--about" => {
            (topic.as_str(), Some(node.as_str()))
        }
        [role, topic] if role == "tutor" => (topic.as_str(), None),
        [role, topic, flag, ..] if role == "tutor" && flag == "--about" => (topic.as_str(), None),
        _ => return None,
    };
    sessions.iter().find(|s| {
        s.role == Role::Tutor && s.topic.as_deref() == Some(topic) && s.node.as_deref() == node
    })
}

/// The live subject-scoped tutor session open for `topic`, if any.
pub(super) fn open_subject_tutor<'a>(sessions: &'a [Session], topic: &str) -> Option<&'a Session> {
    sessions
        .iter()
        .find(|s| s.role == Role::Tutor && s.topic.as_deref() == Some(topic) && s.node.is_none())
}

/// How to open a review tutor on `topic/node_id` (`opsi start tutor <topic> --about <node>`).
fn go_over_start(topic: &str, node_id: &str, sessions: &[Session]) -> LessonStart {
    let live = open_subject_tutor(sessions, topic);
    LessonStart {
        args: vec![
            "tutor".into(),
            topic.into(),
            "--about".into(),
            node_id.into(),
        ],
        underway: live.is_some(),
        session: live.map(|s| s.id.clone()),
        blocked: live.and_then(Blocked::of),
    }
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
    pub capstone: bool,
    /// Its state in words: "confirmed · fading", "part project · worked through".
    pub standing: String,
    pub fading: bool,
    /// What it waits for: "next", "walkthrough ready", "walkthrough opens Thu 26 Nov".
    pub waits: String,
    /// It is the learner's to do now.
    pub now: bool,
}

impl Lesson {
    /// Short statuses sit beside `standing`; longer lines take the full row width below.
    pub fn waits_inline(&self) -> bool {
        !self.waits.is_empty() && self.waits.chars().count() <= 20 && !self.waits.contains(" · ")
    }
}

/// A subject's parts, each with its lessons.
pub fn parts(topic: &MapTopic, now: DateTime<Local>) -> Vec<Part> {
    topic
        .modules
        .iter()
        .map(|module| Part {
            title: module.title.clone(),
            lessons: module
                .nodes
                .iter()
                .map(|node| lesson(topic, node, now))
                .collect(),
        })
        .collect()
}

fn standing(node: &MapNode) -> (String, bool) {
    let mut parts: Vec<&str> = Vec::new();
    if node.capstone {
        parts.push("part project");
    }
    parts.push(level_words(node.level));
    if node.provisional {
        parts.push("placed, unconfirmed");
    }
    let freshness = node
        .freshness
        .and_then(Freshness::word)
        .or_else(|| node.stale.then_some("fading"));
    if let Some(word) = freshness {
        parts.push(word);
    }
    (parts.join(" · "), freshness.is_some())
}

fn lesson(topic: &MapTopic, node: &MapNode, now: DateTime<Local>) -> Lesson {
    let (standing, fading) = standing(node);
    let (waits, urgent) = waits(node, now);
    Lesson {
        key: format!("{}/{}", topic.name, node.id),
        title: node.title.clone(),
        capstone: node.capstone,
        standing,
        fading,
        waits,
        now: urgent,
    }
}

/// A lesson that has been worked through or confirmed.
pub(super) fn reached(node: &MapNode) -> bool {
    node.level >= 3
}

/// "Recoverable errors with Result and Custom error types".
fn titles(map: &[MapTopic], keys: &[String]) -> String {
    let names: Vec<String> = keys
        .iter()
        .map(|key| find_node(map, key).map_or(key.clone(), |n| n.title.clone()))
        .collect();
    join_and(&names)
}

fn waits(node: &MapNode, now: DateTime<Local>) -> (String, bool) {
    if node.appeal_open {
        return ("under appeal".into(), false);
    }
    if node.focus {
        return ("next".into(), true);
    }
    if node.gate_ready
        && node
            .annotation
            .as_deref()
            .is_none_or(|ann| ann == "gate_ready")
    {
        let label = if node.capstone {
            "walkthrough ready"
        } else {
            "exam open"
        };
        return (label.into(), true);
    }
    if let Some(opens) = node.gate_opens
        && node.level == 3
        && !node.gate_ready
        && opens > now.fixed_offset()
    {
        let day = opens.with_timezone(&Local).date_naive();
        let kind = if node.capstone { "walkthrough" } else { "exam" };
        return (format!("{kind} opens {}", on_day(day, now)), false);
    }
    (String::new(), false)
}

/// An open lesson on the Subjects sheet: its state, what it rests on, and the action to
/// go over it once worked through or confirmed.
#[derive(Debug, Clone, PartialEq)]
pub struct LessonDetail {
    pub title: String,
    /// "Ownership · walkthrough ready" or "Errors".
    pub summary: String,
    /// Its state in words, with a quiet freshness hint when fading or faded.
    pub standing: String,
    pub fading: bool,
    /// "Builds on Recoverable errors with Result."
    pub requires: Option<String>,
    /// Quiet action to open a review tutor on a worked-through or confirmed lesson.
    pub go_over: Option<LessonStart>,
    pub evidence: Vec<Line>,
}

/// One record behind a lesson's standing, newest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub date: String,
    pub what: String,
    pub how: String,
    /// The state it set, when it set one.
    pub level: String,
    /// It counted toward the standing.
    pub counted: bool,
}

/// The lesson `key` opened on the sheet, with its evidence from `log`.
pub fn detail(
    topic: &MapTopic,
    map: &[MapTopic],
    key: &str,
    log: &[LogEntry],
    sessions: &[Session],
    now: DateTime<Local>,
) -> Option<LessonDetail> {
    let node = topic.node(key)?;
    let module = topic
        .modules
        .iter()
        .find(|module| module.nodes.iter().any(|n| n.id == node.id))?;
    let (waiting, _) = waits(node, now);
    let summary = [Some(module.title.clone()), Some(waiting)]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let (standing, fading) = standing(node);
    let mut evidence: Vec<Line> = log
        .iter()
        .filter(|entry| entry.node == key && !entry.struck && !entry.void)
        .filter_map(|entry| line(entry, node.capstone, now))
        .collect();
    evidence.reverse();
    let requires =
        (!node.requires.is_empty()).then(|| format!("Builds on {}.", titles(map, &node.requires)));
    let go_over = reached(node).then(|| go_over_start(&topic.name, &node.id, sessions));
    Some(LessonDetail {
        title: node.title.clone(),
        summary,
        standing,
        fading,
        requires,
        go_over,
        evidence,
    })
}

fn line(entry: &LogEntry, capstone: bool, now: DateTime<Local>) -> Option<Line> {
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
        Evidence::Review => (
            outcome("Quick check", "confirmed"),
            format!("{who}{on_appeal}"),
        ),
        Evidence::Gate => (
            outcome(
                if capstone {
                    "Part project walkthrough"
                } else {
                    "Exam"
                },
                "confirmed",
            ),
            format!("{who}{on_appeal}"),
        ),
        Evidence::Teach => (
            outcome("Teach-back", "confirmed"),
            format!("{who}{on_appeal}"),
        ),
        Evidence::Override => (
            "Standing set by hand".to_string(),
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
    use crate::model::fixtures::{at, map_node, now, resume, rust_map, today};
    use crate::views::Role;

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
            keep_fresh: false,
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
    fn subjects_list_each_lesson_with_state_freshness_and_capstone() {
        let mut fading = map_node("r9.1", "Recoverable errors with Result", 4);
        fading.review_due = true;
        fading.stale = true;
        fading.freshness = Some(Freshness::Fading);
        let mut faded = map_node("r9.2", "Result and the ? operator", 4);
        faded.stale = true;
        faded.freshness = Some(Freshness::Faded);
        let mut cap = map_node("r9.3", "Errors part project", 3);
        cap.capstone = true;
        cap.gate_ready = true;
        let mut cap_soon = map_node("r9.4", "Later part project", 3);
        cap_soon.capstone = true;
        cap_soon.gate_opens = Some(at("2026-11-26T10:00:00Z"));
        let mut unreached = map_node("r9.5", "Errors in main", 0);
        unreached.unlocked = false;
        let map = rust_map(vec![fading, faded, cap, cap_soon, unreached]);
        let parts = parts(&map[0], now());
        assert_eq!(parts[0].title, "Errors");
        let lessons = &parts[0].lessons;
        assert_eq!(lessons[0].standing, "confirmed · fading");
        assert!(lessons[0].fading);
        assert_eq!(
            (lessons[0].waits.as_str(), lessons[0].now),
            ("", false),
            "review_due no longer crowds Subjects rows"
        );
        assert_eq!(lessons[1].standing, "confirmed · faded");
        assert!(lessons[1].fading);
        assert!(lessons[2].capstone);
        assert_eq!(lessons[2].standing, "part project · worked through");
        assert_eq!(
            (lessons[2].waits.as_str(), lessons[2].now),
            ("walkthrough ready", true)
        );
        assert_eq!(lessons[3].waits, "walkthrough opens Thu 26 Nov");
        assert_eq!(
            (lessons[4].standing.as_str(), lessons[4].waits.as_str()),
            ("not started", "")
        );
    }

    #[test]
    fn walkthrough_ready_is_hidden_when_annotation_suppresses_gate_ready() {
        let mut cap = map_node("r4.4", "Ownership capstone", 3);
        cap.capstone = true;
        cap.gate_ready = true;
        cap.gate_opens =
            Some(chrono::DateTime::parse_from_rfc3339("2026-11-23T12:00:00Z").unwrap());
        cap.freshness = Some(Freshness::Faded);
        cap.annotation = Some("stale".into());
        let map = rust_map(vec![cap]);
        let lessons = &parts(&map[0], now())[0].lessons;
        assert_eq!(lessons[0].waits, "");
        assert!(!lessons[0].now);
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
        let detail = detail(&map[0], &map, "rust/r9.1", &log, &[], now()).unwrap();
        assert_eq!(detail.summary, "Errors");
        assert_eq!(detail.standing, "confirmed");
        let go_over = detail
            .go_over
            .as_ref()
            .expect("confirmed lesson offers Go over");
        assert_eq!(go_over.args, ["tutor", "rust", "--about", "r9.1"]);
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
                    "in a lesson. Counts toward “in progress”, not “worked through”."
                ),
                ("Sun 1 Nov", "Placement check", "with the dean"),
            ]
        );
        assert!(
            detail.evidence[2].counted,
            "a pass with help still counts toward in progress"
        );
        assert_eq!(detail.evidence[3].level, "in progress");
        assert!(super::detail(&map[0], &map, "rust/r1.1", &log, &[], now()).is_none());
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
            let l = line(e, false, now()).unwrap();
            (l.what, l.how, l.counted)
        };
        assert_eq!(
            said(&lab),
            (
                "Lab done, with help".into(),
                "the checker's tests passed. Counts toward “in progress”, not “worked through”."
                    .into(),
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
                "Quick check set aside".into(),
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
    fn go_over_this_lesson_appears_only_for_worked_through_or_confirmed_lessons() {
        let mut first = map_node("r9.1", "Recoverable errors with Result", 2);
        first.due = None;
        let mut second = map_node("r9.2", "Result and the ? operator", 0);
        second.unlocked = false;
        second.requires = vec!["rust/r9.1".into()];
        second.waits_for = vec!["rust/r9.1".into()];
        let mut worked = map_node("r9.3", "Custom error types", 3);
        worked.freshness = Some(Freshness::Fading);
        let mut done = map_node("r9.4", "Errors part project", 4);
        done.capstone = true;
        done.provisional = true;
        let map = rust_map(vec![first, second, worked, done]);
        let lessons = &parts(&map[0], now())[0].lessons;
        assert_eq!(lessons[1].waits, "");
        assert_eq!(lessons[2].standing, "worked through · fading");
        assert_eq!(
            lessons[3].standing,
            "part project · confirmed · placed, unconfirmed"
        );

        let in_progress = detail(&map[0], &map, "rust/r9.1", &[], &[], now()).unwrap();
        assert_eq!(in_progress.go_over, None);
        let locked = detail(&map[0], &map, "rust/r9.2", &[], &[], now()).unwrap();
        assert_eq!(
            locked.requires.as_deref(),
            Some("Builds on Recoverable errors with Result.")
        );
        assert_eq!(locked.go_over, None);

        let mut review_tutor = crate::model::fixtures::tutor("t8", "2026-11-24T17:00:00Z");
        review_tutor.node = None;
        review_tutor.status = Some(crate::views::Status::Blocked);
        let worked_detail =
            detail(&map[0], &map, "rust/r9.3", &[], &[review_tutor], now()).unwrap();
        assert_eq!(worked_detail.standing, "worked through · fading");
        let go_over = worked_detail.go_over.unwrap();
        assert_eq!(go_over.args, ["tutor", "rust", "--about", "r9.3"]);
        assert_eq!(go_over.session.as_deref(), Some("t8"));
        assert!(go_over.blocked.is_some());
    }

    #[test]
    fn long_waits_lines_take_full_width_and_step_list_wraps() {
        let with_waits = |waits: &str| Lesson {
            key: "rust/r9.1".into(),
            title: "Result".into(),
            capstone: false,
            standing: "not started".into(),
            fading: false,
            waits: waits.into(),
            now: false,
        };
        assert!(!with_waits("").waits_inline());
        assert!(with_waits("next").waits_inline());
        assert!(with_waits("walkthrough ready").waits_inline());
        assert!(with_waits("exam open").waits_inline());
        assert!(with_waits("under appeal").waits_inline());
        assert!(!with_waits("walkthrough opens Thu 26 Nov").waits_inline());
        assert!(!with_waits("exam opens Thu 26 Nov").waits_inline());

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
    fn open_lesson_session_matches_lesson_and_subject_scoped_tutors() {
        let mut open_tutor = crate::model::fixtures::tutor("t4", "2026-11-24T17:00:00Z");
        open_tutor.node = Some("r9.1".into());
        let mut review_tutor = crate::model::fixtures::tutor("t5", "2026-11-24T17:10:00Z");
        review_tutor.node = None;
        let sessions = [open_tutor, review_tutor];
        assert_eq!(
            open_lesson_session(&sessions, &["tutor".into(), "rust".into(), "r9.1".into()])
                .map(|s| s.id.as_str()),
            Some("t4")
        );
        assert_eq!(
            open_lesson_session(&sessions, &["tutor".into(), "rust".into(), "r9.2".into()]),
            None
        );
        assert_eq!(
            open_lesson_session(
                &sessions,
                &[
                    "tutor".into(),
                    "rust".into(),
                    "--about".into(),
                    "r9.1".into()
                ]
            )
            .map(|s| s.id.as_str()),
            Some("t5")
        );
        assert_eq!(
            open_lesson_session(&sessions, &["tutor".into(), "rust".into()]).map(|s| s.id.as_str()),
            Some("t5")
        );
        assert_eq!(
            open_lesson_session(&sessions, &["dean".into(), "rust".into(), "r9.1".into()]),
            None
        );
    }
}
