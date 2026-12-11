//! Plain text and JSON output, and the `.opsimath/state.json` snapshot.

use std::collections::BTreeMap;

use anyhow::Result;
use chrono::NaiveDate;
use serde::Serialize;

use crate::appeal;
use crate::clock::Time;
use crate::config::Config;
use crate::evidence::{self, Grade, Grader, Kind, Record, Ruling};
use crate::graph::{Hold, node_key};
use crate::plan::{self, Day, SlotStatus, Step, StepKind, StepStatus, Today, Week};
use crate::state::{Freshness, NodeState, State};
use crate::vault::{self, Topic, Vault};

const RULE_WIDTH: usize = 68;

#[derive(Debug, Serialize)]
pub struct StateFile {
    pub generated: String,
    pub config: ConfigSummary,
    pub topics: Vec<TopicView>,
    pub today: TodaySummary,
}

#[derive(Debug, Serialize)]
pub struct ConfigSummary {
    pub target_level: u8,
}

#[derive(Debug, Serialize)]
pub struct TodaySummary {
    pub reviews: Vec<String>,
    pub gates: Vec<String>,
    pub focus: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TopicView {
    pub name: String,
    pub title: String,
    /// The hold that keeps the topic out of the day now, if any.
    pub hold: Option<Hold>,
    /// Keep offering occasional checks after every lesson is confirmed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_fresh: bool,
    pub percent: u32,
    /// The vault's target level, which every lesson works toward.
    pub target_level: u8,
    pub modules: Vec<ModuleView>,
}

#[derive(Debug, Serialize)]
pub struct ModuleView {
    pub id: String,
    pub title: String,
    pub started: bool,
    pub nodes: Vec<NodeView>,
}

#[derive(Debug, Serialize)]
pub struct NodeView {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capstone: bool,
    pub level: u8,
    pub provisional: bool,
    pub due: Option<String>,
    pub review_due: bool,
    pub retrievability: Option<f64>,
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness: Option<Freshness>,
    /// When the gate opens, for a node at level 3.
    pub gate_opens: Option<Time>,
    pub gate_ready: bool,
    #[serde(skip)]
    pub needs_recap: bool,
    pub unlocked: bool,
    pub focus: bool,
    /// Its latest exam, review or teach-back is under appeal.
    pub appeal_open: bool,
    pub annotation: Option<Annotation>,
    /// The lessons it requires, as `topic/id` keys.
    pub requires: Vec<String>,
    /// Those of them below level 3, which keep it locked until they reach it.
    pub waits_for: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DueItem {
    pub node: String,
    pub title: String,
    pub due: String,
    pub retrievability: Option<f64>,
}

pub fn topic_view(topic: &Topic, state: &State, config: &Config, now: Time) -> TopicView {
    let focus = plan::focus(std::slice::from_ref(topic), state, config);
    let focus_key = focus.as_ref().map(|f| f.node().to_string());
    let mut modules = Vec::new();
    for module in &topic.graph.modules {
        let mut nodes = Vec::new();
        for node in topic.graph.module_nodes(&module.id) {
            let key = node_key(&topic.name, &node.id);
            let node_state = state.node(&key).cloned().unwrap_or_default();
            let requires: Vec<String> = node
                .requires
                .iter()
                .map(|required| node_key(&topic.name, required))
                .collect();
            let waits_for = requires
                .iter()
                .filter(|required| state.level(required) < 3)
                .cloned()
                .collect();
            let due = node_state
                .card
                .as_ref()
                .map(|card| card.opens(*now.offset()).format("%Y-%m-%d").to_string());
            let mut view = NodeView {
                id: node.id.clone(),
                title: node.title.clone(),
                capstone: node.capstone,
                level: node_state.level,
                provisional: node_state.progress.provisional,
                due,
                review_due: node_state.review_due(),
                retrievability: node_state.retrievability.map(round2),
                stale: node_state.stale,
                freshness: node_state.freshness,
                gate_opens: node_state
                    .gate_opens
                    .map(|opens| opens.with_timezone(now.offset())),
                gate_ready: node_state.gate_ready,
                needs_recap: node_state.needs_recap(),
                unlocked: node_state.unlocked,
                focus: focus_key.as_deref() == Some(key.as_str()),
                appeal_open: node_state.appeal_open,
                annotation: None,
                requires,
                waits_for,
            };
            view.annotation = annotation(&view);
            nodes.push(view);
        }
        modules.push(ModuleView {
            id: module.id.clone(),
            title: module.title.clone(),
            started: plan::module_started(topic, &module.id, state),
            nodes,
        });
    }
    TopicView {
        name: topic.name.clone(),
        title: topic.title().to_string(),
        hold: topic.hold(now).cloned(),
        keep_fresh: topic.graph.keep_fresh,
        percent: percent(topic, state),
        target_level: config.target_level,
        modules,
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The sum of levels over the most they could add up to.
fn percent(topic: &Topic, state: &State) -> u32 {
    let count = topic.graph.nodes.len() as u32;
    if count == 0 {
        return 0;
    }
    let mut sum = 0;
    for node in &topic.graph.nodes {
        sum += u32::from(state.level(&node_key(&topic.name, &node.id)));
    }
    sum * 100 / (count * 5)
}

/// The one note `opsi map --json` gives as `annotation`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Annotation {
    UnderAppeal,
    Focus,
    GateReady,
    ReviewDue,
    Stale,
    Provisional,
    Locked,
}

/// The first of the node's flags in the order the map ranks them.
fn annotation(node: &NodeView) -> Option<Annotation> {
    if node.appeal_open {
        Some(Annotation::UnderAppeal)
    } else if node.focus {
        Some(Annotation::Focus)
    } else if node.gate_ready && !node.needs_recap {
        Some(Annotation::GateReady)
    } else if node.review_due {
        Some(Annotation::ReviewDue)
    } else if node.stale {
        Some(Annotation::Stale)
    } else if node.provisional {
        Some(Annotation::Provisional)
    } else if !node.unlocked {
        Some(Annotation::Locked)
    } else {
        None
    }
}

/// The note `opsi map` prints beside a node's state: freshness (`fading` / `faded`) and
/// action marks only — nothing about reviews being due, and unreached lessons stay unmarked.
fn map_note(node: &NodeView) -> String {
    let mut parts = Vec::new();
    if let Some(freshness) = node.freshness {
        parts.push(freshness.word());
    }
    if node.appeal_open {
        parts.push("under appeal");
    } else if node.focus {
        if node.capstone {
            parts.push("build part project");
        }
        parts.push("<- next");
    } else if node.gate_ready && !node.needs_recap {
        if node.capstone {
            parts.push("talk through part project");
        } else {
            parts.push("exam ready");
        }
    } else if node.provisional {
        parts.push("placed, unconfirmed");
    }
    parts.join(", ")
}

pub fn map_text(view: &TopicView) -> String {
    let mut out = String::new();
    let header = if view.title == view.name {
        format!("Subject: {}", view.name)
    } else {
        format!("Subject: {} ({})", view.title, view.name)
    };
    let total: usize = view.modules.iter().map(|m| m.nodes.len()).sum();
    let worked: usize = view
        .modules
        .iter()
        .flat_map(|m| &m.nodes)
        .filter(|n| n.level >= 3)
        .count();
    let confirmed: usize = view
        .modules
        .iter()
        .flat_map(|m| &m.nodes)
        .filter(|n| n.level >= 4)
        .count();
    if total == 0 {
        out.push_str(&format!("{header}\n"));
    } else {
        let noun = if total == 1 { "lesson" } else { "lessons" };
        out.push_str(&format!(
            "{header}  {worked} of {total} {noun} worked through, {confirmed} confirmed\n"
        ));
    }
    if let Some(hold) = &view.hold {
        out.push_str(&format!("On hold {}\n", hold_text(hold.until)));
    }
    let rule = "-".repeat(RULE_WIDTH);
    out.push_str(&rule);
    out.push('\n');

    let mut label_width = 0;
    for module in &view.modules {
        for node in &module.nodes {
            label_width = label_width.max(node.id.chars().count() + 1 + node.title.chars().count());
        }
    }
    label_width = label_width.max(28) + 2;

    let mut any_nodes = false;
    for module in &view.modules {
        out.push_str(&format!("{} {}\n", module.id, module.title));
        for node in &module.nodes {
            any_nodes = true;
            let label = format!("{} {}", node.id, node.title);
            let words = crate::state::level_words(node.level);
            let note = map_note(node);
            let line = if note.is_empty() {
                format!("  {label:<label_width$}{words}")
            } else {
                format!("  {label:<label_width$}{words:<14}  {note}")
            };
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    if !any_nodes {
        out.push_str("not planned yet\n");
    }
    out.push_str(&rule);
    out.push('\n');
    out
}

pub fn today_text(today: &Today) -> String {
    let mut out = format!("Today: {} minutes", today.budget_minutes);
    if today.minutes_done > 0 {
        out.push_str(&format!(", {} done", today.minutes_done));
    }
    out.push('\n');

    if let Some(resume) = today.resumes.first() {
        out.push_str(&format!(
            "\nNotes from the last session ({})\n",
            resume.title
        ));
        for line in &resume.lines {
            let indented = format!("  {line}");
            out.push_str(indented.trim_end());
            out.push('\n');
        }
    }

    if !today.appeals.is_empty() {
        out.push_str("\nAppeals\n");
        for item in &today.appeals {
            out.push_str(&format!(
                "  {}  {} of {}, graded {}; the dean rules on it\n    \"{}\"\n",
                labelled(today, &item.node),
                item.kind.word(),
                item.graded.format("%a %Y-%m-%d %H:%M"),
                item.grade.map_or("-", Grade::name),
                item.objection
            ));
        }
    }

    // A ruled result is listed only when it was graded or ruled today, and a ruling
    // comes after its grade, so any ruling listed was made today.
    let rulings: Vec<_> = today
        .results
        .iter()
        .filter(|result| result.ruled.is_some())
        .collect();
    if !rulings.is_empty() {
        out.push_str("\nRulings today\n");
        for result in rulings {
            let ruling = result.appeal.and_then(|name| Ruling::parse(name).ok());
            let effect = match ruling {
                Some(Ruling::Upheld) => "the grade stands",
                Some(Ruling::Regraded) => "it counts as passed",
                Some(Ruling::SetAside) => "it counts for nothing",
                None => continue,
            };
            out.push_str(&format!(
                "  {}  {} of {}, graded {}: {}, {effect}\n",
                labelled(today, &result.node),
                result.kind.word(),
                result.at.format("%a %Y-%m-%d %H:%M"),
                result.grade.map_or("-", Grade::name),
                ruling.map_or("", Ruling::word)
            ));
            if let Some(reason) = &result.reason {
                out.push_str(&format!("    \"{reason}\"\n"));
            }
        }
    }

    let open = |kind: StepKind| {
        today
            .agenda
            .iter()
            .filter(move |step| step.kind == kind && step.status == StepStatus::Today)
    };

    out.push_str("\nNext\n");
    let next: Vec<&Step> = today
        .agenda
        .iter()
        .filter(|step| {
            step.status == StepStatus::Today
                && (matches!(step.kind, StepKind::Lesson | StepKind::Diagnostic)
                    || (step.capstone && matches!(step.kind, StepKind::Gate | StepKind::Reviews)))
        })
        .collect();
    let has_today_focus = next.iter().any(|step| !step.recap);
    let beyond_next = today.agenda.iter().find(|step| {
        step.status == StepStatus::Beyond
            && ((matches!(step.kind, StepKind::Lesson | StepKind::Diagnostic) && !step.recap)
                || (step.capstone && matches!(step.kind, StepKind::Gate | StepKind::Reviews)))
    });
    if today.focus.is_empty() && next.is_empty() && beyond_next.is_none() {
        out.push_str("  no open lessons\n");
    } else if next.is_empty() {
        out.push_str("  nothing more fits today's time\n");
    }
    for step in &next {
        if step.kind == StepKind::Gate && step.capstone {
            out.push_str(&format!(
                "  {}  talk through part project, {} min\n",
                step_label(today, step),
                step.minutes
            ));
            continue;
        }
        if step.kind == StepKind::Reviews && step.capstone {
            out.push_str(&format!(
                "  {}  confirming the part, {}, {} min\n",
                confirm_subject(today, step),
                count(step.nodes.len(), "item"),
                step.minutes
            ));
            continue;
        }
        match &step.module {
            Some(module) => out.push_str(&format!(
                "  {}  (part {module} starts with a placement check)  {} min\n",
                step_label(today, step),
                step.minutes
            )),
            None if step.recap => out.push_str(&format!(
                "  {}  recap, {} min\n",
                step_label(today, step),
                step.minutes
            )),
            None if step.daily_limit => out.push_str(&format!(
                "  {}  waits for tomorrow\n",
                step_label(today, step)
            )),
            None if step.capstone => out.push_str(&format!(
                "  {}  build part project, {}{}\n",
                step_label(today, step),
                estimate_text(step),
                if step.started { ", started" } else { "" }
            )),
            None => out.push_str(&format!(
                "  {}  {}{}\n",
                step_label(today, step),
                estimate_text(step),
                if step.started { ", started" } else { "" }
            )),
        }
    }
    if !has_today_focus && let Some(beyond_next) = beyond_next {
        if beyond_next.kind == StepKind::Gate && beyond_next.capstone {
            out.push_str(&format!(
                "  {}  talk through part project, {} min, beyond today's time\n",
                step_label(today, beyond_next),
                beyond_next.minutes
            ));
        } else if beyond_next.kind == StepKind::Reviews && beyond_next.capstone {
            out.push_str(&format!(
                "  {}  confirming the part, {}, {} min, beyond today's time\n",
                confirm_subject(today, beyond_next),
                count(beyond_next.nodes.len(), "item"),
                beyond_next.minutes
            ));
        } else {
            match &beyond_next.module {
                Some(module) => out.push_str(&format!(
                    "  {}  (part {module} starts with a placement check, beyond today's time)  {} min\n",
                    step_label(today, beyond_next),
                    beyond_next.minutes
                )),
                None if beyond_next.capstone => out.push_str(&format!(
                    "  {}  build part project, {}, beyond today's time\n",
                    step_label(today, beyond_next),
                    estimate_text(beyond_next),
                )),
                None => out.push_str(&format!(
                    "  {}  {}, beyond today's time\n",
                    step_label(today, beyond_next),
                    estimate_text(beyond_next),
                )),
            }
        }
    }
    if today.new_today >= today.new_per_day {
        out.push_str(&format!(
            "  {} started today, the daily limit. Spend the rest on labs or project work instead of a new lesson.\n",
            count(today.new_today, "new lesson")
        ));
    }

    let gates: Vec<&Step> = open(StepKind::Gate).filter(|step| !step.capstone).collect();
    if !gates.is_empty() {
        out.push_str("\nExams ready\n");
        for step in gates {
            out.push_str(&format!(
                "  {}  {} min\n",
                step_label(today, step),
                step.minutes
            ));
        }
    }

    let teach: Vec<&Step> = open(StepKind::Teach).collect();
    if !teach.is_empty() {
        out.push_str("\nTeach-backs ready\n");
        for step in teach {
            out.push_str(&format!(
                "  {}  {} min\n",
                step_label(today, step),
                step.minutes
            ));
        }
    }

    let reviews_fit = open(StepKind::Reviews).any(|step| step.optional);
    if reviews_fit {
        out.push_str(&format!(
            "\nQuick check (optional): {} ({} minutes)\n",
            count(today.reviews.len(), "item"),
            today.review_minutes
        ));
    }

    let listed = |status: StepStatus, heading: &str, out: &mut String| {
        let steps: Vec<&Step> = today
            .agenda
            .iter()
            .filter(|step| step.status == status)
            .collect();
        if steps.is_empty() {
            return;
        }
        out.push_str(&format!("\n{heading}\n"));
        for step in steps {
            if status == StepStatus::Beyond && step.kind == StepKind::Reviews && step.optional {
                out.push_str(&format!(
                    "  quick check (optional)  {}  {}\n",
                    count(step.nodes.len(), "item"),
                    estimate_text(step),
                ));
                continue;
            }
            if status == StepStatus::Beyond && step.kind == StepKind::Reviews && step.capstone {
                out.push_str(&format!(
                    "  confirming the part  {} ({})  {}\n",
                    confirm_subject(today, step),
                    count(step.nodes.len(), "item"),
                    estimate_text(step),
                ));
                continue;
            }
            let word = if step.recap {
                "recap"
            } else if step.capstone && step.kind == StepKind::Gate {
                "talk through part project"
            } else if step.capstone && step.kind == StepKind::Lesson {
                "build part project"
            } else {
                step_word(step.kind)
            };
            out.push_str(&format!(
                "  {}  {}  {}{}\n",
                word,
                step_label(today, step),
                estimate_text(step),
                appeal_note(today, step)
            ));
        }
    };
    listed(StepStatus::Beyond, "If you have more time", &mut out);
    listed(StepStatus::Done, "Done today", &mut out);

    if !today.reentry.is_empty() {
        out.push_str("\nRe-entry suggested\n");
        for topic in &today.reentry {
            let title = today.topic_titles.get(topic).unwrap_or(topic);
            let name = if title == topic {
                topic.clone()
            } else {
                format!("{title} ({topic})")
            };
            out.push_str(&format!(
                "  {name}  two or more finished parts have faded — a short refresher sitting is available\n"
            ));
        }
    }

    if !today.held.is_empty() {
        out.push_str("\nOn hold\n");
        for held in &today.held {
            let title = today.topic_titles.get(&held.topic).unwrap_or(&held.topic);
            out.push_str(&format!("  {title} {}\n", hold_text(held.until)));
        }
    }

    if !today.warnings.is_empty() {
        out.push_str("\nWarnings\n");
        for warning in &today.warnings {
            out.push_str(&format!("  {warning}\n"));
        }
    }

    if !today.upcoming.is_empty() || !today.coming_next.is_empty() {
        out.push_str("\nComing up\n");
        for item in today.upcoming.iter().take(UPCOMING_LINES) {
            let when = item.opens.format("%a %Y-%m-%d %H:%M").to_string();
            let label = if item.capstone {
                "talk through part project"
            } else {
                item.kind.name()
            };
            out.push_str(&format!(
                "  {when:<20}  {label:<12}  {}\n",
                labelled(today, &item.node)
            ));
        }
        let more = today.upcoming.len().saturating_sub(UPCOMING_LINES);
        if more > 0 {
            out.push_str(&format!(
                "  and {more} more in the next {} days\n",
                plan::UPCOMING_DAYS
            ));
        }
        for item in &today.coming_next {
            let label = if item.capstone {
                "build part project"
            } else {
                "next lesson"
            };
            out.push_str(&format!("  {label:<20}  {}\n", labelled(today, &item.node)));
        }
    }
    out
}

/// The most `opsi today` shows of what is coming up.
const UPCOMING_LINES: usize = 5;

/// "until Wed 2026-12-02", or "until you resume it".
pub fn hold_text(until: Option<NaiveDate>) -> String {
    match until {
        Some(day) => format!("until {}", day.format("%a %Y-%m-%d")),
        None => "until you resume it".to_string(),
    }
}

/// A step as the learner reads it.
fn step_word(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Reviews => "quick check",
        StepKind::Gate => "exam",
        StepKind::Teach => "teach-back",
        StepKind::Lesson => "lesson",
        StepKind::Diagnostic => "placement check",
    }
}

fn confirm_subject<'a>(today: &'a Today, step: &'a Step) -> &'a str {
    step.topic
        .as_deref()
        .and_then(|t| today.topic_titles.get(t))
        .map(String::as_str)
        .or(step.topic.as_deref())
        .unwrap_or("part")
}

/// For a done exam, review or teach-back step, where its grades stand on appeal: a grade
/// that did not pass and can still be appealed says so, so the learner knows it is not
/// final.
fn appeal_note(today: &Today, step: &Step) -> String {
    if step.status != StepStatus::Done || !step.kind.examined() {
        return String::new();
    }
    let mut notes = Vec::new();
    for node in &step.nodes {
        let Some(result) = today
            .results
            .iter()
            .rev()
            .find(|result| &result.node == node && plan::examines(step.kind, result.kind))
        else {
            continue;
        };
        let note = match result.appeal {
            Some("open") => "under appeal".to_string(),
            Some(ruling) => format!(
                "appeal {}",
                Ruling::parse(ruling).map_or(ruling, Ruling::word)
            ),
            None if !result.passed && result.appealable => {
                "not passed, can be appealed".to_string()
            }
            None => continue,
        };
        notes.push((node, note));
    }
    match notes.as_slice() {
        [] => String::new(),
        [(_, note)] if step.nodes.len() == 1 => format!(", {note}"),
        _ => {
            let parts: Vec<String> = notes
                .iter()
                .map(|(node, note)| format!("{node} {note}"))
                .collect();
            format!("; {}", parts.join("; "))
        }
    }
}

/// The minutes the day gives a step and, for a lesson whose time is known, what it has
/// taken: what is left of it when that is what the day gives, else what was planned and
/// what the day keeps for it. Beside a sitting that had no time to measure, what the others
/// took is only what was measured, and what is left is not known.
fn estimate_text(step: &Step) -> String {
    let planned = step.estimate_minutes.unwrap_or(step.minutes);
    let spent = step.spent_minutes.filter(|spent| *spent > 0);
    let taken = |spent: u32| match spent {
        0..60 => format!("{spent} min"),
        _ => format!("{} h {:02}", spent / 60, spent % 60),
    };
    let not_measured = match step.unmeasured_sittings.unwrap_or(0) {
        0 => None,
        1 => Some("1 sitting not measured".to_string()),
        count => Some(format!("{count} sittings not measured")),
    };
    let text = match (spent, not_measured) {
        (None, None) => return format!("{} min", step.minutes),
        (Some(spent), None) if planned > spent && step.minutes == planned - spent => {
            return format!("about {} min left; {} so far", step.minutes, taken(spent));
        }
        (Some(spent), None) => format!("{planned} min planned; {} so far", taken(spent)),
        (Some(spent), Some(not_measured)) => {
            format!(
                "{planned} min planned; {} measured, {not_measured}",
                taken(spent)
            )
        }
        (None, Some(not_measured)) => format!("{planned} min planned; {not_measured}"),
    };
    if step.minutes == planned {
        text
    } else {
        format!("{text}; {} min kept for today", step.minutes)
    }
}

/// The step's nodes, each as `topic/id Title`.
fn step_label(today: &Today, step: &Step) -> String {
    let labels: Vec<String> = step
        .nodes
        .iter()
        .map(|node| labelled(today, node))
        .collect();
    labels.join(", ")
}

/// Recall as the learner reads it, such as `92%`.
fn percent_text(retrievability: f64) -> String {
    format!("{:.0}%", retrievability * 100.0)
}

/// `topic/id Title`, or the bare key if the node is gone from its graph.
fn labelled(today: &Today, key: &str) -> String {
    match today.titles.get(key) {
        Some(title) => format!("{key} {title}"),
        None => key.to_string(),
    }
}

/// `1 review`, `2 reviews`: a count with its noun, plural unless it is one.
pub fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

pub fn week_text(week: &Week) -> String {
    if !week.fixed {
        return "The bursty profile has no slots. Set profile = \"fixed\" and slots = [\"mon 19:00 45m\"] under [schedule] in opsimath.toml.\n".to_string();
    }
    if week.slots.is_empty() {
        return "No slots set. Add slots = [\"mon 19:00 45m\"] under [schedule] in opsimath.toml.\n"
            .to_string();
    }
    let mut out = String::new();
    for slot in &week.slots {
        let status = match slot.status {
            SlotStatus::Done => "done",
            SlotStatus::Missed => "missed",
            SlotStatus::Upcoming => "upcoming",
        };
        out.push_str(&format!(
            "{} {}  {}  {:>4}  {status}\n",
            slot.date.format("%a"),
            slot.date.format("%Y-%m-%d"),
            slot.start.format("%H:%M"),
            format_minutes(slot.minutes)
        ));
    }
    if let Some(streak) = week.streak {
        out.push_str(&format!("Streak: {} in a row\n", count(streak, "slot")));
    }
    out
}

fn format_minutes(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h{m}m"),
    }
}

pub fn due_items(topics: &[Topic], state: &State, now: Time) -> Vec<DueItem> {
    let mut items = Vec::new();
    for topic in topics {
        for node in &topic.graph.nodes {
            let key = node_key(&topic.name, &node.id);
            let Some(node_state) = state.node(&key) else {
                continue;
            };
            if !node_state.review_due() || topic.hold(now).is_some() {
                continue;
            }
            items.push(DueItem {
                node: key,
                title: node.title.clone(),
                due: due_date(node_state, now),
                retrievability: node_state.retrievability.map(round2),
            });
        }
    }
    items
}

fn due_date(node_state: &NodeState, now: Time) -> String {
    match &node_state.card {
        Some(card) => card.opens(*now.offset()).format("%Y-%m-%d").to_string(),
        None => String::new(),
    }
}

pub fn due_text(items: &[DueItem]) -> String {
    if items.is_empty() {
        return "Nothing due.\n".to_string();
    }
    let mut out = String::new();
    for item in items {
        let recall = match item.retrievability {
            Some(r) => percent_text(r),
            None => "-".to_string(),
        };
        out.push_str(&format!(
            "{} {}  due {}  recall {recall}\n",
            item.node, item.title, item.due
        ));
    }
    out
}

#[derive(Debug, Serialize)]
pub struct LogEntry {
    /// In the offset of now.
    pub ts: Time,
    pub node: String,
    pub kind: &'static str,
    pub grade: Option<&'static str>,
    pub level: Option<u8>,
    pub assisted: bool,
    /// The role that recorded it, marked when a checker gave the verdict.
    pub by: String,
    /// The session that recorded it, which `opsi strike` takes.
    pub session: String,
    pub note: Option<String>,
    /// For an appeal or a ruling: the time of the record it concerns, in the offset of now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<Time>,
    /// For a ruling: upheld, regraded or set-aside.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ruling: Option<&'static str>,
    /// For an appealed exam, review or teach-back: `open`, or the ruling.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appeal: Option<&'static str>,
    /// For a strike: the session it strikes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strikes: Option<String>,
    /// For a strike: when the run it strikes began, in the offset of now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Time>,
    /// For a strike: when the run it strikes ended, if before the strike.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<Time>,
    /// The record's session was struck, so it counts for nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
    /// An exam, review or teach-back that had nothing left to examine, as when a strike
    /// took out the teaching under it, so it counts for nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub void: bool,
}

/// Records paired with their topic name, oldest first, from index `from` on. The records
/// before it still tell where an earlier record stands on appeal.
pub fn log_entries(
    records: &[(String, Record)],
    topics: &[Topic],
    from: usize,
    now: Time,
) -> Vec<LogEntry> {
    let mut by_topic: Vec<(&str, Vec<Record>)> = Vec::new();
    for (topic, record) in records {
        match by_topic.iter_mut().find(|(name, _)| name == topic) {
            Some((_, list)) => list.push(record.clone()),
            None => by_topic.push((topic.as_str(), vec![record.clone()])),
        }
    }
    // What counts, as every other command reads it.
    let empty = crate::graph::Graph::default();
    let counted: Vec<Vec<Record>> = by_topic
        .iter()
        .map(|(name, log)| {
            let graph = topics
                .iter()
                .find(|t| t.name == *name)
                .map_or(&empty, |t| &t.graph);
            crate::state::counting(log, name, graph)
        })
        .collect();
    let mut entries = Vec::new();
    for (topic, record) in records.iter().skip(from) {
        let index = by_topic.iter().position(|(name, _)| name == topic);
        let log = index.map_or(&[][..], |index| by_topic[index].1.as_slice());
        // An appeal the dean ruled on stands though its session is struck.
        let struck = evidence::is_struck(log, record) && !evidence::ruled_on(log, record);
        // A struck record is under no appeal: its appeal went with it.
        let appeal = match (struck, index) {
            (false, Some(index)) => appeal::of_record(&counted[index], record)
                .map(|item| item.outcome().map_or("open", Ruling::name)),
            _ => None,
        };
        let void = !struck
            && record.kind.is_exam()
            && index.is_some_and(|index| !counted[index].contains(record));
        // A strike concerns the topic's log, not a node.
        let node = match record.node.as_str() {
            "" => topic.clone(),
            node => format!("{topic}/{node}"),
        };
        entries.push(LogEntry {
            ts: record.ts.with_timezone(now.offset()),
            node,
            kind: record.kind.name(),
            grade: record.grade.map(|grade| grade.name()),
            level: record.level,
            assisted: record.assisted,
            by: recorded_by(record),
            session: record.session.clone(),
            note: record.note.clone(),
            of: record.of.map(|of| of.with_timezone(now.offset())),
            ruling: record.ruling.map(Ruling::name),
            appeal,
            strikes: record.struck.clone(),
            since: record.since.map(|since| since.with_timezone(now.offset())),
            until: record.until.map(|until| until.with_timezone(now.offset())),
            struck,
            void,
        });
    }
    entries
}

pub fn log_text(entries: &[LogEntry]) -> String {
    let rows: Vec<[String; 3]> = entries
        .iter()
        .map(|entry| {
            let kind = Kind::parse(entry.kind).map_or(entry.kind, Kind::word);
            [entry.node.clone(), kind.to_string(), outcome(entry)]
        })
        .collect();
    let width = |column: usize| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .max()
            .unwrap_or(0)
    };
    let (node_width, kind_width, outcome_width) = (width(0), width(1), width(2));

    let mut out = String::new();
    for ([node, kind, outcome], entry) in rows.iter().zip(entries) {
        let when = entry.ts.format("%Y-%m-%d %H:%M");
        out.push_str(&format!(
            "{when}  {node:node_width$}  {kind:kind_width$}  {outcome:outcome_width$}  by {}\n",
            entry.by
        ));
        if let Some(note) = &entry.note {
            for line in wrap(note, NOTE_WIDTH) {
                out.push_str(&format!("    {line}\n"));
            }
        }
    }
    out
}

const NOTE_WIDTH: usize = 72;

/// The grade, placed level and whether help was given, as one cell, with where an
/// appealed record stands and what an appeal or ruling concerns.
fn outcome(entry: &LogEntry) -> String {
    let mut parts = Vec::new();
    if let Some(session) = &entry.strikes {
        match entry.since {
            Some(since) => parts.push(format!(
                "session {session} from {}",
                since.format("%Y-%m-%d %H:%M")
            )),
            None => parts.push(format!("session {session}")),
        }
    }
    if let Some(ruling) = entry.ruling {
        parts.push(
            Ruling::parse(ruling)
                .map_or(ruling, Ruling::word)
                .to_string(),
        );
    }
    if let Some(of) = entry.of {
        parts.push(format!("of the result of {}", of.format("%Y-%m-%d %H:%M")));
    }
    if let Some(grade) = entry.grade {
        parts.push(grade.to_string());
    }
    if let Some(level) = entry.level {
        parts.push(format!("level {level}"));
    }
    if entry.assisted {
        parts.push("assisted".to_string());
    }
    match entry.appeal {
        Some("open") => parts.push("under appeal".to_string()),
        Some(ruling) => parts.push(format!(
            "appeal {}",
            Ruling::parse(ruling).map_or(ruling, Ruling::word)
        )),
        None => {}
    }
    if entry.struck {
        parts.push("struck".to_string());
    }
    if entry.void {
        parts.push("counts for nothing".to_string());
    }
    parts.join(", ")
}

/// Breaks text into lines of at most `width` characters, at spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn recorded_by(record: &Record) -> String {
    let who = record.role.as_deref().unwrap_or(record.grader.name());
    if record.grader == Grader::Machine && who != "machine" {
        format!("{who}, machine-checked")
    } else {
        who.to_string()
    }
}

pub fn state_file(
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
    day: Option<&Day>,
) -> Result<StateFile> {
    let budget = plan::day_budget(config, now, None, day)?;
    let today = plan::today(topics, state, config, now, budget, &BTreeMap::new(), None)?;
    let mut views = Vec::new();
    for topic in topics {
        views.push(topic_view(topic, state, config, now));
    }
    let mut reviews = Vec::new();
    for item in &today.reviews {
        reviews.push(item.node.clone());
    }
    let mut focus_keys = Vec::new();
    for focus in &today.focus {
        focus_keys.push(focus.node().to_string());
    }
    Ok(StateFile {
        generated: now.to_rfc3339(),
        config: ConfigSummary {
            target_level: config.target_level,
        },
        topics: views,
        today: TodaySummary {
            reviews,
            gates: today.gates,
            focus: focus_keys,
        },
    })
}

pub fn write_state(vault: &Vault, topics: &[Topic], state: &State, now: Time) -> Result<StateFile> {
    let file = state_file(topics, state, &vault.config, now, vault.day().as_ref())?;
    let text = serde_json::to_string_pretty(&file)?;
    vault::write_atomic(&vault.state_path(), &(text + "\n"))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, level: u8) -> NodeView {
        NodeView {
            id: id.to_string(),
            title: format!("Node {id}"),
            capstone: false,
            level,
            provisional: false,
            due: None,
            review_due: false,
            retrievability: None,
            stale: false,
            freshness: None,
            gate_opens: None,
            gate_ready: false,
            needs_recap: false,
            unlocked: true,
            focus: false,
            appeal_open: false,
            annotation: None,
            requires: Vec::new(),
            waits_for: Vec::new(),
        }
    }

