//! What to do today and this week: reviews, gates, the focus node and study slots.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use chrono::{Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

use crate::appeal;
use crate::clock::Time;
use crate::config::{Config, Profile, Slot};
use crate::evidence::{Grade, Kind, Record, Ruling};
use crate::graph::{self, Node, node_key};
use crate::lab;
use crate::note;
use crate::resources;
use crate::runs;
use crate::state::{Freshness, NodeState, State, levels_around};
use crate::strike;
use crate::vault::{self, RESUME_TEMPLATE, Topic};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Focus {
    /// Teach or practise this node next.
    Continue { node: String },
    /// No started module has work left; this module starts with a diagnostic.
    Diagnostic { node: String, module: String },
}

impl Focus {
    pub fn node(&self) -> &str {
        match self {
            Focus::Continue { node } => node,
            Focus::Diagnostic { node, .. } => node,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Today {
    pub budget_minutes: u32,
    /// One per topic with a resume note, the most recently written first. Held topics are
    /// out of the day, so their notes are in `held_resumes` instead.
    pub resumes: Vec<Resume>,
    /// The resume notes of held topics, in the same form and order, for a surface that
    /// shows a topic on its own.
    pub held_resumes: Vec<Resume>,
    pub reviews: Vec<ReviewItem>,
    pub review_minutes: u32,
    pub reviews_left: usize,
    pub gates: Vec<String>,
    /// Level 4 nodes not yet taught back; listed only when the target is level 5.
    pub teach_checks: Vec<String>,
    /// One per topic that has a focus, the topic waiting longest first.
    pub focus: Vec<Focus>,
    pub new_today: usize,
    pub new_per_day: usize,
    pub warnings: Vec<String>,
    /// The same warnings, each with its kind and the facts it states.
    pub warning_items: Vec<Warning>,
    /// Dated work that opens after now, earliest first, up to `UPCOMING_DAYS` ahead.
    pub upcoming: Vec<Upcoming>,
    /// Undated look-ahead: the next lesson after the current focus and, where one is near,
    /// the part's capstone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub coming_next: Vec<ComingNext>,
    /// Subjects where two or more finished parts hold faded lessons, from memory state alone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reentry: Vec<String>,
    /// The day in the order to do it: what was done today, what fits the day's minutes,
    /// then what does not.
    pub agenda: Vec<Step>,
    /// The estimated minutes of the steps done today, out of `budget_minutes`.
    pub minutes_done: u32,
    /// The minutes of their charge that the lessons under way have already used today:
    /// what was left of them when the day began less what is left of them now.
    #[serde(skip)]
    pub minutes_under_way: u32,
    /// The title of each node named above.
    pub titles: BTreeMap<String, String>,
    /// Topics out of the day while their hold lasts. Nothing above comes from them but
    /// `held_resumes`.
    pub held: Vec<Held>,
    /// What to call each topic, by the name in node keys and commands.
    pub topic_titles: BTreeMap<String, String>,
    /// `[learner] channel` is on: the learner talks to sessions through a surface.
    pub channel: bool,
    /// Appeals the dean has not ruled on, oldest first. Their nodes are out of the day.
    pub appeals: Vec<OpenAppeal>,
    /// Exam, review and teach-back grades the learner should hear about today, in the
    /// order given: those graded today, those ruled on today, and each lesson's latest
    /// that did not pass and can still be appealed.
    pub results: Vec<GradedResult>,
}

/// An appeal waiting for the dean.
#[derive(Debug, Clone, Serialize)]
pub struct OpenAppeal {
    pub node: String,
    /// The kind of the appealed record: review, gate or teach.
    pub kind: Kind,
    pub grade: Option<Grade>,
    /// When it was graded, in the offset of now.
    pub graded: Time,
    /// The session that graded it, whose messages and note hold the exchange.
    pub session: String,
    /// When the appeal was filed, in the offset of now.
    pub filed: Time,
    /// The learner's objection, in their words.
    pub objection: String,
}

/// One grade given today, and where it stands on appeal.
#[derive(Debug, Clone, Serialize)]
pub struct GradedResult {
    pub node: String,
    /// review, gate or teach.
    pub kind: Kind,
    pub grade: Option<Grade>,
    /// Passed as graded, before any ruling.
    pub passed: bool,
    /// In the offset of now.
    pub at: Time,
    /// The session that graded it.
    pub session: String,
    /// `open`, or the ruling: `upheld`, `regraded` or `set-aside`. None when not appealed.
    pub appeal: Option<&'static str>,
    /// The dean's reason, once ruled.
    pub reason: Option<String>,
    /// When the dean ruled, in the offset of now.
    pub ruled: Option<Time>,
    /// The dean session that ruled.
    pub ruled_by: Option<String>,
    /// It can be appealed now: the lesson's latest result, not passed, not appealed.
    pub appealable: bool,
    /// The grader's note on the grade, its reason, when it left one.
    pub note: Option<String>,
    /// The lesson's level just before this result and just after it, as the result counts
    /// now: a regraded one as a pass, one set aside as nothing.
    pub level_before: u8,
    pub level_after: u8,
    /// What examines the lesson next, and when. For a result that did not pass, the same
    /// kind of work coming back; otherwise its next review, or its exam where the exam
    /// stands in for that review. None when a later result of the lesson came after this
    /// one, or nothing of the kind lies ahead.
    pub next: Option<Next>,
}

/// What examines a lesson next.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "after", rename_all = "lowercase")]
pub enum Next {
    /// It opens at `opens`, in the offset of now; at or before now, it is open.
    Date { kind: Kind, opens: Time },
    /// It opens once teaching brings the lesson back to `level`. An exam then waits
    /// `gate_min_gap_hours` more.
    Level { kind: Kind, level: u8 },
    /// It waits for the dean's ruling on the lesson's appeal.
    Ruling,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    /// More modules of one topic started and unfinished than `max_active_modules`.
    ActiveModules {
        text: String,
        topic: String,
        modules: Vec<String>,
        limit: usize,
    },
}

#[derive(Debug, Serialize)]
pub struct Resume {
    pub topic: String,
    pub title: String,
    pub lines: Vec<String>,
    /// The role of the session that wrote the note. None when opsi has no record of who
    /// wrote it, as for a hand edit.
    pub role: Option<String>,
    /// When it was written, in the offset of now: by the record of the write, else by the
    /// file's time.
    pub written: Time,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Held {
    pub topic: String,
    /// The day it comes back; None until it is resumed.
    pub until: Option<NaiveDate>,
}

/// The minutes the learner gave for one day, which hold until the day ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Day {
    pub date: NaiveDate,
    pub minutes: u32,
}

/// A review lesson requested for a later sitting, kept in `.opsimath/requests.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecapRequest {
    pub topic: String,
    pub nodes: Vec<String>,
    pub requested_at: Time,
}

/// Undated look-ahead for `Coming up`: the next lesson or a near capstone.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComingNext {
    pub node: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capstone: bool,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

/// One step of the day's agenda.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub kind: StepKind,
    pub status: StepStatus,
    pub minutes: u32,
    /// Every review in a reviews step; the one node otherwise.
    pub nodes: Vec<String>,
    /// None for reviews, which span topics.
    pub topic: Option<String>,
    /// The module a diagnostic places.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The arguments of `opsi start` that begin this step. None when it is done, or when
    /// the session of an earlier examiner step takes it.
    pub start: Option<Vec<String>>,
    /// A lesson taught today that is still its topic's focus: under way, not done. It
    /// stays in the day whatever the minutes left.
    pub started: bool,
    /// A lesson not begun yet on a day that has begun `new_per_day` new lessons, so it
    /// waits for tomorrow.
    pub daily_limit: bool,
    /// On the first open examined step of each status, today's and the one beyond the
    /// day's minutes: how many reviews, exams and teach-backs of that status the one
    /// examiner session takes together, this step's among them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes: Option<Takes>,
    /// For a lesson not finished whose sittings since it was last examined measured any
    /// time: the minutes its tutors have spent on it, over every day, up to the last thing
    /// that happened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spent_minutes: Option<u32>,
    /// For a lesson not finished: how many of those sittings had no time to measure, which
    /// `spent_minutes` leaves out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unmeasured_sittings: Option<u32>,
    /// The lesson's whole estimate, when the day charges less than it in `minutes`: what was
    /// left of a lesson begun on an earlier day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate_minutes: Option<u32>,
    /// A short tutor recap after a missed review or exam, outside `new_per_day`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub recap: bool,
    /// Due one-hop foundations of this lesson absorbed into its cold warm-up, never named here.
    #[serde(skip_serializing_if = "is_zero")]
    pub absorbed: usize,
    /// An optional mixed quick check offered at most once a week per subject.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// A part project step or a quick check that finishes confirming a part.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capstone: bool,
    /// For a lesson: how many sources `resources.md` lists under it, as `opsi resources`
    /// lists them. Left out when the file cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<usize>,
    /// For a lesson: whether it has a lab, as `opsi lab` says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_lab: Option<bool>,
}

/// The examined work one examiner session takes together, counted without naming it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Takes {
    pub reviews: usize,
    pub fading: usize,
    pub faded: usize,
    pub gates: usize,
    pub teach_checks: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Reviews,
    Gate,
    Teach,
    Lesson,
    Diagnostic,
}

impl StepKind {
    pub fn name(self) -> &'static str {
        match self {
            StepKind::Reviews => "reviews",
            StepKind::Gate => "gate",
            StepKind::Teach => "teach",
            StepKind::Lesson => "lesson",
            StepKind::Diagnostic => "diagnostic",
        }
    }

    pub fn examined(self) -> bool {
        matches!(self, StepKind::Reviews | StepKind::Gate | StepKind::Teach)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Done,
    /// Fits the day's minutes.
    Today,
    /// Does not fit what is left of the day's minutes.
    Beyond,
}

impl StepStatus {
    pub fn name(self) -> &'static str {
        match self {
            StepStatus::Done => "done",
            StepStatus::Today => "today",
            StepStatus::Beyond => "beyond",
        }
    }
}

/// Minutes estimated for a short post-miss tutor recap step.
pub const RECAP_MINUTES: u32 = 15;

/// Most items offered in an optional weekly quick check.
pub const OPTIONAL_CHECK_MAX: usize = 5;

/// Minimum days since the last examiner review in a subject before offering another quick check.
pub const OPTIONAL_CHECK_DAYS: i64 = 7;

/// How far ahead `upcoming` looks. The list stays short as the graph grows, and a pass
/// that credits a node can still push later dates out.
pub const UPCOMING_DAYS: i64 = 14;

/// Work that cannot be done before `opens` and can be done any time after.
#[derive(Debug, Clone, Serialize)]
pub struct Upcoming {
    pub node: String,
    pub kind: UpcomingKind,
    /// In the offset of now.
    pub opens: Time,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capstone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpcomingKind {
    Gate,
}

impl UpcomingKind {
    pub fn name(self) -> &'static str {
        match self {
            UpcomingKind::Gate => "exam",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewItem {
    pub node: String,
    pub retrievability: f64,
    /// The due nodes this review stands in for, which the day leaves out.
    pub covers_due: usize,
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness: Option<Freshness>,
}

pub fn module_started(topic: &Topic, module: &str, state: &State) -> bool {
    for node in topic.graph.module_nodes(module) {
        if let Some(node_state) = state.node(&node_key(&topic.name, &node.id))
            && node_state.has_records
        {
            return true;
        }
    }
    false
}

/// Whether a part adds work to the days: one of its lessons was taught or worked on, or has
/// the review card its reviews and exams come due by. A placement that schedules nothing
/// adds none, though it starts the part for `focus`.
fn module_adds_work(topic: &Topic, module: &str, state: &State) -> bool {
    topic.graph.module_nodes(module).into_iter().any(|node| {
        let worked = topic
            .records
            .iter()
            .any(|record| record.node == node.id && taught(record.kind));
        let card = state
            .node(&node_key(&topic.name, &node.id))
            .is_some_and(|node_state| node_state.card.is_some());
        worked || card
    })
}

fn module_finished(topic: &Topic, module: &str, state: &State, config: &Config) -> bool {
    let nodes = topic.graph.module_nodes(module);
    if nodes.is_empty() {
        return false;
    }
    if let Some(capstone) = topic.graph.module_capstone(module) {
        let cap_level = state.level(&node_key(&topic.name, &capstone.id));
        if cap_level < 4 {
            return false;
        }
        return nodes
            .iter()
            .filter(|node| node.id != capstone.id)
            .all(|node| {
                let needed = if graph::cover_weight(&topic.name, capstone, &node.id)
                    >= graph::CAPSTONE_COVER_MIN
                {
                    4
                } else {
                    3
                };
                state.level(&node_key(&topic.name, &node.id)) >= needed
            });
    }
    for node in nodes {
        if state.level(&node_key(&topic.name, &node.id)) < config.target_level {
            return false;
        }
    }
    true
}

/// Whether `node` is a covered lesson in a capstone module whose walkthrough passed
/// (`cap >= 4`) yet `node` stayed at level 3 (for instance, after a miss in the walkthrough)
/// and now waits on a one-item examiner quick check to confirm the part once its recap and
/// hold are done.
fn is_part_confirm_check(topic: &Topic, node: &Node, state: &State) -> bool {
    if node.capstone {
        return false;
    }
    let Some(cap) = topic.graph.module_capstone(&node.module) else {
        return false;
    };
    if state.level(&node_key(&topic.name, &cap.id)) < 4 {
        return false;
    }
    if graph::cover_weight(&topic.name, cap, &node.id) < graph::CAPSTONE_COVER_MIN {
        return false;
    }
    let key = node_key(&topic.name, &node.id);
    let Some(node_state) = state.node(&key) else {
        return false;
    };
    node_state.level == 3
        && node_state.card.is_some()
        && !node_state.needs_recap()
        && !node_state.tutor_held
        && !node_state.miss_held
        && !node_state.appeal_open
}

/// Up to three due, non-provisional one-hop foundations of `lesson_key` that leave the
/// review queue to be checked cold at the start of the lesson's tutor sitting.
pub fn absorbed_foundations(topics: &[Topic], state: &State, lesson_key: &str) -> Vec<String> {
    let Some((topic, node)) = find_node(topics, lesson_key) else {
        return Vec::new();
    };
    let mut eligible: Vec<(bool, f64, f64, String)> = Vec::new();
    for foundation in graph::foundations(&topic.name, node) {
        let Some((f_topic, f_node)) = find_node(topics, &foundation.key) else {
            continue;
        };
        let Some(f_state) = state.node(&foundation.key) else {
            continue;
        };
        if f_state.card.is_none()
            || f_state.tutor_held
            || f_state.progress.provisional
            || f_state.appeal_open
            || (f_state.gate_ready && !f_state.needs_recap())
            || is_part_confirm_check(f_topic, f_node, state)
            || !(f_state.review_due() || f_state.freshness == Some(Freshness::Faded))
        {
            continue;
        }
        let cover = foundation.cover_weight.unwrap_or(0.0);
        let recall = f_state.retrievability.unwrap_or(0.0);
        eligible.push((foundation.required, cover, recall, foundation.key));
    }
    eligible.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| b.2.total_cmp(&a.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    eligible
        .into_iter()
        .take(crate::record::MAX_TUTOR_FOUNDATION_CHECKS)
        .map(|(_, _, _, key)| key)
        .collect()
}

/// Whether `topic` is active (has an unfinished module) or opts in with `keep_fresh`.
fn subject_active_or_keep_fresh(topic: &Topic, state: &State, config: &Config) -> bool {
    if topic.graph.keep_fresh {
        return true;
    }
    topic
        .graph
        .modules
        .iter()
        .any(|module| !module_finished(topic, &module.id, state, config))
}

/// Whether at least `OPTIONAL_CHECK_DAYS` have passed since the last examiner review in `topic`
/// on an earlier day. Once started today, the rest of the check stays open until the day ends.
fn optional_check_ready(topic: &Topic, now: Time) -> bool {
    let today = now.date_naive();
    let rulings = appeal::rulings(&topic.records);
    let last = topic
        .records
        .iter()
        .filter_map(|record| appeal::as_counted(record, &rulings))
        .filter(|record| {
            record.kind == Kind::Review
                && !crate::state::is_tutor_review(record.as_ref())
                && record.ts.with_timezone(now.offset()).date_naive() < today
        })
        .map(|record| record.ts)
        .max();
    last.is_none_or(|ts| now - ts >= Duration::days(OPTIONAL_CHECK_DAYS))
}

/// Nodes of a requested recap that a tutor has not worked on since the request was made.
pub fn open_recap_nodes(topic: &Topic, request: &RecapRequest) -> Vec<String> {
    let mut remaining = Vec::new();
    for id in &request.nodes {
        if topic.graph.node(id).is_none() {
            continue;
        }
        let worked = topic.records.iter().any(|record| {
            record.node == *id
                && record.ts >= request.requested_at
                && (crate::state::tutored(record) || crate::state::is_tutor_review(record))
        });
        if !worked {
            remaining.push(node_key(&topic.name, id));
        }
    }
    remaining
}

/// The node to work on next across `topics`, in topic and graph order.
pub fn focus(topics: &[Topic], state: &State, config: &Config) -> Option<Focus> {
    let mut first_untouched = None;
    for topic in topics {
        for node in &topic.graph.nodes {
            if !module_started(topic, &node.module, state) {
                continue;
            }
            let key = node_key(&topic.name, &node.id);
            let Some(node_state) = state.node(&key) else {
                continue;
            };
            let level = node_state.level;
            // Level 3 waits for its exam and level 4 for its teach-back, not more teaching,
            // and a node under appeal waits for the ruling.
            if !node_state.unlocked
                || node_state.appeal_open
                || node_state.gate_ready
                || level >= config.target_level
                || level >= 3
            {
                continue;
            }
            if level == 1 || level == 2 {
                return Some(Focus::Continue { node: key });
            }
            if first_untouched.is_none() {
                first_untouched = Some(key);
            }
        }
    }
    if let Some(node) = first_untouched {
        return Some(Focus::Continue { node });
    }

    for topic in topics {
        for module in &topic.graph.modules {
            if module_started(topic, &module.id, state) {
                continue;
            }
            for node in topic.graph.module_nodes(&module.id) {
                let key = node_key(&topic.name, &node.id);
                if state.node(&key).is_some_and(|n| n.unlocked) {
                    return Some(Focus::Diagnostic {
                        node: key,
                        module: node_key(&topic.name, &module.id),
                    });
                }
            }
        }
    }
    None
}

/// Whether the day lists a placement check, now, for the part that lesson `key` belongs to.
pub fn placement_listed(
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
    key: &str,
) -> bool {
    let Some((topic, node)) = find_node(topics, key) else {
        return false;
    };
    let part = node_key(&topic.name, &node.module);
    focus_by_topic(&vault::unheld(topics, now), state, config)
        .iter()
        .any(|focus| matches!(focus, Focus::Diagnostic { module, .. } if *module == part))
}

/// Each topic's own focus, in turn: the topic whose last lesson, practice or lab is oldest
/// first, and before those the topics never taught, by name.
pub fn focus_by_topic(topics: &[Topic], state: &State, config: &Config) -> Vec<Focus> {
    let mut ordered: Vec<(Option<Time>, &Topic)> = Vec::new();
    for topic in topics {
        let mut latest = None;
        for record in &topic.records {
            if taught(record.kind) && latest.is_none_or(|time| record.ts > time) {
                latest = Some(record.ts);
            }
        }
        ordered.push((latest, topic));
    }
    ordered.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.name.cmp(&b.1.name)));

    let mut result = Vec::new();
    for (_, topic) in ordered {
        if let Some(focus) = focus(std::slice::from_ref(topic), state, config) {
            result.push(focus);
        }
    }
    result
}

/// The state of each node of `topics`, keyed `topic/id`, in key order.
fn in_topics<'a>(
    topics: &'a [Topic],
    state: &'a State,
) -> impl Iterator<Item = (&'a String, &'a NodeState)> {
    state.nodes.iter().filter(|(key, _)| {
        let (topic, id) = key.split_once('/').unwrap_or((key.as_str(), ""));
        topics
            .iter()
            .any(|t| t.name == topic && t.graph.node(id).is_some())
    })
}

fn taught(kind: Kind) -> bool {
    matches!(kind, Kind::Lesson | Kind::Practice | Kind::Lab)
}

/// Minutes for today: the flag, else the minutes given earlier the same day, else what
/// `budget` gives.
pub fn day_budget(
    config: &Config,
    now: Time,
    minutes: Option<u32>,
    day: Option<&Day>,
) -> Result<u32> {
    if let Some(minutes) = minutes {
        return Ok(minutes);
    }
    if let Some(day) = day
        && day.date == now.date_naive()
    {
        return Ok(day.minutes);
    }
    budget(config, now, None)
}

/// Minutes for today: the flag, else the fixed profile's slot for today, else the default.
pub fn budget(config: &Config, now: Time, minutes: Option<u32>) -> Result<u32> {
    if let Some(minutes) = minutes {
        return Ok(minutes);
    }
    if config.schedule.profile == Profile::Fixed {
        let time = now.time();
        let mut best: Option<Slot> = None;
        for slot in config.slots()? {
            if slot.weekday != now.weekday() {
                continue;
            }
            let end = slot.start + Duration::minutes(i64::from(slot.minutes));
            let covers_now = slot.start <= time && (time < end || end < slot.start);
            if (covers_now || slot.start > time) && best.is_none_or(|b| slot.start < b.start) {
                best = Some(slot);
            }
        }
        if let Some(slot) = best {
            return Ok(slot.minutes);
        }
    }
    Ok(config.schedule.default_minutes)
}

/// What a lesson has taken since it was last examined, in minutes, as `pace::taken` measures
/// it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Taken {
    /// Before the plan's day began.
    pub before_today: u32,
    /// Up to the last thing that happened.
    pub in_all: u32,
    /// The sittings with no time to measure, whose time is in neither figure.
    pub unmeasured: u32,
}

