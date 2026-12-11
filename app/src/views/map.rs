//! `opsi map`, `log` and `resources`: each subject's lessons and levels, the records
//! behind them, and a lesson's reading.

use chrono::NaiveDate;
use serde::Deserialize;

use super::Time;

/// One subject of `opsi map --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MapTopic {
    pub name: String,
    pub title: String,
    pub modules: Vec<MapModule>,
    /// The level the learner aims for, the vault's.
    #[serde(default)]
    pub target_level: Option<u8>,
    #[serde(default)]
    pub keep_fresh: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MapModule {
    pub id: String,
    pub title: String,
    pub nodes: Vec<MapNode>,
}

/// How fresh a reviewed lesson is when it is no longer fresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Freshness {
    Fading,
    Faded,
    #[serde(other)]
    Other,
}

impl Freshness {
    pub fn word(self) -> Option<&'static str> {
        match self {
            Freshness::Fading => Some("fading"),
            Freshness::Faded => Some("faded"),
            Freshness::Other => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MapNode {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub capstone: bool,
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
    /// Freshness hint when no longer fresh: `fading` or `faded`.
    #[serde(default)]
    pub freshness: Option<Freshness>,
    /// When its exam opens, for a lesson at level 3.
    #[serde(default)]
    pub gate_opens: Option<Time>,
    pub gate_ready: bool,
    pub unlocked: bool,
    /// The subject's next lesson.
    pub focus: bool,
    pub appeal_open: bool,
    /// The engine's row annotation (`focus`, `gate_ready`, `stale`, etc.), when present.
    #[serde(default)]
    pub annotation: Option<String>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::parse;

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
        assert!(!map[0].keep_fresh);
        assert!(!node.capstone);
        assert_eq!(node.freshness, None);

        let newer = r#"[{"name": "rust", "title": "Rust", "keep_fresh": true, "modules": [
          {"id": "r1", "title": "Ownership", "nodes": [
            {"id": "r1.1", "title": "Moves", "level": 4, "provisional": false, "review_due": false,
             "stale": true, "freshness": "faded", "gate_ready": false, "unlocked": true, "focus": false, "appeal_open": false},
            {"id": "r1.4", "title": "Ownership capstone", "capstone": true, "level": 3, "provisional": false,
             "review_due": false, "stale": false, "gate_ready": true, "unlocked": true, "focus": false, "appeal_open": false}]}]}]"#;
        let parsed: Vec<MapTopic> = parse("map", newer).unwrap();
        assert!(parsed[0].keep_fresh);
        assert_eq!(
            find_node(&parsed, "rust/r1.1").unwrap().freshness,
            Some(Freshness::Faded)
        );
        assert!(find_node(&parsed, "rust/r1.4").unwrap().capstone);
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
}
