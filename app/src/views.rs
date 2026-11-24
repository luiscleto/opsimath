//! The `--json` views of `opsi` the app reads, as types. Fields the app does not show are
//! left out; serde skips them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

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
    /// A kind this app does not know, from a newer opsi; the thread leaves it out.
    #[serde(other)]
    Other,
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
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub node: Option<String>,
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
    /// For a reply, the id of the question it answers.
    #[serde(default)]
    pub answers: Option<String>,
    /// The files the learner sent with it.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

/// A file sent with a message, as opsi kept it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Attachment {
    /// The name the learner's file had.
    pub name: String,
    /// The copy's path from the vault's root; none when the send failed and the copy was
    /// removed.
    #[serde(default)]
    pub path: Option<String>,
    pub size: u64,
    #[serde(rename = "type")]
    pub media: String,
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
#[serde(from = "SessionView")]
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
    /// The earlier session this one continues.
    #[serde(default)]
    pub follows: Option<Follows>,
    /// An examiner's run: true until it posts its results, which end its exam. None from
    /// an opsi that does not say.
    #[serde(default)]
    pub examining: Option<bool>,
    /// The command that attaches a terminal to the session, as its words; none from an
    /// opsi or a host that cannot say.
    #[serde(default)]
    pub attach: Option<Vec<String>>,
}

/// A session as opsi prints it. An opsi older than runs gives none; the start stands in.
#[derive(Deserialize)]
struct SessionView {
    id: String,
    role: Role,
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    node: Option<String>,
    started: Time,
    #[serde(default)]
    status: Option<Status>,
    #[serde(default)]
    question: Option<String>,
    #[serde(default)]
    run: Option<Time>,
    #[serde(default)]
    follows: Option<Follows>,
    #[serde(default)]
    examining: Option<bool>,
    #[serde(default)]
    attach: Option<Vec<String>>,
}

impl From<SessionView> for Session {
    fn from(view: SessionView) -> Session {
        Session {
            run: view.run.unwrap_or(view.started),
            id: view.id,
            role: view.role,
            topic: view.topic,
            node: view.node,
            started: view.started,
            status: view.status,
            question: view.question,
            follows: view.follows,
            examining: view.examining,
            attach: view.attach,
        }
    }
}

/// An earlier session's run that a later one continues.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Follows {
    pub id: String,
    pub run: Time,
}

impl Session {
    pub fn working(&self) -> bool {
        self.status == Some(Status::Working)
    }

    /// It waits on a prompt in its own terminal, such as a permission question or a login.
    pub fn blocked(&self) -> bool {
        self.status == Some(Status::Blocked)
    }

    /// The `topic/node` of a tutor's lesson.
    pub fn lesson_key(&self) -> Option<String> {
        match self {
            Session {
                role: Role::Tutor,
                topic: Some(topic),
                node: Some(node),
                ..
            } => Some(format!("{topic}/{node}")),
            _ => None,
        }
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Takes {
    #[serde(default)]
    pub reviews: usize,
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

/// One run of `opsi sessions --past --json`, closed or open.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PastRun {
    pub id: String,
    pub role: Role,
    pub run: Time,
    #[serde(default)]
    pub closed: Option<Time>,
    /// The reviews, exams and teach-backs it graded that still count; none from an opsi
    /// too old to say.
    #[serde(default)]
    pub results: Option<Vec<GradedResult>>,
    /// The earlier session this run continues.
    #[serde(default)]
    pub follows: Option<Follows>,
}

/// One subject of `opsi map --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MapTopic {
    pub name: String,
    pub title: String,
    pub modules: Vec<MapModule>,
    /// The level the learner aims for, the vault's.
    #[serde(default)]
    pub target_level: Option<u8>,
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
    /// The lessons it requires, as `topic/id`.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Those of them still below level 3, which keep it locked.
    #[serde(default)]
    pub waits_for: Vec<String>,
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
    /// For an appealed exam, review or teach-back: `open`, or the ruling.
    #[serde(default)]
    pub appeal: Option<String>,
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

/// A lesson's lab, from `opsi lab --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Lab {
    /// The lesson, as `topic/node`.
    pub node: String,
    pub title: String,
    pub folder: PathBuf,
    /// The builder has made the folder.
    pub exists: bool,
    /// How the lesson is checked: `question` for one with no lab.
    pub check: String,
    #[serde(default)]
    pub check_cmd: Option<String>,
    /// The task, the folder's `README.md`, in Markdown.
    #[serde(default)]
    pub task: Option<String>,
    /// The worked example, the folder's `example.md`, in Markdown.
    #[serde(default)]
    pub example: Option<String>,
    #[serde(default)]
    pub last_check: Option<LastCheck>,
    /// opsi's word on whether the lesson has a lab, whether `opsi check` would run its
    /// checker now, and why the lab cannot be worked or checked yet. An opsi from before
    /// them gives none, and the app works them out as that opsi did.
    #[serde(default, rename = "has_lab")]
    pub opsi_has_lab: Option<bool>,
    #[serde(default, rename = "can_check")]
    pub opsi_can_check: Option<bool>,
    #[serde(default, rename = "waiting")]
    pub opsi_waiting: Option<String>,
}

impl Lab {
    pub fn has_lab(&self) -> bool {
        self.opsi_has_lab
            .unwrap_or(self.check != "question" || self.check_cmd.is_some() || self.exists)
    }

