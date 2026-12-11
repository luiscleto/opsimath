//! `opsi today`: the day's plan, the resume notes, dated work coming up, and today's
//! grades.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::Deserialize;

use super::{Role, Time};

/// `opsi today --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Today {
    pub budget_minutes: u32,
    pub resumes: Vec<Resume>,
    pub focus: Vec<Focus>,
    pub upcoming: Vec<Upcoming>,
    #[serde(default)]
    pub coming_next: Vec<ComingNext>,
    #[serde(default)]
    pub reentry: Vec<String>,
    pub agenda: Vec<Step>,
    /// Node titles by `topic/node`.
    pub titles: BTreeMap<String, String>,
    pub topic_titles: BTreeMap<String, String>,
    #[serde(default)]
    pub held: Vec<Held>,
    pub channel: bool,
    /// New lessons begun today, which the daily limit counts.
    #[serde(default)]
    pub new_today: u32,
    /// Today's grades, and older ones that can still be appealed or were ruled today.
    #[serde(default)]
    pub results: Vec<GradedResult>,
}

impl Today {
    pub fn title<'a>(&'a self, node: &'a str) -> &'a str {
        self.titles.get(node).map(String::as_str).unwrap_or(node)
    }

    pub fn subject<'a>(&'a self, topic: &'a str) -> &'a str {
        self.topic_titles
            .get(topic)
            .map(String::as_str)
            .unwrap_or(topic)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Resume {
    pub topic: String,
    pub title: String,
    pub lines: Vec<String>,
    /// The role of the session that wrote it; none for a note opsi has no record of.
    #[serde(default)]
    pub role: Option<Role>,
    #[serde(default)]
    pub written: Option<Time>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Focus {
    Continue { node: String },
    Diagnostic { node: String, module: String },
}

impl Focus {
    pub fn node(&self) -> &str {
        match self {
            Focus::Continue { node } | Focus::Diagnostic { node, .. } => node,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpcomingKind {
    Review,
    Gate,
    Teach,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Upcoming {
    pub node: String,
    pub kind: UpcomingKind,
    pub opens: Time,
    #[serde(default)]
    pub capstone: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ComingNext {
    pub node: String,
    #[serde(default)]
    pub capstone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Reviews,
    Gate,
    Teach,
    Lesson,
    Diagnostic,
}

impl StepKind {
    pub fn examined(self) -> bool {
        matches!(self, StepKind::Reviews | StepKind::Gate | StepKind::Teach)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Done,
    Today,
    Beyond,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Step {
    pub kind: StepKind,
    pub status: StepStatus,
    pub minutes: u32,
    pub nodes: Vec<String>,
    #[serde(default)]
    pub topic: Option<String>,
    /// The arguments of `opsi start` that begin this step.
    #[serde(default)]
    pub start: Option<Vec<String>>,
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub daily_limit: bool,
    /// What the examiner session this step starts takes with it.
    #[serde(default)]
    pub takes: Option<Takes>,
    /// A tutor recap or requested review lesson.
    #[serde(default)]
    pub recap: bool,
    /// Due foundations folded into this lesson's cold warm-up.
    #[serde(default)]
    pub absorbed: usize,
    /// Weekly optional mixed check.
    #[serde(default)]
    pub optional: bool,
    /// A part capstone rather than a per-lesson exam.
    #[serde(default)]
    pub capstone: bool,
    /// For a lesson: how many sources it lists.
    #[serde(default)]
    pub sources: Option<usize>,
    /// For a lesson: whether it has a lab.
    #[serde(default)]
    pub has_lab: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Takes {
    #[serde(default)]
    pub reviews: usize,
    #[serde(default)]
    pub fading: usize,
    #[serde(default)]
    pub faded: usize,
    #[serde(default)]
    pub gates: usize,
    #[serde(default)]
    pub teach_checks: usize,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Held {
    pub topic: String,
    /// The day it comes back; none while it waits for `opsi topic resume`.
    #[serde(default)]
    pub until: Option<NaiveDate>,
}

/// What an examiner grades.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Graded {
    Review,
    Gate,
    Teach,
}

impl Graded {
    pub fn name(self) -> &'static str {
        match self {
            Graded::Review => "review",
            Graded::Gate => "exam",
            Graded::Teach => "teach-back",
        }
    }
}

/// One grade of `today`'s `results`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GradedResult {
    pub node: String,
    pub kind: Graded,
    /// As graded, before any ruling.
    pub passed: bool,
    pub at: Time,
    /// The session that graded it.
    pub session: String,
    /// `open`, or the dean's ruling: `upheld`, `regraded` or `set-aside`.
    #[serde(default)]
    pub appeal: Option<String>,
    /// The dean's reason, once ruled.
    #[serde(default)]
    pub reason: Option<String>,
    pub appealable: bool,
    /// The grader's note.
    #[serde(default)]
    pub note: Option<String>,
    /// The lesson's level just before and after it, as it counts now.
    #[serde(default)]
    pub level_before: Option<u8>,
    #[serde(default)]
    pub level_after: Option<u8>,
    /// What examines the lesson next, when this is its latest result.
    #[serde(default)]
    pub next: Option<NextExam>,
}

/// What brings a lesson's examination back: `after` is `date`, with `kind` and `opens`;
/// `level`, with `kind` and `level`; or `ruling`. Kept as text, so a kind the app does not
/// know reads as nothing rather than failing the whole view.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NextExam {
    pub after: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub opens: Option<Time>,
    #[serde(default)]
    pub level: Option<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::parse;

    #[test]
    fn today_reads_the_agenda_and_the_notes() {
        let json = r#"{
          "budget_minutes": 45, "resumes": [{"topic":"rust","title":"Rust","lines":["Reached 'can follow along'."]}],
          "reviews": [], "review_minutes": 0, "reviews_left": 0, "gates": [], "teach_checks": [],
          "focus": [{"kind":"diagnostic","node":"go/g3.1","module":"go/g3"},{"kind":"continue","node":"rust/r9.2"}],
          "new_today": 0, "new_per_day": 4, "warnings": [], "warning_items": [],
          "upcoming": [{"node":"rust/r9.1","kind":"review","opens":"2026-12-01T09:00:00+00:00"}],
          "agenda": [
            {"kind":"gate","status":"today","minutes":10,"nodes":["rust/r9.1"],"topic":"rust","start":["examiner"],"started":false,"daily_limit":false},
            {"kind":"reviews","status":"today","minutes":5,"nodes":["rust/r8.1","go/g1.1"],"topic":null,"start":null,"started":false,"daily_limit":false},
            {"kind":"lesson","status":"beyond","minutes":30,"nodes":["rust/r9.2"],"topic":"rust","start":["tutor","rust","r9.2"],"started":false,"daily_limit":false}
          ],
          "minutes_done": 0, "titles": {"rust/r9.2":"Result and the ? operator"},
          "held": [], "topic_titles": {"go":"Go","rust":"Rust"}, "channel": true,
          "appeals": [], "results": []
        }"#;
        let today: Today = parse("today", json).unwrap();
        assert_eq!(today.budget_minutes, 45);
        assert_eq!(today.resumes[0].lines.len(), 1);
        assert_eq!(today.focus[0].node(), "go/g3.1");
        assert_eq!(today.agenda[1].start, None);
        assert_eq!(
            today.agenda[2].start.as_deref(),
            Some(&["tutor".to_string(), "rust".into(), "r9.2".into()][..])
        );
        assert_eq!(today.title("rust/r9.2"), "Result and the ? operator");
        assert_eq!(today.title("rust/r9.1"), "rust/r9.1");
        assert_eq!(today.subject("go"), "Go");
        assert_eq!(today.upcoming[0].kind, UpcomingKind::Review);
    }

    #[test]
    fn todays_results_read_with_their_appeal() {
        let json = r#"{"budget_minutes": 45, "resumes": [], "focus": [], "upcoming": [], "agenda": [],
          "titles": {}, "topic_titles": {}, "channel": true,
          "results": [
            {"node": "rust/r4.1", "kind": "review", "grade": "good", "passed": true, "at": "2026-11-24T13:18:22Z", "session": "t2", "appeal": null, "reason": null, "ruled": null, "ruled_by": null, "appealable": false},
            {"node": "rust/r9.1", "kind": "gate", "grade": "again", "passed": false, "at": "2026-11-24T13:24:30Z", "session": "t2", "appeal": "upheld", "reason": "Fair.", "ruled": null, "ruled_by": null, "appealable": false}
          ]}"#;
        let today: Today = parse("today", json).unwrap();
        assert_eq!(today.results.len(), 2);
        assert!(today.results[0].passed);
        assert_eq!(today.results[1].kind, Graded::Gate);
        assert_eq!(today.results[1].appeal.as_deref(), Some("upheld"));
        assert_eq!(Graded::Gate.name(), "exam");
    }

    #[test]
    fn today_reads_journey_fields_and_defaults_them_when_absent() {
        let json = r#"{
          "budget_minutes": 45, "resumes": [], "focus": [],
          "upcoming": [{"node": "rust/r1.4", "kind": "gate", "opens": "2026-12-01T09:00:00Z", "capstone": true}],
          "coming_next": [{"node": "rust/r2.1"}, {"node": "rust/r2.4", "capstone": true}],
          "reentry": ["rust"],
          "agenda": [
            {"kind":"lesson","status":"today","minutes":15,"nodes":["rust/r1.1","rust/r1.2"],"topic":"rust","start":["tutor","rust","--about","r1.1","r1.2"],"recap":true},
            {"kind":"lesson","status":"today","minutes":30,"nodes":["rust/r1.3"],"topic":"rust","start":["tutor","rust","r1.3"],"absorbed":2},
            {"kind":"gate","status":"today","minutes":10,"nodes":["rust/r1.4"],"topic":"rust","start":["examiner"],"capstone":true},
            {"kind":"reviews","status":"beyond","minutes":6,"nodes":["rust/r1.2"],"topic":null,"start":null,"optional":true,"takes":{"reviews":1,"fading":1,"faded":0,"gates":0,"teach_checks":0}}
          ],
          "titles": {}, "topic_titles": {"rust": "Rust"}, "channel": true
        }"#;
        let today: Today = parse("today", json).unwrap();
        assert!(today.upcoming[0].capstone);
        assert_eq!(today.coming_next.len(), 2);
        assert!(!today.coming_next[0].capstone);
        assert!(today.coming_next[1].capstone);
        assert_eq!(today.reentry, ["rust"]);
        assert!(today.agenda[0].recap);
        assert_eq!(today.agenda[1].absorbed, 2);
        assert!(today.agenda[2].capstone);
        assert!(today.agenda[3].optional);
        assert_eq!(today.agenda[3].takes.unwrap().fading, 1);
    }
}