    #[test]
    fn the_log_text_names_the_role_and_the_json_the_session_too() {
        let lines = [
            r#"{"ts":"2026-11-12T20:29:11Z","node":"r1.1","kind":"diagnostic","level":3,"grader":"tutor","session":"t2f","role":"dean","note":"guessed"}"#,
            r#"{"ts":"2026-11-14T00:46:00Z","node":"r1.1","kind":"lab","grade":"good","assisted":true,"grader":"machine","session":"t13z","role":"tutor"}"#,
            r#"{"ts":"2026-11-15T09:00:00Z","node":"r1.1","kind":"review","grade":"again","grader":"examiner","session":"manual"}"#,
        ];
        let entries: Vec<(String, Record)> = lines
            .iter()
            .map(|line| ("rust".to_string(), serde_json::from_str(line).unwrap()))
            .collect();
        let now = Time::parse_from_rfc3339("2026-11-15T10:00:00+00:00").unwrap();
        let entries = log_entries(&entries, &[], 0, now);
        assert_eq!(
            serde_json::to_value(&entries[1]).unwrap(),
            serde_json::json!({
                "ts": "2026-11-14T00:46:00Z",
                "node": "rust/r1.1",
                "kind": "lab",
                "grade": "good",
                "level": null,
                "assisted": true,
                "by": "tutor, machine-checked",
                "session": "t13z",
                "note": null
            })
        );
        assert_eq!(
            log_text(&entries),
            "2026-11-12 20:29  rust/r1.1  placement check  level 3         by dean\n\
             \x20   guessed\n\
             2026-11-14 00:46  rust/r1.1  lab              good, assisted  by tutor, machine-checked\n\
             2026-11-15 09:00  rust/r1.1  review           again           by examiner\n"
        );
    }

