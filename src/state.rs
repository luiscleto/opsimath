//! Levels, review cards and per-node flags, replayed from the evidence logs.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, FixedOffset};
use serde::Serialize;

use crate::appeal;
use crate::clock::Time;
use crate::config::Config;
use crate::evidence::{self, Grade, Grader, Kind, Record};
use crate::graph::{CAPSTONE_COVER_MIN, Graph, Node, cover_weight, node_key};
use crate::schedule::{ReviewCard, Scheduler};
use crate::vault::Topic;

/// Minimum weight for `covers` credit to apply.
const COVER_FLOOR: f64 = 0.2;

/// Credit weight of a tutor's cold `review good` check on a foundation or review lesson.
pub const TUTOR_REVIEW_CREDIT: f64 = 0.75;

/// How long a review must hold after the previous passing exam to count toward level 5.
const LONG_HOLD_DAYS: i64 = 30;

/// Recall below this shows as `faded`.
pub const FADED_BELOW: f64 = 0.4;

/// How fresh a reviewed node is now, when it is no longer fresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Freshness {
    /// Recall is below `stale_below`, at or above `FADED_BELOW`.
    Fading,
    /// Recall is below `FADED_BELOW`, or the latest counted review or exam was an
    /// unanswered miss.
    Faded,
}

impl Freshness {
    pub fn word(self) -> &'static str {
        match self {
            Freshness::Fading => "fading",
            Freshness::Faded => "faded",
        }
    }
}

/// The places three counted passes and the one slip allowed among them take.
const LEVEL_3_WITHIN: usize = 4;

/// What one node's records add up to, before the level 5 rule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub level: u8,
    pub provisional: bool,
    pub taught: bool,
    pub long_hold: bool,
    pub reached_3_at: Option<Time>,
    pub last_gate_fail: Option<Time>,
    last_exam_pass: Option<Time>,
    /// The tasks `task()` names that have been answered since the count last started afresh.
    answered: BTreeSet<String>,
    /// The latest answers that counted or slipped, oldest first, as many as level 3 needs.
    answers: Vec<Answer>,
}

/// What a graded answer adds toward level 3.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Answer {
    /// The first answer to a task, passed without help.
    Counted,
    /// A miss or an assisted answer.
    Slip,
}

impl Progress {
    pub fn apply(&mut self, record: &Record) {
        self.apply_for_node(record, None);
    }

    pub fn apply_for_node(&mut self, record: &Record, node: Option<&Node>) {
        let before = self.level;
        let passed = record.passed();
        match record.kind {
            Kind::Diagnostic => {
                self.level = record.level.unwrap_or(0).min(4);
                self.provisional = self.level > 0;
                self.taught = false;
                self.long_hold = false;
                self.last_gate_fail = None;
                self.start_afresh();
            }
            Kind::Lesson => self.level = self.level.max(1),
            Kind::Practice | Kind::Lab => {
                if passed {
                    self.level = self.level.max(2);
                }
                if let Some(cap) = node.filter(|n| n.capstone) {
                    let built = passed
                        && !record.assisted
                        && if cap.check_cmd.is_some() {
                            record.kind == Kind::Lab
                        } else {
                            record.kind == Kind::Practice
                        };
                    if built {
                        self.level = self.level.max(3);
                        if self.level == 3 {
                            self.provisional = false;
                        }
                    }
                } else {
                    if let Some(answer) = self.weigh(record) {
                        self.answers.push(answer);
                        if self.answers.len() > LEVEL_3_WITHIN {
                            self.answers.remove(0);
                        }
                    }
                    if self.earns_3() {
                        self.level = self.level.max(3);
                        // Evidence now holds the level up, so a placement at 3 or below needs no examiner.
                        if self.level == 3 {
                            self.provisional = false;
                        }
                    }
                }
            }
            Kind::Gate => {
                if passed {
                    self.level = self.level.max(4);
                    self.provisional = false;
                    self.last_gate_fail = None;
                } else {
                    self.last_gate_fail = Some(record.ts);
                    if self.provisional {
                        self.level = self.level.saturating_sub(1).max(1);
                        self.start_afresh();
                        self.provisional = false;
                        self.long_hold = false;
                    }
                }
            }
            Kind::Review => {
                if !is_tutor_review(record) {
                    if passed {
                        self.provisional = false;
                        if let Some(previous) = self.last_exam_pass
                            && record.ts - previous >= Duration::days(LONG_HOLD_DAYS)
                        {
                            self.long_hold = true;
                        }
                    } else if self.provisional {
                        self.level = self.level.saturating_sub(1).max(1);
                        self.start_afresh();
                        self.provisional = false;
                        self.long_hold = false;
                    }
                }
            }
            Kind::Teach => {
                if passed {
                    self.taught = true;
                }
            }
            // Their effect is on the record they concern, which replay applies.
            Kind::Appeal | Kind::Ruling | Kind::Strike => {}
            Kind::Override => {
                // Level 5 is level 4 held up by a teach-back and a long hold; once set, a
                // later miss keeps the level and marks the node faded.
                let level = record.level.unwrap_or(0);
                self.level = level.min(4);
                self.taught = level == 5;
                self.long_hold = level == 5;
                self.provisional = false;
                self.last_gate_fail = None;
                self.start_afresh();
            }
        }
        let lapsed = matches!(record.kind, Kind::Review | Kind::Gate) && !passed;
        if lapsed || matches!(record.kind, Kind::Override | Kind::Diagnostic) {
            // A long hold runs from a passing exam after the latest lapse or reset.
            self.last_exam_pass = None;
        } else if record.kind.is_exam() && passed && !is_tutor_review(record) {
            self.last_exam_pass = Some(record.ts);
        }
        if self.level < 3 {
            self.reached_3_at = None;
        } else if before < 3
            || (before > 3 && self.level == 3)
            || (record.kind == Kind::Gate && !passed && self.level == 3)
        {
            // A failed gate or arrival at 3 starts the wait for the gate.
            self.reached_3_at = Some(record.ts);
        }
    }

    fn start_afresh(&mut self) {
        self.answered.clear();
        self.answers.clear();
    }

    /// What a practice or lab answer adds toward level 3, marking its task answered. A task's
    /// first answer decides it; after that only a miss or an assisted answer adds, as a slip.
    fn weigh(&mut self, record: &Record) -> Option<Answer> {
        let passed = record.passed();
        if !passed && record.kind == Kind::Lab {
            // A lab is worked on until its check passes, so a failed check decides nothing.
            return None;
        }
        let answer = if passed && !record.assisted {
            Answer::Counted
        } else {
            Answer::Slip
        };
        let first = match task(record) {
            Some(task) => self.answered.insert(task),
            None => true,
        };
        (first || answer == Answer::Slip).then_some(answer)
    }

    /// Whether `record` is a practice or lab pass that adds nothing toward level 3, because
    /// its task was answered before.
    pub fn answered_before(&self, record: &Record) -> bool {
        let pass = record.passed() && !record.assisted;
        pass && task(record).is_some_and(|task| self.answered.contains(&task))
    }

    /// Three counted passes, one after another or with one slip between the first and last.
    fn earns_3(&self) -> bool {
        use Answer::{Counted, Slip};
        self.answers.windows(3).any(|places| places == [Counted; 3])
            || self.answers.windows(4).any(|places| {
                places == [Counted, Slip, Counted, Counted]
                    || places == [Counted, Counted, Slip, Counted]
            })
    }

    /// How many more new tasks passed unassisted would earn level 3, if none is missed.
    pub fn passes_to_3(&self) -> u8 {
        let mut ahead = self.clone();
        let mut passes = 0;
        while !ahead.earns_3() {
            ahead.answers.push(Answer::Counted);
            passes += 1;
        }
        passes
    }

    pub fn clear_last_exam_pass(&mut self) {
        self.last_exam_pass = None;
    }

    /// Confirms a level-3 module lesson when its module's capstone exam passes.
    pub fn confirm_by_capstone(&mut self, ts: Time) {
        if self.level == 3 {
            self.level = 4;
            self.provisional = false;
            self.last_exam_pass = Some(ts);
        }
    }

    pub fn level(&self) -> u8 {
        if self.level == 4 && self.taught && self.long_hold {
            5
        } else {
            self.level
        }
    }
}

/// What tells one task from another toward level 3: every lab answer is the node's one lab,
/// and practice is told apart by its question, whatever its first letter's case, runs of
/// spaces, a question mark or full stop at the end or end marks after a last letter.
/// Practice without question text, which older logs hold, is a task of its own each time.
fn task(record: &Record) -> Option<String> {
    match record.kind {
        Kind::Lab => Some("lab".to_string()),
        Kind::Practice => record
            .question
            .as_deref()
            .map(question_task)
            .filter(|question| !question.is_empty())
            .map(|question| format!("practice: {question}")),
        _ => None,
    }
}

/// A question as a task: what writing it again a little differently changes is folded away,
/// and nothing else, since `-d` and `-D` or `5!` and `5` ask different things.
fn question_task(question: &str) -> String {
    let words: Vec<&str> = question.split_whitespace().collect();
    let joined = words.join(" ");
    let asked = joined
        .strip_suffix(['?', '.'])
        .unwrap_or(&joined)
        .trim_end();
    let bare = asked.trim_end_matches(|end: char| ".!,;:".contains(end));
    let text = match bare.chars().next_back() {
        Some(last) if last.is_alphabetic() => bare,
        _ => asked,
    };
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[derive(Debug, Clone, Default)]
pub struct NodeState {
    pub progress: Progress,
    pub card: Option<ReviewCard>,
    pub has_records: bool,
    pub first_lesson: Option<Time>,
    pub level: u8,
    pub due: bool,
    pub retrievability: Option<f64>,
    pub stale: bool,
    pub freshness: Option<Freshness>,
    /// The latest counted review or exam missed and no later pass or tutor sitting answered it.
    pub(crate) unanswered_miss: bool,
    /// When the gate opens for a node at level 3.
    pub gate_opens: Option<Time>,
    pub gate_ready: bool,
    /// When a tutor last taught this node while it already had a review card.
    pub last_tutored_at: Option<Time>,
    /// When review, exam and teach-back open after that tutor sitting.
    pub tutor_hold: Option<Time>,
    /// Whether `now` is still before `tutor_hold`.
    pub tutor_held: bool,
    /// When the latest counted review or exam miss occurred on this node.
    pub last_miss_at: Option<Time>,
    /// When a confirming check opens after that miss.
    pub miss_hold: Option<Time>,
    /// Whether `now` is still before `miss_hold`.
    pub miss_held: bool,
    /// When a teach-back opens while held back by a tutor sitting.
    pub teach_opens: Option<Time>,
    pub unlocked: bool,
    /// Its latest exam, review or teach-back is under appeal, so the day leaves it out.
    pub appeal_open: bool,
    /// Whether a lesson, practice or lab ran today while the node was below level 3.
    pub(crate) learned_today: bool,
}

impl NodeState {
    /// Due for a review of its own. A node below level 3 is being taught again, a tutor
    /// sitting holds review for `gate_min_gap_hours`, a gate-ready node's gate is its
    /// review, and a node under appeal waits for the ruling.
    pub fn review_due(&self) -> bool {
        self.level >= 3 && self.due && !self.tutor_held && !self.gate_ready && !self.appeal_open
    }

    /// Whether a failed review or exam left this node at level 3 or above without a tutor
    /// sitting or later pass since, and with no appeal open.
    pub fn needs_recap(&self) -> bool {
        self.level >= 3 && self.unanswered_miss && !self.appeal_open
    }

    /// When the node's review opens, respecting any tutor hold.
    pub fn review_opens(&self, offset: FixedOffset) -> Option<Time> {
        let opens = self.card.as_ref()?.opens(offset);
        Some(match self.tutor_hold {
            Some(hold) => opens.max(hold.with_timezone(&offset)),
            None => opens,
        })
    }
}

/// Every node in the vault, keyed `topic/id`.
pub struct State {
    pub nodes: BTreeMap<String, NodeState>,
}

impl State {
    pub fn node(&self, key: &str) -> Option<&NodeState> {
        self.nodes.get(key)
    }

    pub fn level(&self, key: &str) -> u8 {
        match self.nodes.get(key) {
            Some(node) => node.level,
            None => 0,
        }
    }
}

/// A level in the learner's words, as their panel shows it.
pub fn level_words(level: u8) -> &'static str {
    match level {
        0 => "not started",
        1 | 2 => "in progress",
        3 => "worked through",
        4 => "confirmed",
        _ => "can teach it",
    }
}

/// Whether an exam, review or teach-back had something to examine, as `opsi record` checks
/// when it is recorded: a review needs a card, an exam level 3 (and for a capstone, every
/// other lesson of its module at level 3 or above), a teach-back level 4.
fn examinable(
    kind: Kind,
    node_id: &str,
    progress: &Progress,
    card: bool,
    graph: &Graph,
    nodes: &BTreeMap<&str, (Progress, bool, bool)>,
) -> bool {
    match kind {
        Kind::Review => card,
        Kind::Gate => {
            if progress.level < 3 {
                return false;
            }
            graph.node(node_id).is_none_or(|node| {
                !node.capstone
                    || graph
                        .module_nodes(&node.module)
                        .into_iter()
                        .filter(|other| other.id != node.id)
                        .all(|other| {
                            nodes
                                .get(other.id.as_str())
                                .is_some_and(|(p, _, _)| p.level >= 3)
                        })
            })
        }
        Kind::Teach => progress.level >= 4,
        _ => true,
    }
}