    pub fn can_check(&self) -> bool {
        self.opsi_can_check
            .unwrap_or(self.exists && self.check_cmd.is_some())
    }

    pub fn waiting(&self) -> Option<String> {
        if self.opsi_has_lab.is_some() {
            return self.opsi_waiting.clone();
        }
        if !self.exists {
            Some("No lab yet: the builder creates its folder.".to_string())
        } else if self.check_cmd.is_none() && self.check != "question" {
            Some("This lab has no check yet: the builder sets one.".to_string())
        } else {
            None
        }
    }
}

/// The last `opsi check` of a lesson, which opsi keeps outside the evidence.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LastCheck {
    pub at: Time,
    pub passed: bool,
    pub exit: i32,
    /// The end of what the checker printed.
    pub output: String,
    /// It was logged as a lab record.
    pub recorded: bool,
    pub assisted: bool,
    /// Why it was not logged, where opsi says.
    #[serde(default)]
    pub unrecorded: Option<Unrecorded>,
}

/// Why an `opsi check` recorded nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unrecorded {
    /// Run with `--no-record`.
    NoRecord,
    /// A tutor is open for the lesson and records its practice and labs, since only it
    /// knows whether it helped.
    Tutor,
    /// The record was refused after the checker ran.
    Refused,
    /// Writing the record failed.
    Failed,
    /// The checker could not run, or opsi stopped before it ran.
    CouldNotRun,
    /// A reason this app does not know, from a newer opsi.
    #[serde(other)]
    Other,
}

/// What `opsi check --json` answers. The checker's output is not in it; `opsi lab` keeps
/// it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CheckRun {
    pub node: String,
    /// The checker ran to its end.
    pub ran: bool,
    pub passed: bool,
    pub recorded: bool,
    #[serde(default)]
    pub unrecorded: Option<Unrecorded>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// What stopped the check or its record, in opsi's words.
    #[serde(default)]
    pub error: Option<String>,
}

/// What `opsi sessions focus --json` answers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Focused {
    /// The host brought the session's window forward.
    pub shown: bool,
    /// Why it could not, in opsi's words.
    #[serde(default)]
    pub reason: Option<String>,
    /// The command that attaches a terminal to the session, as its words.
    #[serde(default)]
    pub attach: Option<Vec<String>>,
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
    #[serde(default)]
    pub role: Option<Role>,
    pub started: bool,
    pub shown: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `opsi config show --json`: inside a vault, each role's command; anywhere, the agents
/// opsi knows and whether the session host is there.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub vault: Option<String>,
    #[serde(default)]
    pub roles: Option<Vec<RoleCommand>>,
    pub agents: Vec<KnownAgent>,
    #[serde(default)]
    pub channel: Option<bool>,
    pub host: Host,
    /// How many files a message may carry and how large each; none outside a vault, or
    /// from an opsi that cannot attach files.
    #[serde(default)]
    pub attachments: Option<Limits>,
    /// The shared agent; none outside a vault, or from an opsi that does not say.
    #[serde(default)]
    pub agent: Option<SharedAgent>,
}

/// opsi's limits on what one reply or tell carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Limits {
    pub max_files: usize,
    /// In megabytes of 1,000,000 bytes.
    pub max_mb: u64,
}

