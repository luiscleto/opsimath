//! The `--json` views of `opsi` the app reads, as types. Fields the app does not show are
//! left out; serde skips them.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::Deserialize;

pub type Time = DateTime<FixedOffset>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Dean,
    Tutor,
    Examiner,
    #[serde(other)]
    Other,
}

impl Role {
    /// The sessions the learner talks to. Builders and scouts work without them.
    pub fn speaks(self) -> bool {
        self != Role::Other
    }

    pub fn name(self) -> &'static str {
        match self {
            Role::Dean => "dean",
            Role::Tutor => "tutor",
            Role::Examiner => "examiner",
            Role::Other => "session",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Dean => "Dean",
            Role::Tutor => "Tutor",
            Role::Examiner => "Examiner",
            Role::Other => "Session",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Say,
    Ask,
    Reply,
    Tell,
    Poke,
}

impl Kind {
    pub fn by_learner(self) -> bool {
        matches!(self, Kind::Reply | Kind::Tell)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskState {
    Open,
    Answered,
    Superseded,
    #[serde(other)]
    Closed,
}

/// One line of `opsi messages --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Message {
    pub id: String,
    pub ts: Time,
    pub session: String,
    pub role: Role,
    pub kind: Kind,
    pub text: String,
    #[serde(default)]
    pub delivered: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub state: Option<AskState>,
    #[serde(default)]
    pub run: Option<Time>,
    #[serde(default)]
    pub struck: bool,
}

impl Message {
    pub fn is_open_question(&self) -> bool {
        self.kind == Kind::Ask && self.state == Some(AskState::Open) && !self.struck
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Working,
    Idle,
    Blocked,
    Done,
    #[serde(other)]
    Unknown,
}

/// One live session of `opsi sessions --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Session {
    pub id: String,
    pub role: Role,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub node: Option<String>,
    pub started: Time,
    #[serde(default)]
    pub status: Option<Status>,
    /// The id of the question it waits on the learner for.
    #[serde(default)]
    pub question: Option<String>,
    pub run: Time,
}

impl Session {
    pub fn working(&self) -> bool {
        self.status == Some(Status::Working)
    }
}

/// `opsi today --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Today {
    pub budget_minutes: u32,
    pub resumes: Vec<Resume>,
    pub focus: Vec<Focus>,
    pub upcoming: Vec<Upcoming>,
    pub agenda: Vec<Step>,
    /// Node titles by `topic/node`.
    pub titles: BTreeMap<String, String>,
    pub topic_titles: BTreeMap<String, String>,
    #[serde(default)]
    pub held: Vec<Held>,
    pub channel: bool,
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
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Held {
    pub topic: String,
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
}

/// One subject of `opsi map --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MapTopic {
    pub name: String,
    pub title: String,
    pub modules: Vec<MapModule>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MapModule {
    pub id: String,
    pub title: String,
    pub nodes: Vec<MapNode>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MapNode {
    pub id: String,
    pub title: String,
    pub level: u8,
    pub provisional: bool,
    /// The day its next review opens.
    #[serde(default)]
    pub due: Option<NaiveDate>,
    pub review_due: bool,
    /// How likely it is recalled now, 0 to 1.
    #[serde(default)]
    pub retrievability: Option<f64>,
    /// Fading: its recall is low.
    pub stale: bool,
    /// When its exam opens, for a lesson at level 3.
    #[serde(default)]
    pub gate_opens: Option<Time>,
    pub gate_ready: bool,
    pub unlocked: bool,
    /// The subject's next lesson.
    pub focus: bool,
    pub appeal_open: bool,
}

impl MapTopic {
    /// The lesson `topic/node`, if this subject holds it.
    pub fn node(&self, key: &str) -> Option<&MapNode> {
        let (topic, id) = key.split_once('/')?;
        if topic != self.name {
            return None;
        }
        self.modules
            .iter()
            .flat_map(|module| &module.nodes)
            .find(|node| node.id == id)
    }
}

/// The lesson `topic/node` in any subject of the map.
pub fn find_node<'a>(map: &'a [MapTopic], key: &str) -> Option<&'a MapNode> {
    map.iter().find_map(|topic| topic.node(key))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    Diagnostic,
    Lesson,
    Practice,
    Lab,
    Review,
    Gate,
    Teach,
    Override,
    Appeal,
    Ruling,
    #[serde(other)]
    Other,
}

/// One record of `opsi log --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LogEntry {
    pub ts: Time,
    pub node: String,
    pub kind: Evidence,
    #[serde(default)]
    pub grade: Option<String>,
    #[serde(default)]
    pub level: Option<u8>,
    pub assisted: bool,
    /// The role that recorded it, such as "examiner" or "tutor, machine-checked".
    pub by: String,
    pub session: String,
    #[serde(default)]
    pub note: Option<String>,
    /// For a ruling: upheld, regraded or set-aside.
    #[serde(default)]
    pub ruling: Option<String>,
    #[serde(default)]
    pub struck: bool,
    #[serde(default)]
    pub void: bool,
}

impl LogEntry {
    /// A grade that is not `again`. Records without a grade pass nothing.
    pub fn passed(&self) -> bool {
        self.grade.as_deref().is_some_and(|grade| grade != "again")
    }
}

/// One lesson's sources, from `opsi resources --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Reading {
    pub node: String,
    pub items: Vec<Source>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Source {
    pub text: String,
    #[serde(default)]
    pub url: Option<String>,
}