    #[test]
    fn notes_wrap_at_spaces() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("unbreakable", 4), ["unbreakable"]);
        assert!(wrap("  ", 4).is_empty());
    }

    #[test]
    fn the_annotation_follows_one_order_and_names_itself_in_json() {
        let mut every = node("r1.1", 3);
        every.focus = true;
        every.gate_ready = true;
        every.review_due = true;
        every.stale = true;
        every.provisional = true;
        every.unlocked = false;
        every.appeal_open = true;
        let order = [
            Annotation::UnderAppeal,
            Annotation::Focus,
            Annotation::GateReady,
            Annotation::ReviewDue,
            Annotation::Stale,
            Annotation::Provisional,
            Annotation::Locked,
        ];
        for expected in order {
            assert_eq!(annotation(&every), Some(expected));
            match expected {
                Annotation::UnderAppeal => every.appeal_open = false,
                Annotation::Focus => every.focus = false,
                Annotation::GateReady => every.gate_ready = false,
                Annotation::ReviewDue => every.review_due = false,
                Annotation::Stale => every.stale = false,
                Annotation::Provisional => every.provisional = false,
                Annotation::Locked => every.unlocked = true,
            }
        }
        assert_eq!(annotation(&every), None);

        let names: Vec<String> = order
            .iter()
            .map(|a| serde_json::to_string(a).unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "\"under_appeal\"",
                "\"focus\"",
                "\"gate_ready\"",
                "\"review_due\"",
                "\"stale\"",
                "\"provisional\"",
                "\"locked\""
            ]
        );
    }

    #[test]
    fn the_map_shows_bars_and_one_annotation() {
        let mut focus = node("r1.3", 1);
        focus.focus = true;
        focus.provisional = true;
        let mut ready = node("r1.2", 3);
        ready.gate_ready = true;
        let mut locked = node("r1.5", 0);
        locked.unlocked = false;
        let view = TopicView {
            name: "rust".to_string(),
            title: "rust".to_string(),
            hold: None,
            keep_fresh: false,
            percent: 28,
            target_level: 4,
            modules: vec![ModuleView {
                id: "r1".to_string(),
                title: "Ownership".to_string(),
                started: true,
                nodes: vec![node("r1.1", 4), ready, focus, locked],
            }],
        };
        let text = map_text(&view);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "Subject: rust  2 of 4 lessons worked through, 1 confirmed"
        );
        assert_eq!(lines[1], "-".repeat(68));
        assert_eq!(lines[2], "r1 Ownership");
        assert_eq!(lines[3], "  r1.1 Node r1.1                confirmed");
        assert_eq!(
            lines[4],
            "  r1.2 Node r1.2                worked through  exam ready"
        );
        assert_eq!(
            lines[5],
            "  r1.3 Node r1.3                in progress     <- next"
        );
        assert_eq!(lines[6], "  r1.5 Node r1.5                not started");
    }

    #[test]
    fn an_empty_topic_is_not_planned_yet() {
        let view = TopicView {
            name: "go".to_string(),
            title: "go".to_string(),
            hold: None,
            keep_fresh: false,
            percent: 0,
            target_level: 4,
            modules: Vec::new(),
        };
        assert!(map_text(&view).contains("not planned yet"));
    }

    #[test]
    fn counts_of_one_are_singular() {
        let slot = |reviews| crate::plan::WeekSlot {
            date: chrono::NaiveDate::from_ymd_opt(2026, 11, 13).unwrap(),
            start: chrono::NaiveTime::from_hms_opt(19, 0, 0).unwrap(),
            minutes: 45,
            status: SlotStatus::Upcoming,
            reviews_due: Some(reviews),
        };
        let week = Week {
            fixed: true,
            slots: vec![slot(1), slot(2)],
            streak: Some(1),
        };
        assert_eq!(
            week_text(&week),
            "Fri 2026-11-13  19:00   45m  upcoming\n\
             Fri 2026-11-13  19:00   45m  upcoming\n\
             Streak: 1 slot in a row\n"
        );
        assert_eq!(count(0, "error"), "0 errors");
        assert_eq!(count(1, "warning"), "1 warning");
    }

    #[test]
    fn map_shows_freshness_beside_level_even_when_review_is_due() {
        let mut fading_due = node("r1.1", 4);
        fading_due.review_due = true;
        fading_due.stale = true;
        fading_due.freshness = Some(Freshness::Fading);
        let mut faded_only = node("r1.2", 4);
        faded_only.stale = true;
        faded_only.freshness = Some(Freshness::Faded);
        let mut faded_gate = node("r1.3", 3);
        faded_gate.gate_ready = true;
        faded_gate.stale = true;
        faded_gate.freshness = Some(Freshness::Faded);
        let view = TopicView {
            name: "rust".to_string(),
            title: "rust".to_string(),
            hold: None,
            keep_fresh: false,
            percent: 73,
            target_level: 4,
            modules: vec![ModuleView {
                id: "r1".to_string(),
                title: "Ownership".to_string(),
                started: true,
                nodes: vec![fading_due, faded_only, faded_gate],
            }],
        };
        let text = map_text(&view);
        assert!(text.contains("confirmed       fading\n"), "{text}");
        assert!(text.contains("confirmed       faded\n"), "{text}");
        assert!(
            text.contains("worked through  faded, exam ready\n"),
            "{text}"
        );
        assert!(!text.contains("review due"), "{text}");
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["modules"][0]["nodes"][0]["freshness"], "fading");
        assert_eq!(json["modules"][0]["nodes"][1]["freshness"], "faded");
        assert_eq!(json["modules"][0]["nodes"][2]["freshness"], "faded");
    }

    #[test]
    fn log_entries_with_graph_keeps_capstone_gate_appeals_and_confirmed_teach_valid() {
        let graph: crate::graph::Graph = toml::from_str(
            r#"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a"
title = "A"
module = "m1"
[[node]]
id = "cap"
title = "Capstone"
module = "m1"
capstone = true
requires = ["a"]
covers = { a = 0.6 }
"#,
        )
        .unwrap();
        let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
        let make = |ts: &str, node: &str, kind: Kind, grade: Option<Grade>| Record {
            ts: at(ts),
            node: node.to_string(),
            kind,
            grade,
            level: None,
            assisted: false,
            grader: Grader::Examiner,
            session: "s1".to_string(),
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
        };
        let mut ov = make("2026-11-01T09:00:00+00:00", "a", Kind::Override, None);
        ov.level = Some(3);
        ov.note = Some("done".to_string());
        let mut cap_prac = make(
            "2026-11-01T10:00:00+00:00",
            "cap",
            Kind::Practice,
            Some(Grade::Good),
        );
        cap_prac.question = Some("work stands".to_string());
        let gate_fail = make(
            "2026-11-02T10:00:00+00:00",
            "cap",
            Kind::Gate,
            Some(Grade::Again),
        );
        let mut appeal_rec = make("2026-11-02T10:05:00+00:00", "cap", Kind::Appeal, None);
        appeal_rec.of = Some(gate_fail.ts);
        appeal_rec.note = Some("answered".to_string());
        let mut ruling_rec = make("2026-11-02T10:10:00+00:00", "cap", Kind::Ruling, None);
        ruling_rec.of = Some(gate_fail.ts);
        ruling_rec.ruling = Some(Ruling::Regraded);
        ruling_rec.session = "dean-1".to_string();
        ruling_rec.note = Some("fair pass".to_string());
        let teach = make(
            "2026-11-03T10:00:00+00:00",
            "a",
            Kind::Teach,
            Some(Grade::Good),
        );
        let log = vec![ov, cap_prac, gate_fail, appeal_rec, ruling_rec, teach];
        let pairs: Vec<(String, Record)> =
            log.iter().cloned().map(|r| ("t".to_string(), r)).collect();
        let topic = Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::new(),
            graph,
            records: log.clone(),
            log,
        };
        let entries = log_entries(&pairs, &[topic], 0, at("2026-11-03T11:00:00+00:00"));
        let gate_entry = entries.iter().find(|e| e.kind == "gate").unwrap();
        assert!(!gate_entry.void, "capstone gate must not be void");
        assert_eq!(gate_entry.appeal, Some("regraded"));
        let teach_entry = entries.iter().find(|e| e.kind == "teach").unwrap();
        assert!(
            !teach_entry.void,
            "capstone-confirmed teach must not be void"
        );
    }

    #[test]
    fn learner_text_uses_part_project_quick_check_plain_map_and_reentry_line() {
        let mut confirmed_due = node("r1.1", 4);
        confirmed_due.review_due = true;
        let mut fading_due = node("r1.2", 4);
        fading_due.review_due = true;
        fading_due.stale = true;
        fading_due.freshness = Some(Freshness::Fading);
        let mut ready_cap = node("r1.3", 3);
        ready_cap.capstone = true;
        ready_cap.gate_ready = true;
        let mut unreached = node("r2.1", 0);
        unreached.unlocked = false;
        let view = TopicView {
            name: "rust".to_string(),
            title: "Rust programming".to_string(),
            hold: None,
            keep_fresh: false,
            percent: 55,
            target_level: 4,
            modules: vec![ModuleView {
                id: "r1".to_string(),
                title: "Part 1".to_string(),
                started: true,
                nodes: vec![confirmed_due, fading_due, ready_cap, unreached],
            }],
        };
        let map = map_text(&view);
        assert!(
            map.contains("3 of 4 lessons worked through, 2 confirmed"),
            "{map}"
        );
        assert!(!map.contains("overall:"), "{map}");
        assert!(!map.contains('%'), "{map}");
        assert!(!map.contains("review due"), "{map}");
        assert!(!map.contains("locked"), "{map}");
        assert!(!map.contains("capstone"), "{map}");
        assert!(map.contains("talk through part project"), "{map}");
        assert!(map.contains("confirmed       fading\n"), "{map}");

        let now = chrono::DateTime::parse_from_rfc3339("2026-11-20T09:00:00+00:00").unwrap();
        let make_step = |kind: StepKind, status: StepStatus, nodes: Vec<&str>, minutes: u32| Step {
            kind,
            status,
            minutes,
            nodes: nodes.into_iter().map(String::from).collect(),
            topic: Some("rust".to_string()),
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
        };
        let mut beyond_cap = make_step(StepKind::Gate, StepStatus::Beyond, vec!["rust/r1.3"], 10);
        beyond_cap.capstone = true;
        let mut open_check = make_step(
            StepKind::Reviews,
            StepStatus::Today,
            vec!["rust/r1.1", "rust/r1.2"],
            4,
        );
        open_check.optional = true;
        open_check.topic = None;
        let mut done_check = make_step(StepKind::Reviews, StepStatus::Done, vec!["rust/r1.1"], 2);
        done_check.topic = None;
        let mut done_cap = make_step(StepKind::Gate, StepStatus::Done, vec!["rust/r1.3"], 10);
        done_cap.capstone = true;
        let mut titles = BTreeMap::new();
        titles.insert("rust/r1.1".to_string(), "Moves".to_string());
        titles.insert("rust/r1.2".to_string(), "Borrowing".to_string());
        titles.insert("rust/r1.3".to_string(), "Mini-project".to_string());
        let mut topic_titles = BTreeMap::new();
        topic_titles.insert("rust".to_string(), "Rust programming".to_string());
        let today = Today {
            budget_minutes: 5,
            resumes: Vec::new(),
            held_resumes: Vec::new(),
            reviews: vec![
                plan::ReviewItem {
                    node: "rust/r1.1".to_string(),
                    retrievability: 0.71,
                    covers_due: 1,
                    stale: false,
                    freshness: None,
                },
                plan::ReviewItem {
                    node: "rust/r1.2".to_string(),
                    retrievability: 0.35,
                    covers_due: 0,
                    stale: true,
                    freshness: Some(Freshness::Faded),
                },
            ],
            review_minutes: 4,
            reviews_left: 0,
            gates: vec!["rust/r1.3".to_string()],
            teach_checks: Vec::new(),
            focus: Vec::new(),
            new_today: 0,
            new_per_day: 2,
            warnings: Vec::new(),
            warning_items: Vec::new(),
            upcoming: vec![plan::Upcoming {
                node: "rust/r1.3".to_string(),
                kind: plan::UpcomingKind::Gate,
                opens: now,
                capstone: true,
            }],
            coming_next: vec![plan::ComingNext {
                node: "rust/r1.3".to_string(),
                capstone: true,
            }],
            reentry: vec!["rust".to_string()],
            agenda: vec![done_check, done_cap, open_check, beyond_cap],
            minutes_done: 12,
            minutes_under_way: 0,
            titles,
            held: Vec::new(),
            topic_titles,
            channel: false,
            appeals: Vec::new(),
            results: Vec::new(),
        };
        let shown = today_text(&today);
        assert!(!shown.contains("target level"), "{shown}");
        assert!(!shown.contains("capstone"), "{shown}");
        assert!(!shown.contains("recall "), "{shown}");
        assert!(!shown.contains("  reviews  "), "{shown}");
        assert!(
            shown.contains(
                "nothing more fits today's time\n  rust/r1.3 Mini-project  talk through part project, 10 min, beyond today's time\n"
            ),
            "{shown}"
        );
        assert!(
            shown.contains("Quick check (optional): 2 items (4 minutes)\n"),
            "{shown}"
        );
        assert!(
            !shown.contains("Quick check (optional): 2 items (4 minutes)\n  rust/r1.1"),
            "quick check text must not name lessons:\n{shown}"
        );
        assert!(
            shown.contains("  quick check  rust/r1.1 Moves  2 min\n"),
            "{shown}"
        );
        assert!(
            shown.contains("  talk through part project  rust/r1.3 Mini-project  10 min\n"),
            "{shown}"
        );
        assert!(shown.contains("Re-entry"), "{shown}");
        assert!(shown.contains("Rust programming (rust)"), "{shown}");
    }

    #[test]
    fn map_hides_gate_ready_during_recap_part_project_distinguishes_build_from_walkthrough_and_week_drops_reviews()
     {
        // After a failed capstone walkthrough, map shows faded without talk-through ready.
        let graph: crate::graph::Graph = toml::from_str(
            r#"
[[module]]
id = "m"
title = "Part 1"
[[node]]
id = "a"
title = "Lesson A"
module = "m"
[[node]]
id = "cap"
title = "Mini-project"
module = "m"
capstone = true
requires = ["a"]
covers = { a = 0.6 }
"#,
        )
        .unwrap();
        let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
        let make = |ts: &str, node_id: &str, kind: Kind, grade: Option<Grade>| Record {
            ts: at(ts),
            node: node_id.to_string(),
            kind,
            grade,
            level: None,
            assisted: false,
            grader: Grader::Examiner,
            session: "s1".to_string(),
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
        };
        let mut ov_a = make("2026-11-01T09:00:00+00:00", "a", Kind::Override, None);
        ov_a.level = Some(3);
        ov_a.note = Some("done".to_string());
        let mut ov_cap = make("2026-11-01T09:00:00+00:00", "cap", Kind::Override, None);
        ov_cap.level = Some(3);
        ov_cap.note = Some("done".to_string());
        let gate_fail = make(
            "2026-11-02T09:00:00+00:00",
            "cap",
            Kind::Gate,
            Some(Grade::Again),
        );
        let log = vec![ov_a, ov_cap, gate_fail];
        let topic = Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::new(),
            graph,
            records: log.clone(),
            log,
        };
        let now = at("2026-11-03T06:00:00+00:00");
        let config = Config::default();
        let state = crate::state::derive(std::slice::from_ref(&topic), &config, now);
        assert!(state.node("t/cap").unwrap().gate_ready);
        assert!(state.node("t/cap").unwrap().needs_recap());
        let view = topic_view(&topic, &state, &config, now);
        let map = map_text(&view);
        assert!(map.contains("faded"), "{map}");
        assert!(
            !map.contains("part project ready")
                && !map.contains("talk through part project")
                && !map.contains("exam ready"),
            "map must not show gate ready while a recap is pending:\n{map}"
        );

        // Map and today distinguish building a part project from talking it through.
        let mut build_cap = node("r1.3", 1);
        build_cap.capstone = true;
        build_cap.focus = true;
        let mut walk_cap = node("r2.3", 3);
        walk_cap.capstone = true;
        walk_cap.gate_ready = true;
        let cap_view = TopicView {
            name: "rust".to_string(),
            title: "Rust".to_string(),
            hold: None,
            keep_fresh: false,
            percent: 40,
            target_level: 4,
            modules: vec![ModuleView {
                id: "r1".to_string(),
                title: "Parts".to_string(),
                started: true,
                nodes: vec![build_cap, walk_cap],
            }],
        };
        let cap_map = map_text(&cap_view);
        assert!(cap_map.contains("build part project, <- next"), "{cap_map}");
        assert!(cap_map.contains("talk through part project"), "{cap_map}");

        let make_step = |kind: StepKind, status: StepStatus, key: &str, minutes: u32| Step {
            kind,
            status,
            minutes,
            nodes: vec![key.to_string()],
            topic: Some("rust".to_string()),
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
            capstone: true,
            sources: None,
            has_lab: None,
        };
        let mut titles = BTreeMap::new();
        titles.insert("rust/r1.3".to_string(), "First project".to_string());
        titles.insert("rust/r2.3".to_string(), "Second project".to_string());
        let mut topic_titles = BTreeMap::new();
        topic_titles.insert("rust".to_string(), "Rust".to_string());
        let today = Today {
            budget_minutes: 60,
            resumes: Vec::new(),
            held_resumes: Vec::new(),
            reviews: Vec::new(),
            review_minutes: 0,
            reviews_left: 0,
            gates: vec!["rust/r2.3".to_string()],
            teach_checks: Vec::new(),
            focus: Vec::new(),
            new_today: 0,
            new_per_day: 2,
            warnings: Vec::new(),
            warning_items: Vec::new(),
            upcoming: vec![plan::Upcoming {
                node: "rust/r2.3".to_string(),
                kind: plan::UpcomingKind::Gate,
                opens: now,
                capstone: true,
            }],
            coming_next: vec![plan::ComingNext {
                node: "rust/r1.3".to_string(),
                capstone: true,
            }],
            reentry: vec!["rust".to_string()],
            agenda: vec![
                make_step(StepKind::Lesson, StepStatus::Today, "rust/r1.3", 45),
                make_step(StepKind::Gate, StepStatus::Today, "rust/r2.3", 10),
                make_step(StepKind::Lesson, StepStatus::Beyond, "rust/r1.3", 45),
                make_step(StepKind::Gate, StepStatus::Beyond, "rust/r2.3", 10),
            ],
            minutes_done: 0,
            minutes_under_way: 0,
            titles,
            held: Vec::new(),
            topic_titles,
            channel: false,
            appeals: Vec::new(),
            results: Vec::new(),
        };
        let shown = today_text(&today);
        assert!(
            shown.contains("rust/r1.3 First project  build part project, 45 min"),
            "{shown}"
        );
        assert!(
            shown.contains("rust/r2.3 Second project  talk through part project, 10 min"),
            "{shown}"
        );
        assert!(
            shown.contains("  build part project  rust/r1.3 First project  45 min\n"),
            "{shown}"
        );
        assert!(
            shown.contains("  talk through part project  rust/r2.3 Second project  10 min\n"),
            "{shown}"
        );
        assert!(
            shown.contains("build part project    rust/r1.3 First project\n"),
            "{shown}"
        );
        assert!(
            shown.contains("talk through part project  rust/r2.3 Second project\n"),
            "{shown}"
        );
        // Re-entry line is reader-facing, not an imperative to an agent.
        assert!(!shown.contains("offer a short refresher"), "{shown}");
        assert!(
            shown.contains("two or more finished parts have faded"),
            "{shown}"
        );

        // Week text says nothing of reviews due.
        let week = Week {
            fixed: true,
            slots: vec![crate::plan::WeekSlot {
                date: chrono::NaiveDate::from_ymd_opt(2026, 11, 13).unwrap(),
                start: chrono::NaiveTime::from_hms_opt(19, 0, 0).unwrap(),
                minutes: 45,
                status: SlotStatus::Upcoming,
                reviews_due: Some(5),
            }],
            streak: Some(2),
        };
        let week_out = week_text(&week);
        assert!(!week_out.contains("review"), "{week_out}");
        assert!(!week_out.contains("due"), "{week_out}");
        assert!(week_out.contains("upcoming"), "{week_out}");
    }
}