/// The command one role starts with.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RoleCommand {
    pub role: String,
    /// None while the vault has no agent set.
    #[serde(default)]
    pub command: Option<String>,
    /// The known agent the command runs, if it is one.
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The role has a command of its own rather than the shared one.
    #[serde(default)]
    pub own: bool,
    /// The program the command runs, and whether it is found on PATH.
    #[serde(default)]
    pub program: Option<String>,
    #[serde(default)]
    pub on_path: Option<bool>,
    /// What opsi finds wrong with the command, such as an unclosed quote.
    #[serde(default)]
    pub problem: Option<String>,
}

/// The vault's shared agent, as opsi gives it: each part none when it is not set, or,
/// for the agent and model, when the command is not a known agent's.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SharedAgent {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

/// An agent CLI opsi knows how to start.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct KnownAgent {
    pub name: String,
    pub label: String,
    pub program: String,
    pub installed: bool,
    /// opsi can pass it a model.
    pub names_model: bool,
}

/// Whether the session host is there, and if not, the program that is missing.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Host {
    pub present: bool,
    #[serde(default)]
    pub missing: Option<String>,
}

/// `opsi init --json`: what it made, and the vault's settings after.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Init {
    pub existed: bool,
    pub settings: Config,
}

pub fn parse<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Result<T> {
    serde_json::from_str(json).with_context(|| format!("reading what `opsi {what}` printed"))
}

/// The last good value of a view, and why the latest read failed, if it did.
pub struct Loaded<T> {
    pub value: Option<T>,
    pub error: Option<String>,
    /// When the read that gave them began.
    pub read: Option<Instant>,
}
impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Loaded {
            value: None,
            error: None,
            read: None,
        }
    }
}
impl<T> Loaded<T> {
    /// Keeps what a read that began at `began` gave, unless a read that began later has
    /// already been kept: reads finish in any order.
    pub fn set_read(&mut self, began: Instant, result: anyhow::Result<T>) {
        if self.read.is_some_and(|read| read > began) {
            return;
        }
        self.read = Some(began);
        match result {
            Ok(value) => {
                self.value = Some(value);
                self.error = None;
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn init_and_sessions_read_what_surfaces_need() {
        let init = r#"{"existed":false,"created":["v/opsimath.toml"],"kept":[],"picked":null,
          "settings":{"vault":"v","roles":[{"role":"dean","command":null,"own":false}],"agents":[],
          "channel":true,"host":{"present":true,"missing":null}}}"#;
        let init: Init = parse("init", init).unwrap();
        assert!(!init.existed);
        assert_eq!(init.settings.roles.unwrap()[0].command, None);

        let sessions = r#"[
          {"id":"t2","role":"examiner","started":"2026-11-24T17:00:00Z","examining":true},
          {"id":"t3","role":"examiner","started":"2026-11-24T18:00:00Z","examining":false},
          {"id":"t5","role":"dean","started":"2026-11-24T09:00:00Z"}]"#;
        let sessions: Vec<Session> = parse("sessions", sessions).unwrap();
        let marks: Vec<Option<bool>> = sessions.iter().map(|s| s.examining).collect();
        assert_eq!(marks, [Some(true), Some(false), None]);
    }

    #[test]
    fn a_message_reads_with_its_files_and_config_with_its_limits() {
        let json = r#"[{"id":"m8","ts":"2026-11-24T16:59:23Z","session":"t1","role":"tutor","kind":"tell","text":"see these","delivered":true,
          "attachments":[{"name":"shot.png","path":".opsimath/attachments/m8/shot.png","size":303,"type":"image/png","sha256":"f9"},
                         {"name":"gone.txt","size":6,"type":"text/plain","sha256":"58"}]}]"#;
        let messages: Vec<Message> = parse("messages", json).unwrap();
        let files = &messages[0].attachments;
        assert_eq!(
            files[0].path.as_deref(),
            Some(".opsimath/attachments/m8/shot.png")
        );
        assert_eq!((files[0].size, files[0].media.as_str()), (303, "image/png"));
        assert_eq!(files[1].path, None);