/// The records of a topic's log that count, the one view every command reads: those
/// `evidence::counted` keeps, less each exam, review or teach-back that had nothing to
/// examine. Graph context lets a capstone's exam count once it and its module's lessons are
/// at level 3 and lets capstone-confirmed lessons take a later teach-back.
pub fn counting(log: &[Record], topic: &str, graph: &Graph) -> Vec<Record> {
    let counted = evidence::counted(log);
    let rulings = appeal::rulings(&counted);
    let mut order: Vec<usize> = (0..counted.len()).collect();
    order.sort_by_key(|&index| counted[index].ts);
    let mut nodes: BTreeMap<&str, (Progress, bool, bool)> = BTreeMap::new();
    let mut void = vec![false; counted.len()];
    for index in order {
        let logged = &counted[index];
        if matches!(logged.kind, Kind::Appeal | Kind::Ruling) {
            continue;
        }
        // Whether there was anything to examine comes first: a ruling cannot give an exam
        // something to examine, and a set-aside exam is still one a strike can leave empty.
        let (progress, card, _) = nodes.get(logged.node.as_str()).cloned().unwrap_or_default();
        if !examinable(logged.kind, &logged.node, &progress, card, graph, &nodes) {
            void[index] = true;
            continue;
        }
        let Some(record) = appeal::as_counted(logged, &rulings) else {
            continue;
        };
        let node_def = graph.node(&record.node);
        let capstone_confirmed = node_def.is_some_and(|n| {
            !n.capstone
                && graph
                    .module_capstone(&n.module)
                    .and_then(|cap| nodes.get(cap.id.as_str()))
                    .is_some_and(|(p, _, _)| p.level >= 4)
        });
        let (progress, card, unanswered_miss) = nodes.entry(logged.node.as_str()).or_default();
        let had_card = *card;
        progress.apply_for_node(&record, node_def);
        let tutor_review = is_tutor_review(&record);
        if tutor_review {
            *unanswered_miss = false;
        } else if matches!(record.kind, Kind::Review | Kind::Gate) && !record.passed() {
            *unanswered_miss = true;
        } else if (record.kind.is_exam() && record.passed())
            || tutored(&record)
            || matches!(record.kind, Kind::Override | Kind::Diagnostic)
        {
            *unanswered_miss = false;
        }
        let placed = matches!(record.kind, Kind::Override | Kind::Diagnostic);
        if placed && progress.level < 3 {
            *card = false;
        } else if had_card
            && !tutor_review
            && !(record.grade.is_some() && record.kind.is_exam())
            && tutored(&record)
        {
            progress.clear_last_exam_pass();
        } else if !had_card && progress.level >= 3 {
            *card = true;
        }
        if record.kind == Kind::Review
            && record.passed()
            && !tutor_review
            && capstone_confirmed
            && progress.level == 3
        {
            progress.confirm_by_capstone(record.ts);
        }
        if record.kind == Kind::Gate
            && record.passed()
            && let Some(capstone) = graph.node(&record.node).filter(|n| n.capstone)
        {
            for other in graph.module_nodes(&capstone.module) {
                if other.id != capstone.id
                    && cover_weight(topic, capstone, &other.id) >= CAPSTONE_COVER_MIN
                    && let Some((other_progress, _, other_miss)) = nodes.get_mut(other.id.as_str())
                    && !*other_miss
                {
                    other_progress.confirm_by_capstone(record.ts);
                }
            }
        }
    }
    let mut kept = Vec::new();
    for (record, void) in counted.iter().zip(void) {
        if !void {
            kept.push(record.clone());
        }
    }
    kept
}

/// The level of `record`'s node just before it and just after it, as it counts now, with
/// rulings and capstone confirmations applied.
pub fn levels_around(records: &[Record], record: &Record, topic: &str, graph: &Graph) -> (u8, u8) {
    let rulings = appeal::rulings(records);
    let capstone_info = graph.node(&record.node).and_then(|node| {
        if node.capstone {
            return None;
        }
        let cap = graph.module_capstone(&node.module)?;
        Some((
            cap.id.as_str(),
            cover_weight(topic, cap, &node.id) >= CAPSTONE_COVER_MIN,
        ))
    });
    let mut relevant: Vec<&Record> = records
        .iter()
        .filter(|logged| {
            logged.node == record.node || capstone_info.is_some_and(|(cap, _)| logged.node == cap)
        })
        .collect();
    relevant.sort_by_key(|logged| logged.ts);
    let node_def = graph.node(&record.node);
    let cap_def = capstone_info.and_then(|(cap, _)| graph.node(cap));
    let mut progress = Progress::default();
    let mut card = false;
    let mut unanswered_miss = false;
    let mut cap_progress = Progress::default();
    for logged in relevant {
        if matches!(logged.kind, Kind::Appeal | Kind::Ruling) {
            continue;
        }
        let before = progress.level();
        if let Some(counted) = appeal::as_counted(logged, &rulings) {
            let counted = counted.as_ref();
            if logged.node == record.node {
                let had_card = card;
                progress.apply_for_node(counted, node_def);
                let tutor_review = is_tutor_review(counted);
                if tutor_review {
                    unanswered_miss = false;
                } else if matches!(counted.kind, Kind::Review | Kind::Gate) && !counted.passed() {
                    unanswered_miss = true;
                } else if (counted.kind.is_exam() && counted.passed())
                    || tutored(counted)
                    || matches!(counted.kind, Kind::Override | Kind::Diagnostic)
                {
                    unanswered_miss = false;
                }
                let placed = matches!(counted.kind, Kind::Override | Kind::Diagnostic);
                if placed && progress.level < 3 {
                    card = false;
                } else if had_card
                    && !tutor_review
                    && !(counted.grade.is_some() && counted.kind.is_exam())
                    && tutored(counted)
                {
                    progress.clear_last_exam_pass();
                } else if !had_card && progress.level >= 3 {
                    card = true;
                }
                if counted.kind == Kind::Review
                    && counted.passed()
                    && !tutor_review
                    && capstone_info.is_some()
                    && cap_progress.level >= 4
                    && progress.level == 3
                {
                    progress.confirm_by_capstone(counted.ts);
                }
            } else {
                cap_progress.apply_for_node(counted, cap_def);
                if counted.kind == Kind::Gate
                    && counted.passed()
                    && capstone_info.is_some_and(|(_, covers_enough)| covers_enough)
                    && !unanswered_miss
                {
                    progress.confirm_by_capstone(counted.ts);
                }
            }
        }
        if logged == record {
            return (before, progress.level());
        }
    }
    let level = progress.level();
    (level, level)
}

/// Replays every topic's log in time order. Topics replay together because a pass in one
/// topic can credit a card in another.
pub fn derive(topics: &[Topic], config: &Config, now: Time) -> State {
    let scheduler = Scheduler::new(config.retention);
    let mut nodes: BTreeMap<String, NodeState> = BTreeMap::new();
    for topic in topics {
        for node in &topic.graph.nodes {
            nodes.insert(node_key(&topic.name, &node.id), NodeState::default());
        }
    }

    let mut order: Vec<(Time, usize, usize)> = Vec::new();
    for (topic_index, topic) in topics.iter().enumerate() {
        for (record_index, record) in topic.records.iter().enumerate() {
            order.push((record.ts, topic_index, record_index));
        }
    }
    order.sort_by_key(|entry| entry.0);
    let rulings: Vec<_> = topics
        .iter()
        .map(|topic| appeal::rulings(&topic.records))
        .collect();

    for (_, topic_index, record_index) in order {
        let topic = &topics[topic_index];
        let logged = &topic.records[record_index];
        if matches!(logged.kind, Kind::Appeal | Kind::Ruling) {
            continue;
        }
        // A ruling applies at the time of the record it concerns, as if graded so then.
        let Some(record) = appeal::as_counted(logged, &rulings[topic_index]) else {
            continue;
        };
        let record = record.as_ref();
        let Some(graph_node) = topic.graph.node(&record.node) else {
            continue;
        };
        let capstone_confirmed = !graph_node.capstone
            && topic
                .graph
                .module_capstone(&graph_node.module)
                .and_then(|cap| nodes.get(&node_key(&topic.name, &cap.id)))
                .is_some_and(|cap_state| cap_state.progress.level >= 4);
        let key = node_key(&topic.name, &record.node);
        let Some(state) = nodes.get_mut(&key) else {
            continue;
        };
        state.has_records = true;
        let had_card = state.card.is_some();
        let level_before = state.progress.level;
        if record.kind == Kind::Lesson && state.first_lesson.is_none() && level_before < 3 {
            state.first_lesson = Some(record.ts);
        }
        if matches!(record.kind, Kind::Lesson | Kind::Practice | Kind::Lab)
            && level_before < 3
            && record.ts.with_timezone(now.offset()).date_naive() == now.date_naive()
        {
            state.learned_today = true;
        }
        state.progress.apply_for_node(record, Some(graph_node));
        let tutor_review = is_tutor_review(record);
        if tutor_review {
            // A cold tutor check handles the node in place: no separate recap is asked for,
            // and any recap already waiting on it is cleared.
            state.unanswered_miss = false;
            if !record.passed() {
                state.last_miss_at = Some(record.ts);
            }
        } else if matches!(record.kind, Kind::Review | Kind::Gate) && !record.passed() {
            state.unanswered_miss = true;
            state.last_miss_at = Some(record.ts);
        } else if (record.kind.is_exam() && record.passed())
            || matches!(record.kind, Kind::Override | Kind::Diagnostic)
        {
            state.unanswered_miss = false;
            state.last_miss_at = None;
        } else if tutored(record) {
            state.unanswered_miss = false;
        }
        let placed = matches!(record.kind, Kind::Override | Kind::Diagnostic);
        if placed && state.progress.level < 3 {
            // A level set below 3 has nothing to review yet; level 3 starts a new card.
            state.card = None;
            state.last_tutored_at = None;
        } else if let Some(card) = &mut state.card {
            if tutor_review {
                if record.passed() {
                    scheduler.credit(card, record.ts, TUTOR_REVIEW_CREDIT);
                } else if let Some(grade) = record.grade {
                    scheduler.rate(card, grade, record.ts);
                    state.last_tutored_at = Some(record.ts);
                }
            } else if let Some(grade) = record.grade
                && record.kind.is_exam()
            {
                scheduler.rate(card, grade, record.ts);
            } else if had_card && tutored(record) {
                scheduler.reset(card, record.ts);
                state.progress.clear_last_exam_pass();
                state.last_tutored_at = Some(record.ts);
            }
        } else if state.progress.level >= 3 {
            state.card = Some(scheduler.start(record.ts));
            if graph_node.capstone && !placed && tutored(record) {
                state.last_tutored_at = Some(record.ts);
            }
        } else if graph_node.capstone && !placed && tutored(record) {
            state.last_tutored_at = Some(record.ts);
        }

        if record.kind == Kind::Review
            && record.passed()
            && !tutor_review
            && capstone_confirmed
            && state.progress.level == 3
        {
            state.progress.confirm_by_capstone(record.ts);
        }

        let earned_3 = matches!(record.kind, Kind::Practice | Kind::Lab)
            && level_before < 3
            && state.progress.level >= 3;

        let capstone_gate_pass =
            record.kind == Kind::Gate && record.passed() && graph_node.capstone;
        if capstone_gate_pass {
            for other in topic.graph.module_nodes(&graph_node.module) {
                if other.id != graph_node.id
                    && cover_weight(&topic.name, graph_node, &other.id) >= CAPSTONE_COVER_MIN
                {
                    let other_key = node_key(&topic.name, &other.id);
                    if let Some(other_state) = nodes.get_mut(&other_key)
                        && other_state.progress.level == 3
                        && !other_state.unanswered_miss
                    {
                        other_state.progress.confirm_by_capstone(record.ts);
                    }
                }
            }
        }
        if gives_credit(record) || earned_3 {
            for (covered_key, weight) in covered_targets(topics, &topic.name, &record.node) {
                if let Some(covered_state) = nodes.get_mut(&covered_key)
                    && let Some(card) = &mut covered_state.card
                {
                    if capstone_gate_pass && covered_state.unanswered_miss {
                        continue;
                    }
                    scheduler.credit(card, record.ts, weight);
                }
            }
        }
    }

    let gap = Duration::hours(i64::from(config.gate_min_gap_hours));
    for state in nodes.values_mut() {
        state.level = state.progress.level();
        if let Some(card) = &state.card {
            let retrievability = card.retrievability(now);
            state.retrievability = Some(retrievability);
            state.due = card.opens(*now.offset()) <= now;
            if state.level >= 3 {
                state.freshness = if state.unanswered_miss || retrievability < FADED_BELOW {
                    Some(Freshness::Faded)
                } else if retrievability < config.stale_below {
                    Some(Freshness::Fading)
                } else {
                    None
                };
                state.stale = state.freshness.is_some();
            }
        }
        state.tutor_hold = state.last_tutored_at.map(|ts| ts + gap);
        state.tutor_held = state.tutor_hold.is_some_and(|opens| now < opens);
        state.miss_hold = state.last_miss_at.map(|ts| ts + gap);
        state.miss_held = state.miss_hold.is_some_and(|opens| now < opens);
        if state.level == 4 && !state.progress.taught {
            state.teach_opens = state.tutor_hold.filter(|opens| *opens > now);
        }
    }

    let mut gate_updates: Vec<(String, Option<Time>, bool)> = Vec::new();
    for topic in topics {
        for node in &topic.graph.nodes {
            let key = node_key(&topic.name, &node.id);
            let Some(state) = nodes.get(&key) else {
                continue;
            };
            if node.capstone {
                if state.level == 3 {
                    let others: Vec<&crate::graph::Node> = topic
                        .graph
                        .module_nodes(&node.module)
                        .into_iter()
                        .filter(|other| other.id != node.id)
                        .collect();
                    let all_ready = others.iter().all(|other| {
                        nodes
                            .get(&node_key(&topic.name, &other.id))
                            .is_some_and(|s| s.level >= 3)
                    });
                    if all_ready {
                        let mut opens: Option<Time> = None;
                        let mut bump = |candidate: Option<Time>| {
                            if let Some(ts) = candidate {
                                opens = Some(opens.map_or(ts, |old| old.max(ts)));
                            }
                        };
                        for other in others {
                            if let Some(other_state) = nodes.get(&node_key(&topic.name, &other.id))
                            {
                                bump(other_state.progress.reached_3_at.map(|ts| ts + gap));
                                bump(other_state.tutor_hold);
                            }
                        }
                        bump(state.progress.reached_3_at.map(|ts| ts + gap));
                        bump(state.tutor_hold);
                        bump(state.progress.last_gate_fail.map(|ts| ts + gap));
                        let ready = opens.is_some_and(|ts| now >= ts);
                        gate_updates.push((key, opens, ready));
                    }
                }
            } else if topic.graph.module_capstone(&node.module).is_none() && state.level == 3 {
                let from_3 = state.progress.reached_3_at.map(|ts| ts + gap);
                let opens = match (from_3, state.tutor_hold) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                let ready = opens.is_some_and(|opens| now >= opens);
                gate_updates.push((key, opens, ready));
            }
        }
    }
    for (key, opens, ready) in gate_updates {
        if let Some(state) = nodes.get_mut(&key) {
            state.gate_opens = opens;
            state.gate_ready = ready;
        }
    }

    for topic in topics {
        for open in appeal::appeals(&topic.records) {
            if open.is_open()
                && let Some(state) = nodes.get_mut(&node_key(&topic.name, &open.of.node))
            {
                // Its exam waits for the ruling too.
                state.appeal_open = true;
                state.gate_ready = false;
            }
        }
    }

    let mut unlocked = Vec::new();
    for topic in topics {
        for node in &topic.graph.nodes {
            let mut open = true;
            for required in &node.requires {
                let level = match nodes.get(&node_key(&topic.name, required)) {
                    Some(state) => state.level,
                    None => 0,
                };
                if level < 3 {
                    open = false;
                }
            }
            unlocked.push((node_key(&topic.name, &node.id), open));
        }
    }
    for (key, open) in unlocked {
        if let Some(state) = nodes.get_mut(&key) {
            state.unlocked = open;
        }
    }

    State { nodes }
}