/// The lessons whose time the day's plan at `now` needs: the next lesson of each subject not
/// on hold, and those taught today.
pub fn lessons_to_measure(
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
) -> Vec<String> {
    let unheld = vault::unheld(topics, now);
    let mut keys: Vec<String> = focus_by_topic(&unheld, state, config)
        .into_iter()
        .filter_map(|item| match item {
            Focus::Continue { node } => Some(node),
            Focus::Diagnostic { .. } => None,
        })
        .collect();
    for step in done_today(&unheld, state, config, now, &BTreeMap::new(), None) {
        if step.kind == StepKind::Lesson && !keys.contains(&step.nodes[0]) {
            keys.push(step.nodes[0].clone());
        }
    }
    keys
}

/// The day's plan at `now` in `budget_minutes`. `taken` holds, by node key, what lessons a
/// tutor has recorded anything of have taken; each is charged to the day what was left of it
/// when the day began.
pub fn today(
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
    budget_minutes: u32,
    taken: &BTreeMap<String, Taken>,
    examiner_minutes: Option<u32>,
) -> Result<Today> {
    today_with_requests(
        topics,
        state,
        config,
        now,
        budget_minutes,
        taken,
        examiner_minutes,
        &[],
    )
}

/// Like `today`, also placing any pending requested review lessons first.
#[allow(clippy::too_many_arguments)]
pub fn today_with_requests(
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
    budget_minutes: u32,
    taken: &BTreeMap<String, Taken>,
    examiner_minutes: Option<u32>,
    requests: &[RecapRequest],
) -> Result<Today> {
    let all = topics;
    let mut held = Vec::new();
    for topic in all {
        if let Some(hold) = topic.hold(now) {
            held.push(Held {
                topic: topic.name.clone(),
                until: hold.until,
            });
        }
    }
    let unheld = vault::unheld(all, now);
    let topics = unheld.as_slice();
    let (held_resumes, resumes): (Vec<Resume>, Vec<Resume>) = resumes(all, now)?
        .into_iter()
        .partition(|resume| held.iter().any(|hold| hold.topic == resume.topic));
    let nodes = || in_topics(topics, state);

    let mut done = done_today(topics, state, config, now, taken, examiner_minutes);

    let mut gates = Vec::new();
    for (key, node_state) in nodes() {
        if node_state.gate_ready && !node_state.appeal_open && !node_state.needs_recap() {
            gates.push(key.clone());
        }
    }
    sort_in_graph_order(topics, &mut gates);

    let mut teach_checks = Vec::new();
    if config.target_level == 5 {
        for (key, node_state) in nodes() {
            if node_state.level == 4
                && !node_state.progress.taught
                && !node_state.appeal_open
                && !node_state.tutor_held
            {
                teach_checks.push(key.clone());
            }
        }
        sort_in_graph_order(topics, &mut teach_checks);
    }

    let mut new_today = 0;
    for (_, node_state) in nodes() {
        if let Some(first) = node_state.first_lesson
            && first.with_timezone(now.offset()).date_naive() == now.date_naive()
        {
            new_today += 1;
        }
    }

    let mut warning_items = Vec::new();
    for topic in topics {
        let mut active = Vec::new();
        for module in &topic.graph.modules {
            if module_adds_work(topic, &module.id, state)
                && !module_finished(topic, &module.id, state, config)
            {
                active.push(node_key(&topic.name, &module.id));
            }
        }
        if active.len() > config.max_active_modules {
            warning_items.push(Warning::ActiveModules {
                text: format!(
                    "{} parts are in progress in {} ({}); the limit is {} per subject. Finish \
                     one before starting another",
                    active.len(),
                    topic.title(),
                    active.join(", "),
                    config.max_active_modules
                ),
                topic: topic.name.clone(),
                modules: active,
                limit: config.max_active_modules,
            });
        }
    }
    let warnings = warning_items
        .iter()
        .map(|item| match item {
            Warning::ActiveModules { text, .. } => text.clone(),
        })
        .collect();

    let focus = focus_by_topic(topics, state, config);
    let upcoming = upcoming(topics, state, now);
    let coming_next = coming_next(topics, state, &focus, &upcoming);
    let reentry = reentry_subjects(topics, state, config);
    // A lesson taught today that is still its topic's focus is under way, not done.
    let mut started = Vec::new();
    done.retain(|step| {
        let key = &step.nodes[0];
        let under_way = step.kind == StepKind::Lesson
            && state.level(key) < 3
            && focus
                .iter()
                .any(|item| matches!(item, Focus::Continue { node } if node == key));
        if under_way {
            started.push(key.clone());
        }
        !under_way
    });

    let mut lessons = Vec::new();
    let mut minutes_under_way = 0;
    for item in &focus {
        let next = match item {
            Focus::Continue { node } => {
                let estimate = lesson_minutes(topics, config, node);
                let measured = taken.get(node);
                let charge = charge(estimate, measured);
                let mut lesson = step(StepKind::Lesson, charge, vec![node.clone()]);
                lesson.capstone = find_node(topics, node).is_some_and(|(_, n)| n.capstone);
                lesson.started = started.contains(node);
                if let Some(measured) = measured {
                    if lesson.started {
                        let left_now = left_of(estimate, measured.in_all);
                        minutes_under_way += charge.saturating_sub(left_now);
                    }
                    lesson.spent_minutes = (measured.in_all > 0).then_some(measured.in_all);
                    lesson.unmeasured_sittings =
                        (measured.unmeasured > 0).then_some(measured.unmeasured);
                }
                lesson.estimate_minutes = (charge != estimate).then_some(estimate);
                let new = state.node(node).is_some_and(|n| n.first_lesson.is_none());
                lesson.daily_limit =
                    new && !lesson.started && new_today >= config.schedule.new_per_day;
                lesson
            }
            Focus::Diagnostic { node, module } => {
                let mut diagnostic = step(
                    StepKind::Diagnostic,
                    config.schedule.diagnostic_minutes,
                    vec![node.clone()],
                );
                diagnostic.module = Some(module.clone());
                diagnostic
            }
        };
        lessons.push(next);
    }
    // The lesson under way comes first; the rest keep their turn.
    lessons.sort_by_key(|step| !step.started);

    // Absorb up to three due one-hop foundations into the suggested lesson.
    let mut absorbed_set: BTreeSet<String> = BTreeSet::new();
    if let Some(suggested) = lessons
        .iter_mut()
        .find(|s| s.kind == StepKind::Lesson && !s.daily_limit)
    {
        let absorbed = absorbed_foundations(topics, state, &suggested.nodes[0]);
        suggested.absorbed = absorbed.len();
        absorbed_set.extend(absorbed);
    }

    // Part-confirming checks: covered lessons left at level 3 after a passing walkthrough,
    // once their recap is done and the hold has passed, outside the weekly limit.
    let mut confirm_checks: Vec<String> = Vec::new();
    for topic in topics {
        for node in &topic.graph.nodes {
            if is_part_confirm_check(topic, node, state) {
                confirm_checks.push(node_key(&topic.name, &node.id));
            }
        }
    }
    sort_in_graph_order(topics, &mut confirm_checks);
    let confirm_set: BTreeSet<String> = confirm_checks.iter().cloned().collect();

    // Optional weekly mixed check: active (or keep_fresh) subjects, >= 7 days since last
    // examiner review, unabsorbed due or faded items, at most 5, best remembered first.
    let mut due: Vec<String> = Vec::new();
    for topic in topics {
        if !subject_active_or_keep_fresh(topic, state, config) || !optional_check_ready(topic, now)
        {
            continue;
        }
        for node in &topic.graph.nodes {
            let key = node_key(&topic.name, &node.id);
            if absorbed_set.contains(&key) || confirm_set.contains(&key) {
                continue;
            }
            let Some(node_state) = state.node(&key) else {
                continue;
            };
            if node_state.appeal_open
                || node_state.tutor_held
                || node_state.miss_held
                || node_state.gate_ready
                || node_state.needs_recap()
                || node_state.level < 3
                || node_state.card.is_none()
            {
                continue;
            }
            if node_state.review_due() || node_state.freshness == Some(Freshness::Faded) {
                due.push(key);
            }
        }
    }
    let mut ranked: Vec<ReviewItem> = Vec::new();
    for key in &due {
        let covers_due = due
            .iter()
            .filter(|other| *other != key && covers(topics, key, other))
            .count();
        let node_state = state.node(key);
        let retrievability = node_state.and_then(|n| n.retrievability).unwrap_or(0.0);
        let stale = node_state.is_some_and(|n| n.stale);
        let freshness = node_state.and_then(|n| n.freshness);
        ranked.push(ReviewItem {
            node: key.clone(),
            retrievability,
            covers_due,
            stale,
            freshness,
        });
    }
    ranked.sort_by(|a, b| {
        let tier = |item: &ReviewItem| match item.freshness {
            None => 0u8,
            Some(Freshness::Fading) => 1,
            Some(Freshness::Faded) => 2,
        };
        let covers = |item: &ReviewItem| if item.stale { 0 } else { item.covers_due };
        tier(a)
            .cmp(&tier(b))
            .then_with(|| covers(b).cmp(&covers(a)))
            .then_with(|| b.retrievability.total_cmp(&a.retrievability))
    });
    let reviews_done: usize = done
        .iter()
        .filter(|step| step.kind == StepKind::Reviews)
        .map(|step| step.nodes.len())
        .sum();
    let review_budget = f64::from(budget_minutes) * config.schedule.review_share;
    let cap = (review_budget / f64::from(config.schedule.review_minutes_each)).floor() as usize;
    let fit = cap.min(OPTIONAL_CHECK_MAX).saturating_sub(reviews_done);
    // A due node is left out only when a review that is kept covers it, so two nodes
    // that cover each other cannot both drop out. That review stands in for it.
    let mut kept: Vec<ReviewItem> = Vec::new();
    for mut item in ranked {
        if let Some(review) = kept
            .iter_mut()
            .find(|review| covers(topics, &review.node, &item.node))
        {
            review.covers_due += 1;
            continue;
        }
        if kept.len() < fit {
            item.covers_due = 0;
            kept.push(item);
        }
    }
    let review_minutes = kept.len() as u32 * config.schedule.review_minutes_each;
    let reviews_left = 0;

    // Requested review lessons come first, until a tutor works on them or they are dropped.
    let mut requested_nodes: BTreeSet<String> = BTreeSet::new();
    let mut open = Vec::new();
    for request in requests {
        let Some(topic) = topics.iter().find(|t| t.name == request.topic) else {
            continue;
        };
        let remaining: Vec<String> = open_recap_nodes(topic, request)
            .into_iter()
            .filter(|key| requested_nodes.insert(key.clone()))
            .collect();
        if remaining.is_empty() {
            continue;
        }
        let mut recap = step(StepKind::Lesson, RECAP_MINUTES, remaining);
        recap.topic = Some(topic.name.clone());
        recap.recap = true;
        open.push(recap);
    }

    let (capstone_gates, other_gates): (Vec<String>, Vec<String>) = gates
        .iter()
        .cloned()
        .partition(|key| find_node(topics, key).is_some_and(|(_, node)| node.capstone));

    // Order: requested recaps; started lessons, capstones, and other lessons; post-miss recaps;
    // non-capstone exams and teach-backs; last, the optional check.
    let (started_lessons, other_lessons): (Vec<Step>, Vec<Step>) =
        lessons.into_iter().partition(|step| step.started);
    open.extend(started_lessons);
    for key in &capstone_gates {
        let mut gate = step(
            StepKind::Gate,
            config.schedule.gate_minutes,
            vec![key.clone()],
        );
        gate.capstone = true;
        open.push(gate);
    }
    for key in &confirm_checks {
        if requested_nodes.contains(key) {
            continue;
        }
        let mut check = step(
            StepKind::Reviews,
            config.schedule.review_minutes_each,
            vec![key.clone()],
        );
        check.topic = Some(topic_of(key).to_string());
        check.capstone = true;
        open.push(check);
    }
    open.extend(other_lessons);

    let mut recaps = Vec::new();
    for (key, node_state) in nodes() {
        if node_state.needs_recap() && !requested_nodes.contains(key) && !absorbed_set.contains(key)
        {
            recaps.push(key.clone());
        }
    }
    sort_in_graph_order(topics, &mut recaps);
    for key in &recaps {
        let mut recap = step(StepKind::Lesson, RECAP_MINUTES, vec![key.clone()]);
        recap.recap = true;
        open.push(recap);
    }
    for key in &other_gates {
        open.push(step(
            StepKind::Gate,
            config.schedule.gate_minutes,
            vec![key.clone()],
        ));
    }
    for key in &teach_checks {
        open.push(step(
            StepKind::Teach,
            config.schedule.teach_minutes,
            vec![key.clone()],
        ));
    }
    if !kept.is_empty() {
        let mut check = step(
            StepKind::Reviews,
            review_minutes,
            kept.iter().map(|item| item.node.clone()).collect(),
        );
        check.optional = true;
        open.push(check);
    }

    let minutes_done: u32 = done.iter().map(|step| step.minutes).sum();
    let mut agenda = agenda(
        done,
        open,
        budget_minutes.saturating_sub(minutes_done),
        state,
    );
    for step in agenda
        .iter_mut()
        .filter(|step| step.kind == StepKind::Lesson && step.nodes.len() == 1)
    {
        if let Some((topic, node)) = find_node(all, &step.nodes[0]) {
            step.sources = sources(topic, node);
            step.has_lab = Some(lab::has_lab(topic, node));
        }
    }
    let (appeals, results) = appeals_and_results(topics, state, config, now);
    let mut titles = BTreeMap::new();
    let named = kept
        .iter()
        .map(|item| item.node.as_str())
        .chain(gates.iter().map(String::as_str))
        .chain(teach_checks.iter().map(String::as_str))
        .chain(focus.iter().map(Focus::node))
        .chain(upcoming.iter().map(|item| item.node.as_str()))
        .chain(coming_next.iter().map(|item| item.node.as_str()))
        .chain(appeals.iter().map(|item| item.node.as_str()))
        .chain(results.iter().map(|item| item.node.as_str()))
        .chain(
            agenda
                .iter()
                .flat_map(|step| step.nodes.iter().map(String::as_str)),
        );
    for key in named {
        if let Some((_, node)) = find_node(topics, key) {
            titles.insert(key.to_string(), node.title.clone());
        }
    }
    Ok(Today {
        budget_minutes,
        resumes,
        held_resumes,
        reviews: kept,
        review_minutes,
        reviews_left,
        gates,
        teach_checks,
        focus,
        new_today,
        new_per_day: config.schedule.new_per_day,
        warnings,
        warning_items,
        upcoming,
        coming_next,
        reentry,
        agenda,
        minutes_done,
        minutes_under_way,
        titles,
        held,
        topic_titles: all
            .iter()
            .map(|topic| (topic.name.clone(), topic.title().to_string()))
            .collect(),
        channel: config.learner.channel,
        appeals,
        results,
    })
}

/// The open appeals of `topics`, and the grades given today with where each stands.
fn appeals_and_results(
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
) -> (Vec<OpenAppeal>, Vec<GradedResult>) {
    let mut open = Vec::new();
    let mut results = Vec::new();
    let today = |ts: Time| ts.with_timezone(now.offset()).date_naive() == now.date_naive();
    for topic in topics {
        // A lesson gone from the graph is gone from every view, as derivation ignores it.
        let mut appeals = appeal::appeals(&topic.records);
        appeals.retain(|item| topic.graph.node(&item.of.node).is_some());
        for item in appeals.iter().filter(|item| item.is_open()) {
            open.push(OpenAppeal {
                node: node_key(&topic.name, &item.of.node),
                kind: item.of.kind,
                grade: item.of.grade,
                graded: item.of.ts.with_timezone(now.offset()),
                session: item.of.session.clone(),
                filed: item.filed.ts.with_timezone(now.offset()),
                objection: item.filed.note.clone().unwrap_or_default(),
            });
        }
        for record in &topic.records {
            if !record.kind.is_exam() || topic.graph.node(&record.node).is_none() {
                continue;
            }
            let ruling = appeals
                .iter()
                .find(|item| item.of == record)
                .and_then(|item| item.ruling);
            let appealable = appeal::bar(&topic.records, record).is_none();
            if !today(record.ts) && !ruling.is_some_and(|ruling| today(ruling.ts)) && !appealable {
                continue;
            }
            results.push(graded_result(topic, record, state, config, now));
        }
    }
    open.sort_by_key(|item| item.filed);
    results.sort_by_key(|item| item.at);
    (open, results)
}

/// An exam, review or teach-back record of `topic` that counts, as a result the learner
/// reads: where it stands on appeal, what it did to the lesson's level, and what comes next.
pub fn graded_result(
    topic: &Topic,
    record: &Record,
    state: &State,
    config: &Config,
    now: Time,
) -> GradedResult {
    let appealed = appeal::of_record(&topic.records, record);
    let ruling = appealed.and_then(|item| item.ruling);
    let outcome = appealed.and_then(|item| item.outcome());
    let (level_before, level_after) =
        levels_around(&topic.records, record, &topic.name, &topic.graph);
    let key = node_key(&topic.name, &record.node);
    let latest = appeal::latest_exam(&topic.records, &record.node) == Some(record);
    let next = match state.node(&key) {
        Some(node) if latest => {
            let passed = record.passed() || outcome == Some(Ruling::Regraded);
            next_exam(record, passed, node, config, now)
        }
        _ => None,
    };
    GradedResult {
        node: key,
        kind: record.kind,
        grade: record.grade,
        passed: record.passed(),
        at: record.ts.with_timezone(now.offset()),
        session: record.session.clone(),
        appeal: appealed.map(|item| item.outcome().map_or("open", Ruling::name)),
        reason: ruling.and_then(|ruling| ruling.note.clone()),
        ruled: ruling.map(|ruling| ruling.ts.with_timezone(now.offset())),
        ruled_by: ruling.map(|ruling| ruling.session.clone()),
        appealable: appeal::bar(&topic.records, record).is_none(),
        note: record.note.clone(),
        level_before,
        level_after,
        next,
    }
}