        let config = r#"{"vault":".","roles":[],"agents":[],"channel":true,"host":{"present":true},
          "attachments":{"max_files":8,"max_mb":20}}"#;
        let config: Config = parse("config", config).unwrap();
        assert_eq!(
            config.attachments,
            Some(Limits {
                max_files: 8,
                max_mb: 20
            })
        );
        let older =
            r#"{"vault":".","roles":[],"agents":[],"channel":true,"host":{"present":true}}"#;
        assert_eq!(parse::<Config>("config", older).unwrap().attachments, None);
    }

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
    fn the_engines_newer_fields_read_and_their_absence_does_not_fail() {
        let json = r#"{"budget_minutes": 45, "focus": [], "upcoming": [], "titles": {}, "topic_titles": {}, "channel": true,
          "new_today": 2, "held": [{"topic": "go", "until": "2026-11-25"}, {"topic": "c"}],
          "resumes": [{"topic": "rust", "title": "Rust", "lines": [], "role": "tutor", "written": "2026-11-23T14:13:44Z"},
                      {"topic": "go", "title": "Go", "lines": []}],
          "agenda": [{"kind": "reviews", "status": "today", "minutes": 4, "nodes": ["rust/r4.1"], "start": ["examiner"],
                      "takes": {"reviews": 1, "gates": 1, "teach_checks": 0}}],
          "results": [
            {"node": "rust/r9.1", "kind": "gate", "passed": false, "at": "2026-11-24T14:07:17Z", "session": "t2", "appealable": true,
             "note": "Missed From.", "level_before": 3, "level_after": 2, "next": {"after": "level", "kind": "gate", "level": 3}},
            {"node": "rust/r4.1", "kind": "review", "passed": true, "at": "2026-11-24T13:54:17Z", "session": "t2", "appealable": false,
             "next": {"after": "someday", "kind": "quiz"}},
            {"node": "rust/r4.2", "kind": "review", "passed": true, "at": "2026-11-24T13:54:17Z", "session": "t2", "appealable": false}
          ]}"#;
        let today: Today = parse("today", json).unwrap();
        assert_eq!(today.new_today, 2);
        assert_eq!(today.held[0].until, NaiveDate::from_ymd_opt(2026, 11, 25));
        assert_eq!(today.held[1].until, None);
        assert_eq!(today.resumes[0].role, Some(Role::Tutor));
        assert!(today.resumes[1].written.is_none());
        let takes = today.agenda[0].takes.unwrap();
        assert_eq!((takes.reviews, takes.gates, takes.teach_checks), (1, 1, 0));
        let failed = &today.results[0];
        assert_eq!(failed.note.as_deref(), Some("Missed From."));
        assert_eq!(
            (failed.level_before, failed.level_after),
            (Some(3), Some(2))
        );
        assert_eq!(failed.next.as_ref().unwrap().level, Some(3));
        assert_eq!(today.results[1].next.as_ref().unwrap().after, "someday");
        assert_eq!(today.results[2].next, None);

        let past: Vec<PastRun> = parse(
            "sessions",
            r#"[{"id":"t2","name":"opsi-examiner","role":"examiner","topic":null,"node":null,"run":"2026-11-24T13:48:16Z",
                 "closed":"2026-11-24T14:20:00Z","open":false,"records":{"rust":2},"struck":{},"messages":9,
                 "results":[{"node":"rust/r4.1","kind":"review","passed":true,"at":"2026-11-24T13:54:17Z","session":"t2","appealable":false}]},
                {"id":"t5","role":"dean","run":"2026-11-24T13:38:16Z"}]"#,
        )
        .unwrap();
        assert_eq!(past[0].results.as_ref().unwrap().len(), 1);
        assert!(past[0].closed.is_some());
        assert_eq!(past[1].results, None, "an opsi too old to list them");

        let map: Vec<MapTopic> = parse(
            "map",
            r#"[{"name": "rust", "title": "Rust", "target_level": 4, "modules": [{"id": "r9", "title": "Errors", "nodes": [
              {"id": "r9.2", "title": "Result and ?", "level": 0, "provisional": false, "review_due": false, "stale": false,
               "gate_ready": false, "unlocked": false, "focus": false, "appeal_open": false,
               "requires": ["rust/r9.1"], "waits_for": ["rust/r9.1"]},
              {"id": "r9.1", "title": "Result", "level": 2, "provisional": false, "review_due": false, "stale": false,
               "gate_ready": false, "unlocked": true, "focus": false, "appeal_open": false}]}]}]"#,
        )
        .unwrap();
        assert_eq!(map[0].target_level, Some(4));
        let node = find_node(&map, "rust/r9.2").unwrap();
        assert_eq!(node.waits_for, ["rust/r9.1"]);
        assert!(find_node(&map, "rust/r9.1").unwrap().requires.is_empty());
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

    #[test]
    fn a_session_may_say_which_earlier_one_it_continues() {
        let sessions: Vec<Session> = parse(
            "sessions",
            r#"[{"id":"t8","role":"dean","started":"2026-11-24T16:00:00Z","run":"2026-11-24T16:00:00Z",
                 "follows":{"id":"t5","run":"2026-11-24T09:50:00Z"}},
                {"id":"t5","role":"dean","started":"2026-11-24T09:50:00Z","run":"2026-11-24T09:50:00Z"}]"#,
        )
        .unwrap();
        let follows = sessions[0].follows.as_ref().unwrap();
        assert_eq!(follows.id, "t5");
        assert_eq!(sessions[1].follows, None);
        let past: Vec<PastRun> = parse(
            "sessions",
            r#"[{"id":"t8","role":"dean","run":"2026-11-24T16:00:00Z",
                 "follows":{"id":"t5","run":"2026-11-24T09:50:00Z"}}]"#,
        )
        .unwrap();
        assert!(past[0].follows.is_some());
    }

    #[test]
    fn an_older_opsi_without_runs_or_with_new_kinds_still_reads() {
        let sessions: Vec<Session> = parse(
            "sessions",
            r#"[{"id":"t5","role":"dean","started":"2026-11-24T16:00:00Z"}]"#,
        )
        .unwrap();
        assert_eq!(sessions[0].run, sessions[0].started);
        let messages: Vec<Message> = parse(
            "messages",
            r#"[{"id":"m1","ts":"2026-11-24T16:00:00Z","session":"t5","role":"dean","kind":"react","text":"+1"}]"#,
        )
        .unwrap();
        assert_eq!(messages[0].kind, Kind::Other);
        assert!(!messages[0].kind.by_learner());
    }

    #[test]
    fn readings_unconfirmed_sends_and_ruled_records_read() {
        let readings: Vec<Reading> = parse(
            "resources",
            r#"[{"node":"rust/r9.2","items":[{"text":"Book 9.2","url":"https://doc.rust-lang.org/book/ch09-02.html"},{"text":"Ask the tutor"}]}]"#,
        )
        .unwrap();
        assert_eq!(readings[0].items.len(), 2);
        assert!(readings[0].items[0].url.is_some());
        assert_eq!(readings[0].items[1].url, None);

        let messages: Vec<Message> = parse(
            "messages",
            r#"[{"id":"m1","ts":"2026-11-24T16:00:00Z","session":"t2","role":"examiner","kind":"reply","text":"B","delivered":null,"answers":"m0"}]"#,
        )
        .unwrap();
        assert_eq!(messages[0].delivered, None, "a send opsi could not confirm");
        assert_eq!(messages[0].answers.as_deref(), Some("m0"));

        let log: Vec<LogEntry> = parse(
            "log",
            r#"[{"ts":"2026-11-24T16:00:00Z","node":"rust/r9.1","kind":"gate","grade":"again","assisted":false,"by":"examiner","session":"t2","appeal":"regraded","struck":true,"void":true},
                {"ts":"2026-11-24T17:00:00Z","node":"rust/r9.1","kind":"ruling","assisted":false,"by":"dean","session":"t5","ruling":"regraded"}]"#,
        )
        .unwrap();
        assert_eq!(log[0].appeal.as_deref(), Some("regraded"));
        assert!(log[0].struck && log[0].void);
        assert_eq!(log[1].ruling.as_deref(), Some("regraded"));
    }

    #[test]
    fn whether_a_lab_is_there_and_can_be_checked_comes_from_opsi() {
        let said: Lab = parse(
            "lab",
            r#"{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":false,
                "check":"code","check_cmd":"go test","has_lab":false,"can_check":false,
                "waiting":"No lab yet: the builder creates its folder.","a_later_field":[1]}"#,
        )
        .unwrap();
        assert!(
            !said.has_lab(),
            "opsi's word, over what the app would work out"
        );
        assert!(!said.can_check());
        assert_eq!(
            said.waiting().as_deref(),
            Some("No lab yet: the builder creates its folder.")
        );
        let ready: Lab = parse(
            "lab",
            r#"{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":true,
                "check":"question","check_cmd":null,"has_lab":true,"can_check":true,"waiting":null}"#,
        )
        .unwrap();
        assert!(ready.has_lab() && ready.can_check());
        assert_eq!(ready.waiting(), None);

        let questions_with_a_folder: Lab = parse(
            "lab",
            r#"{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":true,
                "check":"question","check_cmd":null}"#,
        )
        .unwrap();
        assert!(questions_with_a_folder.has_lab(), "an older opsi: its rule");
        assert!(!questions_with_a_folder.can_check());
        assert_eq!(
            questions_with_a_folder.waiting(),
            None,
            "questions check it; no checker is missing"
        );
        let unbuilt = Lab {
            exists: false,
            check: "code".into(),
            ..questions_with_a_folder.clone()
        };
        assert_eq!(
            unbuilt.waiting().as_deref(),
            Some("No lab yet: the builder creates its folder.")
        );
        let unchecked = Lab {
            check: "code".into(),
            ..questions_with_a_folder
        };
        assert!(unchecked.waiting().unwrap().contains("no check yet"));
    }

    #[test]
    fn a_lab_reads_with_its_last_check_and_a_lesson_of_questions_has_none() {
        let lab: Lab = parse(
            "lab",
            r##"{"node":"go/g3.1","title":"Errors as values","folder":"/v/go/labs/g3.1","exists":true,
                "check":"code","check_cmd":"go test ./...","task":"# Load the config\n","example":null,
                "last_check":{"at":"2026-11-24T19:22:00+01:00","passed":false,"exit":1,
                "output":"--- FAIL: TestMissingFile\n","recorded":true,"assisted":false}}"##,
        )
        .unwrap();
        assert!(lab.has_lab());
        let check = lab.last_check.unwrap();
        assert!(!check.passed && check.recorded);
        assert_eq!(check.exit, 1);
        assert_eq!(check.unrecorded, None, "a check kept before opsi said why");

        let held: LastCheck = parse(
            "lab",
            r#"{"at":"2026-11-24T18:15:19Z","passed":false,"exit":101,"output":"","recorded":false,
                "assisted":false,"unrecorded":"tutor"}"#,
        )
        .unwrap();
        assert_eq!(held.unrecorded, Some(Unrecorded::Tutor));
        let newer: LastCheck = parse(
            "lab",
            r#"{"at":"2026-11-24T18:15:19Z","passed":false,"exit":101,"output":"","recorded":false,
                "assisted":false,"unrecorded":"later_reason","by":"someone"}"#,
        )
        .unwrap();
        assert_eq!(newer.unrecorded, Some(Unrecorded::Other));

        let run: CheckRun = parse(
            "check",
            r#"{"node":"rust/r9.2","ran":true,"exit":101,"passed":false,"recorded":false,
                "unrecorded":"tutor","tutor":"opsi-tutor-rust","assisted":false,"outcome":null,
                "notes":[],"warnings":[],"error":null,"a_field_from_later":1}"#,
        )
        .unwrap();
        assert!(run.ran && !run.recorded);
        assert_eq!(run.unrecorded, Some(Unrecorded::Tutor));

        let none: Lab = parse(
            "lab",
            r#"{"node":"go/g3.2","title":"Wrapping","folder":"/v/go/labs/g3.2","exists":false,
                "check":"question","check_cmd":null,"task":null,"example":null,"last_check":null}"#,
        )
        .unwrap();
        assert!(!none.has_lab());
        let unbuilt = Lab {
            check: "code".into(),
            ..none.clone()
        };
        assert!(unbuilt.has_lab(), "the builder has not made it yet");
        let folder = Lab {
            exists: true,
            ..none
        };
        assert!(folder.has_lab());
    }

    #[test]
    fn a_read_that_began_earlier_never_replaces_a_newer_one() {
        let first = Instant::now();
        let second = first + Duration::from_millis(5);
        let mut sessions: Loaded<u32> = Loaded::default();
        sessions.set_read(second, Ok(2));
        sessions.set_read(first, Ok(1));
        assert_eq!(sessions.value, Some(2), "the older read finished last");
        sessions.set_read(
            second + Duration::from_millis(5),
            Err(anyhow::anyhow!("gone")),
        );
        assert_eq!(sessions.value, Some(2));
        assert_eq!(sessions.error.as_deref(), Some("gone"));
    }
}