/// Nodes covered by `topic_name`/`node_id` in one or two hops, with weights multiplied on
/// the second hop, taking the highest weight across paths, dropping weights below
/// `COVER_FLOOR` and never covering itself.
fn covered_targets(topics: &[Topic], topic_name: &str, node_id: &str) -> BTreeMap<String, f64> {
    let origin = node_key(topic_name, node_id);
    let mut weights: BTreeMap<String, f64> = BTreeMap::new();
    let find = |key: &str| {
        let (name, id) = key.split_once('/')?;
        topics
            .iter()
            .find(|topic| topic.name == name)
            .and_then(|topic| topic.graph.node(id))
    };
    let Some(start) = find(&origin) else {
        return weights;
    };
    for (first, &w1) in &start.covers {
        let k1 = node_key(topic_name, first);
        if k1 == origin || w1 <= 0.0 {
            continue;
        }
        if w1 >= COVER_FLOOR {
            weights
                .entry(k1.clone())
                .and_modify(|w| *w = w.max(w1))
                .or_insert(w1);
        }
        if let Some(mid) = find(&k1) {
            let mid_topic = k1.split_once('/').map_or(topic_name, |(t, _)| t);
            for (second, &w2) in &mid.covers {
                let k2 = node_key(mid_topic, second);
                let w = w1 * w2;
                if k2 == origin || w < COVER_FLOOR {
                    continue;
                }
                weights
                    .entry(k2)
                    .and_modify(|best| *best = best.max(w))
                    .or_insert(w);
            }
        }
    }
    weights
}

fn gives_credit(record: &Record) -> bool {
    if is_tutor_review(record) {
        return false;
    }
    let strong = matches!(record.grade, Some(Grade::Good) | Some(Grade::Easy));
    if record.kind.is_exam() {
        return strong;
    }
    record.kind == Kind::Lab && record.passed() && !record.assisted
}

/// Whether `record` is a tutor's cold review check.
pub(crate) fn is_tutor_review(record: &Record) -> bool {
    record.kind == Kind::Review
        && (record.role.as_deref() == Some(crate::session::TUTOR) || record.grader == Grader::Tutor)
}