/// What examines the node of `record`, its latest result, next. `passed` is whether the
/// result counts as a pass now. The rules are those that put work in the day: an exam at
/// level 3 once its wait is over, a review when its card opens unless the exam opens first
/// or is open already, a teach-back at level 4 when the target is 5. A result that did not
/// pass brings back its own kind; where that kind no longer applies, as after an exam
/// failed at level 5 or an override since, the node's review is next.
fn next_exam(
    record: &Record,
    passed: bool,
    node: &NodeState,
    config: &Config,
    now: Time,
) -> Option<Next> {
    if node.appeal_open {
        return Some(Next::Ruling);
    }
    let offset = *now.offset();
    let gate = node.gate_opens.map(|opens| opens.with_timezone(&offset));
    let review = (node.level >= 3)
        .then(|| node.review_opens(offset))
        .flatten();
    let again = match record.kind {
        _ if passed => None,
        Kind::Gate => match gate {
            Some(opens) => Some(Next::Date {
                kind: Kind::Gate,
                opens,
            }),
            None if node.level < 3 => Some(Next::Level {
                kind: Kind::Gate,
                level: 3,
            }),
            None => None,
        },
        Kind::Teach if config.target_level < 5 || node.progress.taught => None,
        Kind::Teach if node.level < 4 => Some(Next::Level {
            kind: Kind::Teach,
            level: 4,
        }),
        Kind::Teach => {
            let opens = match node.tutor_hold {
                Some(hold) => record.ts.max(hold),
                None => record.ts,
            };
            Some(Next::Date {
                kind: Kind::Teach,
                opens: opens.with_timezone(&offset),
            })
        }
        _ => None,
    };
    again.or(match (gate, review) {
        (Some(gate), Some(review)) if review < gate && !node.gate_ready => Some(Next::Date {
            kind: Kind::Review,
            opens: review,
        }),
        (Some(opens), _) => Some(Next::Date {
            kind: Kind::Gate,
            opens,
        }),
        (None, Some(opens)) => Some(Next::Date {
            kind: Kind::Review,
            opens,
        }),
        (None, None) => None,
    })
}

/// Whether a step of `step` kind takes records of `kind`.
pub fn examines(step: StepKind, kind: Kind) -> bool {
    matches!(
        (step, kind),
        (StepKind::Reviews, Kind::Review)
            | (StepKind::Gate, Kind::Gate)
            | (StepKind::Teach, Kind::Teach)
    )
}

fn step(kind: StepKind, minutes: u32, nodes: Vec<String>) -> Step {
    let topic = match kind {
        StepKind::Reviews => None,
        _ => nodes.first().map(|node| topic_of(node).to_string()),
    };
    Step {
        kind,
        status: StepStatus::Today,
        minutes,
        nodes,
        topic,
        module: None,
        start: None,
        started: false,
        daily_limit: false,
        takes: None,
        spent_minutes: None,
        unmeasured_sittings: None,
        estimate_minutes: None,
        recap: false,
        absorbed: 0,
        optional: false,
        capstone: false,
        sources: None,
        has_lab: None,
    }
}

/// How many sources `topic`'s `resources.md` lists under `node`; none when it cannot be read.
fn sources(topic: &Topic, node: &Node) -> Option<usize> {
    let text = resources::read(topic).ok()?;
    let sections = resources::sections(&topic.name, &topic.graph, &text, Some(&node.id));
    Some(sections.first().map_or(0, |section| section.items.len()))
}

fn topic_of(key: &str) -> &str {
    key.split_once('/').map_or(key, |(topic, _)| topic)
}

/// The least a lesson under way is charged, unless its whole estimate is less: a lesson that
/// has run over still needs time to close.
const LEAST_LEFT_MINUTES: u32 = 15;

/// What a lesson estimated at `estimate` minutes is charged to the day, under way or done:
/// what was left of it when the day began, its whole estimate when it began today or its
/// time is not known.
fn charge(estimate: u32, taken: Option<&Taken>) -> u32 {
    taken.map_or(estimate, |taken| left_of(estimate, taken.before_today))
}

/// What is left of a lesson estimated at `estimate` minutes that has taken `taken`.
fn left_of(estimate: u32, taken: u32) -> u32 {
    estimate
        .saturating_sub(taken)
        .max(estimate.min(LEAST_LEFT_MINUTES))
}

fn lesson_minutes(topics: &[Topic], config: &Config, key: &str) -> u32 {
    find_node(topics, key)
        .and_then(|(_, node)| node.minutes)
        .unwrap_or(config.schedule.lesson_minutes)
}

/// The steps today's records show were taken, in the order they began, by the same
/// estimates as the steps still open, and a lesson by its charge for the day.
fn done_today(
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
    measured: &BTreeMap<String, Taken>,
    examiner_minutes: Option<u32>,
) -> Vec<Step> {
    let mut records = Vec::new();
    for topic in topics {
        for record in &topic.records {
            let today = record.ts.with_timezone(now.offset()).date_naive() == now.date_naive();
            if today && topic.graph.node(&record.node).is_some() {
                records.push((record.ts, topic, record));
            }
        }
    }
    records.sort_by_key(|(ts, _, _)| *ts);

    let mut done: Vec<Step> = Vec::new();
    for (_, topic, record) in records {
        let key = node_key(&topic.name, &record.node);
        let kind = match record.kind {
            Kind::Review if !crate::state::is_tutor_review(record) => StepKind::Reviews,
            Kind::Gate => StepKind::Gate,
            Kind::Teach => StepKind::Teach,
            Kind::Diagnostic => StepKind::Diagnostic,
            kind if taught(kind) => {
                if !state.node(&key).is_some_and(|n| n.learned_today) {
                    continue;
                }
                StepKind::Lesson
            }
            _ => continue,
        };
        let same = done.iter_mut().find(|step| {
            step.kind == kind
                && match kind {
                    StepKind::Reviews => true,
                    StepKind::Diagnostic => step.topic.as_deref() == Some(topic.name.as_str()),
                    _ => step.nodes[0] == key,
                }
        });
        if let Some(step) = same {
            if kind == StepKind::Reviews && !step.nodes.contains(&key) {
                step.nodes.push(key);
                step.minutes += config.schedule.review_minutes_each;
            }
            continue;
        }
        let minutes = match kind {
            StepKind::Reviews => config.schedule.review_minutes_each,
            StepKind::Gate => config.schedule.gate_minutes,
            StepKind::Teach => config.schedule.teach_minutes,
            StepKind::Lesson => charge(lesson_minutes(topics, config, &key), measured.get(&key)),
            StepKind::Diagnostic => config.schedule.diagnostic_minutes,
        };
        let graph_node = topic.graph.node(&record.node);
        let module = graph_node.map(|node| node_key(&topic.name, &node.module));
        let mut taken = step(kind, minutes, vec![key]);
        taken.status = StepStatus::Done;
        if matches!(kind, StepKind::Gate | StepKind::Lesson) {
            taken.capstone = graph_node.is_some_and(|node| node.capstone);
        }
        if kind == StepKind::Diagnostic {
            taken.module = module;
        }
        if kind == StepKind::Lesson {
            let estimate = lesson_minutes(topics, config, &taken.nodes[0]);
            taken.estimate_minutes = (minutes != estimate).then_some(estimate);
        }
        done.push(taken);
    }
    if let Some(spent) = examiner_minutes {
        let examined: Vec<usize> = done
            .iter()
            .enumerate()
            .filter(|(_, step)| step.kind.examined())
            .map(|(index, _)| index)
            .collect();
        let estimated: u32 = examined.iter().map(|&index| done[index].minutes).sum();
        if !examined.is_empty() && estimated > 0 {
            let mut left = spent;
            let last = examined.len() - 1;
            for (pos, &index) in examined.iter().enumerate() {
                if pos == last {
                    done[index].minutes = left;
                } else {
                    let share = ((u64::from(spent) * u64::from(done[index].minutes)
                        + u64::from(estimated) / 2)
                        / u64::from(estimated)) as u32;
                    let share = share.min(left);
                    done[index].minutes = share;
                    left -= share;
                }
            }
        }
    }
    done
}

/// The done steps, then the open steps that fit `left` minutes in order, then the rest,
/// then the new lessons that wait for tomorrow. A started step always fits, and its
/// minutes come out of `left` first; a waiting one uses none and starts nothing. The
/// first open examiner step starts the one examiner session that takes them all.
fn agenda(done: Vec<Step>, open: Vec<Step>, mut left: u32, state: &State) -> Vec<Step> {
    for step in &open {
        if step.started {
            left = left.saturating_sub(step.minutes);
        }
    }
    let mut fits = Vec::new();
    let mut beyond = Vec::new();
    let mut waiting = Vec::new();
    for mut step in open {
        if step.daily_limit {
            waiting.push(step);
        } else if step.started {
            fits.push(step);
        } else if step.minutes <= left {
            left -= step.minutes;
            fits.push(step);
        } else {
            step.status = StepStatus::Beyond;
            beyond.push(step);
        }
    }
    let mut examiner_started = false;
    let mut steps = done;
    for mut step in fits.into_iter().chain(beyond) {
        let on_lesson = |role: &str| {
            step.nodes
                .first()
                .and_then(|node| node.split_once('/'))
                .map(|(topic, id)| vec![role.to_string(), topic.to_string(), id.to_string()])
        };
        step.start = match step.kind {
            kind if kind.examined() => {
                if examiner_started {
                    None
                } else {
                    examiner_started = true;
                    Some(vec!["examiner".to_string()])
                }
            }
            StepKind::Lesson if step.recap => step.topic.as_ref().map(|topic| {
                let mut args = vec!["tutor".to_string(), topic.clone(), "--about".to_string()];
                for node in &step.nodes {
                    let id = node.split_once('/').map_or(node.as_str(), |(_, id)| id);
                    args.push(id.to_string());
                }
                args
            }),
            StepKind::Lesson => on_lesson("tutor"),
            _ => on_lesson("dean"),
        };
        steps.push(step);
    }
    for status in [StepStatus::Today, StepStatus::Beyond] {
        let mut takes = Takes::default();
        let mut first = None;
        for (index, step) in steps.iter().enumerate() {
            if !step.kind.examined() || step.status != status {
                continue;
            }
            first.get_or_insert(index);
            match step.kind {
                StepKind::Reviews => {
                    takes.reviews += step.nodes.len();
                    for key in &step.nodes {
                        match state.node(key).and_then(|n| n.freshness) {
                            Some(Freshness::Fading) => takes.fading += 1,
                            Some(Freshness::Faded) => takes.faded += 1,
                            None => {}
                        }
                    }
                }
                StepKind::Gate => takes.gates += 1,
                _ => takes.teach_checks += 1,
            }
        }
        if let Some(index) = first {
            steps[index].takes = Some(takes);
        }
    }
    steps.extend(waiting);
    steps
}

/// Gates and capstones that open after now and within `UPCOMING_DAYS`, earliest first.
/// Reviews are never listed in `Coming up`.
fn upcoming(topics: &[Topic], state: &State, now: Time) -> Vec<Upcoming> {
    let until = now + Duration::days(UPCOMING_DAYS);
    let mut items = Vec::new();
    for topic in topics {
        for node in &topic.graph.nodes {
            let key = node_key(&topic.name, &node.id);
            let Some(node_state) = state.node(&key) else {
                continue;
            };
            if node_state.appeal_open {
                continue;
            }
            if let Some(opens) = node_state.gate_opens
                && opens > now
            {
                items.push((opens, key, node.capstone));
            }
        }
    }
    // A stable sort keeps graph order among items that open at the same moment.
    items.sort_by_key(|(opens, _, _)| *opens);
    items
        .into_iter()
        .filter(|(opens, _, _)| *opens <= until)
        .map(|(opens, node, capstone)| Upcoming {
            node,
            kind: UpcomingKind::Gate,
            opens: opens.with_timezone(now.offset()),
            capstone,
        })
        .collect()
}

/// Undated look-ahead for `Coming up`: the next lesson after the current focus and, where
/// a part's capstone is near (at most two lessons left in that part), the capstone.
fn coming_next(
    topics: &[Topic],
    state: &State,
    focus: &[Focus],
    upcoming: &[Upcoming],
) -> Vec<ComingNext> {
    let mut items = Vec::new();
    for item in focus {
        let Focus::Continue { node: focus_key } = item else {
            continue;
        };
        let Some((topic, focus_node)) = find_node(topics, focus_key) else {
            continue;
        };
        let mut next_lesson: Option<(usize, String)> = None;
        let mut seen_focus = false;
        for (index, node) in topic.graph.nodes.iter().enumerate() {
            if node.id == focus_node.id {
                seen_focus = true;
                continue;
            }
            if !seen_focus || node.capstone {
                continue;
            }
            let key = node_key(&topic.name, &node.id);
            if state.level(&key) < 3 {
                next_lesson = Some((index, key));
                break;
            }
        }
        let mut near_capstone: Option<(usize, String)> = None;
        if let Some(capstone) = topic.graph.module_capstone(&focus_node.module) {
            let cap_key = node_key(&topic.name, &capstone.id);
            let cap_state = state.node(&cap_key);
            let already_listed = upcoming.iter().any(|u| u.node == cap_key)
                || cap_state.is_some_and(|s| s.gate_ready || s.level >= 4);
            let remaining = topic
                .graph
                .module_nodes(&focus_node.module)
                .into_iter()
                .filter(|n| n.id != capstone.id && state.level(&node_key(&topic.name, &n.id)) < 3)
                .count();
            if !already_listed && capstone.id != focus_node.id && remaining <= 2 {
                let cap_index = topic
                    .graph
                    .nodes
                    .iter()
                    .position(|n| n.id == capstone.id)
                    .unwrap_or(usize::MAX);
                near_capstone = Some((cap_index, cap_key));
            }
        }
        let mut topic_items: Vec<(usize, ComingNext)> = Vec::new();
        if let Some((index, node)) = next_lesson {
            topic_items.push((
                index,
                ComingNext {
                    node,
                    capstone: false,
                },
            ));
        }
        if let Some((index, node)) = near_capstone {
            topic_items.push((
                index,
                ComingNext {
                    node,
                    capstone: true,
                },
            ));
        }
        topic_items.sort_by_key(|(index, _)| *index);
        items.extend(topic_items.into_iter().map(|(_, item)| item));
    }
    items
}

/// Subjects where two or more finished parts hold faded lessons, from memory state alone.
fn reentry_subjects(topics: &[Topic], state: &State, config: &Config) -> Vec<String> {
    let mut found = Vec::new();
    for topic in topics {
        if !subject_active_or_keep_fresh(topic, state, config) {
            continue;
        }
        let faded_parts = topic
            .graph
            .modules
            .iter()
            .filter(|module| {
                module_finished(topic, &module.id, state, config)
                    && topic
                        .graph
                        .module_nodes(&module.id)
                        .into_iter()
                        .any(|node| {
                            state
                                .node(&node_key(&topic.name, &node.id))
                                .is_some_and(|s| s.freshness == Some(Freshness::Faded))
                        })
            })
            .count();
        if faded_parts >= 2 {
            found.push(topic.name.clone());
        }
    }
    found
}

/// Whether a review of `reviewer` exercises `key` enough to stand in for its review.
fn covers(topics: &[Topic], reviewer: &str, key: &str) -> bool {
    let Some((topic, node)) = find_node(topics, reviewer) else {
        return false;
    };
    for (covered, weight) in &node.covers {
        if *weight >= 0.5 && node_key(&topic.name, covered) == key {
            return true;
        }
    }
    false
}

pub fn find_node<'a>(topics: &'a [Topic], key: &str) -> Option<(&'a Topic, &'a Node)> {
    let (topic_name, id) = key.split_once('/')?;
    let topic = topics.iter().find(|t| t.name == topic_name)?;
    let node = topic.graph.node(id)?;
    Some((topic, node))
}

fn sort_in_graph_order(topics: &[Topic], keys: &mut [String]) {
    let mut order = Vec::new();
    for topic in topics {
        for node in &topic.graph.nodes {
            order.push(node_key(&topic.name, &node.id));
        }
    }
    keys.sort_by_key(|key| order.iter().position(|k| k == key));
}

/// The resume note of each of `topics` that has one, the most recently written first, with
/// who wrote it. An untouched template or a note with no lines is none. `topics` holds
/// every topic, since the strikes in all their logs say who wrote each note.
fn resumes(topics: &[Topic], now: Time) -> Result<Vec<Resume>> {
    let Some(first) = topics.first() else {
        return Ok(Vec::new());
    };
    // A topic's folder sits in the vault's root, which keeps who wrote each note. That
    // record is not evidence: one that cannot be read leaves each note without its writer.
    let root = first.dir.parent().unwrap_or(&first.dir);
    let unread = |err: anyhow::Error| {
        eprintln!("warning: {err:#}; the resume notes show without who wrote them");
    };
    let written = note::written(root).unwrap_or_else(|err| {
        unread(err);
        Vec::new()
    });
    let strikes = strike::struck_runs(topics);
    let mut runs: Option<Vec<runs::Run>> = None;
    let mut found = Vec::new();
    for topic in topics {
        let path = topic.dir.join("resume.md");
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        if note::resume_lines(&text).is_empty() || text.trim() == RESUME_TEMPLATE.trim() {
            continue;
        }
        let modified = metadata
            .modified()
            .with_context(|| format!("reading the time of {}", path.display()))?;
        let lines = note::resume_lines(&text)
            .into_iter()
            .take(note::RESUME_LINES)
            .map(str::to_string)
            .collect();
        let author = strike::resume_author(&written, &strikes, topic, &text);
        let role = match author {
            Some(write) if write.role.is_some() => write.role.clone(),
            Some(write) => {
                let runs = runs.get_or_insert_with(|| {
                    runs::all(root).unwrap_or_else(|err| {
                        unread(err);
                        Vec::new()
                    })
                });
                runs::of_line(runs, &write.session, write.run, write.ts)
                    .map(|run| run.entry.role.clone())
            }
            None => None,
        };
        let when = match author {
            Some(write) => write.ts,
            None => chrono::DateTime::<chrono::Local>::from(modified)
                .fixed_offset()
                .with_nanosecond(0)
                .unwrap_or(now),
        };
        found.push(Resume {
            topic: topic.name.clone(),
            title: topic.title().to_string(),
            lines,
            role,
            written: when.with_timezone(now.offset()),
        });
    }
    found.sort_by_key(|resume| std::cmp::Reverse(resume.written));
    Ok(found)
}