/// What `opsi reply --json` and `opsi tell --json` answer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Delivery {
    pub delivered: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// What `opsi start --json` answers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Started {
    #[serde(default)]
    pub id: Option<String>,
    pub started: bool,
    pub shown: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

pub fn parse<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Result<T> {
    serde_json::from_str(json).with_context(|| format!("reading what `opsi {what}` printed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_read_with_their_state_and_outcome() {
        let json = r#"[
          {"id":"m1","ts":"2026-11-24T12:14:17Z","session":"t5","role":"dean","kind":"say","text":"Your plan.","run":"2026-11-24T12:12:17Z"},
          {"id":"m2","ts":"2026-11-24T12:33:17Z","session":"t1","role":"tutor","topic":"rust","node":"r9.2","kind":"ask","text":"What?","state":"open","run":"2026-11-24T12:27:17Z"},
          {"id":"m3","ts":"2026-11-24T12:34:17Z","session":"t1","role":"tutor","kind":"reply","text":"A Result.","answers":"m2","delivered":false,"reason":"the tutor is still working"},
          {"id":"m4","ts":"2026-11-24T12:35:17Z","session":"b1","role":"builder","kind":"say","text":"Lab ready.","struck":true}
        ]"#;
        let messages: Vec<Message> = parse("messages", json).unwrap();
        assert_eq!(messages.len(), 4);
        assert!(messages[1].is_open_question());
        assert_eq!(messages[2].delivered, Some(false));
        assert_eq!(
            messages[2].reason.as_deref(),
            Some("the tutor is still working")
        );
        assert_eq!(messages[2].run, None);
        assert_eq!(messages[3].role, Role::Other);
        assert!(messages[3].struck);
        assert!(!messages[0].struck);
    }

    #[test]
    fn sessions_read_with_status_and_question() {
        let json = r#"[
          {"id":"t5","name":"opsi-dean","role":"dean","topic":null,"node":null,"started":"2026-11-24T12:12:17Z","status":"idle","where":null,"question":null,"run":"2026-11-24T12:12:17Z"},
          {"id":"t1","name":"opsi-tutor-rust","role":"tutor","topic":"rust","node":"r9.2","started":"2026-11-24T12:27:17Z","status":"working","question":"m7","run":"2026-11-24T12:27:17Z"},
          {"id":"t2","name":"opsi-scout","role":"scout","started":"2026-11-24T12:27:17Z","status":"something new","run":"2026-11-24T12:27:17Z"}
        ]"#;
        let sessions: Vec<Session> = parse("sessions", json).unwrap();
        assert_eq!(sessions[0].role, Role::Dean);
        assert_eq!(sessions[0].question, None);
        assert!(sessions[1].working());
        assert_eq!(sessions[1].question.as_deref(), Some("m7"));
        assert_eq!(sessions[2].status, Some(Status::Unknown));
        assert!(!sessions[2].role.speaks());
    }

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
    fn the_map_finds_a_lesson_by_its_key() {
        let json = r#"[{"name": "rust", "title": "Rust", "hold": null, "percent": 30, "modules": [
          {"id": "r9", "title": "Errors", "started": true, "nodes": [
            {"id": "r9.1", "title": "Recoverable errors with Result", "level": 3, "provisional": false,
             "due": "2026-11-25", "review_due": false, "retrievability": 0.93, "stale": false,
             "gate_opens": "2026-11-23T07:30:57Z", "gate_ready": true, "unlocked": true, "focus": false,
             "appeal_open": false, "annotation": "gate_ready"}]}]}]"#;
        let map: Vec<MapTopic> = parse("map", json).unwrap();
        let node = find_node(&map, "rust/r9.1").unwrap();
        assert_eq!(node.level, 3);
        assert_eq!(node.due, NaiveDate::from_ymd_opt(2026, 11, 25));
        assert!(find_node(&map, "go/r9.1").is_none());
        assert!(find_node(&map, "r9.1").is_none());
    }

    #[test]
    fn log_entries_read_and_know_a_pass() {
        let json = r#"[
          {"ts": "2026-11-24T13:18:22Z", "node": "rust/r4.1", "kind": "review", "grade": "good", "level": null, "assisted": false, "by": "examiner", "session": "t2", "note": null},
          {"ts": "2026-11-24T13:24:30Z", "node": "rust/r9.1", "kind": "gate", "grade": "again", "level": null, "assisted": false, "by": "examiner", "session": "t2", "note": "missed From"},
          {"ts": "2026-11-24T13:30:00Z", "node": "rust/r9.1", "kind": "strike", "grade": null, "level": null, "assisted": false, "by": "dean", "session": "d1", "note": null, "strikes": "t9"}
        ]"#;
        let log: Vec<LogEntry> = parse("log", json).unwrap();
        assert!(log[0].passed());
        assert!(!log[1].passed());
        assert_eq!(log[1].note.as_deref(), Some("missed From"));
        assert_eq!(log[2].kind, Evidence::Other);
    }

    #[test]
    fn send_and_start_answers_read() {
        let refused: Delivery = parse(
            "tell",
            r#"{"delivered": false, "reason": "the tutor is still working"}"#,
        )
        .unwrap();
        assert!(!refused.delivered);
        let started: Started = parse(
            "start",
            r#"{"id":"t13z","name":"opsi-dean","role":"dean","title":"Dean","started":true,"shown":false,"closed":[],"reason":null}"#,
        )
        .unwrap();
        assert_eq!(started.id.as_deref(), Some("t13z"));
        assert!(parse::<Delivery>("tell", "not json").is_err());
    }
}