/// Whether a tutor taught the node here (not a solo unassisted lab check).
pub(crate) fn tutored(record: &Record) -> bool {
    match record.kind {
        Kind::Lesson | Kind::Practice => true,
        Kind::Lab => {
            record.role.as_deref() == Some(crate::session::TUTOR)
                || record.assisted
                || record.grader == Grader::Tutor
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::Grader;
    use crate::graph::Graph;
    use chrono::DateTime;

    fn at(day: u32, hour: u32) -> Time {
        let text = format!("2026-11-{day:02}T{hour:02}:00:00+00:00");
        DateTime::parse_from_rfc3339(&text).unwrap()
    }

    fn rec(ts: Time, node: &str, kind: Kind, grade: Option<Grade>) -> Record {
        Record {
            ts,
            node: node.to_string(),
            kind,
            grade,
            level: None,
            assisted: false,
            grader: Grader::Examiner,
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

    fn replay(records: &[Record]) -> Progress {
        let mut progress = Progress::default();
        for record in records {
            progress.apply(record);
        }
        progress
    }

    fn passing(kind: Kind, question: Option<&str>, assisted: bool) -> Record {
        let mut record = rec(at(1, 9), "a", kind, Some(Grade::Good));
        record.question = question.map(str::to_string);
        record.assisted = assisted;
        record
    }

    #[test]
    fn a_failed_review_or_gate_before_level_5_restarts_the_30_day_clock() {
        let mut records = vec![with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 3)];
        records.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(3, 9), "a", Kind::Teach, Some(Grade::Good)));
        records.push(rec(at(15, 9), "a", Kind::Review, Some(Grade::Again)));
        // 31 days after the original gate, but only 18 days after the failed review.
        records.push(rec(
            at(2, 9) + Duration::days(31),
            "a",
            Kind::Review,
            Some(Grade::Good),
        ));
        assert_eq!(replay(&records).level(), 4);
        records.push(rec(
            at(2, 9) + Duration::days(31 + LONG_HOLD_DAYS),
            "a",
            Kind::Review,
            Some(Grade::Good),
        ));
        assert_eq!(replay(&records).level(), 5);
    }

    fn q(question: &str) -> Record {
        passing(Kind::Practice, Some(question), false)
    }

    fn miss(question: &str) -> Record {
        let mut record = q(question);
        record.grade = Some(Grade::Again);
        record
    }

    fn level_after(records: &[Record]) -> u8 {
        replay(records).level
    }

    #[test]
    fn a_task_counts_once_and_a_rerun_takes_no_place() {
        let lab = passing(Kind::Lab, None, false);
        assert_eq!(level_after(&[lab.clone(), lab.clone(), lab.clone()]), 2);
        let q1_again = passing(Kind::Practice, Some(" q1 "), false);
        assert_eq!(
            level_after(&[lab.clone(), q("q1"), q1_again, lab.clone()]),
            2
        );
        assert_eq!(level_after(&[lab, q("q1"), q("q2")]), 3);
        assert_eq!(
            level_after(&[q("q1"), miss("q2"), q("q3"), q("q3"), q("q3"), q("q4")]),
            3,
            "reruns between the passes take no place"
        );
        assert_eq!(
            level_after(&[q("q1"), miss("q2"), q("q1"), q("q1"), q("q3")]),
            2,
            "a rerun after a miss is still a rerun"
        );

        let unasked = passing(Kind::Practice, None, false);
        assert_eq!(
            level_after(&[unasked.clone(), unasked.clone(), unasked]),
            3,
            "older logs without question text replay as before"
        );
    }

    #[test]
    fn reruns_of_earlier_passes_do_not_step_over_misses() {
        let mut records = vec![q("q1"), q("q2"), miss("q3"), q("q3"), q("q1"), q("q2")];
        assert_eq!(level_after(&records), 2);
        assert_eq!(replay(&records).passes_to_3(), 1);

        let lab = passing(Kind::Lab, None, false);
        records = vec![lab.clone(), miss("q1"), miss("q2"), lab, q("q3"), q("q4")];
        assert_eq!(level_after(&records), 2);
        records.push(q("q5"));
        assert_eq!(level_after(&records), 3);
    }

    #[test]
    fn one_miss_or_assisted_answer_among_three_passes_still_earns_level_3() {
        let helped = passing(Kind::Practice, Some("q2"), true);
        assert_eq!(level_after(&[q("q1"), q("q2"), miss("q3"), q("q4")]), 3);
        assert_eq!(level_after(&[q("q1"), miss("q2"), q("q3"), q("q4")]), 3);
        assert_eq!(level_after(&[q("q1"), helped, q("q3"), q("q4")]), 3);

        let unasked = passing(Kind::Practice, None, false);
        let unasked_miss = rec(at(1, 9), "a", Kind::Practice, Some(Grade::Again));
        assert_eq!(
            level_after(&[unasked.clone(), unasked_miss, unasked.clone(), unasked]),
            3,
            "a miss without question text is a task of its own"
        );
    }

    #[test]
    fn a_lab_is_worked_on_until_it_passes_and_its_first_pass_decides() {
        let lab_fail = rec(at(1, 9), "a", Kind::Lab, Some(Grade::Again));
        let lab = passing(Kind::Lab, None, false);
        let helped_lab = passing(Kind::Lab, None, true);
        let records = [
            q("q1"),
            q("q2"),
            lab_fail.clone(),
            lab_fail.clone(),
            lab.clone(),
        ];
        assert_eq!(level_after(&records), 3);
        assert_eq!(
            level_after(&[
                lab_fail.clone(),
                lab_fail.clone(),
                lab.clone(),
                q("q1"),
                q("q2")
            ]),
            3
        );

        let mut records = vec![q("q1"), q("q2"), lab_fail, helped_lab.clone()];
        assert_eq!(replay(&records).passes_to_3(), 1, "one slip, not two");
        records.push(lab.clone());
        assert_eq!(
            level_after(&records),
            2,
            "the assisted pass decided the lab"
        );
        assert_eq!(replay(&records).passes_to_3(), 1);
        records.push(q("q3"));
        assert_eq!(level_after(&records), 3);

        assert_eq!(
            level_after(&[q("q1"), lab.clone(), helped_lab, miss("q2"), q("q3")]),
            2,
            "help on a lab already passed is still a slip"
        );
    }

    #[test]
    fn a_question_written_again_with_other_case_spaces_or_end_is_the_same_task() {
        let p = replay(&[miss("What is a borrow?")]);
        for again in [
            "What is a borrow",
            "what is a borrow?",
            "What is  a borrow?",
            " What is\ta borrow ? ",
            "What is a borrow.",
            "What is a borrow...",
        ] {
            assert!(p.answered_before(&q(again)), "{again:?}");
        }
        for other in [
            "What is a borrow checker?",
            "What is a borrow, here?",
            "Whatis a borrow?",
            "WHAT is a borrow?",
            "What is a Borrow?",
            "What is a borrow?!",
        ] {
            assert!(!p.answered_before(&q(other)), "{other:?}");
        }
        let records = [
            miss("What is a borrow?"),
            q("What is a borrow"),
            q("what is a borrow?"),
            q("What is  a borrow?"),
        ];
        assert_eq!(level_after(&records), 2);
    }

    /// Questions that a tutor writes again a little differently, each list one task.
    const SAME: [&[&str]; 5] = [
        &[
            "What is a borrow?",
            "what is a borrow",
            "What is  a borrow?",
            "What is a borrow.",
        ],
        &["What is O(n)?", "What is O(n)"],
        &["Explain O(n).", "Explain O(n)", "Explain O(n)?"],
        &["Convert 7 to base 10.", "Convert 7 to base 10"],
        &[
            "Is this a borrow?",
            " is this a borrow ? ",
            "Is this a borrow!",
        ],
    ];

    /// Questions that differ only where the answer can differ, each pair two tasks.
    const APART: [[&str; 2]; 9] = [
        ["What does git branch -d do?", "What does git branch -D do?"],
        [r"What does \d match?", r"What does \D match?"],
        ["What is Co?", "What is CO?"],
        ["Is this O(n)?", "Is this o(n)?"],
        ["Evaluate 5!", "Evaluate 5"],
        ["Evaluate 5!", "Evaluate 5."],
        ["Meaning of ?", "Meaning of !"],
        ["Meaning of .", "Meaning of ,"],
        ["Is it a?", "Is it a?!"],
    ];

    #[test]
    fn writing_a_question_again_keeps_its_task() {
        for same in SAME {
            for question in same {
                assert_eq!(
                    question_task(question),
                    question_task(same[0]),
                    "{question:?}"
                );
            }
        }
    }

    #[test]
    fn questions_that_differ_in_what_they_ask_are_two_tasks() {
        for [one, other] in APART {
            assert_ne!(
                question_task(one),
                question_task(other),
                "{one:?} and {other:?}"
            );
        }
    }

    #[test]
    fn what_the_rule_takes_for_one_task_was_one_task_before() {
        fn old_rule(question: &str) -> String {
            let words: Vec<&str> = question.split_whitespace().collect();
            words
                .join(" ")
                .trim_end_matches(|end: char| end == ' ' || "?.!,;:".contains(end))
                .to_lowercase()
        }
        let mut questions: Vec<&str> = SAME.iter().flat_map(|same| same.iter().copied()).collect();
        questions.extend(APART.iter().flatten());
        questions.extend([
            "What is a borrow...",
            " WHAT is\ta borrow?! ",
            "What is a borrow?!",
            "what is a borrow?.",
            "a",
            "A.",
            "?",
            "!",
            "",
            "Évaluer 5 !",
            "évaluer 5!",
        ]);
        for one in &questions {
            for other in &questions {
                if question_task(one) == question_task(other) {
                    assert_eq!(old_rule(one), old_rule(other), "{one:?} and {other:?}");
                }
            }
        }
    }

    #[test]
    fn a_task_first_missed_or_helped_adds_nothing_when_passed_later() {
        let mut records = vec![q("q1"), q("q2"), miss("q3")];
        assert_eq!(replay(&records).passes_to_3(), 1);
        records.push(q("q3"));
        assert_eq!(level_after(&records), 2);
        assert_eq!(replay(&records).passes_to_3(), 1, "still one more");
        records.push(q("q4"));
        assert_eq!(level_after(&records), 3);

        let helped = passing(Kind::Practice, Some("q2"), true);
        let mut records = vec![q("q1"), helped, q("q2"), q("q3")];
        assert_eq!(level_after(&records), 2);
        records.push(q("q4"));
        assert_eq!(level_after(&records), 3);

        let mut records = vec![miss("q3"), q("q3"), q("q4"), q("q5")];
        assert_eq!(level_after(&records), 2);
        records.push(q("q6"));
        assert_eq!(level_after(&records), 3);
    }

    #[test]
    fn a_later_miss_on_a_task_answered_before_is_still_a_slip() {
        let records = [q("q1"), q("q2"), miss("q1"), miss("q2"), q("q3")];
        assert_eq!(level_after(&records), 2);
        assert_eq!(replay(&records).passes_to_3(), 2);
    }

    #[test]
    fn two_slips_among_three_passes_do_not_earn_level_3() {
        let mut records = vec![q("q1"), miss("q2"), miss("q2"), q("q2"), q("q3")];
        assert_eq!(level_after(&records), 2);
        records.push(q("q4"));
        assert_eq!(level_after(&records), 2);
        records.push(q("q5"));
        assert_eq!(level_after(&records), 3);

        assert_eq!(
            level_after(&[q("q1"), miss("q2"), q("q3"), miss("q4"), q("q5")]),
            2
        );
    }

    #[test]
    fn a_miss_after_level_3_is_earned_leaves_it_at_3() {
        assert_eq!(level_after(&[q("q1"), q("q2"), q("q3"), miss("q4")]), 3);
    }

    #[test]
    fn what_a_pass_still_needs_counts_new_tasks_passed_with_none_missed() {
        let helped = passing(Kind::Practice, Some("q2"), true);
        let cases = [
            (vec![], 3),
            (vec![q("q1")], 2),
            (vec![q("q1"), q("q2")], 1),
            (vec![q("q1"), q("q2"), miss("q3")], 1),
            (vec![q("q1"), miss("q2"), miss("q2")], 3),
            (vec![q("q1"), q("q2"), miss("q3"), q("q3")], 1),
            (vec![q("q1"), helped, q("q2"), q("q3")], 1),
        ];
        for (records, needed) in cases {
            assert_eq!(replay(&records).passes_to_3(), needed, "{records:?}");
        }
    }

    #[test]
    fn what_clears_the_count_leaves_only_the_answers_after_it() {
        let placed = with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 2);
        let overridden = with_level(rec(at(1, 9), "a", Kind::Override, None), 2);
        for clear in [placed, overridden] {
            let p = replay(&[q("q1"), q("q2"), clear.clone(), q("q3"), q("q4")]);
            assert_eq!(p.level, 2, "a placement or override clears the count");
            let p = replay(&[miss("q1"), clear, q("q1"), q("q2"), q("q3")]);
            assert_eq!(p.level, 3, "and forgets which tasks were answered");
        }

        let gate_fail = rec(at(1, 9), "a", Kind::Gate, Some(Grade::Again));
        let review_fail = rec(at(1, 9), "a", Kind::Review, Some(Grade::Again));
        let placed_3 = with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 3);
        for fail in [gate_fail.clone(), review_fail.clone()] {
            // A failed exam on a provisional placement drops a level and clears the count.
            let p = replay(&[placed_3.clone(), q("q1"), fail.clone(), q("q2"), q("q3")]);
            assert_eq!(
                p.level, 2,
                "a failed exam on a provisional placement clears the count"
            );
            let p = replay(&[
                placed_3.clone(),
                miss("q1"),
                fail.clone(),
                q("q1"),
                q("q2"),
                q("q3"),
            ]);
            assert_eq!(p.level, 3, "the tasks before it count again");

            // A failed exam on a demonstrated level keeps the level and leaves the count.
            let before = replay(&[q("q1"), q("q2"), q("q3")]);
            let mut after = before.clone();
            after.apply(&fail);
            assert_eq!(after.level, 3);
            assert_eq!(
                (after.answers, after.answered),
                (before.answers, before.answered)
            );
        }

        let at_5 = with_level(rec(at(1, 9), "a", Kind::Override, None), 5);
        for fail in [gate_fail, review_fail] {
            let before = replay(&[at_5.clone(), q("q1"), miss("q2")]);
            assert_eq!(before.level(), 5);
            let mut after = before.clone();
            after.apply(&fail);
            assert_eq!(after.level(), 5);
            assert_eq!(
                (after.answers, after.answered),
                (before.answers, before.answered),
                "a failed exam at 5 keeps level 5 and leaves the count"
            );
        }
    }

    #[test]
    fn a_pass_knows_whether_its_task_was_answered_before() {
        let lab_fail = rec(at(1, 9), "a", Kind::Lab, Some(Grade::Again));
        let lab = passing(Kind::Lab, None, false);
        let p = replay(&[q("q1"), miss("q2"), lab_fail]);
        assert!(p.answered_before(&q("q1")));
        assert!(p.answered_before(&q("q2")));
        assert!(!p.answered_before(&q("q3")));
        assert!(!p.answered_before(&lab), "a failed check answers nothing");
        assert!(
            !p.answered_before(&miss("q1")),
            "a miss is a slip, not nothing"
        );
        assert!(replay(std::slice::from_ref(&lab)).answered_before(&lab));
    }

    fn asked(hour: u32, question: &str, grade: Grade) -> Record {
        let mut record = rec(at(1, hour), "a", Kind::Practice, Some(grade));
        record.question = Some(question.to_string());
        record
    }

    #[test]
    fn level_3_with_one_miss_opens_the_gate_from_the_pass_that_earned_it() {
        let config = Config::default();
        let records = vec![
            asked(9, "q1", Grade::Good),
            asked(10, "q2", Grade::Again),
            asked(11, "q3", Grade::Good),
            asked(12, "q4", Grade::Good),
        ];
        let state = derive(&[topic(GRAPH, records)], &config, at(1, 13));
        let a = state.node("t/a").unwrap();
        assert_eq!(a.level, 3);
        assert_eq!(a.progress.reached_3_at, Some(at(1, 12)));
        assert_eq!(a.gate_opens, Some(at(2, 8)));
    }

    #[test]
    fn an_exam_failed_at_a_level_one_miss_allowed_counts_and_keeps_level_3() {
        let config = Config::default();
        let mut records = vec![
            asked(9, "q1", Grade::Good),
            asked(10, "q2", Grade::Good),
            asked(11, "q3", Grade::Again),
            asked(12, "q4", Grade::Good),
        ];
        records.push(rec(at(2, 15), "a", Kind::Gate, Some(Grade::Again)));
        let parsed: Graph = toml::from_str(GRAPH).unwrap();
        let counted = counting(&records, "t", &parsed);
        assert!(
            counted.iter().any(|record| record.kind == Kind::Gate),
            "the gate came at level 3, so it is kept"
        );
        let state = derive(&[topic(GRAPH, counted)], &config, at(2, 18));
        let a = state.node("t/a").unwrap();
        assert_eq!(a.level, 3, "the failed gate counts and keeps level 3");
        assert_eq!(a.progress.reached_3_at, Some(at(2, 15)));
    }

    /// Practice and lab answers from four questions and the lab, each passed, missed or
    /// assisted.
    fn every_answer() -> Vec<Record> {
        let mut answers = Vec::new();
        for question in [Some("q1"), Some("q2"), Some("q3"), Some("q4"), None] {
            let kind = if question.is_some() {
                Kind::Practice
            } else {
                Kind::Lab
            };
            let mut missed = passing(kind, question, false);
            missed.grade = Some(Grade::Again);
            answers.push(passing(kind, question, false));
            answers.push(missed);
            answers.push(passing(kind, question, true));
        }
        answers
    }

    #[test]
    fn what_a_pass_still_needs_is_exact_and_never_rises_after_an_unassisted_pass() {
        // Both checks look only at a state and the answer after it, so the states reachable
        // in up to eight answers, each tried with every answer, cover every such sequence.
        let answers = every_answer();
        let mut layer = vec![Progress::default()];
        let mut seen = layer.clone();
        for _ in 0..8 {
            let mut next = Vec::new();
            for progress in &layer {
                for answer in &answers {
                    let mut after = progress.clone();
                    after.apply(answer);
                    let unassisted_pass = answer.passed() && !answer.assisted;
                    if unassisted_pass && progress.level < 3 && after.level < 3 {
                        assert!(
                            after.passes_to_3() <= progress.passes_to_3(),
                            "{progress:?} then {answer:?}"
                        );
                    }
                    if !next.contains(&after) {
                        next.push(after);
                    }
                }
            }
            for progress in &next {
                if !seen.contains(progress) {
                    seen.push(progress.clone());
                }
            }
            layer = next;
        }
        assert!(seen.len() > 100, "{} states", seen.len());
        for progress in seen.iter().filter(|progress| progress.level < 3) {
            let needed = progress.passes_to_3();
            let mut ahead = progress.clone();
            for new in 1..=needed {
                ahead.apply(&q(&format!("new {new}")));
                let earned = ahead.level >= 3;
                assert_eq!(earned, new == needed, "{progress:?} after {new} new tasks");
            }
        }
    }

    #[test]
    fn where_no_task_is_answered_twice_level_3_comes_no_later_than_three_in_a_row() {
        // Level 3 as three different tasks passed unassisted with nothing between them.
        #[derive(Clone, Default)]
        struct InARow {
            level: u8,
            tasks: Vec<String>,
        }
        fn in_a_row(old: &mut InARow, record: &Record) {
            if !record.passed() || record.assisted {
                old.tasks.clear();
            } else if let Some(task) = task(record)
                && !old.tasks.contains(&task)
            {
                old.tasks.push(task);
            }
            if record.passed() {
                old.level = old.level.max(if old.tasks.len() >= 3 { 3 } else { 2 });
            }
        }
        fn walk(new: &Progress, old: &InARow, answers: &[Record], used: &mut Vec<usize>) -> usize {
            assert!(new.level >= old.level, "answers {used:?}");
            let mut sequences = 1;
            for (index, answer) in answers.iter().enumerate() {
                if used.iter().any(|earlier| earlier / 3 == index / 3) {
                    continue;
                }
                let (mut new, mut old) = (new.clone(), old.clone());
                new.apply(answer);
                in_a_row(&mut old, answer);
                used.push(index);
                sequences += walk(&new, &old, answers, used);
                used.pop();
            }
            sequences
        }
        let answers = every_answer();
        let sequences = walk(
            &Progress::default(),
            &InARow::default(),
            &answers,
            &mut Vec::new(),
        );
        assert_eq!(
            sequences,
            1 + 15 + 15 * 12 + 15 * 12 * 9 + 15 * 12 * 9 * 6 + 15 * 12 * 9 * 6 * 3
        );
    }

    #[test]
    fn a_placement_is_provisional_only_while_nothing_confirms_it() {
        let placed = |level| with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), level);
        assert!(
            !replay(&[placed(0)]).provisional,
            "level 0 has nothing to confirm"
        );
        assert!(replay(&[placed(2)]).provisional);

        let q1 = passing(Kind::Practice, Some("q1"), false);
        let q2 = passing(Kind::Practice, Some("q2"), false);
        let lab = passing(Kind::Lab, None, false);
        let p = replay(&[placed(2), q1.clone(), q2.clone()]);
        assert!(p.provisional, "two tasks do not earn level 3");
        let p = replay(&[placed(2), q1.clone(), miss("q2"), miss("q2"), q2.clone()]);
        assert!(
            p.provisional,
            "two slips among the passes do not earn level 3"
        );
        for level in [0, 2, 3] {
            for slip in [None, Some(miss("q3"))] {
                let mut records = vec![placed(level), q1.clone()];
                records.extend(slip);
                records.extend([q2.clone(), lab.clone()]);
                let p = replay(&records);
                assert_eq!(p.level, 3);
                assert!(!p.provisional, "placed at {level}, then earned 3");
            }
        }
        let p = replay(&[placed(4), q1, q2, lab]);
        assert_eq!(p.level, 4);
        assert!(p.provisional, "a placement at 4 waits for an examiner");
    }

    fn practice(day: u32, grade: Grade) -> Record {
        rec(at(day, 10), "n", Kind::Practice, Some(grade))
    }

    fn with_level(mut record: Record, level: u8) -> Record {
        record.level = Some(level);
        record
    }

    fn assisted(mut record: Record) -> Record {
        record.assisted = true;
        record
    }

    #[test]
    fn diagnostic_places_provisionally_and_caps_at_4() {
        let p = replay(&[with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 5)]);
        assert_eq!(p.level, 4);
        assert!(p.provisional);
        let p = replay(&[
            practice(1, Grade::Good),
            with_level(rec(at(2, 9), "n", Kind::Diagnostic, None), 2),
        ]);
        assert_eq!(p.level, 2);
    }

    #[test]
    fn lesson_raises_to_1() {
        let p = replay(&[rec(at(1, 9), "n", Kind::Lesson, None)]);
        assert_eq!(p.level, 1);
        let p = replay(&[
            with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 3),
            rec(at(1, 10), "n", Kind::Lesson, None),
        ]);
        assert_eq!(p.level, 3);
    }

    #[test]
    fn assisted_pass_reaches_2() {
        let p = replay(&[assisted(practice(1, Grade::Good))]);
        assert_eq!(p.level, 2);
    }

    #[test]
    fn three_unassisted_passes_reach_3() {
        let p = replay(&[practice(1, Grade::Good), practice(2, Grade::Hard)]);
        assert_eq!(p.level, 2);
        let mut records = vec![practice(1, Grade::Good), practice(2, Grade::Hard)];
        records.push(rec(at(3, 10), "n", Kind::Lab, Some(Grade::Easy)));
        let p = replay(&records);
        assert_eq!(p.level, 3);
        assert_eq!(p.reached_3_at, Some(at(3, 10)));
    }

    fn at_level_3() -> Vec<Record> {
        vec![
            practice(1, Grade::Good),
            practice(2, Grade::Good),
            practice(3, Grade::Good),
        ]
    }

    #[test]
    fn gate_pass_reaches_4_and_confirms() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 3)];
        records.push(rec(at(2, 10), "n", Kind::Gate, Some(Grade::Good)));
        let p = replay(&records);
        assert_eq!(p.level, 4);
        assert!(!p.provisional);
    }

    #[test]
    fn gate_fail_keeps_earned_3_and_lowers_only_provisional_placements() {
        let mut records = at_level_3();
        records.push(rec(at(5, 10), "n", Kind::Gate, Some(Grade::Again)));
        let p = replay(&records);
        assert_eq!(p.level, 3);
        assert_eq!(p.reached_3_at, Some(at(5, 10)));

        let records = vec![
            with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 3),
            rec(at(5, 10), "n", Kind::Gate, Some(Grade::Again)),
        ];
        let p = replay(&records);
        assert_eq!(p.level, 2);
        assert_eq!(p.reached_3_at, None);
        assert!(!p.provisional);

        let records = vec![
            with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 1),
            rec(at(5, 10), "n", Kind::Gate, Some(Grade::Again)),
        ];
        assert_eq!(replay(&records).level, 1);
    }

    #[test]
    fn regaining_3_resets_reached_3_at() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 3)];
        records.push(rec(at(5, 10), "n", Kind::Gate, Some(Grade::Again)));
        records.push(practice(6, Grade::Good));
        records.push(practice(7, Grade::Good));
        let p = replay(&records);
        assert_eq!(p.level, 2);
        records.push(practice(8, Grade::Good));
        let p = replay(&records);
        assert_eq!(p.level, 3);
        assert_eq!(p.reached_3_at, Some(at(8, 10)));
    }

    #[test]
    fn review_pass_confirms_and_sets_long_hold_after_30_days() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 4)];
        records.push(rec(at(2, 9), "n", Kind::Review, Some(Grade::Good)));
        let p = replay(&records);
        assert!(!p.provisional);
        assert!(!p.long_hold);
        let mut late = rec(at(2, 9), "n", Kind::Review, Some(Grade::Good));
        late.ts = at(2, 9) + Duration::days(30);
        records.push(late);
        let p = replay(&records);
        assert!(p.long_hold);
    }

    #[test]
    fn review_fail_keeps_confirmed_level_4() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 4)];
        records.push(rec(at(2, 9), "n", Kind::Review, Some(Grade::Good)));
        let mut late = rec(at(2, 9), "n", Kind::Review, Some(Grade::Good));
        late.ts = at(2, 9) + Duration::days(31);
        records.push(late.clone());
        late.ts += Duration::days(1);
        late.grade = Some(Grade::Again);
        records.push(late);
        let p = replay(&records);
        assert_eq!(p.level, 4);
        assert!(p.long_hold);
        assert!(!p.provisional);
    }

    #[test]
    fn teach_pass_marks_taught_and_fail_changes_nothing() {
        let base = vec![with_level(rec(at(1, 9), "n", Kind::Override, None), 4)];
        let mut failed = base.clone();
        failed.push(rec(at(2, 9), "n", Kind::Teach, Some(Grade::Again)));
        assert_eq!(replay(&failed), replay(&base));
        let mut passed = base;
        passed.push(rec(at(2, 9), "n", Kind::Teach, Some(Grade::Good)));
        assert!(replay(&passed).taught);
    }

    #[test]
    fn review_fail_at_level_5_keeps_level_5() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Override, None), 4)];
        records.push(rec(at(1, 10), "n", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(2, 9), "n", Kind::Teach, Some(Grade::Good)));
        let mut review = rec(at(2, 9), "n", Kind::Review, Some(Grade::Good));
        review.ts += Duration::days(30);
        records.push(review.clone());
        assert_eq!(replay(&records).level(), 5);

        review.ts += Duration::days(1);
        review.grade = Some(Grade::Again);
        records.push(review.clone());
        let p = replay(&records);
        assert_eq!(p.level(), 5);
        assert!(p.long_hold);
        assert!(p.taught);
    }

    #[test]
    fn override_sets_the_level() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Diagnostic, None), 4)];
        records.push(with_level(rec(at(2, 9), "n", Kind::Override, None), 1));
        let p = replay(&records);
        assert_eq!(p.level, 1);
        assert!(!p.provisional);
    }

    #[test]
    fn level_5_needs_teaching_and_a_long_hold() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Override, None), 4)];
        records.push(rec(at(1, 10), "n", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(2, 9), "n", Kind::Teach, Some(Grade::Good)));
        assert_eq!(replay(&records).level(), 4);
        let mut late = rec(at(2, 9), "n", Kind::Review, Some(Grade::Good));
        late.ts += Duration::days(30);
        records.push(late);
        let p = replay(&records);
        assert_eq!(p.level, 4);
        assert_eq!(p.level(), 5);
    }

    fn topic(graph: &str, records: Vec<Record>) -> Topic {
        Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::from("t"),
            graph: toml::from_str::<Graph>(graph).unwrap(),
            records,
            log: Vec::new(),
        }
    }

    const GRAPH: &str = r#"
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
covers = { "a" = 0.5 }
"#;

    fn three_passes(node: &str, day: u32) -> Vec<Record> {
        let mut records = Vec::new();
        for hour in [9, 10, 11] {
            records.push(rec(at(day, hour), node, Kind::Practice, Some(Grade::Good)));
        }
        records
    }

    #[test]
    fn the_card_starts_at_level_3_and_rates_exams_in_order() {
        let config = Config::default();
        let mut records = vec![rec(at(1, 8), "a", Kind::Lesson, None)];
        records.extend(three_passes("a", 1));
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(1, 12));
        let card = state.node("t/a").unwrap().card.clone().unwrap();
        assert_eq!(card.due(), at(8, 11));
        assert!(!state.node("t/a").unwrap().due);
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(7, 23));
        assert!(!state.node("t/a").unwrap().due);
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(8, 0));
        assert!(
            state.node("t/a").unwrap().due,
            "due from the start of the day the card falls due"
        );

        let mut solo_lab = rec(at(8, 12), "a", Kind::Lab, Some(Grade::Good));
        solo_lab.grader = Grader::Machine;
        records.push(solo_lab);
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(8, 13));
        assert_eq!(
            state.node("t/a").unwrap().card.clone().unwrap().due(),
            at(8, 11)
        );
        assert!(state.node("t/a").unwrap().due);

        records.push(rec(at(8, 12), "a", Kind::Review, Some(Grade::Good)));
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(8, 13));
        let reviewed = state.node("t/a").unwrap().card.clone().unwrap();
        assert!(reviewed.due() > at(15, 0));
        assert!(!state.node("t/a").unwrap().due);

        let scheduler = Scheduler::new(config.retention);
        let mut expected = scheduler.start(at(1, 11));
        scheduler.rate(&mut expected, Grade::Good, at(8, 12));
        assert_eq!(reviewed.due(), expected.due());
    }

    #[test]
    fn the_card_stays_when_a_provisional_level_drops() {
        let config = Config::default();
        let mut records = vec![with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 3)];
        records.push(rec(at(9, 12), "a", Kind::Review, Some(Grade::Again)));
        let state = derive(&[topic(GRAPH, records)], &config, at(9, 13));
        let node = state.node("t/a").unwrap();
        assert_eq!(node.level, 2);
        assert!(node.card.is_some());
    }

    #[test]
    fn a_strong_pass_credits_covered_cards() {
        let config = Config::default();
        let mut records = three_passes("a", 1);
        let base = derive(&[topic(GRAPH, records.clone())], &config, at(6, 12))
            .node("t/a")
            .unwrap()
            .card
            .clone()
            .unwrap();
        records.extend(three_passes("b", 3));
        let after_lvl3 = derive(&[topic(GRAPH, records.clone())], &config, at(6, 12))
            .node("t/a")
            .unwrap()
            .card
            .clone()
            .unwrap();
        assert!(after_lvl3.stability() > base.stability());
        records.push(rec(at(6, 10), "b", Kind::Review, Some(Grade::Good)));
        let state = derive(&[topic(GRAPH, records)], &config, at(6, 12));
        let card = state.node("t/a").unwrap().card.clone().unwrap();
        assert!(card.stability() > after_lvl3.stability());
        assert!(card.due() > base.due());
        assert!(!state.node("t/a").unwrap().due);
    }

    #[test]
    fn hard_grades_and_assisted_labs_give_no_credit() {
        let config = Config::default();
        let mut records = three_passes("a", 1);
        records.extend(three_passes("b", 3));
        let after_lvl3 = derive(&[topic(GRAPH, records.clone())], &config, at(6, 12))
            .node("t/a")
            .unwrap()
            .card
            .clone()
            .unwrap();
        records.push(rec(at(6, 10), "b", Kind::Review, Some(Grade::Hard)));
        let mut lab = rec(at(6, 10), "b", Kind::Lab, Some(Grade::Good));
        lab.assisted = true;
        records.push(lab);
        let state = derive(&[topic(GRAPH, records)], &config, at(6, 12));
        let card = state.node("t/a").unwrap().card.clone().unwrap();
        assert!((card.stability() - after_lvl3.stability()).abs() < 1e-9);
        assert_eq!(card.due(), after_lvl3.due());
    }

    #[test]
    fn an_unassisted_lab_pass_gives_credit() {
        let config = Config::default();
        let mut records = three_passes("a", 1);
        let base = derive(&[topic(GRAPH, records.clone())], &config, at(6, 12))
            .node("t/a")
            .unwrap()
            .card
            .clone()
            .unwrap();
        records.push(rec(at(6, 10), "b", Kind::Lab, Some(Grade::Good)));
        let state = derive(&[topic(GRAPH, records)], &config, at(6, 12));
        let card = state.node("t/a").unwrap().card.clone().unwrap();
        assert!(card.stability() > base.stability());
        assert!(card.due() > base.due());
    }

    #[test]
    fn flags() {
        let config = Config::default();
        let records = three_passes("a", 1);
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(2, 6));
        let a = state.node("t/a").unwrap();
        assert!(a.unlocked);
        assert!(!a.gate_ready);
        assert!(state.node("t/b").unwrap().unlocked);
        let state = derive(&[topic(GRAPH, records)], &config, at(2, 7));
        assert!(state.node("t/a").unwrap().gate_ready);
        let state = derive(&[topic(GRAPH, Vec::new())], &config, at(2, 7));
        assert!(!state.node("t/b").unwrap().unlocked);
        let stale = derive(&[topic(GRAPH, three_passes("a", 1))], &config, at(27, 7));
        assert!(stale.node("t/a").unwrap().stale);
    }

    #[test]
    fn a_lapse_to_3_restarts_the_gate_gap() {
        let config = Config::default();
        let records = vec![
            with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 4),
            rec(at(10, 9), "a", Kind::Review, Some(Grade::Again)),
        ];
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(11, 4));
        let a = state.node("t/a").unwrap();
        assert_eq!(a.level, 3);
        assert_eq!(a.progress.reached_3_at, Some(at(10, 9)));
        assert!(!a.gate_ready);
        let state = derive(&[topic(GRAPH, records)], &config, at(11, 5));
        assert!(state.node("t/a").unwrap().gate_ready);
    }

    #[test]
    fn an_override_or_placement_sets_the_level_shown_and_clears_what_held_it_higher() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Override, None), 4)];
        records.push(rec(at(1, 10), "n", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(2, 9), "n", Kind::Teach, Some(Grade::Good)));
        let mut review = rec(at(2, 9), "n", Kind::Review, Some(Grade::Good));
        review.ts += Duration::days(30);
        records.push(review.clone());
        assert_eq!(replay(&records).level(), 5);

        for kind in [Kind::Override, Kind::Diagnostic] {
            let mut lowered = records.clone();
            lowered.push(with_level(
                rec(at(2, 9) + Duration::days(31), "n", kind, None),
                4,
            ));
            let p = replay(&lowered);
            assert_eq!(p.level(), 4, "{kind:?} to 4 from 5");
            assert!(!p.taught && !p.long_hold, "{kind:?}");
        }
    }

    /// A lesson at level 5 by evidence, its 30-day review held on day `LONG` after 2026-11-02.
    fn at_5() -> Vec<Record> {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Override, None), 4)];
        records.push(rec(at(1, 10), "n", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(2, 9), "n", Kind::Teach, Some(Grade::Good)));
        records.push(on_day(LONG, Kind::Review, Grade::Good));
        assert_eq!(replay(&records).level(), 5);
        records
    }

    const LONG: i64 = 30;

    fn on_day(day: i64, kind: Kind, grade: Grade) -> Record {
        rec(at(2, 9) + Duration::days(day), "n", kind, Some(grade))
    }

    #[test]
    fn level_5_stays_5_after_a_failed_review_or_gate() {
        for kind in [Kind::Review, Kind::Gate] {
            let mut records = at_5();
            records.push(on_day(LONG + 40, kind, Grade::Again));
            assert_eq!(replay(&records).level(), 5, "{kind:?}");
        }
    }

    #[test]
    fn an_override_or_placement_needs_a_new_long_hold_for_level_5() {
        for kind in [Kind::Override, Kind::Diagnostic] {
            let mut records = at_5();
            records.push(with_level(
                rec(at(2, 9) + Duration::days(LONG + 40), "n", kind, None),
                4,
            ));
            records.push(on_day(LONG + 41, Kind::Review, Grade::Good));
            records.push(on_day(LONG + 42, Kind::Teach, Grade::Good));
            assert_eq!(
                replay(&records).level(),
                4,
                "{kind:?} then a review a day later"
            );
            records.push(on_day(LONG + 42 + LONG, Kind::Review, Grade::Good));
            assert_eq!(
                replay(&records).level(),
                5,
                "{kind:?} then a review 30 days later"
            );
        }
    }

    #[test]
    fn an_override_to_5_still_holds_level_5() {
        let mut records = at_5();
        records.push(with_level(
            rec(
                at(2, 9) + Duration::days(LONG + 40),
                "n",
                Kind::Override,
                None,
            ),
            5,
        ));
        records.push(on_day(LONG + 41, Kind::Review, Grade::Good));
        assert_eq!(replay(&records).level(), 5);
    }

    #[test]
    fn a_failed_exam_keeps_a_lesson_overridden_to_5() {
        let mut records = vec![with_level(rec(at(1, 9), "n", Kind::Override, None), 5)];
        assert_eq!(replay(&records).level(), 5);
        records.push(rec(at(2, 9), "n", Kind::Gate, Some(Grade::Again)));
        assert_eq!(replay(&records).level(), 5);
        records.push(rec(at(3, 9), "n", Kind::Review, Some(Grade::Again)));
        assert_eq!(replay(&records).level(), 5);
    }

    #[test]
    fn an_override_below_3_leaves_no_review_card() {
        let config = Config::default();
        for kind in [Kind::Override, Kind::Diagnostic] {
            let mut records = three_passes("a", 1);
            records.push(with_level(rec(at(2, 9), "a", kind, None), 2));
            let state = derive(&[topic(GRAPH, records.clone())], &config, at(20, 9));
            let a = state.node("t/a").unwrap();
            assert_eq!(a.level, 2);
            assert!(a.card.is_none(), "{kind:?}");
            assert!(!a.due);

            records.push(with_level(rec(at(3, 9), "a", kind, None), 3));
            let state = derive(&[topic(GRAPH, records)], &config, at(3, 10));
            let card = state.node("t/a").unwrap().card.clone().unwrap();
            let fresh = Scheduler::new(config.retention).start(at(3, 9));
            assert_eq!(card.due(), fresh.due(), "a new card starts at 3 again");
        }
    }

    #[test]
    fn a_result_knows_the_level_before_and_after_it_as_it_counts_now() {
        let mut records = vec![with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 3)];
        records.push(rec(at(1, 12), "b", Kind::Lesson, None));
        let parsed: Graph = toml::from_str(GRAPH).unwrap();
        let failed = rec(at(4, 9), "a", Kind::Gate, Some(Grade::Again));
        records.push(failed.clone());
        assert_eq!(levels_around(&records, &failed, "t", &parsed), (3, 2));

        let mut appeal = rec(at(4, 10), "a", Kind::Appeal, None);
        appeal.of = Some(failed.ts);
        let mut ruling = rec(at(5, 9), "a", Kind::Ruling, None);
        ruling.of = Some(failed.ts);
        ruling.ruling = Some(crate::evidence::Ruling::Regraded);
        records.extend([appeal, ruling.clone()]);
        assert_eq!(
            levels_around(&records, &failed, "t", &parsed),
            (3, 4),
            "regraded"
        );

        ruling.ruling = Some(crate::evidence::Ruling::SetAside);
        let last = records.len() - 1;
        records[last] = ruling;
        assert_eq!(
            levels_around(&records, &failed, "t", &parsed),
            (3, 3),
            "set aside"
        );
    }

    #[test]
    fn a_node_below_level_3_is_not_due_for_review() {
        let config = Config::default();
        for kind in [Kind::Gate, Kind::Review] {
            let mut records = vec![with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 3)];
            records.push(rec(at(5, 9), "a", kind, Some(Grade::Again)));
            let state = derive(&[topic(GRAPH, records)], &config, at(10, 9));
            let a = state.node("t/a").unwrap();
            assert_eq!(a.level, 2, "{kind:?}");
            assert!(a.card.is_some(), "{kind:?}");
            assert!(a.due, "{kind:?}");
            assert!(!a.review_due(), "{kind:?}");
        }
    }

    #[test]
    fn a_lesson_at_level_3_or_above_does_not_set_first_lesson() {
        let config = Config::default();
        for level in [3, 4] {
            for kind in [Kind::Diagnostic, Kind::Override] {
                let records = vec![
                    with_level(rec(at(1, 9), "a", kind, None), level),
                    rec(at(5, 9), "a", Kind::Lesson, None),
                ];
                let state = derive(&[topic(GRAPH, records)], &config, at(5, 10));
                let a = state.node("t/a").unwrap();
                assert_eq!(a.first_lesson, None, "{kind:?} at level {level}");
            }
        }

        let records = vec![
            with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 2),
            rec(at(5, 9), "a", Kind::Lesson, None),
        ];
        let state = derive(&[topic(GRAPH, records)], &config, at(5, 10));
        assert_eq!(state.node("t/a").unwrap().first_lesson, Some(at(5, 9)));
    }

    #[test]
    fn a_failed_review_or_gate_keeps_demonstrated_level_and_marks_faded() {
        let config = Config::default();

        // Earned level 3 fails a gate: stays at 3, waits gate_min_gap_hours again, faded,
        // dependent node stays unlocked.
        let mut records = three_passes("a", 1);
        records.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Again)));
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(2, 12));
        let a = state.node("t/a").unwrap();
        assert_eq!(a.level, 3);
        assert_eq!(a.progress.reached_3_at, Some(at(2, 9)));
        assert!(!a.gate_ready);
        assert_eq!(a.freshness, Some(Freshness::Faded));
        assert!(a.stale);
        assert!(state.node("t/b").unwrap().unlocked);
        let state_after_wait = derive(&[topic(GRAPH, records)], &config, at(3, 5));
        assert!(state_after_wait.node("t/a").unwrap().gate_ready);

        // Earned level 4 fails a review: stays at 4, faded; later pass clears faded.
        let mut records = three_passes("a", 1);
        records.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(10, 9), "a", Kind::Review, Some(Grade::Again)));
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(10, 12));
        let a = state.node("t/a").unwrap();
        assert_eq!(a.level, 4);
        assert_eq!(a.freshness, Some(Freshness::Faded));
        assert!(a.stale);

        // Solo unassisted lab does not clear faded; tutor sitting does.
        let mut with_solo_lab = records.clone();
        with_solo_lab.push(rec(at(10, 13), "a", Kind::Lab, Some(Grade::Good)));
        let state = derive(&[topic(GRAPH, with_solo_lab)], &config, at(10, 14));
        assert_eq!(state.node("t/a").unwrap().freshness, Some(Freshness::Faded));

        let mut with_tutor = records.clone();
        let mut lesson = rec(at(10, 13), "a", Kind::Lesson, None);
        lesson.role = Some("tutor".to_string());
        with_tutor.push(lesson);
        let state = derive(&[topic(GRAPH, with_tutor)], &config, at(10, 14));
        assert_eq!(state.node("t/a").unwrap().freshness, None);

        records.push(rec(at(12, 9), "a", Kind::Review, Some(Grade::Good)));
        let state = derive(&[topic(GRAPH, records)], &config, at(12, 12));
        assert_eq!(state.node("t/a").unwrap().freshness, None);

        // Earned level 5 stays 5 on failed review or gate.
        let mut records = three_passes("a", 1);
        records.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(3, 9), "a", Kind::Teach, Some(Grade::Good)));
        records.push(rec(
            at(3, 9) + Duration::days(LONG_HOLD_DAYS),
            "a",
            Kind::Review,
            Some(Grade::Good),
        ));
        records.push(rec(
            at(3, 9) + Duration::days(LONG_HOLD_DAYS + 10),
            "a",
            Kind::Review,
            Some(Grade::Again),
        ));
        let state = derive(
            &[topic(GRAPH, records.clone())],
            &config,
            at(3, 9) + Duration::days(LONG_HOLD_DAYS + 11),
        );
        assert_eq!(state.node("t/a").unwrap().level, 5);
        assert_eq!(state.node("t/a").unwrap().freshness, Some(Freshness::Faded));

        // Provisional diagnostic placement still drops on its first failed review or gate.
        let records = vec![
            with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 4),
            rec(at(10, 9), "a", Kind::Review, Some(Grade::Again)),
        ];
        let state = derive(&[topic(GRAPH, records)], &config, at(10, 12));
        let a = state.node("t/a").unwrap();
        assert_eq!(a.level, 3);
        assert!(!a.progress.provisional);
        assert_eq!(a.freshness, Some(Freshness::Faded));

        // Freshness thresholds from recall alone: fresh >= 0.6, fading [0.4, 0.6), faded < 0.4.
        let records = three_passes("a", 1);
        let fresh = derive(&[topic(GRAPH, records.clone())], &config, at(10, 12));
        assert_eq!(fresh.node("t/a").unwrap().freshness, None);
        let fading = derive(
            &[topic(GRAPH, records.clone())],
            &config,
            at(1, 12) + Duration::days(30),
        );
        assert_eq!(
            fading.node("t/a").unwrap().freshness,
            Some(Freshness::Fading)
        );
        let faded = derive(
            &[topic(GRAPH, records)],
            &config,
            at(1, 12) + Duration::days(80),
        );
        assert_eq!(faded.node("t/a").unwrap().freshness, Some(Freshness::Faded));
    }

    #[test]
    fn tutor_teaching_a_card_node_resets_card_holds_exams_and_clears_long_hold_clock() {
        let config = Config::default();
        let mut records = three_passes("a", 1);
        records.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(3, 9), "a", Kind::Teach, Some(Grade::Good)));
        records.push(rec(at(15, 9), "a", Kind::Review, Some(Grade::Good)));
        let before = derive(&[topic(GRAPH, records.clone())], &config, at(20, 9));
        let grown = before
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        let s0 = Scheduler::new(config.retention).start(at(1, 9)).stability();
        assert!(grown > s0);

        // A solo unassisted lab leaves the card, hold, and long-hold clock untouched.
        let mut with_solo = records.clone();
        let mut lab = rec(at(20, 9), "a", Kind::Lab, Some(Grade::Good));
        lab.grader = Grader::Machine;
        with_solo.push(lab);
        let state = derive(&[topic(GRAPH, with_solo.clone())], &config, at(20, 10));
        let a = state.node("t/a").unwrap();
        assert!((a.card.as_ref().unwrap().stability() - grown).abs() < 1e-9);
        assert_eq!(a.last_tutored_at, None);
        assert_eq!(a.tutor_hold, None);

        // A tutor sitting resets stability to S0, holds exams for 20h, and clears last_exam_pass.
        let mut recap = rec(at(20, 9), "a", Kind::Lesson, None);
        recap.role = Some("tutor".to_string());
        records.push(recap);
        let held = derive(&[topic(GRAPH, records.clone())], &config, at(21, 4));
        let a = held.node("t/a").unwrap();
        assert!((a.card.as_ref().unwrap().stability() - s0).abs() < 1e-9);
        assert_eq!(a.last_tutored_at, Some(at(20, 9)));
        assert_eq!(a.tutor_hold, Some(at(21, 5)));
        assert!(a.tutor_held);
        assert!(!a.review_due());

        // A review 30 days after the earlier day-15 review does not earn level 5 because the
        // tutor sitting cleared the long-hold clock.
        let mut after_30 = records.clone();
        after_30.push(rec(
            at(15, 9) + Duration::days(LONG_HOLD_DAYS),
            "a",
            Kind::Review,
            Some(Grade::Good),
        ));
        let state = derive(
            &[topic(GRAPH, after_30)],
            &config,
            at(15, 9) + Duration::days(LONG_HOLD_DAYS + 1),
        );
        assert_eq!(state.node("t/a").unwrap().level, 4);

        // On an open level 3 gate, a tutor sitting pushes gate_opens out by 20h.
        let mut lvl3 = three_passes("a", 1);
        let mut recap3 = rec(at(5, 9), "a", Kind::Lesson, None);
        recap3.role = Some("tutor".to_string());
        lvl3.push(recap3);
        let held = derive(&[topic(GRAPH, lvl3.clone())], &config, at(6, 4));
        let a = held.node("t/a").unwrap();
        assert_eq!(a.gate_opens, Some(at(6, 5)));
        assert!(!a.gate_ready);
        let ready = derive(&[topic(GRAPH, lvl3)], &config, at(6, 5));
        assert!(ready.node("t/a").unwrap().gate_ready);
    }

    #[test]
    fn needs_recap_follows_unanswered_review_or_gate_misses_at_level_3_or_above() {
        let config = Config::default();

        // Failed review at level 4 needs a recap.
        let mut records = three_passes("a", 1);
        records.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(10, 9), "a", Kind::Review, Some(Grade::Again)));
        let state = derive(&[topic(GRAPH, records.clone())], &config, at(10, 12));
        assert!(state.node("t/a").unwrap().needs_recap());

        // Failed teach-back does not emit an automatic recap.
        let mut teach_fail = three_passes("a", 1);
        teach_fail.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)));
        teach_fail.push(rec(at(3, 9), "a", Kind::Teach, Some(Grade::Again)));
        let state = derive(&[topic(GRAPH, teach_fail)], &config, at(3, 12));
        assert!(!state.node("t/a").unwrap().needs_recap());

        // Provisional level 3 failing gate drops to 2 (normal focus, no recap).
        let prov = vec![
            with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 3),
            rec(at(2, 9), "a", Kind::Gate, Some(Grade::Again)),
        ];
        let state = derive(&[topic(GRAPH, prov)], &config, at(2, 12));
        assert_eq!(state.node("t/a").unwrap().level, 2);
        assert!(!state.node("t/a").unwrap().needs_recap());

        // Open appeal suppresses recap; set-aside/regraded clear it; upheld restores it.
        let mut appealed = records.clone();
        let mut appeal = rec(at(10, 10), "a", Kind::Appeal, None);
        appeal.of = Some(at(10, 9));
        appealed.push(appeal);
        let state = derive(&[topic(GRAPH, appealed.clone())], &config, at(10, 12));
        assert!(!state.node("t/a").unwrap().needs_recap());

        for (ruling_kind, expect) in [
            (crate::evidence::Ruling::SetAside, false),
            (crate::evidence::Ruling::Regraded, false),
            (crate::evidence::Ruling::Upheld, true),
        ] {
            let mut ruled = appealed.clone();
            let mut ruling = rec(at(11, 9), "a", Kind::Ruling, None);
            ruling.of = Some(at(10, 9));
            ruling.ruling = Some(ruling_kind);
            ruled.push(ruling);
            let state = derive(&[topic(GRAPH, ruled)], &config, at(11, 12));
            assert_eq!(
                state.node("t/a").unwrap().needs_recap(),
                expect,
                "{ruling_kind:?}"
            );
        }

        // Tutor sitting or later pass clears it; solo unassisted lab does not.
        let mut solo = records.clone();
        let mut lab = rec(at(10, 11), "a", Kind::Lab, Some(Grade::Good));
        lab.grader = Grader::Machine;
        solo.push(lab);
        assert!(
            derive(&[topic(GRAPH, solo)], &config, at(10, 12))
                .node("t/a")
                .unwrap()
                .needs_recap()
        );

        let mut with_tutor = records.clone();
        let mut lesson = rec(at(10, 11), "a", Kind::Lesson, None);
        lesson.role = Some("tutor".to_string());
        with_tutor.push(lesson);
        assert!(
            !derive(&[topic(GRAPH, with_tutor)], &config, at(10, 12))
                .node("t/a")
                .unwrap()
                .needs_recap()
        );

        records.push(rec(at(12, 9), "a", Kind::Review, Some(Grade::Good)));
        assert!(
            !derive(&[topic(GRAPH, records)], &config, at(12, 12))
                .node("t/a")
                .unwrap()
                .needs_recap()
        );
    }

    #[test]
    fn two_hop_covers_level_3_trigger_and_level_invariants() {
        let chain = r#"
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
covers = { "a" = 0.5 }
[[node]]
id = "c"
title = "C"
module = "m"
covers = { "b" = 0.5 }
[[node]]
id = "d"
title = "D"
module = "m"
covers = { "a" = 0.3 }
[[node]]
id = "e"
title = "E"
module = "m"
covers = { "d" = 0.3 }
"#;
        let config = Config::default();

        // 2-hop c -> b -> a has 0.5 * 0.5 = 0.25 >= 0.2 (fires);
        // 2-hop e -> d -> a has 0.3 * 0.3 = 0.09 < 0.2 (drops).
        let mut base_records = three_passes("a", 1);
        base_records.push(with_level(rec(at(1, 9), "c", Kind::Diagnostic, None), 4));
        base_records.push(with_level(rec(at(1, 9), "e", Kind::Diagnostic, None), 4));
        let base_s = derive(&[topic(chain, base_records.clone())], &config, at(10, 12))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();

        let mut via_e = base_records.clone();
        via_e.push(rec(at(10, 9), "e", Kind::Review, Some(Grade::Good)));
        let s_e = derive(&[topic(chain, via_e)], &config, at(10, 12))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        assert!((s_e - base_s).abs() < 1e-9, "0.3 * 0.3 = 0.09 must drop");

        let mut via_c = base_records;
        via_c.push(rec(at(10, 9), "c", Kind::Review, Some(Grade::Good)));
        let s_c = derive(&[topic(chain, via_c)], &config, at(10, 12))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        assert!(s_c > base_s, "0.5 * 0.5 = 0.25 must refresh a");

        // Single practice pass below level 3 gives no credit; reaching level 3 fires once.
        let mut prac = three_passes("a", 1);
        prac.push(rec(at(6, 9), "b", Kind::Practice, Some(Grade::Good)));
        let after_one = derive(&[topic(chain, prac.clone())], &config, at(6, 12))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        assert!((after_one - base_s).abs() < 1e-9);
        prac.push(rec(at(6, 10), "b", Kind::Practice, Some(Grade::Good)));
        prac.push(rec(at(6, 11), "b", Kind::Practice, Some(Grade::Good)));
        let after_three = derive(&[topic(chain, prac)], &config, at(6, 12))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        assert!(after_three > base_s);

        // Credit never raises a level, sets long_hold, or clears provisional.
        let mut inv = vec![
            with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 4),
            with_level(rec(at(1, 9), "b", Kind::Diagnostic, None), 4),
        ];
        inv.push(rec(at(2, 9), "a", Kind::Teach, Some(Grade::Good)));
        inv.push(rec(
            at(2, 9) + Duration::days(LONG_HOLD_DAYS + 5),
            "b",
            Kind::Review,
            Some(Grade::Good),
        ));
        let state = derive(
            &[topic(chain, inv)],
            &config,
            at(2, 9) + Duration::days(LONG_HOLD_DAYS + 6),
        );
        let a = state.node("t/a").unwrap();
        assert_eq!(a.level, 4, "credit never earns level 5");
        assert!(!a.progress.long_hold, "credit never sets long_hold");
        assert!(a.progress.provisional, "credit never clears provisional");
    }

    #[test]
    fn tutor_cold_review_good_credits_075_without_reset_hold_long_hold_or_confirming_placement() {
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
covers = { a = 0.5 }
"#;
        let config = Config::default();

        // Compare a tutor cold `review good` (0.75 credit) against an examiner direct `good`
        // and verify same-day union with later `covers` credit stays strictly below direct.
        let mut base = vec![
            rec(at(1, 9), "a", Kind::Lesson, None),
            rec(at(1, 9), "a", Kind::Practice, Some(Grade::Good)),
            rec(at(1, 9), "a", Kind::Practice, Some(Grade::Good)),
            rec(at(1, 9), "a", Kind::Practice, Some(Grade::Good)),
            rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)),
        ];
        base.push(rec(at(10, 9), "a", Kind::Review, Some(Grade::Good)));
        let s_before = derive(&[topic(graph, base.clone())], &config, at(20, 9))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        let d_before = derive(&[topic(graph, base.clone())], &config, at(20, 9))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .difficulty();

        let mut direct = base.clone();
        direct.push(rec(at(20, 9), "a", Kind::Review, Some(Grade::Good)));
        let s_direct = derive(&[topic(graph, direct)], &config, at(20, 10))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();

        let mut tutor_only = base.clone();
        let mut tr = rec(at(20, 9), "a", Kind::Review, Some(Grade::Good));
        tr.role = Some("tutor".to_string());
        tr.grader = Grader::Tutor;
        tutor_only.push(tr.clone());
        let state_tutor = derive(&[topic(graph, tutor_only.clone())], &config, at(20, 10));
        let a = state_tutor.node("t/a").unwrap();
        let s_tutor = a.card.as_ref().unwrap().stability();
        let d_tutor = a.card.as_ref().unwrap().difficulty();
        assert!(
            s_tutor > s_before && s_tutor < s_direct,
            "{s_before} < {s_tutor} < {s_direct}"
        );
        assert!(
            (d_tutor - d_before).abs() < 1e-9,
            "difficulty stays untouched"
        );
        assert!(a.tutor_hold.is_none(), "cold good starts no tutor hold");
        assert!(!a.tutor_held);

        // Same-day union with b reaching level 3 (covers a at 0.5) gives w_eff = 0.875 < 1.0.
        let mut union = tutor_only;
        for min in [1, 2, 3] {
            let mut p = rec(
                at(20, 9) + Duration::minutes(min),
                "b",
                Kind::Practice,
                Some(Grade::Good),
            );
            p.question = Some(format!("q{min}"));
            union.push(p);
        }
        let s_union = derive(&[topic(graph, union)], &config, at(20, 10))
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        assert!(
            s_union > s_tutor && s_union < s_direct,
            "{s_tutor} < {s_union} < {s_direct}"
        );

        // Never sets long_hold or confirms provisional placement, and clears unanswered_miss.
        let mut prov = vec![
            with_level(rec(at(1, 9), "a", Kind::Diagnostic, None), 4),
            rec(at(2, 9), "a", Kind::Teach, Some(Grade::Good)),
        ];
        let mut late_tr = rec(
            at(2, 9) + Duration::days(LONG_HOLD_DAYS + 5),
            "a",
            Kind::Review,
            Some(Grade::Good),
        );
        late_tr.role = Some("tutor".to_string());
        late_tr.grader = Grader::Tutor;
        prov.push(late_tr);
        let st = derive(
            &[topic(graph, prov)],
            &config,
            at(2, 9) + Duration::days(LONG_HOLD_DAYS + 6),
        );
        let a = st.node("t/a").unwrap();
        assert!(
            a.progress.provisional,
            "tutor review good never confirms provisional"
        );
        assert!(
            !a.progress.long_hold,
            "tutor review good never earns long_hold"
        );
        assert_eq!(a.level, 4);

        // Clears an unanswered miss (and its recap) when the learner answers cold.
        let mut missed = base;
        missed.push(rec(at(18, 9), "a", Kind::Review, Some(Grade::Again)));
        let before_tr = derive(&[topic(graph, missed.clone())], &config, at(19, 9));
        assert!(before_tr.node("t/a").unwrap().needs_recap());
        missed.push(tr);
        let after_tr = derive(&[topic(graph, missed)], &config, at(20, 10));
        let a = after_tr.node("t/a").unwrap();
        assert!(
            !a.needs_recap(),
            "tutor cold review good clears unanswered_miss"
        );
        assert!(a.tutor_hold.is_none());
    }

    #[test]
    fn tutor_cold_review_again_rates_card_starts_hold_and_clears_recap() {
        let graph = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
"#;
        let config = Config::default();
        let mut records = vec![
            rec(at(1, 9), "a", Kind::Lesson, None),
            rec(at(1, 9), "a", Kind::Practice, Some(Grade::Good)),
            rec(at(1, 9), "a", Kind::Practice, Some(Grade::Good)),
            rec(at(1, 9), "a", Kind::Practice, Some(Grade::Good)),
            rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)),
            // Earlier examiner miss asks for a recap.
            rec(at(10, 9), "a", Kind::Review, Some(Grade::Again)),
        ];
        let before = derive(&[topic(graph, records.clone())], &config, at(11, 9));
        assert!(before.node("t/a").unwrap().needs_recap());
        let s_before = before
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();

        // Tutor cold review `again` rates card, starts 20h hold, asks for no recap and clears
        // the existing recap.
        let mut tr = rec(at(12, 9), "a", Kind::Review, Some(Grade::Again));
        tr.role = Some("tutor".to_string());
        tr.grader = Grader::Tutor;
        records.push(tr);

        let after = derive(&[topic(graph, records)], &config, at(12, 10));
        let a = after.node("t/a").unwrap();
        assert_eq!(a.level, 4, "level is kept");
        assert!(
            !a.needs_recap(),
            "tutor review again asks for no recap and clears prior recap"
        );
        assert!(a.tutor_held, "starts the day's tutor hold");
        assert_eq!(a.tutor_hold, Some(at(13, 5)));
        let s_after = a.card.as_ref().unwrap().stability();
        assert!(
            s_after <= s_before,
            "card was rated Again: {s_after} <= {s_before}"
        );
    }

    #[test]
    fn capstone_module_suppresses_per_lesson_gates_and_confirms_covered_lessons() {
        let graph = r#"
[[module]]
id = "m1"
title = "With capstone"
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
requires = ["b"]
[[node]]
id = "d"
title = "D"
module = "m1"
requires = ["a"]
[[node]]
id = "cap"
title = "Capstone"
module = "m1"
capstone = true
requires = ["a", "b", "c", "d"]
covers = { a = 0.6, b = 0.5, c = 0.3, d = 0.6 }

[[module]]
id = "m2"
title = "Without capstone"
[[node]]
id = "x"
title = "X"
module = "m2"
"#;
        let config = Config::default();
        let mut records = Vec::new();
        let mut ov = rec(at(1, 9), "d", Kind::Override, None);
        ov.level = Some(4);
        ov.note = Some("already confirmed".to_string());
        records.push(ov);
        for (day, id) in [(1, "a"), (2, "b"), (3, "c"), (1, "x")] {
            for i in 1..=3 {
                let mut p = rec(
                    at(day, 9) + Duration::minutes(i),
                    id,
                    Kind::Practice,
                    Some(Grade::Good),
                );
                p.question = Some(format!("q{i}"));
                records.push(p);
            }
        }
        let mut cap_build = rec(at(3, 10), "cap", Kind::Practice, Some(Grade::Good));
        cap_build.question = Some("work stands".to_string());
        records.push(cap_build);
        let held = derive(&[topic(graph, records.clone())], &config, at(3, 19));
        for id in ["t/a", "t/b", "t/c"] {
            let n = held.node(id).unwrap();
            assert!(
                !n.gate_ready,
                "{id} must not be gate_ready in a capstone module"
            );
            assert!(n.gate_opens.is_none(), "{id} has no per-lesson gate_opens");
        }
        assert!(!held.node("t/cap").unwrap().gate_ready);
        assert!(held.node("t/cap").unwrap().gate_opens.is_some());
        assert!(held.node("t/x").unwrap().gate_ready);

        let ready = derive(&[topic(graph, records.clone())], &config, at(4, 9));
        assert!(ready.node("t/cap").unwrap().gate_ready);
        let a_s_before = ready
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();

        let mut with_fail = records.clone();
        with_fail.push(rec(at(4, 9), "cap", Kind::Gate, Some(Grade::Again)));
        let after_fail = derive(&[topic(graph, with_fail.clone())], &config, at(4, 15));
        assert!(!after_fail.node("t/cap").unwrap().gate_ready);
        let after_wait = derive(&[topic(graph, with_fail)], &config, at(5, 6));
        assert!(after_wait.node("t/cap").unwrap().gate_ready);

        records.push(rec(at(5, 9), "cap", Kind::Gate, Some(Grade::Good)));
        let parsed: Graph = toml::from_str(graph).unwrap();
        let counted = counting(&records, "t", &parsed);
        assert!(
            counted
                .iter()
                .any(|r| r.node == "cap" && r.kind == Kind::Gate),
            "capstone gate counts once cap and its module lessons are at level 3"
        );
        let after = derive(&[topic(graph, counted)], &config, at(5, 10));
        assert_eq!(after.level("t/cap"), 4);
        assert_eq!(after.level("t/a"), 4);
        assert_eq!(after.level("t/b"), 4);
        assert_eq!(after.level("t/c"), 3, "covers < 0.5 is not confirmed");
        assert_eq!(after.level("t/d"), 4, "already at 4 stays 4");
        assert!(!after.node("t/cap").unwrap().gate_ready);
        let a_s_after = after
            .node("t/a")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();
        assert!(
            a_s_after > a_s_before,
            "capstone pass credits covered cards"
        );
    }

    #[test]
    fn level_words_use_the_learners_plain_states() {
        assert_eq!(level_words(0), "not started");
        assert_eq!(level_words(1), "in progress");
        assert_eq!(level_words(2), "in progress");
        assert_eq!(level_words(3), "worked through");
        assert_eq!(level_words(4), "confirmed");
        assert_eq!(level_words(5), "can teach it");
    }

    #[test]
    fn capstone_requires_build_to_level_3_and_respects_pre_card_tutor_hold() {
        let graph_with_cmd = r#"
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
        let mut ov = rec(at(1, 9), "a", Kind::Override, None);
        ov.level = Some(3);
        ov.note = Some("done".to_string());
        records.push(ov);

        // Before cap is built, walkthrough does not open even after 20h from a reaching 3.
        let before_build = derive(&[topic(graph_with_cmd, records.clone())], &config, at(3, 9));
        let cap = before_build.node("t/cap").unwrap();
        assert_eq!(cap.level, 0);
        assert!(!cap.gate_ready);
        assert!(cap.gate_opens.is_none());

        // Tutor sitting before cap has a card records last_tutored_at; unassisted practice
        // and assisted lab do not earn level 3 when check_cmd is set.
        let mut lesson = rec(at(3, 10), "cap", Kind::Lesson, None);
        lesson.role = Some("tutor".to_string());
        records.push(lesson);
        let mut prac = rec(at(3, 11), "cap", Kind::Practice, Some(Grade::Good));
        prac.role = Some("tutor".to_string());
        prac.question = Some("q".to_string());
        records.push(prac);
        let mut assisted_lab = rec(at(3, 12), "cap", Kind::Lab, Some(Grade::Good));
        assisted_lab.assisted = true;
        assisted_lab.role = Some("tutor".to_string());
        records.push(assisted_lab);
        let mid = derive(
            &[topic(graph_with_cmd, records.clone())],
            &config,
            at(3, 13),
        );
        let cap = mid.node("t/cap").unwrap();
        assert_eq!(cap.level, 2);
        assert_eq!(cap.last_tutored_at, Some(at(3, 12)));
        assert!(!cap.gate_ready);
        assert!(cap.gate_opens.is_none());

        // One unassisted Lab pass earns level 3, and walkthrough opens 20h later.
        let mut lab = rec(at(3, 14), "cap", Kind::Lab, Some(Grade::Good));
        lab.grader = Grader::Machine;
        records.push(lab);
        let just_built = derive(
            &[topic(graph_with_cmd, records.clone())],
            &config,
            at(3, 15),
        );
        let cap = just_built.node("t/cap").unwrap();
        assert_eq!(cap.level, 3);
        assert!(!cap.gate_ready);
        assert_eq!(cap.gate_opens, Some(at(4, 10)));

        let ready = derive(&[topic(graph_with_cmd, records)], &config, at(4, 10));
        assert!(ready.node("t/cap").unwrap().gate_ready);

        // Without check_cmd, one unassisted Practice pass earns level 3.
        let graph_no_cmd = r#"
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
requires = ["a"]
covers = { a = 0.6 }
"#;
        let mut no_cmd_records = Vec::new();
        let mut ov = rec(at(1, 9), "a", Kind::Override, None);
        ov.level = Some(3);
        ov.note = Some("done".to_string());
        no_cmd_records.push(ov);
        let mut p = rec(at(2, 10), "cap", Kind::Practice, Some(Grade::Good));
        p.role = Some("tutor".to_string());
        p.question = Some("walk through work".to_string());
        no_cmd_records.push(p);
        let after_prac = derive(&[topic(graph_no_cmd, no_cmd_records)], &config, at(3, 6));
        let cap = after_prac.node("t/cap").unwrap();
        assert_eq!(cap.level, 3);
        assert!(cap.gate_ready);
    }

    #[test]
    fn capstone_pass_leaves_unanswered_miss_unconfirmed_until_examiner_review() {
        let graph = r#"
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
id = "cap"
title = "Capstone"
module = "m1"
capstone = true
requires = ["a", "b"]
covers = { a = 0.6, b = 0.7 }
"#;
        let config = Config::default();
        let mut records = Vec::new();
        for id in ["a", "b"] {
            let mut ov = rec(at(1, 9), id, Kind::Override, None);
            ov.level = Some(3);
            ov.note = Some("worked through".to_string());
            records.push(ov);
        }
        let mut cap_prac = rec(at(2, 9), "cap", Kind::Practice, Some(Grade::Good));
        cap_prac.question = Some("part project stands".to_string());
        records.push(cap_prac);

        // During walkthrough: miss on b first, then gate pass on cap.
        records.push(rec(at(5, 10), "b", Kind::Review, Some(Grade::Again)));
        let before_pass = derive(&[topic(graph, records.clone())], &config, at(5, 10));
        let b_s_after_miss = before_pass
            .node("t/b")
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .stability();

        records.push(rec(at(5, 11), "cap", Kind::Gate, Some(Grade::Good)));
        let after_pass = derive(&[topic(graph, records.clone())], &config, at(5, 12));
        assert_eq!(after_pass.level("t/cap"), 4);
        assert_eq!(after_pass.level("t/a"), 4);
        let b = after_pass.node("t/b").unwrap();
        assert_eq!(b.level, 3, "missed lesson stays worked through");
        assert_eq!(b.freshness, Some(Freshness::Faded));
        assert!(b.needs_recap(), "missed lesson keeps its recap");
        assert!(
            (b.card.as_ref().unwrap().stability() - b_s_after_miss).abs() < 1e-9,
            "capstone pass must not credit a lesson with an unanswered miss"
        );

        // A tutor's cold review pass does not confirm b.
        let mut tutor_rev = rec(at(7, 9), "b", Kind::Review, Some(Grade::Good));
        tutor_rev.role = Some("tutor".to_string());
        tutor_rev.grader = Grader::Tutor;
        let mut with_tutor = records.clone();
        with_tutor.push(tutor_rev);
        let after_tutor = derive(&[topic(graph, with_tutor)], &config, at(7, 10));
        assert_eq!(after_tutor.level("t/b"), 3);

        // An examiner's passing review confirms b from 3 to 4.
        let exam_rev = rec(at(8, 9), "b", Kind::Review, Some(Grade::Good));
        records.push(exam_rev.clone());
        let parsed: Graph = toml::from_str(graph).unwrap();
        let after_exam = derive(&[topic(graph, records.clone())], &config, at(8, 10));
        assert_eq!(after_exam.level("t/b"), 4);
        assert!(!after_exam.node("t/b").unwrap().needs_recap());
        assert_eq!(levels_around(&records, &exam_rev, "t", &parsed), (3, 4));
    }

    #[test]
    fn levels_around_clears_last_exam_pass_on_tutor_sitting() {
        let graph: Graph = toml::from_str(GRAPH).unwrap();
        let config = Config::default();
        let mut records = Vec::new();
        let mut ov = rec(at(1, 9), "a", Kind::Override, None);
        ov.level = Some(3);
        ov.note = Some("init".to_string());
        records.push(ov);
        records.push(rec(at(2, 9), "a", Kind::Gate, Some(Grade::Good)));
        records.push(rec(at(3, 9), "a", Kind::Teach, Some(Grade::Good)));
        let mut recap = rec(at(10, 9), "a", Kind::Lesson, None);
        recap.role = Some("tutor".to_string());
        records.push(recap);
        let review = rec(
            at(2, 9) + Duration::days(34),
            "a",
            Kind::Review,
            Some(Grade::Good),
        );
        records.push(review.clone());

        let derived = derive(
            &[topic(GRAPH, records.clone())],
            &config,
            at(2, 9) + Duration::days(34),
        );
        assert_eq!(derived.level("t/a"), 4);
        assert_eq!(levels_around(&records, &review, "t", &graph), (4, 4));
    }

    #[test]
    fn manual_lesson_and_tutor_graded_review_obey_role_boundaries() {
        let config = Config::default();
        let s0 = Scheduler::new(config.retention).start(at(1, 9)).stability();
        // Manual `lesson` with no role resets grown stability back to S0 and starts tutor hold.
        let mut grown = Vec::new();
        let mut ov = rec(at(1, 9), "a", Kind::Override, None);
        ov.level = Some(4);
        ov.note = Some("done".to_string());
        grown.push(ov.clone());
        grown.push(rec(at(10, 9), "a", Kind::Review, Some(Grade::Good)));
        grown.push(rec(at(12, 9), "a", Kind::Lesson, None));
        let state = derive(&[topic(GRAPH, grown)], &config, at(12, 10));
        let a = state.node("t/a").unwrap();
        assert!((a.card.as_ref().unwrap().stability() - s0).abs() < 1e-9);
        assert_eq!(a.last_tutored_at, Some(at(12, 9)));
        assert!(a.tutor_held);

        // Manual `lesson` with no role also clears `needs_recap` after a missed review.
        let missed = vec![
            ov,
            rec(at(10, 9), "a", Kind::Review, Some(Grade::Again)),
            rec(at(12, 9), "a", Kind::Lesson, None),
        ];
        let state = derive(&[topic(GRAPH, missed)], &config, at(12, 10));
        let a = state.node("t/a").unwrap();
        assert!(a.card.as_ref().unwrap().stability() <= s0);
        assert!(a.tutor_held);
        assert!(!a.needs_recap());

        // Manual `--grader tutor` review on a provisional diagnostic placement does not confirm.
        let mut diag = rec(at(1, 9), "a", Kind::Diagnostic, None);
        diag.level = Some(4);
        let mut manual_tutor_rev = rec(at(10, 9), "a", Kind::Review, Some(Grade::Good));
        manual_tutor_rev.grader = Grader::Tutor;
        let state = derive(
            &[topic(GRAPH, vec![diag, manual_tutor_rev])],
            &config,
            at(10, 10),
        );
        let a = state.node("t/a").unwrap();
        assert!(
            a.progress.provisional,
            "tutor-graded review must never confirm a provisional placement"
        );
    }
}