#[derive(Debug, Serialize)]
pub struct Week {
    pub fixed: bool,
    pub slots: Vec<WeekSlot>,
    pub streak: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct WeekSlot {
    pub date: NaiveDate,
    pub start: NaiveTime,
    pub minutes: u32,
    pub status: SlotStatus,
    /// For upcoming slots: reviews due by the slot's start.
    pub reviews_due: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SlotStatus {
    Done,
    /// Ended with no study that day.
    Missed,
    /// Not ended yet and not studied.
    Upcoming,
}

pub fn week(topics: &[Topic], state: &State, config: &Config, now: Time) -> Result<Week> {
    if config.schedule.profile != Profile::Fixed {
        return Ok(Week {
            fixed: false,
            slots: Vec::new(),
            streak: None,
        });
    }
    let mut slots = config.slots()?;
    slots.sort_by_key(|slot| (slot.weekday.num_days_from_monday(), slot.start));

    let mut study_days = BTreeSet::new();
    for topic in topics {
        for record in &topic.records {
            let study = !matches!(record.kind, Kind::Override | Kind::Appeal | Kind::Ruling);
            if study {
                study_days.insert(record.ts.with_timezone(now.offset()).date_naive());
            }
        }
    }

    let today = now.date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let mut week_slots = Vec::new();
    for slot in &slots {
        let date = monday + Duration::days(i64::from(slot.weekday.num_days_from_monday()));
        let Some(start) = slot_time(now, date, slot.start) else {
            continue;
        };
        let end = start + Duration::minutes(i64::from(slot.minutes));
        let (status, reviews_due) = if start <= now && study_days.contains(&date) {
            (SlotStatus::Done, None)
        } else if end <= now {
            (SlotStatus::Missed, None)
        } else {
            (
                SlotStatus::Upcoming,
                Some(reviews_due_by(topics, state, start)),
            )
        };
        week_slots.push(WeekSlot {
            date,
            start: slot.start,
            minutes: slot.minutes,
            status,
            reviews_due,
        });
    }

    let streak = if config.schedule.show_streak {
        Some(streak(&slots, &study_days, now, monday))
    } else {
        None
    };
    Ok(Week {
        fixed: true,
        slots: week_slots,
        streak,
    })
}

fn slot_time(now: Time, date: NaiveDate, start: NaiveTime) -> Option<Time> {
    now.offset()
        .from_local_datetime(&date.and_time(start))
        .single()
}

/// The reviews `today` would list as due at `time`: of topics not held then, and not of
/// a node whose gate is open by then, since the gate is its review.
fn reviews_due_by(topics: &[Topic], state: &State, time: Time) -> usize {
    let unheld = vault::unheld(topics, time);
    let mut count = 0;
    for (_, node_state) in in_topics(&unheld, state) {
        let gate_open = node_state.gate_opens.is_some_and(|opens| opens <= time);
        if node_state.appeal_open {
            continue;
        }
        if node_state.level >= 3
            && let Some(opens) = node_state.review_opens(*time.offset())
            && opens <= time
            && !gate_open
        {
            count += 1;
        }
    }
    count
}

/// Consecutive past slots with study, counting back from the most recent.
fn streak(slots: &[Slot], study_days: &BTreeSet<NaiveDate>, now: Time, monday: NaiveDate) -> usize {
    let Some(first_day) = study_days.first() else {
        return 0;
    };
    let mut count = 0;
    let mut week_start = monday;
    while week_start + Duration::days(6) >= *first_day {
        for slot in slots.iter().rev() {
            let date = week_start + Duration::days(i64::from(slot.weekday.num_days_from_monday()));
            let Some(start) = slot_time(now, date, slot.start) else {
                continue;
            };
            let end = start + Duration::minutes(i64::from(slot.minutes));
            let studied = study_days.contains(&date);
            // A slot still under way breaks no streak until it ends unstudied.
            if start > now || (end > now && !studied) {
                continue;
            }
            if !studied {
                return count;
            }
            count += 1;
        }
        week_start -= Duration::days(7);
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::{Grade, Grader, Kind, Record};
    use crate::graph::Graph;
    use crate::state::derive;
    use chrono::DateTime;

    fn at(text: &str) -> Time {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn rec(ts: &str, node: &str, kind: Kind, grade: Option<Grade>) -> Record {
        Record {
            ts: at(ts),
            node: node.to_string(),
            kind,
            grade,
            level: None,
            assisted: false,
            grader: crate::record::default_grader(kind),
            session: "s".to_string(),
            role: None,
            question: None,
            note: None,
            of: None,
            ruling: None,
            struck: None,
            message: None,
            since: None,
            until: None,
            run: None,
        }
    }

    fn graph(modules: &[(&str, &[&str])]) -> String {
        let mut text = String::new();
        for (module, nodes) in modules {
            text.push_str(&format!(
                "[[module]]\nid = \"{module}\"\ntitle = \"{module}\"\n"
            ));
            for node in *nodes {
                text.push_str(&format!(
                    "[[node]]\nid = \"{node}\"\ntitle = \"{node}\"\nmodule = \"{module}\"\n"
                ));
            }
        }
        text
    }

    fn topic(graph_text: &str, records: Vec<Record>) -> Topic {
        named_topic("t", graph_text, records)
    }

    fn named_topic(name: &str, graph_text: &str, records: Vec<Record>) -> Topic {
        Topic {
            name: name.to_string(),
            dir: std::path::PathBuf::from("/nonexistent"),
            graph: toml::from_str::<Graph>(graph_text).unwrap(),
            records,
            log: Vec::new(),
        }
    }

    fn level_3(node: &str, day: &str) -> Vec<Record> {
        let mut records = Vec::new();
        for hour in ["09", "10", "11"] {
            let ts = format!("2026-11-{day}T{hour}:00:00+00:00");
            records.push(rec(&ts, node, Kind::Practice, Some(Grade::Good)));
        }
        records
    }

    /// Placed at level 4, so the node has a card and is not waiting for a gate.
    fn placed_at_4(node: &str, day: &str) -> Record {
        let ts = format!("2026-11-{day}T11:00:00+00:00");
        let mut record = rec(&ts, node, Kind::Diagnostic, None);
        record.level = Some(4);
        record
    }

    #[test]
    fn reviews_fit_the_budget_and_report_the_rest() {
        let nodes = ["a", "b", "c", "d", "e", "f", "g"];
        let text = format!("keep_fresh = true\n{}", graph(&[("m", &nodes)]));
        let mut records = Vec::new();
        for node in nodes {
            records.push(placed_at_4(node, "01"));
        }
        let topics = vec![topic(&text, records)];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        // Optional check is capped at 5 items and never reports reviews_left.
        assert_eq!(today.reviews.len(), 5);
        assert_eq!(today.review_minutes, 10);
        assert_eq!(today.reviews_left, 0);
        let today =
            super::today(&topics, &state, &config, now, 120, &BTreeMap::new(), None).unwrap();
        assert_eq!(today.reviews.len(), 5);
        assert_eq!(today.reviews_left, 0);
    }

    #[test]
    fn covered_due_nodes_are_dropped_and_coverers_go_first() {
        let text = r#"
keep_fresh = true
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
[[node]]
id = "b"
title = "B"
module = "m"
[[node]]
id = "c"
title = "C"
module = "m"
covers = { "a" = 0.5, "b" = 0.3 }
[[node]]
id = "d"
title = "D"
module = "m"
"#;
        let records = vec![
            placed_at_4("d", "01"),
            placed_at_4("a", "02"),
            placed_at_4("b", "02"),
            placed_at_4("c", "02"),
        ];
        let topics = vec![topic(text, records)];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 200, &BTreeMap::new(), None).unwrap();
        let mut order = Vec::new();
        for item in &today.reviews {
            order.push(item.node.as_str());
        }
        // c covers a enough to stand in for it, so c goes first and a is dropped; b is the
        // best-remembered of the rest.
        assert_eq!(order, vec!["t/c", "t/b", "t/d"]);
        assert_eq!(today.reviews[0].covers_due, 1);
    }

    #[test]
    fn a_review_stands_in_only_for_the_due_reviews_it_drops() {
        let text = r#"
keep_fresh = true
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
[[node]]
id = "b"
title = "B"
module = "m"
covers = { "b" = 1.0 }
[[node]]
id = "c"
title = "C"
module = "m"
covers = { "a" = 0.2, "b" = 0.2 }
[[node]]
id = "x"
title = "X"
module = "m"
covers = { "a" = 0.5 }
[[node]]
id = "y"
title = "Y"
module = "m"
covers = { "a" = 0.5 }
"#;
        let mut records = Vec::new();
        for node in ["x", "y", "a", "b", "c"] {
            records.push(placed_at_4(node, "01"));
        }
        let topics = vec![topic(text, records)];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 200, &BTreeMap::new(), None).unwrap();
        let mut stands_in = Vec::new();
        for item in &today.reviews {
            stands_in.push(format!("{} {}", item.node, item.covers_due));
        }
        // x and y both cover a, which x drops first; b covering itself and c covering
        // lightly stand in for nothing.
        assert_eq!(stands_in, vec!["t/x 1", "t/y 0", "t/b 0", "t/c 0"]);
    }

    #[test]
    fn nodes_that_cover_each_other_leave_one_review_or_defer_both() {
        let text = r#"
keep_fresh = true
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
covers = { "b" = 0.5 }
[[node]]
id = "b"
title = "B"
module = "m"
covers = { "a" = 0.5 }
"#;
        let records = vec![placed_at_4("a", "01"), placed_at_4("b", "02")];
        let topics = vec![topic(text, records)];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 200, &BTreeMap::new(), None).unwrap();
        let order: Vec<&str> = today
            .reviews
            .iter()
            .map(|item| item.node.as_str())
            .collect();
        assert_eq!(order, vec!["t/b"]);
        assert_eq!(today.reviews_left, 0);

        let today = super::today(&topics, &state, &config, now, 4, &BTreeMap::new(), None).unwrap();
        assert!(today.reviews.is_empty());
        assert_eq!(today.reviews_left, 0);
    }

    #[test]
    fn focus_prefers_started_work_then_untouched_then_the_next_module() {
        let text = graph(&[("m1", &["a", "b", "c"]), ("m2", &["x", "y"])]);
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");

        let topics = vec![topic(&text, Vec::new())];
        let state = derive(&topics, &config, now);
        assert_eq!(
            focus(&topics, &state, &config),
            Some(Focus::Diagnostic {
                node: "t/a".to_string(),
                module: "t/m1".to_string()
            })
        );

        let records = vec![rec("2026-11-01T09:00:00+00:00", "b", Kind::Lesson, None)];
        let topics = vec![topic(&text, records)];
        let state = derive(&topics, &config, now);
        assert_eq!(
            focus(&topics, &state, &config),
            Some(Focus::Continue {
                node: "t/b".to_string()
            })
        );

        let mut records = level_3("b", "01");
        records.push(rec("2026-11-01T09:00:00+00:00", "c", Kind::Lesson, None));
        let topics = vec![topic(&text, records)];
        let state = derive(&topics, &config, now);
        assert_eq!(
            focus(&topics, &state, &config),
            Some(Focus::Continue {
                node: "t/c".to_string()
            })
        );

        let mut records = level_3("a", "01");
        records.extend(level_3("b", "01"));
        records.extend(level_3("c", "01"));
        let topics = vec![topic(&text, records)];
        let state = derive(&topics, &config, now);
        assert_eq!(
            focus(&topics, &state, &config),
            Some(Focus::Diagnostic {
                node: "t/x".to_string(),
                module: "t/m2".to_string()
            })
        );
    }

    #[test]
    fn today_rotates_topics_whose_teaching_is_oldest_first() {
        let text = graph(&[("m", &["a", "b"])]);
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let older = vec![rec("2026-11-01T09:00:00+00:00", "b", Kind::Lesson, None)];
        let newer = vec![rec("2026-11-05T09:00:00+00:00", "a", Kind::Lesson, None)];
        let topics = vec![
            named_topic("alpha", &text, older),
            named_topic("beta", &text, newer),
            named_topic("delta", &text, Vec::new()),
            named_topic("gamma", &text, Vec::new()),
        ];
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        let mut keys = Vec::new();
        for focus in &today.focus {
            keys.push(focus.node());
        }
        // Topics never taught come first, by name; then the oldest lesson first.
        assert_eq!(keys, vec!["delta/a", "gamma/a", "alpha/b", "beta/a"]);
        assert_eq!(
            today.focus[0],
            Focus::Diagnostic {
                node: "delta/a".to_string(),
                module: "delta/m".to_string()
            }
        );
    }

    #[test]
    fn gate_ready_nodes_are_not_listed_as_reviews() {
        let text = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
[[node]]
id = "b"
title = "B"
module = "m"
covers = { "a" = 1.0 }
"#;
        let mut records = level_3("a", "01");
        records.push(rec(
            "2026-11-02T12:00:00+00:00",
            "a",
            Kind::Gate,
            Some(Grade::Good),
        ));
        records.extend(level_3("b", "01"));
        let topics = vec![topic(text, records)];
        let config = Config::default();
        let now = at("2026-12-20T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        assert!(state.node("t/a").unwrap().due);
        assert!(state.node("t/b").unwrap().due);
        assert!(state.node("t/b").unwrap().gate_ready);
        let today = today(&topics, &state, &config, now, 200, &BTreeMap::new(), None).unwrap();
        let mut reviews = Vec::new();
        for item in &today.reviews {
            reviews.push(item.node.as_str());
        }
        // b is gate ready, so it neither appears nor stands in for a.
        assert_eq!(reviews, vec!["t/a"]);
        assert_eq!(today.gates, vec!["t/b"]);
        let mut due = Vec::new();
        for item in crate::render::due_items(&topics, &state, now) {
            due.push(item.node);
        }
        assert_eq!(due, vec!["t/a"]);
        let view = crate::render::topic_view(&topics[0], &state, &config, now);
        let flags: Vec<(&str, bool, bool)> = view.modules[0]
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node.review_due, node.gate_ready))
            .collect();
        assert_eq!(flags, vec![("a", true, false), ("b", false, true)]);
    }

    fn opens(today: &Today) -> Vec<(&str, UpcomingKind, String)> {
        today
            .upcoming
            .iter()
            .map(|item| (item.node.as_str(), item.kind, item.opens.to_rfc3339()))
            .collect()
    }

    #[test]
    fn upcoming_lists_dated_work_earliest_first_without_reviews() {
        let text = graph(&[("m", &["a", "b", "c"])]);
        // a is due now. b reached level 3 at 11:00; its gate opens tomorrow. c's review is
        // due in six days, and reviews are never listed under Coming up.
        let mut records = vec![placed_at_4("a", "01"), placed_at_4("c", "09")];
        records.extend(level_3("b", "10"));
        let topics = vec![topic(&text, records)];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            opens(&today),
            vec![(
                "t/b",
                UpcomingKind::Gate,
                "2026-11-11T07:00:00+00:00".to_string()
            )]
        );
        assert_eq!(today.titles["t/b"], "b");
    }

    #[test]
    fn a_review_due_before_the_gate_opens_leaves_only_the_gate_in_upcoming() {
        let text = graph(&[("m", &["b"])]);
        let topics = vec![topic(&text, level_3("b", "10"))];
        let config = Config {
            gate_min_gap_hours: 200,
            ..Config::default()
        };
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            opens(&today),
            vec![(
                "t/b",
                UpcomingKind::Gate,
                "2026-11-18T19:00:00+00:00".to_string()
            )]
        );
    }

    #[test]
    fn the_text_shows_five_upcoming_lines_and_counts_the_rest() {
        let text = graph(&[("m", &["a", "b", "c", "d", "e", "f"])]);
        let mut records = Vec::new();
        for (node, day) in [
            ("a", "01"),
            ("b", "02"),
            ("c", "03"),
            ("d", "04"),
            ("e", "05"),
            ("f", "06"),
        ] {
            records.extend(level_3(node, day));
        }
        let topics = vec![topic(&text, records)];
        let config = Config::default();
        let state = derive(&topics, &config, at("2026-11-06T12:00:00+00:00"));
        let now = at("2026-11-01T12:00:00+00:00");
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        let text = crate::render::today_text(&today);
        assert!(
            text.ends_with(
                "\nComing up\n  Mon 2026-11-02 07:00  exam          t/a a\n  Tue 2026-11-03 07:00  exam          t/b b\n  Wed 2026-11-04 07:00  exam          t/c c\n  Thu 2026-11-05 07:00  exam          t/d d\n  Fri 2026-11-06 07:00  exam          t/e e\n  and 1 more in the next 14 days\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn upcoming_stops_two_weeks_ahead() {
        let text = graph(&[("m", &["a"])]);
        let topics = vec![topic(&text, level_3("a", "10"))];
        let config = Config::default();
        // The gate opens 2026-11-11 07:00.
        let state = derive(&topics, &config, at("2026-11-10T12:00:00+00:00"));
        let near = today(
            &topics,
            &state,
            &config,
            at("2026-10-28T12:00:00+00:00"),
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert_eq!(near.upcoming.len(), 1);
        let far = today(
            &topics,
            &state,
            &config,
            at("2026-10-27T12:00:00+00:00"),
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(far.upcoming.is_empty());
    }

    #[test]
    fn each_topic_with_a_note_has_its_resume_most_recent_first() {
        let dir = tempfile::tempdir().unwrap();
        let text = graph(&[("m", &["a"])]);
        let mut topics = Vec::new();
        for name in ["noted", "fresh", "other"] {
            let mut topic = named_topic(name, &text, Vec::new());
            topic.dir = dir.path().join(name);
            std::fs::create_dir_all(&topic.dir).unwrap();
            topics.push(topic);
        }
        std::fs::write(topics[1].dir.join("resume.md"), RESUME_TEMPLATE).unwrap();
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let resumes = |topics: &[Topic]| {
            today(topics, &state, &config, now, 45, &BTreeMap::new(), None)
                .unwrap()
                .resumes
        };
        assert!(
            resumes(&topics).is_empty(),
            "an untouched template is no note"
        );

        let write = |topic: &Topic, text: &str, seconds: u64| {
            let path = topic.dir.join("resume.md");
            std::fs::write(&path, text).unwrap();
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        write(&topics[0], "Stopped at r1.3, lab half done.\n", 1_000);
        write(&topics[2], "# Resume\n\nRead chapter 2.\n", 2_000);
        let found = resumes(&topics);
        let named: Vec<(&str, &str)> = found
            .iter()
            .map(|resume| (resume.topic.as_str(), resume.title.as_str()))
            .collect();
        assert_eq!(named, [("other", "other"), ("noted", "noted")]);
        assert_eq!(found[0].lines, vec!["Read chapter 2."]);
        assert_eq!(found[1].lines, vec!["Stopped at r1.3, lab half done."]);

        let note: Vec<String> = (1..=8).map(|n| format!("line {n}")).collect();
        write(
            &topics[0],
            &format!("# Resume\n\n{}\n", note.join("\n")),
            3_000,
        );
        let found = resumes(&topics);
        assert_eq!(found[0].topic, "noted");
        assert_eq!(found[0].lines, note);

        write(&topics[0], "# Resume\n\n", 4_000);
        let found = resumes(&topics);
        assert_eq!(found.len(), 1, "a note with no lines is no note");

        write(&topics[0], "Stopped at r1.3.\n", 5_000);
        let held = format!("hold = {{ until = \"2026-11-12\" }}\n{text}");
        topics[2].graph = toml::from_str::<Graph>(&held).unwrap();
        let day = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        let topics_of = |found: &[Resume]| -> Vec<String> {
            found.iter().map(|resume| resume.topic.clone()).collect()
        };
        assert_eq!(topics_of(&day.resumes), ["noted"]);
        assert_eq!(
            topics_of(&day.held_resumes),
            ["other"],
            "a held topic's note is apart from the day's"
        );
        assert_eq!(day.held_resumes[0].lines, vec!["Read chapter 2."]);
    }

    #[test]
    fn a_lesson_at_level_4_is_never_the_next_lesson() {
        let text = graph(&[("m", &["a", "b"])]);
        let config = Config {
            target_level: 5,
            ..Config::default()
        };
        let now = at("2026-11-10T12:00:00+00:00");
        let topics = vec![topic(&text, vec![placed_at_4("a", "01")])];
        let state = derive(&topics, &config, now);
        assert_eq!(
            focus(&topics, &state, &config),
            Some(Focus::Continue {
                node: "t/b".to_string()
            })
        );
        let topics = vec![topic(
            &graph(&[("m", &["a"])]),
            vec![placed_at_4("a", "01")],
        )];
        let state = derive(&topics, &config, now);
        assert_eq!(
            focus(&topics, &state, &config),
            None,
            "its teach-back is the examiner's"
        );
    }

    #[test]
    fn focus_skips_locked_nodes() {
        let text = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
[[node]]
id = "b"
title = "B"
module = "m"
requires = ["a"]
"#;
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let records = vec![
            rec("2026-11-01T09:00:00+00:00", "b", Kind::Lesson, None),
            rec("2026-11-01T09:00:00+00:00", "a", Kind::Lesson, None),
        ];
        let topics = vec![topic(text, records)];
        let state = derive(&topics, &config, now);
        assert_eq!(
            focus(&topics, &state, &config),
            Some(Focus::Continue {
                node: "t/a".to_string()
            })
        );
    }

    #[test]
    fn new_lessons_started_today_are_counted() {
        let nodes = ["a", "b", "c", "d", "e"];
        let text = graph(&[("m", &nodes)]);
        let mut records = Vec::new();
        for node in ["a", "b", "c"] {
            records.push(rec("2026-11-10T09:00:00+00:00", node, Kind::Lesson, None));
        }
        records.push(rec("2026-11-09T09:00:00+00:00", "d", Kind::Lesson, None));
        records.push(rec("2026-11-10T10:00:00+00:00", "d", Kind::Lesson, None));
        let mut config = Config::default();
        config.schedule.new_per_day = 3;
        let now = at("2026-11-10T12:00:00+00:00");
        let topics = vec![topic(&text, records)];
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(today.new_today, 3);
        assert_eq!(today.new_per_day, 3);
    }

    #[test]
    fn a_new_lesson_past_the_daily_limit_says_it_waits_for_tomorrow() {
        let mut records = vec![rec("2026-11-10T09:00:00+00:00", "a", Kind::Lesson, None)];
        records.extend(level_3("a", "10"));
        let topics = vec![
            named_topic("t", &graph(&[("m", &["a", "b"])]), records),
            named_topic(
                "u",
                &graph(&[("m", &["x"])]),
                vec![rec("2026-11-09T09:00:00+00:00", "x", Kind::Lesson, None)],
            ),
        ];
        let mut config = Config::default();
        config.schedule.new_per_day = 1;
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 120, &BTreeMap::new(), None).unwrap();
        let json = serde_json::to_value(&today).unwrap();
        let limited: Vec<(&str, bool)> = json["agenda"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|step| step["status"] != "done")
            .map(|step| {
                (
                    step["nodes"][0].as_str().unwrap(),
                    step["daily_limit"].as_bool().unwrap(),
                )
            })
            .collect();
        // b would be a new lesson, one more than the day allows; x was begun yesterday.
        assert_eq!(limited, [("u/x", false), ("t/b", true)]);
    }

    #[test]
    fn teach_checks_show_only_when_the_target_is_5() {
        let text = graph(&[("m", &["a", "b"])]);
        let mut records = Vec::new();
        for node in ["a", "b"] {
            let mut placed = rec("2026-11-01T09:00:00+00:00", node, Kind::Override, None);
            placed.level = Some(4);
            records.push(placed);
        }
        records.push(rec(
            "2026-11-02T09:00:00+00:00",
            "b",
            Kind::Teach,
            Some(Grade::Good),
        ));
        let now = at("2026-11-03T12:00:00+00:00");
        let topics = vec![topic(&text, records)];
        let mut config = Config::default();
        let state = derive(&topics, &config, now);
        assert!(
            today(&topics, &state, &config, now, 45, &BTreeMap::new(), None)
                .unwrap()
                .teach_checks
                .is_empty()
        );
        config.target_level = 5;
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(today.teach_checks, vec!["t/a"]);
    }

    #[test]
    fn too_many_active_modules_in_one_topic_warn() {
        let text = graph(&[("m1", &["a"]), ("m2", &["b"]), ("m3", &["c"])]);
        let lessons = |nodes: &[&str]| -> Vec<Record> {
            nodes
                .iter()
                .map(|node| rec("2026-11-10T09:00:00+00:00", node, Kind::Lesson, None))
                .collect()
        };
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let topics = vec![
            named_topic("rust", &text, lessons(&["a", "b", "c"])),
            named_topic("go", &text, lessons(&["a", "b"])),
            named_topic("spanish", &text, lessons(&["a", "b"])),
        ];
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        let text = "3 parts are in progress in rust (rust/m1, rust/m2, rust/m3); the limit is 2 \
                    per subject. Finish one before starting another";
        assert_eq!(today.warnings, vec![text.to_string()]);
        assert_eq!(
            serde_json::to_value(&today).unwrap()["warning_items"],
            serde_json::json!([{
                "kind": "active_modules",
                "text": text,
                "topic": "rust",
                "modules": ["rust/m1", "rust/m2", "rust/m3"],
                "limit": 2
            }])
        );
    }

    #[test]
    fn a_placement_that_schedules_nothing_puts_no_part_in_progress() {
        let text = graph(&[("m1", &["a"]), ("m2", &["b"]), ("m3", &["c"])]);
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let warnings = |placed_at: u8| {
            let mut records: Vec<Record> = ["a", "b"]
                .iter()
                .map(|node| rec("2026-11-10T09:00:00+00:00", node, Kind::Lesson, None))
                .collect();
            let mut placed = rec("2026-11-10T09:00:00+00:00", "c", Kind::Diagnostic, None);
            placed.level = Some(placed_at);
            records.push(placed);
            let topics = vec![named_topic("rust", &text, records)];
            let state = derive(&topics, &config, now);
            today(&topics, &state, &config, now, 45, &BTreeMap::new(), None)
                .unwrap()
                .warnings
        };
        assert!(warnings(1).is_empty(), "{:?}", warnings(1));
        assert_eq!(
            warnings(3),
            vec![
                "3 parts are in progress in rust (rust/m1, rust/m2, rust/m3); the limit is 2 \
                 per subject. Finish one before starting another"
                    .to_string()
            ],
            "placed at 3, c has a review and an exam to come"
        );
    }

    /// Each step as `kind status minutes nodes start`, for comparing agendas at a glance.
    fn steps(today: &Today) -> Vec<String> {
        today
            .agenda
            .iter()
            .map(|step| {
                let start = match &step.start {
                    Some(args) => args.join(" "),
                    None => "-".to_string(),
                };
                format!(
                    "{} {} {} {} {start}",
                    step.kind.name(),
                    step.status.name(),
                    step.minutes,
                    step.nodes.join(",")
                )
            })
            .collect()
    }

    #[test]
    fn the_agenda_puts_the_examiner_first_then_one_lesson_per_topic_sized_to_the_day() {
        let text = graph(&[("m", &["a", "g", "n"])]);
        // In t, a is due for review, g waits for its exam and n is the next lesson. In u,
        // whose last lesson is older, x is the next lesson.
        let mut records = vec![placed_at_4("a", "01")];
        records.extend(level_3("g", "08"));
        let topics = vec![
            named_topic("t", &text, records),
            named_topic(
                "u",
                &graph(&[("m", &["x"])]),
                vec![rec("2026-11-02T09:00:00+00:00", "x", Kind::Lesson, None)],
            ),
        ];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            steps(&today),
            vec![
                "lesson today 30 u/x tutor u x",
                "gate today 10 t/g examiner",
                "reviews today 2 t/a -",
                "lesson beyond 30 t/n tutor t n",
            ]
        );
        assert_eq!(today.minutes_done, 0);
        assert_eq!(today.agenda[0].topic.as_deref(), Some("u"));
        assert_eq!(today.agenda[2].topic, None);
    }

    #[test]
    fn a_placement_check_starts_the_dean_on_the_lesson_whose_part_it_checks() {
        let topics = vec![
            named_topic("t", &graph(&[("m", &["a", "b"])]), Vec::new()),
            named_topic(
                "u",
                &graph(&[("m", &["x"])]),
                vec![rec("2026-11-02T09:00:00+00:00", "x", Kind::Lesson, None)],
            ),
        ];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 120, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            steps(&today),
            vec![
                "diagnostic today 15 t/a dean t a",
                "lesson today 30 u/x tutor u x"
            ]
        );
    }

    #[test]
    fn only_a_part_the_day_lists_a_placement_check_for_takes_one() {
        let held = format!(
            "hold = {{ until = \"2026-12-01\" }}\n{}",
            graph(&[("m", &["h"])])
        );
        let topics = vec![
            named_topic(
                "t",
                &graph(&[("m", &["a", "b"]), ("n", &["c"])]),
                Vec::new(),
            ),
            named_topic(
                "u",
                &graph(&[("m", &["x"])]),
                vec![rec("2026-11-02T09:00:00+00:00", "x", Kind::Lesson, None)],
            ),
            named_topic("w", &held, Vec::new()),
        ];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let listed = |key| placement_listed(&topics, &state, &config, now, key);
        assert!(listed("t/a"));
        assert!(listed("t/b"), "a lesson of the part the check places");
        assert!(!listed("t/c"), "a part that waits its turn");
        assert!(!listed("u/x"), "a part already started");
        assert!(!listed("w/h"), "a subject on hold");
        assert!(!listed("t/z"));
    }

    #[test]
    fn the_first_examined_step_of_each_status_counts_what_the_examiner_takes_with_it() {
        let text = graph(&[("m", &["a", "b", "g", "h", "n"])]);
        let mut records = vec![placed_at_4("a", "01"), placed_at_4("b", "01")];
        records.extend(level_3("g", "08"));
        records.extend(level_3("h", "08"));
        let topics = vec![topic(&text, records)];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        // The review share of 15 minutes holds one review of 2, then one exam of 10 fits and
        // the second does not.
        let today = today(&topics, &state, &config, now, 15, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            steps(&today),
            vec![
                "gate today 10 t/g examiner",
                "reviews today 2 t/a -",
                "lesson beyond 30 t/n tutor t n",
                "gate beyond 10 t/h -",
            ]
        );
        let takes: Vec<Option<Takes>> = today.agenda.iter().map(|step| step.takes).collect();
        let counted = |reviews, fading, faded, gates| {
            Some(Takes {
                reviews,
                fading,
                faded,
                gates,
                teach_checks: 0,
            })
        };
        assert_eq!(
            takes,
            [counted(1, 0, 0, 1), None, None, counted(0, 0, 0, 1)]
        );
        let json = serde_json::to_value(&today.agenda).unwrap();
        assert_eq!(
            json[0]["takes"],
            serde_json::json!({"reviews": 1, "fading": 0, "faded": 0, "gates": 1, "teach_checks": 0})
        );
        assert_eq!(json[1].get("takes"), None);
    }

    #[test]
    fn the_text_follows_the_agenda_and_sets_apart_what_does_not_fit() {
        let text = graph(&[("m", &["a", "g", "n"])]);
        let mut records = vec![placed_at_4("a", "01")];
        records.extend(level_3("g", "08"));
        records.push(rec(
            "2026-11-10T08:00:00+00:00",
            "a",
            Kind::Review,
            Some(Grade::Good),
        ));
        let topics = vec![
            named_topic("t", &text, records),
            named_topic(
                "u",
                &graph(&[("m", &["x"])]),
                vec![rec("2026-11-02T09:00:00+00:00", "x", Kind::Lesson, None)],
            ),
        ];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        let text = crate::render::today_text(&today);
        assert!(text.starts_with("Today: 45 minutes, 2 done\n"), "{text}");
        assert!(
            text.contains(
                "\nNext\n  u/x x  30 min\n\nExams ready\n  t/g g  10 min\n\nIf you have more time\n  lesson  t/n n  30 min\n\nDone today\n  quick check  t/a a  2 min\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn work_done_today_is_listed_done_and_uses_the_day() {
        let text = graph(&[("m", &["a", "b"])]);
        let records = vec![
            rec("2026-11-10T09:00:00+00:00", "a", Kind::Lesson, None),
            rec(
                "2026-11-10T09:20:00+00:00",
                "a",
                Kind::Practice,
                Some(Grade::Good),
            ),
        ];
        let topics = vec![
            named_topic("t", &text, records),
            named_topic(
                "u",
                &graph(&[("m", &["x"])]),
                vec![rec("2026-11-02T09:00:00+00:00", "x", Kind::Lesson, None)],
            ),
        ];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 60, &BTreeMap::new(), None).unwrap();
        // a is still t's next lesson, so it is under way rather than done: one open step,
        // first under Next, its minutes charged once.
        assert_eq!(today.minutes_done, 0);
        assert_eq!(
            steps(&today),
            vec![
                "lesson today 30 t/a tutor t a",
                "lesson today 30 u/x tutor u x",
            ]
        );
        assert!(today.agenda[0].started);
        assert!(!today.agenda[1].started);
        let shown = crate::render::today_text(&today);
        assert!(
            shown.contains("\nNext\n  t/a a  30 min, started\n  u/x x  30 min\n"),
            "{shown}"
        );
        assert!(!shown.contains("Done today"), "{shown}");

        let today =
            super::today(&topics, &state, &config, now, 20, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            steps(&today),
            vec![
                "lesson today 30 t/a tutor t a",
                "lesson beyond 30 u/x tutor u x",
            ],
            "a started lesson stays under Next whatever the time left"
        );

        let mut records = topics[0].records.clone();
        for hour in ["10", "11"] {
            let mut pass = rec(
                &format!("2026-11-10T{hour}:00:00+00:00"),
                "a",
                Kind::Practice,
                Some(Grade::Good),
            );
            pass.question = Some(format!("question {hour}"));
            records.push(pass);
        }
        let topics = vec![named_topic("t", &text, records), topics[1].clone()];
        let state = derive(&topics, &config, now);
        let today =
            super::today(&topics, &state, &config, now, 60, &BTreeMap::new(), None).unwrap();
        assert_eq!(today.minutes_done, 30);
        assert_eq!(
            steps(&today),
            vec![
                "lesson done 30 t/a -",
                "lesson today 30 u/x tutor u x",
                "lesson beyond 30 t/b tutor t b",
            ],
            "at level 3 a is no longer the next lesson, so it is done"
        );
    }

    #[test]
    fn one_open_examiner_step_starts_the_examiner_even_when_the_first_is_beyond_the_day() {
        let text = graph(&[("m", &["a", "g", "l"])]);
        let mut records = vec![placed_at_4("a", "01")];
        records.extend(level_3("g", "08"));
        records.push(rec("2026-11-10T09:00:00+00:00", "l", Kind::Lesson, None));
        let topics = vec![topic(&text, records)];
        let mut config = Config::default();
        config.schedule.review_minutes_each = 20;
        config.schedule.review_share = 1.0;
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        // The lesson started today keeps 30 minutes, leaving 15: the 20-minute review does
        // not fit, the exam does, and it starts the examiner that also takes the review.
        assert_eq!(
            steps(&today),
            vec![
                "lesson today 30 t/l tutor t l",
                "gate today 10 t/g examiner",
                "reviews beyond 20 t/a -",
            ]
        );
    }

    #[test]
    fn a_node_can_carry_its_own_lesson_minutes() {
        let text = "[[module]]\nid = \"m\"\ntitle = \"m\"\n[[node]]\nid = \"a\"\ntitle = \"a\"\nmodule = \"m\"\nminutes = 20\n";
        let topics = vec![topic(
            text,
            vec![rec("2026-11-02T09:00:00+00:00", "a", Kind::Lesson, None)],
        )];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(steps(&today), vec!["lesson today 20 t/a tutor t a"]);
    }

    #[test]
    fn budget_comes_from_flag_slot_or_default() {
        let mut config = Config::default();
        let tuesday_evening = at("2026-11-10T18:00:00+00:00");
        assert_eq!(budget(&config, tuesday_evening, Some(90)).unwrap(), 90);
        assert_eq!(budget(&config, tuesday_evening, None).unwrap(), 45);
        config.schedule.profile = Profile::Fixed;
        config.schedule.slots = vec!["tue 17:30 1h".to_string(), "tue 20:00 2h".to_string()];
        assert_eq!(budget(&config, tuesday_evening, None).unwrap(), 60);
        let later = at("2026-11-10T19:00:00+00:00");
        assert_eq!(budget(&config, later, None).unwrap(), 120);
        let night = at("2026-11-10T23:00:00+00:00");
        assert_eq!(budget(&config, night, None).unwrap(), 45);
    }

    #[test]
    fn the_minutes_given_for_a_day_hold_for_that_day() {
        let config = Config::default();
        let now = at("2026-11-10T18:00:00+00:00");
        let given = Day {
            date: now.date_naive(),
            minutes: 120,
        };
        assert_eq!(day_budget(&config, now, None, Some(&given)).unwrap(), 120);
        assert_eq!(
            day_budget(&config, now, Some(30), Some(&given)).unwrap(),
            30
        );
        let tomorrow = at("2026-11-11T08:00:00+00:00");
        assert_eq!(
            day_budget(&config, tomorrow, None, Some(&given)).unwrap(),
            45
        );
    }

    #[test]
    fn week_marks_slots_and_counts_the_streak() {
        let text = graph(&[("m", &["a"])]);
        let mut records = level_3("a", "02");
        records.push(rec(
            "2026-11-04T19:30:00+00:00",
            "a",
            Kind::Practice,
            Some(Grade::Good),
        ));
        records.push(rec(
            "2026-11-09T19:30:00+00:00",
            "a",
            Kind::Practice,
            Some(Grade::Good),
        ));
        let mut config = Config::default();
        config.schedule.profile = Profile::Fixed;
        config.schedule.slots = vec![
            "mon 19:00 45m".to_string(),
            "wed 19:00 45m".to_string(),
            "fri 19:00 45m".to_string(),
        ];
        config.schedule.show_streak = true;
        let now = at("2026-11-12T12:00:00+00:00");
        let topics = vec![topic(&text, records)];
        let state = derive(&topics, &config, now);
        let week = week(&topics, &state, &config, now).unwrap();
        let mut statuses = Vec::new();
        for slot in &week.slots {
            statuses.push(slot.status);
        }
        assert_eq!(
            statuses,
            vec![SlotStatus::Done, SlotStatus::Missed, SlotStatus::Upcoming]
        );
        // a waits for its exam, which stands in for its review.
        assert_eq!(week.slots[2].reviews_due, Some(0));
        assert_eq!(week.streak, Some(0));

        let now = at("2026-11-11T12:00:00+00:00");
        let week = super::week(&topics, &state, &config, now).unwrap();
        assert_eq!(week.streak, Some(1));
    }

    #[test]
    fn a_week_slot_is_missed_once_it_ends_and_counts_reviews_as_today_does() {
        // In t, a is due for review from 11-04 and g's exam opens on 11-03, so g's exam
        // stands in for its review. h is held until Tuesday 11-10, with b due.
        let mut records = vec![placed_at_4("a", "01")];
        records.extend(level_3("g", "02"));
        records.push(rec("2026-11-06T19:10:00+00:00", "n", Kind::Lesson, None));
        let held = format!(
            "hold = {{ until = \"2026-11-10\" }}\n{}",
            graph(&[("m", &["b"])])
        );
        let topics = vec![
            named_topic("t", &graph(&[("m", &["a", "g", "n"])]), records),
            named_topic("h", &held, vec![placed_at_4("b", "01")]),
        ];
        let mut config = Config::default();
        config.schedule.profile = Profile::Fixed;
        config.schedule.slots = vec!["mon 19:00 45m".to_string(), "fri 19:00 45m".to_string()];
        config.schedule.show_streak = true;

        let during = at("2026-11-09T19:05:00+00:00");
        let state = derive(&topics, &config, during);
        let week = week(&topics, &state, &config, during).unwrap();
        let slots: Vec<(SlotStatus, Option<usize>)> = week
            .slots
            .iter()
            .map(|slot| (slot.status, slot.reviews_due))
            .collect();
        assert_eq!(
            slots,
            vec![
                (SlotStatus::Upcoming, Some(1)),
                (SlotStatus::Upcoming, Some(2))
            ],
            "Monday's slot is under way; h is back by Friday"
        );
        assert_eq!(week.streak, Some(2), "a slot under way breaks no streak");

        let after = at("2026-11-09T19:45:00+00:00");
        let week = super::week(&topics, &state, &config, after).unwrap();
        assert_eq!(week.slots[0].status, SlotStatus::Missed);
        assert_eq!(week.streak, Some(0));
    }

    /// A record of `kind` about another record of `node`, at `of`.
    fn about(ts: &str, node: &str, kind: Kind, of: &str, session: &str, note: &str) -> Record {
        let mut record = rec(ts, node, kind, None);
        record.of = Some(at(of));
        record.session = session.to_string();
        record.note = Some(note.to_string());
        record
    }

    fn graded(ts: &str, node: &str, grade: Grade, session: &str) -> Record {
        let mut record = rec(ts, node, Kind::Gate, Some(grade));
        record.session = session.to_string();
        record
    }

    #[test]
    fn results_carry_todays_rulings_and_what_can_still_be_appealed() {
        let gate = "2026-11-02T09:00:00+00:00";
        let mut records = Vec::new();
        for node in ["a", "b", "c"] {
            records.extend(level_3(node, "01"));
        }
        records.push(graded(gate, "a", Grade::Again, "e1"));
        records.push(graded(gate, "b", Grade::Again, "e1"));
        records.push(graded(gate, "c", Grade::Good, "e1"));
        records.push(about(
            "2026-11-02T10:00:00+00:00",
            "a",
            Kind::Appeal,
            gate,
            "e1",
            "unclear",
        ));
        let mut ruling = about(
            "2026-11-03T09:00:00+00:00",
            "a",
            Kind::Ruling,
            gate,
            "d1",
            "right",
        );
        ruling.ruling = Some(Ruling::Regraded);
        records.push(ruling);
        let topics = vec![topic(&graph(&[("m", &["a", "b", "c"])]), records)];
        let config = Config::default();
        let now = at("2026-11-03T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            serde_json::to_value(&today.results).unwrap(),
            serde_json::json!([
                {
                    "node": "t/a", "kind": "gate", "grade": "again", "passed": false,
                    "at": "2026-11-02T09:00:00Z", "session": "e1", "appeal": "regraded",
                    "reason": "right", "ruled": "2026-11-03T09:00:00Z",
                    "ruled_by": "d1", "appealable": false, "note": null,
                    "level_before": 3, "level_after": 4,
                    "next": {"after": "date", "kind": "review", "opens": "2026-11-10T00:00:00Z"}
                },
                {
                    "node": "t/b", "kind": "gate", "grade": "again", "passed": false,
                    "at": "2026-11-02T09:00:00Z", "session": "e1", "appeal": null,
                    "reason": null, "ruled": null,
                    "ruled_by": null, "appealable": true, "note": null,
                    "level_before": 3, "level_after": 3,
                    "next": {"after": "date", "kind": "gate", "opens": "2026-11-03T05:00:00Z"}
                }
            ])
        );
        let text = crate::render::today_text(&today);
        assert!(
            text.contains(
                "\nRulings today\n  t/a a  exam of Mon 2026-11-02 09:00, graded again: regraded, it counts as passed\n    \"right\"\n"
            ),
            "{text}"
        );
        let tomorrow = at("2026-11-04T12:00:00+00:00");
        let later = super::today(
            &topics,
            &state,
            &config,
            tomorrow,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        let nodes: Vec<&str> = later.results.iter().map(|r| r.node.as_str()).collect();
        assert_eq!(nodes, ["t/b"], "a ruling is news on its day only");
    }

    #[test]
    fn a_lesson_gone_from_the_graph_takes_its_appeals_and_results_with_it() {
        let gate = "2026-11-03T09:00:00+00:00";
        let mut records = level_3("x", "01");
        records.push(graded(gate, "x", Grade::Again, "e1"));
        records.push(about(
            "2026-11-03T10:00:00+00:00",
            "x",
            Kind::Appeal,
            gate,
            "e1",
            "unclear",
        ));
        let topics = vec![topic(&graph(&[("m", &["a"])]), records)];
        let config = Config::default();
        let now = at("2026-11-03T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert!(today.appeals.is_empty());
        assert!(today.results.is_empty());
        assert!(
            today
                .agenda
                .iter()
                .all(|step| step.status != StepStatus::Done),
            "{:?}",
            today.agenda
        );
    }

    #[test]
    fn a_lesson_held_for_tomorrow_uses_no_minutes_and_starts_nothing() {
        let mut records = vec![rec("2026-11-10T09:00:00+00:00", "a", Kind::Lesson, None)];
        records.extend(level_3("a", "10"));
        let mut placed = rec("2026-11-08T09:00:00+00:00", "y", Kind::Diagnostic, None);
        placed.level = Some(0);
        let topics = vec![
            named_topic("t", &graph(&[("m", &["a", "b"])]), records),
            named_topic(
                "u",
                &graph(&[("m", &["x"])]),
                vec![rec("2026-11-09T09:00:00+00:00", "x", Kind::Lesson, None)],
            ),
            named_topic("w", &graph(&[("m", &["y"])]), vec![placed]),
        ];
        let mut config = Config::default();
        config.schedule.new_per_day = 1;
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 60, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            steps(&today),
            vec![
                "lesson done 30 t/a -",
                "lesson today 30 u/x tutor u x",
                "lesson today 30 w/y -",
                "lesson today 30 t/b -",
            ]
        );
        let limited: Vec<bool> = today.agenda.iter().map(|step| step.daily_limit).collect();
        assert_eq!(limited, [false, false, true, true]);
        let text = crate::render::today_text(&today);
        assert!(
            text.contains(
                "\nNext\n  u/x x  30 min\n  w/y y  waits for tomorrow\n  t/b b  waits for tomorrow\n  1 new lesson started today, the daily limit."
            ),
            "{text}"
        );
    }

    #[test]
    fn a_week_counts_only_study_and_leaves_out_lessons_under_appeal() {
        let review = "2026-11-02T11:00:00+00:00";
        let mut c_review = rec(review, "c", Kind::Review, Some(Grade::Again));
        c_review.session = "e1".to_string();
        let mut override_b = rec("2026-11-04T10:00:00+00:00", "b", Kind::Override, None);
        override_b.level = Some(2);
        override_b.note = Some("knew it".to_string());
        let records = vec![
            rec("2026-10-20T09:00:00+00:00", "c", Kind::Diagnostic, None),
            rec("2026-11-02T10:00:00+00:00", "a", Kind::Lesson, None),
            c_review,
            override_b,
            about(
                "2026-11-04T11:00:00+00:00",
                "c",
                Kind::Appeal,
                review,
                "e1",
                "unclear",
            ),
        ];
        let mut records = records;
        records[0].level = Some(4);
        let topics = vec![topic(&graph(&[("m", &["a", "b", "c"])]), records)];
        let mut config = Config::default();
        config.schedule.profile = Profile::Fixed;
        config.schedule.slots = vec![
            "mon 19:00 45m".to_string(),
            "wed 19:00 45m".to_string(),
            "fri 19:00 45m".to_string(),
        ];
        config.schedule.show_streak = true;
        let now = at("2026-11-05T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let week = week(&topics, &state, &config, now).unwrap();
        let statuses: Vec<SlotStatus> = week.slots.iter().map(|slot| slot.status).collect();
        assert_eq!(
            statuses,
            [SlotStatus::Done, SlotStatus::Missed, SlotStatus::Upcoming],
            "an override and an appeal are not study"
        );
        assert_eq!(week.slots[2].reviews_due, Some(0), "c is under appeal");
        assert_eq!(week.streak, Some(0));
    }

    /// The latest result of `t/a` as `opsi today` gives it, and when its card opens.
    fn latest_result(
        records: Vec<Record>,
        config: &Config,
        now: &str,
    ) -> (GradedResult, Option<Time>) {
        let topic = topic(&graph(&[("m", &["a"])]), records);
        let now = at(now);
        let state = derive(std::slice::from_ref(&topic), config, now);
        let latest = appeal::latest_exam(&topic.records, "a").unwrap();
        let result = graded_result(&topic, latest, &state, config, now);
        let card = state.node("t/a").unwrap().card.as_ref();
        (result, card.map(|card| card.opens(*now.offset())))
    }

    fn set_level(ts: &str, kind: Kind, level: u8) -> Record {
        let mut record = rec(ts, "a", kind, None);
        record.level = Some(level);
        record
    }

    #[test]
    fn an_open_exam_stands_in_for_a_review_that_opened_before_it() {
        let failed = rec(
            "2026-11-04T09:00:00+00:00",
            "a",
            Kind::Review,
            Some(Grade::Again),
        );
        let records = vec![placed_at_4("a", "01"), failed];
        let config = Config {
            gate_min_gap_hours: 48,
            ..Config::default()
        };
        let gate = Next::Date {
            kind: Kind::Gate,
            opens: at("2026-11-06T09:00:00+00:00"),
        };
        let (result, card) = latest_result(records.clone(), &config, "2026-11-04T10:00:00+00:00");
        assert_eq!(
            result.next,
            Some(Next::Date {
                kind: Kind::Review,
                opens: at("2026-11-06T00:00:00+00:00"),
            }),
            "the review opens first"
        );
        assert_eq!(card, Some(at("2026-11-06T00:00:00+00:00")));
        let (result, _) = latest_result(records, &config, "2026-11-07T10:00:00+00:00");
        assert_eq!(result.next, Some(gate), "the open exam is its review");
    }

    #[test]
    fn a_result_whose_kind_does_not_come_back_gives_the_scheduled_review() {
        let target_5 = Config {
            target_level: 5,
            ..Config::default()
        };
        let review = |card: Option<Time>| {
            card.map(|opens| Next::Date {
                kind: Kind::Review,
                opens,
            })
        };
        let failed = |ts: &str, kind: Kind| rec(ts, "a", kind, Some(Grade::Again));

        // An exam failed at level 5 keeps level 5, where reviews go on.
        let records = vec![
            set_level("2026-11-01T09:00:00+00:00", Kind::Override, 5),
            failed("2026-11-04T09:00:00+00:00", Kind::Gate),
        ];
        let (result, card) = latest_result(records, &target_5, "2026-11-04T10:00:00+00:00");
        assert_eq!((result.level_before, result.level_after), (5, 5));
        assert!(card.is_some());
        assert_eq!(result.next, review(card));

        // An exam failed at 3, then an override or a placement to 4.
        for kind in [Kind::Override, Kind::Diagnostic] {
            let mut records = level_3("a", "01");
            records.push(failed("2026-11-02T12:00:00+00:00", Kind::Gate));
            records.push(set_level("2026-11-02T13:00:00+00:00", kind, 4));
            let config = Config::default();
            let (result, card) = latest_result(records, &config, "2026-11-02T14:00:00+00:00");
            assert_eq!(
                (result.level_before, result.level_after),
                (3, 3),
                "{kind:?}"
            );
            assert!(card.is_some(), "{kind:?}");
            assert_eq!(result.next, review(card), "{kind:?}");
        }

        // A teach-back failed at 4 comes back at once, unless an override takes the
        // lesson to 5 or the target is 4.
        let teach = vec![
            placed_at_4("a", "01"),
            failed("2026-11-02T09:00:00+00:00", Kind::Teach),
        ];
        let now = "2026-11-02T10:00:00+00:00";
        let (result, _) = latest_result(teach.clone(), &target_5, now);
        assert_eq!(
            result.next,
            Some(Next::Date {
                kind: Kind::Teach,
                opens: at("2026-11-02T09:00:00+00:00"),
            })
        );
        let mut overridden = teach.clone();
        overridden.push(set_level("2026-11-02T09:30:00+00:00", Kind::Override, 5));
        let (result, card) = latest_result(overridden, &target_5, now);
        assert!(card.is_some());
        assert_eq!(result.next, review(card));
        let (result, card) = latest_result(teach, &Config::default(), now);
        assert!(card.is_some());
        assert_eq!(result.next, review(card));
    }

    #[test]
    fn an_upheld_exam_comes_back_and_one_set_aside_leaves_the_exam_ahead() {
        let gate = "2026-11-02T12:00:00+00:00";
        let mut records = level_3("a", "01");
        records.push(graded(gate, "a", Grade::Again, "e1"));
        records.push(about(
            "2026-11-02T13:00:00+00:00",
            "a",
            Kind::Appeal,
            gate,
            "e1",
            "unclear",
        ));
        let ruled = |ruling: Ruling| {
            let mut records = records.clone();
            let mut record = about(
                "2026-11-03T09:00:00+00:00",
                "a",
                Kind::Ruling,
                gate,
                "d1",
                "because",
            );
            record.ruling = Some(ruling);
            records.push(record);
            latest_result(records, &Config::default(), "2026-11-03T10:00:00+00:00").0
        };
        let upheld = ruled(Ruling::Upheld);
        assert_eq!((upheld.level_before, upheld.level_after), (3, 3));
        assert_eq!(
            upheld.next,
            Some(Next::Date {
                kind: Kind::Gate,
                opens: at("2026-11-03T08:00:00+00:00"),
            }),
            "a failed gate at 3 waits gate_min_gap_hours again"
        );
        let set_aside = ruled(Ruling::SetAside);
        assert_eq!((set_aside.level_before, set_aside.level_after), (3, 3));
        assert_eq!(
            set_aside.next,
            Some(Next::Date {
                kind: Kind::Gate,
                opens: at("2026-11-02T07:00:00+00:00"),
            }),
            "the wait from reaching 3 still holds"
        );
    }

    #[test]
    fn a_lapsed_node_below_level_3_is_not_put_up_for_review() {
        let text = graph(&[("m", &["a"])]);
        let mut placed = rec("2026-11-01T11:00:00+00:00", "a", Kind::Diagnostic, None);
        placed.level = Some(3);
        let records = vec![
            placed,
            rec(
                "2026-11-02T12:00:00+00:00",
                "a",
                Kind::Gate,
                Some(Grade::Again),
            ),
        ];
        let topics = vec![topic(&text, records)];
        let config = Config::default();
        let now = at("2026-11-05T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert!(today.reviews.is_empty());
        assert_eq!(
            today.focus,
            vec![Focus::Continue {
                node: "t/a".to_string()
            }]
        );
    }

    #[test]
    fn a_lesson_on_a_placed_node_does_not_use_a_new_lesson_slot() {
        let text = graph(&[("m", &["a", "b"])]);
        let records = vec![
            placed_at_4("a", "01"),
            rec("2026-11-10T09:00:00+00:00", "a", Kind::Lesson, None),
        ];
        let topics = vec![topic(&text, records)];
        let mut config = Config::default();
        config.schedule.new_per_day = 1;
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 90, &BTreeMap::new(), None).unwrap();
        assert_eq!(today.new_today, 0);
        let lesson = today
            .agenda
            .iter()
            .find(|step| step.kind == StepKind::Lesson && step.nodes == vec!["t/b"])
            .unwrap();
        assert_eq!(lesson.status, StepStatus::Today);
        assert!(!lesson.daily_limit);
    }

    #[test]
    fn best_remembered_reviews_come_first_and_stale_covers_do_not_lift() {
        let text = r#"
keep_fresh = true
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
[[node]]
id = "b"
title = "B"
module = "m"
[[node]]
id = "c"
title = "C"
module = "m"
covers = { "d" = 0.5 }
[[node]]
id = "d"
title = "D"
module = "m"
[[node]]
id = "e"
title = "E"
module = "m"
covers = { "f" = 0.5, "g" = 0.5 }
[[node]]
id = "f"
title = "F"
module = "m"
[[node]]
id = "g"
title = "G"
module = "m"
"#;
        let placed_on = |node: &str, ts: &str| {
            let mut record = rec(ts, node, Kind::Diagnostic, None);
            record.level = Some(4);
            record
        };
        // With now on 2026-11-22: a, b, c, d are due and not stale (recall >= 0.60);
        // e, f, g are stale (recall < 0.60), with recall f > e > g.
        let records = vec![
            placed_on("a", "2026-11-14T11:00:00+00:00"),
            placed_on("b", "2026-11-11T11:00:00+00:00"),
            placed_on("c", "2026-11-10T11:00:00+00:00"),
            placed_on("d", "2026-11-13T11:00:00+00:00"),
            placed_on("e", "2026-10-18T11:00:00+00:00"),
            placed_on("f", "2026-10-28T11:00:00+00:00"),
            placed_on("g", "2026-10-10T11:00:00+00:00"),
        ];
        let topics = vec![topic(text, records)];
        let config = Config::default();
        let now = at("2026-11-22T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        for key in ["t/a", "t/b", "t/c", "t/d"] {
            assert!(!state.node(key).unwrap().stale, "{key} should not be stale");
        }
        for key in ["t/e", "t/f", "t/g"] {
            assert!(state.node(key).unwrap().stale, "{key} should be stale");
        }

        let today = today(&topics, &state, &config, now, 200, &BTreeMap::new(), None).unwrap();
        let order: Vec<(&str, bool)> = today
            .reviews
            .iter()
            .map(|item| (item.node.as_str(), item.stale))
            .collect();
        // Not-stale first: c covers d, then a before b (higher recall).
        // Stale next: f before e (higher recall; e's covers do not lift it), and e drops g.
        assert_eq!(
            order,
            vec![
                ("t/c", false),
                ("t/a", false),
                ("t/b", false),
                ("t/f", true),
                ("t/e", true),
            ]
        );
        assert_eq!(today.reviews[0].covers_due, 1);
        assert_eq!(today.reviews[4].covers_due, 1);
        assert_eq!(
            today.agenda[0].takes,
            Some(Takes {
                reviews: 5,
                fading: 2,
                faded: 0,
                gates: 0,
                teach_checks: 0,
            })
        );
        let json = serde_json::to_value(&today).unwrap();
        assert_eq!(json["reviews"][0]["stale"], false);
        assert_eq!(json["reviews"][0].get("freshness"), None);
        assert_eq!(json["reviews"][3]["stale"], true);
        assert_eq!(json["reviews"][3]["freshness"], "fading");
        assert_eq!(json["agenda"][0]["takes"]["fading"], 2);
        assert_eq!(json["agenda"][0]["takes"]["faded"], 0);
    }

    #[test]
    fn today_text_marks_fading_reviews_and_hides_deferred_ones() {
        let text = format!("keep_fresh = true\n{}", graph(&[("m", &["a", "b", "c"])]));
        let placed_on = |node: &str, ts: &str| {
            let mut record = rec(ts, node, Kind::Diagnostic, None);
            record.level = Some(4);
            record
        };
        let records = vec![
            placed_on("a", "2026-11-14T11:00:00+00:00"),
            placed_on("b", "2026-10-28T11:00:00+00:00"),
            placed_on("c", "2026-10-15T11:00:00+00:00"),
        ];
        let topics = vec![topic(&text, records.clone())];
        let config = Config::default();
        let now = at("2026-11-22T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        // Budget 20 keeps 2 reviews: a (not stale) and b (stale); c (stale) is deferred.
        let today = today(&topics, &state, &config, now, 20, &BTreeMap::new(), None).unwrap();
        assert_eq!(today.reviews.len(), 2);
        assert_eq!(today.reviews[0].node, "t/a");
        assert_eq!(today.reviews[0].freshness, None);
        assert_eq!(today.reviews[1].node, "t/b");
        assert_eq!(today.reviews[1].freshness, Some(Freshness::Fading));
        let shown = crate::render::today_text(&today);
        assert!(
            shown.contains("Quick check (optional): 2 items (4 minutes)\n"),
            "{shown}"
        );
        for hidden in ["t/a", "t/b", "t/c"] {
            assert!(
                !shown.contains(hidden),
                "quick check text must not name {hidden}:\n{shown}"
            );
        }
        assert_eq!(
            today.agenda[0].takes,
            Some(Takes {
                reviews: 2,
                fading: 1,
                faded: 0,
                gates: 0,
                teach_checks: 0,
            })
        );

        // When reviews do not fit today's remaining time, takes on the beyond step still
        // counts the fading ones and the beyond line names none of them.
        let text_with_done = graph(&[("m", &["a", "b", "c", "d"])]);
        let mut used_day = records;
        used_day.push(rec("2026-11-22T09:00:00+00:00", "d", Kind::Lesson, None));
        let topics = vec![topic(&text_with_done, used_day)];
        let state = derive(&topics, &config, now);
        let today =
            super::today(&topics, &state, &config, now, 20, &BTreeMap::new(), None).unwrap();
        let beyond = today
            .agenda
            .iter()
            .find(|step| step.kind == StepKind::Reviews)
            .unwrap();
        assert_eq!(beyond.status, StepStatus::Beyond);
        assert_eq!(
            beyond.takes,
            Some(Takes {
                reviews: 2,
                fading: 1,
                faded: 0,
                gates: 0,
                teach_checks: 0,
            })
        );
        let shown = crate::render::today_text(&today);
        assert!(shown.contains("quick check (optional)  2 items"), "{shown}");
        assert!(!shown.contains("fading"), "{shown}");
        assert!(!shown.contains("t/c"), "{shown}");
    }

    #[test]
    fn reviews_done_today_count_against_the_review_share() {
        // Two keep_fresh subjects so completing reviews in topic a throttles a for 7 days
        // while also subtracting from the daily review share for topic b.
        let text_a = format!(
            "keep_fresh = true\n{}",
            graph(&[("m", &["a", "b", "c", "d", "e"])])
        );
        let text_b = format!(
            "keep_fresh = true\n{}",
            graph(&[("m", &["x", "y", "z", "w", "v"])])
        );
        let mut rec_a = Vec::new();
        for node in ["a", "b", "c", "d", "e"] {
            rec_a.push(placed_at_4(node, "01"));
        }
        let mut rec_b = Vec::new();
        for node in ["x", "y", "z", "w", "v"] {
            rec_b.push(placed_at_4(node, "01"));
        }
        let config = Config::default();
        let now = at("2026-11-20T12:00:00+00:00");
        let topics = vec![
            named_topic("ta", &text_a, rec_a.clone()),
            named_topic("tb", &text_b, rec_b.clone()),
        ];
        let state = derive(&topics, &config, now);
        // 45 min * 0.25 = 11.25 min; at 2 min each, cap is 5 reviews.
        let first = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(first.reviews.len(), 5);
        assert_eq!(first.reviews_left, 0);

        // After completing 3 reviews today in ta, only 2 more fit from tb; after 5, none fit.
        let mut after_three = rec_a.clone();
        for (i, node) in ["a", "b", "c"].iter().enumerate() {
            let ts = format!("2026-11-20T09:0{i}:00+00:00");
            after_three.push(rec(&ts, node, Kind::Review, Some(Grade::Good)));
        }
        let topics = vec![
            named_topic("ta", &text_a, after_three),
            named_topic("tb", &text_b, rec_b.clone()),
        ];
        let state = derive(&topics, &config, now);
        let second =
            super::today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(second.reviews.len(), 2);
        assert_eq!(second.reviews_left, 0);

        let mut after_five = rec_a;
        for (i, node) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            let ts = format!("2026-11-20T09:0{i}:00+00:00");
            after_five.push(rec(&ts, node, Kind::Review, Some(Grade::Good)));
        }
        let topics = vec![
            named_topic("ta", &text_a, after_five),
            named_topic("tb", &text_b, rec_b),
        ];
        let state = derive(&topics, &config, now);
        let third =
            super::today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert!(third.reviews.is_empty());
        assert_eq!(third.reviews_left, 0);
    }

    #[test]
    fn tutor_hold_defers_teach_checks_and_omits_lesson_charge_at_level_3_or_above() {
        let text = graph(&[("m", &["a", "b"])]);
        let mut recap = rec("2026-11-10T09:00:00+00:00", "a", Kind::Lesson, None);
        recap.role = Some("tutor".to_string());
        let records = vec![placed_at_4("a", "01"), recap];
        let topics = vec![topic(&text, records)];
        let config = Config {
            target_level: 5,
            ..Config::default()
        };
        let held_now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, held_now);
        let today = today(
            &topics,
            &state,
            &config,
            held_now,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(today.teach_checks.is_empty(), "held for 20h after tutor");
        assert_eq!(today.minutes_done, 0, "no 30-minute charge for recap at 3+");
        assert!(
            today
                .agenda
                .iter()
                .all(|step| step.status != StepStatus::Done),
            "{:?}",
            today.agenda
        );

        let after_hold = at("2026-11-11T05:00:00+00:00");
        let state = derive(&topics, &config, after_hold);
        let today = super::today(
            &topics,
            &state,
            &config,
            after_hold,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert_eq!(today.teach_checks, vec!["t/a"]);
    }

    #[test]
    fn a_missed_review_or_gate_adds_a_recap_step_beside_focus_outside_new_per_day() {
        let text = graph(&[("m", &["a", "b", "c"])]);
        let mut records = level_3("a", "01");
        records.push(rec(
            "2026-11-02T09:00:00+00:00",
            "a",
            Kind::Gate,
            Some(Grade::Good),
        ));
        records.push(rec(
            "2026-11-10T09:00:00+00:00",
            "a",
            Kind::Review,
            Some(Grade::Again),
        ));
        // b is begun and finished today, using up new_per_day = 1.
        records.push(rec("2026-11-10T10:00:00+00:00", "b", Kind::Lesson, None));
        records.extend(level_3("b", "10"));
        let topics = vec![topic(&text, records.clone())];
        let mut config = Config::default();
        config.schedule.new_per_day = 1;
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 60, &BTreeMap::new(), None).unwrap();

        // Focus still holds c; recap does not displace focus.
        assert_eq!(
            today.focus,
            vec![Focus::Continue {
                node: "t/c".to_string()
            }]
        );
        let recap = today
            .agenda
            .iter()
            .find(|step| step.recap)
            .expect("recap step should be in agenda");
        assert_eq!(recap.kind, StepKind::Lesson);
        assert_eq!(recap.nodes, vec!["t/a"]);
        assert_eq!(recap.minutes, 15);
        assert_eq!(recap.status, StepStatus::Today);
        assert!(!recap.daily_limit, "recap is outside new_per_day");
        assert_eq!(
            recap.start.as_deref(),
            Some(
                &[
                    "tutor".to_string(),
                    "t".to_string(),
                    "--about".to_string(),
                    "a".to_string()
                ][..]
            )
        );
        let next = today
            .agenda
            .iter()
            .find(|step| step.kind == StepKind::Lesson && step.nodes == vec!["t/c"])
            .unwrap();
        assert!(!next.recap);
        assert!(next.daily_limit);

        let json = serde_json::to_value(&today.agenda).unwrap();
        let recap_json = json
            .as_array()
            .unwrap()
            .iter()
            .find(|step| step["nodes"] == serde_json::json!(["t/a"]) && step["kind"] == "lesson")
            .unwrap();
        assert_eq!(recap_json["recap"], true);
        let next_json = json
            .as_array()
            .unwrap()
            .iter()
            .find(|step| step["nodes"] == serde_json::json!(["t/c"]))
            .unwrap();
        assert_eq!(next_json.get("recap"), None);

        let text_out = crate::render::today_text(&today);
        assert!(text_out.contains("t/a a  recap, 15 min"), "{text_out}");
    }

    #[test]
    fn today_text_names_the_next_lesson_even_when_the_days_time_is_used_up() {
        let text = graph(&[("m", &["a", "b"])]);
        let mut records = vec![rec("2026-11-10T09:00:00+00:00", "a", Kind::Lesson, None)];
        records.extend(level_3("a", "10"));
        let topics = vec![topic(&text, records)];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        // Budget 30 is completely used by finishing a (30 min).
        let today = today(&topics, &state, &config, now, 30, &BTreeMap::new(), None).unwrap();
        let shown = crate::render::today_text(&today);
        let next_section = shown.split("\nNext\n").nth(1).unwrap();
        let next_section = next_section.split("\n\n").next().unwrap();
        assert!(
            next_section.contains("t/b b"),
            "Next section must name the next lesson even when budget is full:\n{shown}"
        );
    }

    #[test]
    fn done_examiner_steps_use_measured_minutes_while_estimates_stay_settings() {
        let text_a = graph(&[("m", &["a", "b", "g", "h"])]);
        let text_b = format!("keep_fresh = true\n{}", graph(&[("m", &["c"])]));
        let mut rec_a = vec![placed_at_4("a", "01"), placed_at_4("b", "01")];
        rec_a.extend(level_3("g", "08"));
        rec_a.extend(level_3("h", "08"));
        // Done today in ta: 2 reviews (est 4m) and 1 gate (est 10m). Still open: 1 review in tb (c) and 1 gate in ta (h).
        rec_a.push(rec(
            "2026-11-10T09:00:00+00:00",
            "a",
            Kind::Review,
            Some(Grade::Good),
        ));
        rec_a.push(rec(
            "2026-11-10T09:10:00+00:00",
            "b",
            Kind::Review,
            Some(Grade::Good),
        ));
        rec_a.push(rec(
            "2026-11-10T09:25:00+00:00",
            "g",
            Kind::Gate,
            Some(Grade::Good),
        ));
        let topics = vec![
            named_topic("ta", &text_a, rec_a),
            named_topic("tb", &text_b, vec![placed_at_4("c", "01")]),
        ];
        let config = Config::default();
        let now = at("2026-11-10T12:00:00+00:00");
        let state = derive(&topics, &config, now);

        // Without measured examiner time, done uses estimates (4 + 10 = 14).
        let unmeasured = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(unmeasured.minutes_done, 14);

        // With 35 measured examiner minutes, done reflects 35 while open estimates stay settings.
        let measured = super::today(
            &topics,
            &state,
            &config,
            now,
            45,
            &BTreeMap::new(),
            Some(35),
        )
        .unwrap();
        assert_eq!(measured.minutes_done, 35);
        let done_exam: u32 = measured
            .agenda
            .iter()
            .filter(|step| step.status == StepStatus::Done && step.kind.examined())
            .map(|step| step.minutes)
            .sum();
        assert_eq!(done_exam, 35);
        let open_review = measured
            .agenda
            .iter()
            .find(|step| step.kind == StepKind::Reviews && step.status != StepStatus::Done)
            .unwrap();
        assert_eq!(open_review.minutes, config.schedule.review_minutes_each);
        let open_gate = measured
            .agenda
            .iter()
            .find(|step| step.kind == StepKind::Gate && step.status != StepStatus::Done)
            .unwrap();
        assert_eq!(open_gate.minutes, config.schedule.gate_minutes);
    }

    #[test]
    fn lesson_absorbs_up_to_three_non_provisional_foundations_and_never_names_them() {
        let text = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "f1"
title = "F1"
module = "m"
[[node]]
id = "f2"
title = "F2"
module = "m"
[[node]]
id = "f3"
title = "F3"
module = "m"
[[node]]
id = "f4"
title = "F4"
module = "m"
[[node]]
id = "prov"
title = "Prov"
module = "m"
[[node]]
id = "cur"
title = "Cur"
module = "m"
requires = ["f1", "f2", "prov"]
covers = { f3 = 0.5, f4 = 0.4 }
"#;
        let mut records = Vec::new();
        for id in ["f1", "f2", "f3", "f4"] {
            let mut ov = rec("2026-11-01T09:00:00+00:00", id, Kind::Override, None);
            ov.level = Some(4);
            ov.note = Some("done".to_string());
            records.push(ov);
        }
        records.push(placed_at_4("prov", "01"));
        let topics = vec![topic(text, records)];
        let config = Config::default();
        let now = at("2026-11-15T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let today = today(&topics, &state, &config, now, 60, &BTreeMap::new(), None).unwrap();

        // Lesson comes first and absorbs 3 due non-provisional foundations (f1, f2, f3);
        // overflow (f4) and provisional (prov) remain in the optional check.
        assert_eq!(today.agenda[0].kind, StepKind::Lesson);
        assert_eq!(today.agenda[0].nodes, vec!["t/cur"]);
        assert_eq!(today.agenda[0].absorbed, 3);
        let check = today
            .agenda
            .iter()
            .find(|step| step.kind == StepKind::Reviews)
            .unwrap();
        assert!(check.optional);
        let check_nodes: Vec<&str> = check.nodes.iter().map(String::as_str).collect();
        assert!(!check_nodes.contains(&"t/f1"));
        assert!(!check_nodes.contains(&"t/f2"));
        assert!(!check_nodes.contains(&"t/f3"));
        assert!(check_nodes.contains(&"t/f4"));
        assert!(check_nodes.contains(&"t/prov"));

        // Learner-facing text never names absorbed foundations.
        let shown = crate::render::today_text(&today);
        assert!(!shown.contains("t/f1"), "{shown}");
        assert!(!shown.contains("t/f2"), "{shown}");
        assert!(!shown.contains("t/f3"), "{shown}");
    }

    #[test]
    fn optional_check_respects_active_keep_fresh_and_seven_day_examiner_throttle() {
        let finished_graph = graph(&[("m", &["a", "b"])]);
        let keep_fresh_graph = format!("keep_fresh = true\n{finished_graph}");
        let mut records = vec![placed_at_4("a", "01"), placed_at_4("b", "01")];
        let config = Config::default();
        let now = at("2026-11-20T12:00:00+00:00");

        // Finished subject without keep_fresh is silent.
        let topics = vec![topic(&finished_graph, records.clone())];
        let state = derive(&topics, &config, now);
        let quiet = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert!(quiet.reviews.is_empty());

        // Finished subject with keep_fresh offers the optional check.
        let topics = vec![topic(&keep_fresh_graph, records.clone())];
        let state = derive(&topics, &config, now);
        let offered = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(offered.reviews.len(), 2);
        assert!(offered.agenda[0].optional);

        // An examiner review 6 days ago suppresses the optional check; 7 days ago allows it.
        records.push(rec(
            "2026-11-14T13:00:00+00:00",
            "a",
            Kind::Review,
            Some(Grade::Good),
        ));
        let topics = vec![topic(&keep_fresh_graph, records.clone())];
        let state = derive(&topics, &config, now);
        let held = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert!(
            held.reviews.is_empty(),
            "less than 7 days since examiner review"
        );

        let later = at("2026-11-21T13:00:00+00:00");
        let state = derive(&topics, &config, later);
        let ready = today(&topics, &state, &config, later, 45, &BTreeMap::new(), None).unwrap();
        assert!(
            !ready.reviews.is_empty(),
            "7 days passed since examiner review"
        );
    }

    #[test]
    fn requested_recap_leads_today_and_clears_when_tutor_works_on_its_nodes() {
        let text = graph(&[("m", &["a", "b", "c"])]);
        let mut records = vec![placed_at_4("a", "01"), placed_at_4("b", "01")];
        let config = Config::default();
        let now = at("2026-11-15T12:00:00+00:00");
        let req = RecapRequest {
            topic: "t".to_string(),
            nodes: vec!["a".to_string(), "b".to_string()],
            requested_at: at("2026-11-14T20:00:00+00:00"),
        };

        let topics = vec![topic(&text, records.clone())];
        let state = derive(&topics, &config, now);
        let plan = today_with_requests(
            &topics,
            &state,
            &config,
            now,
            60,
            &BTreeMap::new(),
            None,
            std::slice::from_ref(&req),
        )
        .unwrap();
        assert_eq!(plan.agenda[0].kind, StepKind::Lesson);
        assert!(plan.agenda[0].recap);
        assert_eq!(plan.agenda[0].nodes, vec!["t/a", "t/b"]);
        assert_eq!(
            plan.agenda[0].start.as_deref(),
            Some(
                &[
                    "tutor".to_string(),
                    "t".to_string(),
                    "--about".to_string(),
                    "a".to_string(),
                    "b".to_string(),
                ][..]
            )
        );

        // Tutor cold review on a and recap lesson on b clear the request.
        let mut tr = rec(
            "2026-11-15T10:00:00+00:00",
            "a",
            Kind::Review,
            Some(Grade::Good),
        );
        tr.role = Some("tutor".to_string());
        let mut tl = rec("2026-11-15T10:05:00+00:00", "b", Kind::Lesson, None);
        tl.role = Some("tutor".to_string());
        records.push(tr);
        records.push(tl);
        let topics = vec![topic(&text, records)];
        let state = derive(&topics, &config, now);
        let after = today_with_requests(
            &topics,
            &state,
            &config,
            now,
            60,
            &BTreeMap::new(),
            None,
            &[req],
        )
        .unwrap();
        assert!(after.agenda.iter().all(|step| !step.recap));
    }

    #[test]
    fn coming_up_lists_next_lesson_and_near_capstone_and_reentry_counts_faded_finished_parts() {
        let text = r#"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a1"
title = "A1"
module = "m1"
[[node]]
id = "a2"
title = "A2"
module = "m1"

[[module]]
id = "m2"
title = "Part 2"
[[node]]
id = "b1"
title = "B1"
module = "m2"
[[node]]
id = "b2"
title = "B2"
module = "m2"

[[module]]
id = "m3"
title = "Part 3"
[[node]]
id = "c1"
title = "C1"
module = "m3"
[[node]]
id = "c2"
title = "C2"
module = "m3"
requires = ["c1"]
[[node]]
id = "c3"
title = "Part 3 capstone"
module = "m3"
capstone = true
requires = ["c1", "c2"]
covers = { c1 = 0.6, c2 = 0.6 }
"#;
        let config = Config::default();
        // Finish m1 and m2 long ago so both hold faded lessons; start c1 in m3.
        let mut records = Vec::new();
        for id in ["a1", "a2", "b1", "b2"] {
            let mut ov = rec("2026-08-01T09:00:00+00:00", id, Kind::Override, None);
            ov.level = Some(4);
            ov.note = Some("done".to_string());
            records.push(ov);
        }
        records.push(rec("2026-11-15T09:00:00+00:00", "c1", Kind::Lesson, None));
        let topics = vec![topic(text, records)];
        let now = at("2026-11-15T12:00:00+00:00");
        let state = derive(&topics, &config, now);
        let plan = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();

        assert_eq!(plan.reentry, vec!["t"]);
        assert_eq!(
            plan.coming_next,
            vec![
                ComingNext {
                    node: "t/c2".to_string(),
                    capstone: false,
                },
                ComingNext {
                    node: "t/c3".to_string(),
                    capstone: true,
                },
            ]
        );
        let shown = crate::render::today_text(&plan);
        assert!(shown.contains("Coming up\n"), "{shown}");
        assert!(shown.contains("next lesson           t/c2 C2\n"), "{shown}");
        assert!(
            shown.contains("build part project    t/c3 Part 3 capstone\n"),
            "{shown}"
        );
    }

    #[test]
    fn capstone_is_focus_until_built_and_failed_gate_next_matches_upcoming() {
        let text = r#"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a"
title = "A"
module = "m1"
[[node]]
id = "cap"
title = "Part project"
module = "m1"
capstone = true
check = "code"
check_cmd = "sh check.sh"
requires = ["a"]
covers = { a = 0.6 }
"#;
        let config = Config::default();
        let mut records = Vec::new();
        let mut ov = rec("2026-11-01T09:00:00+00:00", "a", Kind::Override, None);
        ov.level = Some(3);
        ov.note = Some("done".to_string());
        records.push(ov);

        // Before building cap, cap is the focus lesson (part project), not a ready gate.
        let now1 = at("2026-11-03T09:00:00+00:00");
        let topics1 = vec![topic(text, records.clone())];
        let state1 = derive(&topics1, &config, now1);
        let plan1 = today(&topics1, &state1, &config, now1, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            plan1.focus,
            vec![Focus::Continue {
                node: "t/cap".to_string()
            }]
        );
        assert!(plan1.gates.is_empty());
        assert!(plan1.upcoming.is_empty());
        let build_step = plan1
            .agenda
            .iter()
            .find(|s| s.kind == StepKind::Lesson && s.nodes == vec!["t/cap"])
            .expect("capstone build lesson step");
        assert!(build_step.capstone);

        // One unassisted Lab pass moves cap to level 3; upcoming opens 20h later.
        let mut lab = rec(
            "2026-11-03T10:00:00+00:00",
            "cap",
            Kind::Lab,
            Some(Grade::Good),
        );
        lab.grader = Grader::Machine;
        records.push(lab);
        let now2 = at("2026-11-03T10:05:00+00:00");
        let topics2 = vec![topic(text, records.clone())];
        let state2 = derive(&topics2, &config, now2);
        let plan2 = today(&topics2, &state2, &config, now2, 45, &BTreeMap::new(), None).unwrap();
        assert!(plan2.focus.is_empty());
        assert!(plan2.gates.is_empty());
        assert_eq!(plan2.upcoming.len(), 1);
        assert_eq!(plan2.upcoming[0].node, "t/cap");
        assert!(plan2.upcoming[0].capstone);
        assert_eq!(plan2.upcoming[0].opens, at("2026-11-04T06:00:00+00:00"));

        // 20h later, walkthrough opens; failing it sets results[0].next == Date matching upcoming.
        records.push(rec(
            "2026-11-04T10:00:00+00:00",
            "cap",
            Kind::Gate,
            Some(Grade::Again),
        ));
        let now3 = at("2026-11-04T10:05:00+00:00");
        let topics3 = vec![topic(text, records)];
        let state3 = derive(&topics3, &config, now3);
        let plan3 = today(&topics3, &state3, &config, now3, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(plan3.upcoming.len(), 1);
        assert_eq!(plan3.upcoming[0].opens, at("2026-11-05T06:00:00+00:00"));
        assert_eq!(plan3.results.len(), 1);
        assert_eq!(
            plan3.results[0].next,
            Some(Next::Date {
                kind: Kind::Gate,
                opens: at("2026-11-05T06:00:00+00:00"),
            })
        );
    }

    #[test]
    fn unanswered_miss_appears_once_and_faded_foundation_stays_absorbed() {
        let text = r#"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a"
title = "A"
module = "m1"
[[node]]
id = "b"
title = "B"
module = "m1"
requires = ["a"]
[[node]]
id = "c"
title = "C"
module = "m1"
"#;
        let config = Config::default();
        // a at level 3 fails its gate on Nov 2. Five minutes later, a must NOT enter quick check.
        // Twenty hours later, a appears ONCE (recap OR absorbed into b, never also gate or review).
        let mut records = Vec::new();
        let mut ov = rec("2026-11-01T09:00:00+00:00", "a", Kind::Override, None);
        ov.level = Some(3);
        ov.note = Some("done".to_string());
        records.push(ov);
        records.push(rec(
            "2026-11-02T09:00:00+00:00",
            "a",
            Kind::Gate,
            Some(Grade::Again),
        ));
        let now_5m = at("2026-11-02T09:05:00+00:00");
        let topics = vec![topic(text, records.clone())];
        let state = derive(&topics, &config, now_5m);
        let plan = today(&topics, &state, &config, now_5m, 45, &BTreeMap::new(), None).unwrap();
        assert!(
            plan.reviews.is_empty(),
            "failed gate must not enter quick check"
        );
        assert!(plan.gates.is_empty());

        // 20h later: a is gate_ready and needs_recap; b builds on a (requires = ["a"]), so a is
        // absorbed into b (even though a is not review_due yet, it is faded!) and appears in
        // neither gates, reviews, nor a separate recap step.
        let now_21h = at("2026-11-03T06:00:00+00:00");
        let state2 = derive(&topics, &config, now_21h);
        let plan2 = today(
            &topics,
            &state2,
            &config,
            now_21h,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(plan2.reviews.is_empty(), "must not enter quick check");
        assert!(
            plan2.gates.is_empty(),
            "must not double-queue as gate while recap is open"
        );
        assert!(
            plan2.agenda.iter().all(|s| !s.recap),
            "absorbed into b, so no separate recap"
        );
        let b_step = plan2
            .agenda
            .iter()
            .find(|s| s.kind == StepKind::Lesson && s.nodes == vec!["t/b"])
            .unwrap();
        assert_eq!(b_step.absorbed, 1, "faded foundation a is absorbed into b");

        // When b is already done (no lesson builds on a), a appears once as its recap, never as
        // a gate or quick check.
        let mut records_no_b = records;
        let mut ov_b = rec("2026-11-01T09:00:00+00:00", "b", Kind::Override, None);
        ov_b.level = Some(4);
        ov_b.note = Some("done".to_string());
        records_no_b.push(ov_b);
        let topics3 = vec![topic(text, records_no_b)];
        let state3 = derive(&topics3, &config, now_21h);
        let plan3 = today(
            &topics3,
            &state3,
            &config,
            now_21h,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(plan3.reviews.is_empty());
        assert!(plan3.gates.is_empty());
        let a_steps: Vec<_> = plan3
            .agenda
            .iter()
            .filter(|s| s.nodes.iter().any(|n| n == "t/a"))
            .collect();
        assert_eq!(a_steps.len(), 1, "t/a must appear only once: {a_steps:?}");
        assert!(a_steps[0].recap);
    }

    #[test]
    fn optional_quick_check_stays_open_today_after_first_item_and_caps_total_at_five() {
        let text = r#"
keep_fresh = true
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "n1"
title = "N1"
module = "m1"
[[node]]
id = "n2"
title = "N2"
module = "m1"
[[node]]
id = "n3"
title = "N3"
module = "m1"
[[node]]
id = "n4"
title = "N4"
module = "m1"
[[node]]
id = "n5"
title = "N5"
module = "m1"
[[node]]
id = "n6"
title = "N6"
module = "m1"
"#;
        let config = Config::default();
        let mut records = Vec::new();
        for id in ["n1", "n2", "n3", "n4", "n5", "n6"] {
            let mut ov = rec("2026-11-01T09:00:00+00:00", id, Kind::Override, None);
            ov.level = Some(4);
            ov.note = Some("done".to_string());
            records.push(ov);
        }
        // Budget 60 min (review_share 0.25 => 15 min => cap 7 > OPTIONAL_CHECK_MAX 5).
        let now1 = at("2026-11-15T09:00:00+00:00");
        let topics1 = vec![topic(text, records.clone())];
        let state1 = derive(&topics1, &config, now1);
        let plan1 = today(&topics1, &state1, &config, now1, 60, &BTreeMap::new(), None).unwrap();
        assert_eq!(plan1.reviews.len(), 5);

        // Recording item #1 today keeps the remaining 4 items open today (total 1 + 4 = 5, not 6!).
        records.push(rec(
            "2026-11-15T09:02:00+00:00",
            "n1",
            Kind::Review,
            Some(Grade::Good),
        ));
        let now2 = at("2026-11-15T09:03:00+00:00");
        let topics2 = vec![topic(text, records.clone())];
        let state2 = derive(&topics2, &config, now2);
        let plan2 = today(&topics2, &state2, &config, now2, 60, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            plan2.reviews.len(),
            4,
            "remaining 4 items stay open today and total stays capped at 5"
        );

        // Tomorrow, the 7-day throttle suppresses the optional check.
        let tomorrow = at("2026-11-16T09:00:00+00:00");
        let state3 = derive(&topics2, &config, tomorrow);
        let plan3 = today(
            &topics2,
            &state3,
            &config,
            tomorrow,
            60,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(plan3.reviews.is_empty());
    }

    #[test]
    fn finished_subject_is_quiet_for_reentry_and_coming_up_keeps_graph_order() {
        let finished_capstone = r#"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a1"
title = "A1"
module = "m1"
[[node]]
id = "a2"
title = "A2"
module = "m1"
requires = ["a1"]
[[node]]
id = "cap1"
title = "Cap 1"
module = "m1"
capstone = true
requires = ["a1", "a2"]
covers = { a1 = 0.6, a2 = 0.3 }

[[module]]
id = "m2"
title = "Part 2"
[[node]]
id = "b1"
title = "B1"
module = "m2"
[[node]]
id = "cap2"
title = "Cap 2"
module = "m2"
capstone = true
requires = ["b1"]
covers = { b1 = 0.6 }
"#;
        let config = Config::default();
        let mut records = Vec::new();
        for (id, level) in [("a1", 4), ("a2", 3), ("cap1", 4), ("b1", 4), ("cap2", 4)] {
            let mut ov = rec("2026-08-01T09:00:00+00:00", id, Kind::Override, None);
            ov.level = Some(level);
            ov.note = Some("done".to_string());
            records.push(ov);
        }
        let now = at("2026-12-01T09:00:00+00:00");
        let topics = vec![topic(finished_capstone, records)];
        let state = derive(&topics, &config, now);
        let plan = today(&topics, &state, &config, now, 45, &BTreeMap::new(), None).unwrap();
        assert!(
            plan.reentry.is_empty(),
            "finished capstone subject (even with a <0.5 lesson at level 3) must not trigger reentry"
        );
        assert!(
            plan.reviews.is_empty(),
            "finished capstone subject with keep_fresh=false must stay quiet"
        );

        // Coming up lists a part's capstone BEFORE the next part's first lesson.
        let two_parts = r#"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a1"
title = "A1"
module = "m1"
[[node]]
id = "cap1"
title = "Cap 1"
module = "m1"
capstone = true
requires = ["a1"]
covers = { a1 = 0.6 }
[[module]]
id = "m2"
title = "Part 2"
[[node]]
id = "b1"
title = "B1"
module = "m2"
"#;
        let topics2 = vec![topic(
            two_parts,
            vec![rec("2026-11-01T09:00:00+00:00", "a1", Kind::Lesson, None)],
        )];
        let now2 = at("2026-11-02T09:00:00+00:00");
        let state2 = derive(&topics2, &config, now2);
        let plan2 = today(&topics2, &state2, &config, now2, 45, &BTreeMap::new(), None).unwrap();
        assert_eq!(
            plan2.coming_next,
            vec![
                ComingNext {
                    node: "t/cap1".to_string(),
                    capstone: true,
                },
                ComingNext {
                    node: "t/b1".to_string(),
                    capstone: false,
                },
            ]
        );
    }

    #[test]
    fn unconfirmed_part_lesson_gets_one_item_confirming_check_after_recap_and_hold() {
        let graph = r#"
title = "Signals"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a1"
title = "Fourier Series"
module = "m1"
[[node]]
id = "a2"
title = "Side Note"
module = "m1"
requires = ["a1"]
[[node]]
id = "cap1"
title = "Filter Build"
module = "m1"
capstone = true
requires = ["a1", "a2"]
covers = { a1 = 0.6, a2 = 0.3 }
"#;
        let config = Config::default();
        let mut records = Vec::new();
        for id in ["a1", "a2", "cap1"] {
            let mut ov = rec("2026-11-01T09:00:00+00:00", id, Kind::Override, None);
            ov.level = Some(3);
            ov.note = Some("done".to_string());
            records.push(ov);
        }
        // Day 10: walkthrough passes on cap1, but examiner records a miss on a1.
        records.push(rec(
            "2026-11-10T09:00:00+00:00",
            "a1",
            Kind::Review,
            Some(Grade::Again),
        ));
        records.push(rec(
            "2026-11-10T09:05:00+00:00",
            "cap1",
            Kind::Gate,
            Some(Grade::Good),
        ));

        // Right after walkthrough: a1 needs a recap, no confirming check yet.
        let now1 = at("2026-11-10T10:00:00+00:00");
        let topics1 = vec![topic(graph, records.clone())];
        let state1 = derive(&topics1, &config, now1);
        assert_eq!(state1.level("t/cap1"), 4);
        assert_eq!(state1.level("t/a1"), 3);
        let plan1 = today(&topics1, &state1, &config, now1, 45, &BTreeMap::new(), None).unwrap();
        assert!(
            plan1
                .agenda
                .iter()
                .any(|s| s.kind == StepKind::Lesson && s.recap && s.nodes == ["t/a1"])
        );
        assert!(
            !plan1
                .agenda
                .iter()
                .any(|s| s.kind == StepKind::Reviews && s.status == StepStatus::Today)
        );

        // Day 11 09:00: tutor recaps a1.
        records.push(rec("2026-11-11T09:00:00+00:00", "a1", Kind::Lesson, None));
        let hold_now = at("2026-11-11T15:00:00+00:00");
        let topics2 = vec![topic(graph, records.clone())];
        let state2 = derive(&topics2, &config, hold_now);
        let plan2 = today(
            &topics2,
            &state2,
            &config,
            hold_now,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(
            !plan2
                .agenda
                .iter()
                .any(|s| s.kind == StepKind::Reviews && s.status == StepStatus::Today),
            "confirming check must wait for the 20h tutor hold"
        );

        // Day 12 09:00: 24h after recap (hold passed), only 2 days after the walkthrough's
        // examiner review (inside the 7-day weekly limit) and well before a1's card.due, in
        // the only/last part with keep_fresh=false.
        let ready_now = at("2026-11-12T09:00:00+00:00");
        let state3 = derive(&topics2, &config, ready_now);
        let plan3 = today(
            &topics2,
            &state3,
            &config,
            ready_now,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        let confirm = plan3
            .agenda
            .iter()
            .find(|s| s.kind == StepKind::Reviews && s.status == StepStatus::Today)
            .expect("unconfirmed part lesson must be offered as a confirming check");
        assert!(!confirm.optional, "confirming check is not optional");
        assert!(confirm.capstone, "confirming check belongs to the part");
        assert_eq!(confirm.nodes, vec!["t/a1"]);
        assert_eq!(
            confirm.start.as_deref(),
            Some(&["examiner".to_string()][..])
        );
        assert_eq!(confirm.takes.map(|t| t.reviews), Some(1));
        assert!(
            plan3.reviews.is_empty(),
            "confirming check must not be listed in optional reviews"
        );
        let text = crate::render::today_text(&plan3);
        assert!(
            text.contains("confirming the part"),
            "today text must list confirming check as confirming the part:\n{text}"
        );
        assert!(
            !text.contains("Quick check (optional)"),
            "today text must not list confirming check as optional:\n{text}"
        );
        assert!(
            !text.contains("Fourier Series") && !text.contains("t/a1"),
            "today text must not name quick-check items:\n{text}"
        );

        // Examiner confirms a1 -> level 4, part finishes (a2 < 0.5 stays level 3), subject quiet.
        records.push(rec(
            "2026-11-12T09:10:00+00:00",
            "a1",
            Kind::Review,
            Some(Grade::Good),
        ));
        let done_now = at("2026-11-13T09:00:00+00:00");
        let topics4 = vec![topic(graph, records)];
        let state4 = derive(&topics4, &config, done_now);
        assert_eq!(state4.level("t/a1"), 4);
        let plan4 = today(
            &topics4,
            &state4,
            &config,
            done_now,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(
            !plan4
                .agenda
                .iter()
                .any(|s| s.kind == StepKind::Reviews && s.status == StepStatus::Today),
            "finished subject should be quiet once a1 is confirmed"
        );
    }

    #[test]
    fn gate_ready_faded_foundation_is_not_absorbed_into_next_lesson() {
        let graph = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
[[node]]
id = "b"
title = "B"
module = "m"
requires = ["a"]
"#;
        let config = Config::default();
        let mut ov = rec("2026-08-01T09:00:00+00:00", "a", Kind::Override, None);
        ov.level = Some(3);
        ov.note = Some("done".to_string());
        let topics = vec![topic(graph, vec![ov])];
        let now = at("2026-11-01T09:00:00+00:00");
        let state = derive(&topics, &config, now);
        let a = state.node("t/a").unwrap();
        assert!(a.gate_ready);
        assert!(!a.needs_recap());
        assert_eq!(a.freshness, Some(Freshness::Faded));

        assert!(
            absorbed_foundations(&topics, &state, "t/b").is_empty(),
            "gate-ready non-capstone foundation must stay in Exams ready, not be absorbed"
        );
        let plan = today(&topics, &state, &config, now, 60, &BTreeMap::new(), None).unwrap();
        assert_eq!(plan.gates, vec!["t/a"]);
        let b = plan
            .agenda
            .iter()
            .find(|s| s.kind == StepKind::Lesson && s.nodes == ["t/b"])
            .unwrap();
        assert_eq!(b.absorbed, 0);
    }

    #[test]
    fn part_confirming_check_waits_for_miss_hold_even_after_tutor_cold_review_and_failed_recheck() {
        let graph = r#"
title = "Signals"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "m.1"
title = "Lesson 1"
module = "m1"
[[node]]
id = "m.2"
title = "Lesson 2"
module = "m1"
requires = ["m.1"]
[[node]]
id = "cap"
title = "Part Project"
module = "m1"
capstone = true
requires = ["m.1", "m.2"]
covers = { "m.1" = 0.6, "m.2" = 0.6 }
"#;
        let config = Config::default(); // gate_min_gap_hours = 20
        let mut records = Vec::new();
        for id in ["m.1", "m.2", "cap"] {
            let mut ov = rec("2026-11-01T09:00:00+00:00", id, Kind::Override, None);
            ov.level = Some(3);
            ov.note = Some("done".to_string());
            records.push(ov);
        }
        // Day 2 10:00: walkthrough misses m.1, then passes cap at 10:05.
        records.push(rec(
            "2026-11-02T10:00:00+00:00",
            "m.1",
            Kind::Review,
            Some(Grade::Again),
        ));
        records.push(rec(
            "2026-11-02T10:05:00+00:00",
            "cap",
            Kind::Gate,
            Some(Grade::Good),
        ));
        // Day 2 10:10: tutor cold `review good` clears unanswered_miss with no tutor_hold.
        let mut tutor_ok = rec(
            "2026-11-02T10:10:00+00:00",
            "m.1",
            Kind::Review,
            Some(Grade::Good),
        );
        tutor_ok.role = Some("tutor".to_string());
        tutor_ok.grader = crate::evidence::Grader::Tutor;
        tutor_ok.session = "t1".to_string();
        records.push(tutor_ok);

        // Day 2 10:11 (11 min after miss): today must NOT offer confirming check or optional check.
        let same_day = at("2026-11-02T10:11:00+00:00");
        let topics1 = vec![topic(graph, records.clone())];
        let state1 = derive(&topics1, &config, same_day);
        let plan1 = today(
            &topics1,
            &state1,
            &config,
            same_day,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(
            !plan1
                .agenda
                .iter()
                .any(|s| s.kind == StepKind::Reviews && s.status == StepStatus::Today),
            "confirming check must wait gate_min_gap_hours after the walkthrough miss"
        );

        // Day 2 10:12: fresh examiner review confirming m.1 must be refused by validate().
        let mut early_exam = rec(
            "2026-11-02T10:12:00+00:00",
            "m.1",
            Kind::Review,
            Some(Grade::Good),
        );
        early_exam.role = Some("examiner".to_string());
        early_exam.session = "e2".to_string();
        let state_early = derive(&topics1, &config, early_exam.ts);
        assert!(
            crate::record::validate(&topics1, &state_early, &config, "t", &early_exam, None)
                .is_err(),
            "confirming examiner review must be refused before gate_min_gap_hours after miss"
        );

        // Day 3 06:00 (+20h after Day 2 10:00 miss): confirming check opens.
        let day3_open = at("2026-11-03T06:00:00+00:00");
        let state_open = derive(&topics1, &config, day3_open);
        let plan_open = today(
            &topics1,
            &state_open,
            &config,
            day3_open,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(
            plan_open.agenda.iter().any(|s| s.kind == StepKind::Reviews
                && s.capstone
                && !s.optional
                && s.nodes == ["t/m.1"]),
            "confirming check should open once gate_min_gap_hours after the miss passes"
        );

        // Loop after a failed confirming check: Day 3 06:05 examiner misses m.1 again,
        // Day 3 06:10 tutor records cold `review good` again.
        let mut fail2 = rec(
            "2026-11-03T06:05:00+00:00",
            "m.1",
            Kind::Review,
            Some(Grade::Again),
        );
        fail2.role = Some("examiner".to_string());
        fail2.session = "e3".to_string();
        records.push(fail2);
        let mut tutor_ok2 = rec(
            "2026-11-03T06:10:00+00:00",
            "m.1",
            Kind::Review,
            Some(Grade::Good),
        );
        tutor_ok2.role = Some("tutor".to_string());
        tutor_ok2.grader = crate::evidence::Grader::Tutor;
        tutor_ok2.session = "t2".to_string();
        records.push(tutor_ok2);

        // Day 3 06:11: still closed in today and refused by validate().
        let loop_now = at("2026-11-03T06:11:00+00:00");
        let topics2 = vec![topic(graph, records.clone())];
        let state2 = derive(&topics2, &config, loop_now);
        let plan2 = today(
            &topics2,
            &state2,
            &config,
            loop_now,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(
            !plan2
                .agenda
                .iter()
                .any(|s| s.kind == StepKind::Reviews && s.status == StepStatus::Today),
            "confirming check must stay closed for gate_min_gap_hours after a failed confirming check"
        );
        let mut early_loop = rec(
            "2026-11-03T06:12:00+00:00",
            "m.1",
            Kind::Review,
            Some(Grade::Good),
        );
        early_loop.role = Some("examiner".to_string());
        early_loop.session = "e4".to_string();
        let state_loop_exam = derive(&topics2, &config, early_loop.ts);
        assert!(
            crate::record::validate(&topics2, &state_loop_exam, &config, "t", &early_loop, None)
                .is_err(),
            "confirming examiner review must be refused before gate_min_gap_hours after failed recheck"
        );

        // Day 4 02:05 (+20h after Day 3 06:05 miss): opens and confirms m.1 to level 4.
        let day4_open = at("2026-11-04T02:05:00+00:00");
        let state3 = derive(&topics2, &config, day4_open);
        let plan3 = today(
            &topics2,
            &state3,
            &config,
            day4_open,
            45,
            &BTreeMap::new(),
            None,
        )
        .unwrap();
        assert!(plan3.agenda.iter().any(|s| s.kind == StepKind::Reviews
            && s.capstone
            && !s.optional
            && s.nodes == ["t/m.1"]));
        let mut pass_exam = rec(
            "2026-11-04T02:06:00+00:00",
            "m.1",
            Kind::Review,
            Some(Grade::Good),
        );
        pass_exam.role = Some("examiner".to_string());
        pass_exam.session = "e5".to_string();
        let state_pass = derive(&topics2, &config, pass_exam.ts);
        assert!(
            crate::record::validate(&topics2, &state_pass, &config, "t", &pass_exam, None).is_ok()
        );
        records.push(pass_exam);
        let topics3 = vec![topic(graph, records)];
        let state_final = derive(&topics3, &config, at("2026-11-04T02:07:00+00:00"));
        assert_eq!(state_final.level("t/m.1"), 4);
    }
}
