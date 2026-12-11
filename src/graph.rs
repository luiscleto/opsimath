//! A topic's prerequisite graph in `graph.toml`, and the checks `opsi graph lint` runs on it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    /// What to call the topic, where its folder name would read badly.
    #[serde(default)]
    pub title: Option<String>,
    /// The topic is out of the learner's days while this lasts.
    #[serde(default)]
    pub hold: Option<Hold>,
    /// Keep offering occasional checks after every lesson is confirmed.
    #[serde(default)]
    pub keep_fresh: bool,
    #[serde(default, rename = "module")]
    pub modules: Vec<Module>,
    /// In teaching order.
    #[serde(default, rename = "node")]
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    /// The day the topic comes back. None holds it until it is resumed.
    pub until: Option<NaiveDate>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub title: String,
    pub module: String,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub covers: BTreeMap<String, f64>,
    #[serde(default)]
    pub check: Check,
    pub check_cmd: Option<String>,
    pub source: Option<String>,
    /// How long a lesson on it takes, where `lesson_minutes` would be wrong.
    pub minutes: Option<u32>,
    /// Confirms its module as a whole when its exam passes.
    #[serde(default)]
    pub capstone: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Check {
    #[default]
    Question,
    Sim,
    Code,
    Build,
}

impl Check {
    pub fn name(self) -> &'static str {
        match self {
            Check::Question => "question",
            Check::Sim => "sim",
            Check::Code => "code",
            Check::Build => "build",
        }
    }
}

#[derive(Debug, Default)]
pub struct Lint {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Graph {
    pub fn load(path: &Path) -> Result<Graph> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn module_nodes(&self, module: &str) -> Vec<&Node> {
        let mut nodes = Vec::new();
        for node in &self.nodes {
            if node.module == module {
                nodes.push(node);
            }
        }
        nodes
    }

    pub fn module_capstone(&self, module: &str) -> Option<&Node> {
        self.nodes
            .iter()
            .find(|node| node.module == module && node.capstone)
    }
}

/// Minimum `covers` weight on a capstone for a passing capstone exam to confirm a module lesson.
pub const CAPSTONE_COVER_MIN: f64 = 0.5;

/// Weight at which `node` in `topic` covers `target_id` in the same topic, if any.
pub fn cover_weight(topic: &str, node: &Node, target_id: &str) -> f64 {
    let target = node_key(topic, target_id);
    node.covers
        .iter()
        .filter(|(cov, _)| node_key(topic, cov) == target)
        .map(|(_, &w)| w)
        .fold(0.0, f64::max)
}

/// Minimum `covers` weight for a one-hop foundation of a lesson.
pub const FOUNDATION_COVER_MIN: f64 = 0.4;

/// A one-hop foundation of a lesson: a direct prerequisite or a covered node with weight
/// at least `FOUNDATION_COVER_MIN`.
#[derive(Debug, Clone, PartialEq)]
pub struct Foundation {
    pub key: String,
    pub required: bool,
    pub cover_weight: Option<f64>,
}

/// One-hop foundations of `topic`/`node`, deduplicated by key and never including itself.
pub fn foundations(topic: &str, node: &Node) -> Vec<Foundation> {
    let origin = node_key(topic, &node.id);
    let mut by_key: BTreeMap<String, Foundation> = BTreeMap::new();
    for req in &node.requires {
        let key = node_key(topic, req);
        if key == origin {
            continue;
        }
        by_key
            .entry(key.clone())
            .and_modify(|f| f.required = true)
            .or_insert(Foundation {
                key,
                required: true,
                cover_weight: None,
            });
    }
    for (cov, &weight) in &node.covers {
        if weight < FOUNDATION_COVER_MIN {
            continue;
        }
        let key = node_key(topic, cov);
        if key == origin {
            continue;
        }
        by_key
            .entry(key.clone())
            .and_modify(|f| {
                f.cover_weight = Some(f.cover_weight.map_or(weight, |old| old.max(weight)));
            })
            .or_insert(Foundation {
                key,
                required: false,
                cover_weight: Some(weight),
            });
    }
    by_key.into_values().collect()
}

/// The vault-wide key of a node: `topic/id`. A reference with a slash already names its topic.
pub fn node_key(topic: &str, reference: &str) -> String {
    if reference.contains('/') {
        reference.to_string()
    } else {
        format!("{topic}/{reference}")
    }
}

/// A name that is safe as one path component and in a `topic/id` key: letters, digits,
/// '.', '-' and '_', not starting with '.'.
pub fn is_slug(text: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_';
    !text.is_empty() && !text.starts_with('.') && text.chars().all(allowed)
}

pub const SLUG_RULE: &str = "use letters, digits, '.', '-' and '_', not starting with '.'";

/// Checks one topic's graph. `graphs` holds every topic in the vault by name, so that
/// references, cycles and covers that cross topics are checked too.
pub fn lint(topic: &str, graphs: &BTreeMap<&str, &Graph>) -> Lint {
    let mut lint = Lint::default();
    let Some(graph) = graphs.get(topic) else {
        return lint;
    };
    let find = |key: &str| {
        let (name, id) = key.split_once('/')?;
        graphs.get(name)?.node(id)
    };

    let mut module_ids = BTreeSet::new();
    for module in &graph.modules {
        if !module_ids.insert(module.id.as_str()) {
            lint.errors
                .push(format!("duplicate module id {}", module.id));
        }
        if !is_slug(&module.id) {
            lint.errors.push(format!(
                "module id {:?} is not a plain name: {SLUG_RULE}",
                module.id
            ));
        }
    }
    let mut node_ids = BTreeSet::new();
    for node in &graph.nodes {
        if !node_ids.insert(node.id.as_str()) {
            lint.errors.push(format!("duplicate node id {}", node.id));
        }
        if !is_slug(&node.id) {
            lint.errors.push(format!(
                "node id {:?} is not a plain name: {SLUG_RULE}",
                node.id
            ));
        }
    }

    for node in &graph.nodes {
        if !module_ids.contains(node.module.as_str()) {
            lint.errors.push(format!(
                "node {} names unknown module {}",
                node.id, node.module
            ));
        }
        for required in &node.requires {
            if find(&node_key(topic, required)).is_none() {
                lint.errors
                    .push(format!("node {} requires unknown node {required}", node.id));
            }
        }
        let mut cover_sum = 0.0;
        for (covered, weight) in &node.covers {
            if find(&node_key(topic, covered)).is_none() {
                lint.errors
                    .push(format!("node {} covers unknown node {covered}", node.id));
            }
            if !(0.0..=1.0).contains(weight) {
                lint.errors.push(format!(
                    "node {} covers {covered} with weight {weight}, outside 0-1",
                    node.id
                ));
            } else {
                cover_sum += *weight;
                if *weight > 0.8 {
                    lint.warnings.push(format!(
                        "node {} covers {covered} with weight {weight}; weights above 0.8 are \
                         for full subsumption",
                        node.id
                    ));
                } else if *weight < 0.2 {
                    lint.warnings.push(format!(
                        "node {} covers {covered} with weight {weight}; weights below 0.2 give \
                         no credit",
                        node.id
                    ));
                }
            }
        }
        if !node.capstone && cover_sum > 3.0 {
            lint.warnings.push(format!(
                "node {} covers weights sum to {cover_sum:.2}; keep the total at or below 3.0",
                node.id
            ));
        }
        let needs_cmd = matches!(node.check, Check::Sim | Check::Code | Check::Build);
        if needs_cmd && node.check_cmd.is_none() {
            lint.warnings.push(format!(
                "node {} has a {} check but no check_cmd",
                node.id,
                node.check.name()
            ));
        }
        if node.minutes == Some(0) {
            lint.errors
                .push(format!("node {} has minutes = 0; give at least 1", node.id));
        }
    }

    for node in &graph.nodes {
        let key = node_key(topic, &node.id);
        for covered in node.covers.keys() {
            let covered = node_key(topic, covered);
            if covered == key {
                lint.errors.push(format!("node {} covers itself", node.id));
                continue;
            }
            let Some(other) = find(&covered) else {
                continue;
            };
            // A pair inside the topic is named once; a pair across topics, once in each.
            let same_topic = covered.starts_with(&format!("{topic}/"));
            let covers_back = other
                .covers
                .keys()
                .any(|back| node_key(topic_of(&covered), back) == key);
            if covers_back && (!same_topic || key < covered) {
                lint.errors.push(format!(
                    "nodes {} and {} cover each other; a review of either can stand in for \
                     both, so keep the cover one way",
                    node.id,
                    relative(topic, &covered)
                ));
            }
        }
    }

    for node in &graph.nodes {
        let key = node_key(topic, &node.id);
        if let Some(cycle) = covers_path_back(&key, &key, graphs, &mut BTreeSet::new())
            && cycle.len() >= 3
        {
            let mut steps = vec![node.id.clone()];
            for step in cycle {
                steps.push(relative(topic, &step).to_string());
            }
            lint.errors
                .push(format!("cycle in covers: {}", steps.join(" -> ")));
            break;
        }
    }

    for node in &graph.nodes {
        let key = node_key(topic, &node.id);
        if let Some(cycle) = path_back(&key, &key, graphs, &mut BTreeSet::new()) {
            let mut steps = vec![node.id.clone()];
            for step in cycle {
                steps.push(relative(topic, &step).to_string());
            }
            lint.errors
                .push(format!("cycle in requires: {}", steps.join(" -> ")));
            break;
        }
    }

    for module in &graph.modules {
        let nodes = graph.module_nodes(&module.id);
        let count = nodes.len();
        if !(4..=10).contains(&count) {
            lint.warnings.push(format!(
                "module {} has {count} nodes; 4 to 10 keeps a module teachable",
                module.id
            ));
        }
        let capstones: Vec<&Node> = nodes.iter().copied().filter(|n| n.capstone).collect();
        if capstones.len() > 1 {
            let ids: Vec<&str> = capstones.iter().map(|n| n.id.as_str()).collect();
            lint.errors.push(format!(
                "module {} has more than one capstone ({}); keep at most one",
                module.id,
                ids.join(", ")
            ));
        }
        if let Some(capstone) = capstones.first() {
            if nodes.last().map(|n| n.id.as_str()) != Some(capstone.id.as_str()) {
                lint.errors.push(format!(
                    "capstone {} must be the last node of module {}",
                    capstone.id, module.id
                ));
            }
            for other in &nodes {
                if other.id == capstone.id {
                    continue;
                }
                let weight = cover_weight(topic, capstone, &other.id);
                if weight < CAPSTONE_COVER_MIN {
                    lint.warnings.push(format!(
                        "capstone {} covers module lesson {} below {}; passing it will not \
                         confirm {}",
                        capstone.id, other.id, CAPSTONE_COVER_MIN, other.id
                    ));
                }
            }
        }
    }

    lint
}

fn topic_of(key: &str) -> &str {
    key.split_once('/').map_or(key, |(topic, _)| topic)
}

/// A key as the linted topic names it: its own nodes by id, others by `topic/id`.
fn relative<'a>(topic: &str, key: &'a str) -> &'a str {
    match key.split_once('/') {
        Some((name, id)) if name == topic => id,
        _ => key,
    }
}

/// The `covers` steps from `from` that lead back to `target`, if any do, across topics.
fn covers_path_back(
    from: &str,
    target: &str,
    graphs: &BTreeMap<&str, &Graph>,
    seen: &mut BTreeSet<String>,
) -> Option<Vec<String>> {
    let (name, id) = from.split_once('/')?;
    let node = graphs.get(name)?.node(id)?;
    for covered in node.covers.keys() {
        let next = node_key(name, covered);
        if next == target {
            return Some(vec![next]);
        }
        if !seen.insert(next.clone()) {
            continue;
        }
        if let Some(mut rest) = covers_path_back(&next, target, graphs, seen) {
            rest.insert(0, next);
            return Some(rest);
        }
    }
    None
}

/// The `requires` steps from `from` that lead back to `target`, if any do, across topics.
fn path_back(
    from: &str,
    target: &str,
    graphs: &BTreeMap<&str, &Graph>,
    seen: &mut BTreeSet<String>,
) -> Option<Vec<String>> {
    let (name, id) = from.split_once('/')?;
    let node = graphs.get(name)?.node(id)?;
    for required in &node.requires {
        let next = node_key(name, required);
        if next == target {
            return Some(vec![next]);
        }
        if !seen.insert(next.clone()) {
            continue;
        }
        if let Some(mut rest) = path_back(&next, target, graphs, seen) {
            rest.insert(0, next);
            return Some(rest);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(id: &str, count: usize) -> String {
        let mut text = format!("[[module]]\nid = \"{id}\"\ntitle = \"Module {id}\"\n");
        for i in 1..=count {
            text.push_str(&format!(
                "[[node]]\nid = \"{id}.{i}\"\ntitle = \"Node {i}\"\nmodule = \"{id}\"\n"
            ));
        }
        text
    }

    fn lint_text(text: &str) -> Lint {
        let other = module("x", 0) + "[[node]]\nid = \"x1\"\ntitle = \"X\"\nmodule = \"x\"\n";
        lint_vault(&[("t", text), ("other", &other)], "t")
    }

    /// Lints `topic` in a vault of the topics given, by name and graph text.
    fn lint_vault(topics: &[(&str, &str)], topic: &str) -> Lint {
        let graphs: Vec<(&str, Graph)> = topics
            .iter()
            .map(|(name, text)| (*name, toml::from_str(text).unwrap()))
            .collect();
        let by_name: BTreeMap<&str, &Graph> =
            graphs.iter().map(|(name, graph)| (*name, graph)).collect();
        lint(topic, &by_name)
    }

    #[test]
    fn a_clean_graph_has_no_findings() {
        let mut text = module("a", 4);
        text.push_str("[[node]]\nid = \"a.5\"\ntitle = \"T\"\nmodule = \"a\"\n");
        text.push_str("requires = [\"a.1\", \"other/x1\"]\ncovers = { \"a.1\" = 0.5 }\n");
        text.push_str("check = \"code\"\ncheck_cmd = \"cargo test\"\n");
        let lint = lint_text(&text);
        assert!(lint.errors.is_empty(), "{:?}", lint.errors);
        assert!(lint.warnings.is_empty(), "{:?}", lint.warnings);
    }

    #[test]
    fn duplicate_ids_are_errors() {
        let mut text = module("a", 4);
        text.push_str("[[node]]\nid = \"a.1\"\ntitle = \"Again\"\nmodule = \"a\"\n");
        text.push_str(&module("a", 0));
        let lint = lint_text(&text);
        assert!(lint.errors.contains(&"duplicate node id a.1".to_string()));
        assert!(lint.errors.contains(&"duplicate module id a".to_string()));
    }

    #[test]
    fn unknown_module_is_an_error() {
        let mut text = module("a", 4);
        text.push_str("[[node]]\nid = \"z.1\"\ntitle = \"T\"\nmodule = \"z\"\n");
        let lint = lint_text(&text);
        assert_eq!(lint.errors, vec!["node z.1 names unknown module z"]);
    }

    #[test]
    fn unknown_requires_and_covers_are_errors() {
        let mut text = module("a", 4);
        text.push_str("[[node]]\nid = \"a.5\"\ntitle = \"T\"\nmodule = \"a\"\n");
        text.push_str("requires = [\"a.9\", \"other/nope\"]\ncovers = { \"a.8\" = 0.5 }\n");
        let lint = lint_text(&text);
        assert_eq!(
            lint.errors,
            vec![
                "node a.5 requires unknown node a.9",
                "node a.5 requires unknown node other/nope",
                "node a.5 covers unknown node a.8",
            ]
        );
    }

    #[test]
    fn ids_must_be_plain_names_and_minutes_at_least_1() {
        let mut text = module("m/1", 0);
        text.push_str("[[node]]\nid = \"../..\"\ntitle = \"T\"\nmodule = \"m/1\"\n");
        text.push_str("[[node]]\nid = \"a b\"\ntitle = \"T\"\nmodule = \"m/1\"\nminutes = 0\n");
        let lint = lint_text(&text);
        let rule = "use letters, digits, '.', '-' and '_', not starting with '.'";
        assert_eq!(
            lint.errors,
            vec![
                format!("module id \"m/1\" is not a plain name: {rule}"),
                format!("node id \"../..\" is not a plain name: {rule}"),
                format!("node id \"a b\" is not a plain name: {rule}"),
                "node a b has minutes = 0; give at least 1".to_string(),
            ]
        );
    }

    #[test]
    fn cycles_and_covers_are_checked_across_subjects() {
        let t1 = "[[module]]\nid = \"m\"\ntitle = \"M\"\n\
                  [[node]]\nid = \"d\"\ntitle = \"D\"\nmodule = \"m\"\n\
                  requires = [\"t2/x\"]\ncovers = { \"d\" = 0.5, \"t2/y\" = 0.5 }\n";
        let t2 = "[[module]]\nid = \"m\"\ntitle = \"M\"\n\
                  [[node]]\nid = \"x\"\ntitle = \"X\"\nmodule = \"m\"\nrequires = [\"t1/d\"]\n\
                  [[node]]\nid = \"y\"\ntitle = \"Y\"\nmodule = \"m\"\ncovers = { \"t1/d\" = 0.2 }\n";
        let vault = [("t1", t1), ("t2", t2)];
        assert_eq!(
            lint_vault(&vault, "t1").errors,
            vec![
                "node d covers itself",
                "nodes d and t2/y cover each other; a review of either can stand in for both, so \
                 keep the cover one way",
                "cycle in requires: d -> t2/x -> d",
            ]
        );
        assert_eq!(
            lint_vault(&vault, "t2").errors,
            vec![
                "nodes y and t1/d cover each other; a review of either can stand in for both, so \
                 keep the cover one way",
                "cycle in requires: x -> t1/d -> x",
            ]
        );
    }

    #[test]
    fn nodes_that_cover_each_other_are_an_error() {
        let mut text = module("a", 2);
        text.push_str("[[node]]\nid = \"a.3\"\ntitle = \"T\"\nmodule = \"a\"\n");
        text.push_str("covers = { \"a.4\" = 0.5, \"a.1\" = 0.2 }\n");
        text.push_str("[[node]]\nid = \"a.4\"\ntitle = \"T\"\nmodule = \"a\"\n");
        text.push_str("covers = { \"a.3\" = 0.3 }\n");
        let lint = lint_text(&text);
        assert_eq!(
            lint.errors,
            vec![
                "nodes a.3 and a.4 cover each other; a review of either can stand in for both, so \
                 keep the cover one way"
            ]
        );
    }

    #[test]
    fn a_cycle_is_an_error() {
        let mut text = module("a", 0);
        text.push_str(
            "[[node]]\nid = \"a.1\"\ntitle = \"T\"\nmodule = \"a\"\nrequires = [\"a.3\"]\n",
        );
        text.push_str(
            "[[node]]\nid = \"a.2\"\ntitle = \"T\"\nmodule = \"a\"\nrequires = [\"a.1\"]\n",
        );
        text.push_str(
            "[[node]]\nid = \"a.3\"\ntitle = \"T\"\nmodule = \"a\"\nrequires = [\"a.2\"]\n",
        );
        text.push_str("[[node]]\nid = \"a.4\"\ntitle = \"T\"\nmodule = \"a\"\n");
        let lint = lint_text(&text);
        assert_eq!(
            lint.errors,
            vec!["cycle in requires: a.1 -> a.3 -> a.2 -> a.1"]
        );
    }

    #[test]
    fn a_weight_outside_zero_to_one_is_an_error() {
        let mut text = module("a", 4);
        text.push_str(
            "[[node]]\nid = \"a.5\"\ntitle = \"T\"\nmodule = \"a\"\ncovers = { \"a.1\" = 1.5 }\n",
        );
        let lint = lint_text(&text);
        assert_eq!(
            lint.errors,
            vec!["node a.5 covers a.1 with weight 1.5, outside 0-1"]
        );
    }

    #[test]
    fn module_size_warnings() {
        let mut text = module("small", 3);
        text.push_str(&module("big", 11));
        let lint = lint_text(&text);
        assert!(lint.errors.is_empty());
        assert_eq!(lint.warnings.len(), 2);
        assert!(lint.warnings[0].starts_with("module small has 3 nodes"));
        assert!(lint.warnings[1].starts_with("module big has 11 nodes"));
    }

    #[test]
    fn a_runnable_check_without_a_command_warns() {
        let mut text = module("a", 4);
        for check in ["sim", "code", "build", "question"] {
            text.push_str(&format!(
                "[[node]]\nid = \"{check}\"\ntitle = \"T\"\nmodule = \"a\"\ncheck = \"{check}\"\n"
            ));
        }
        let lint = lint_text(&text);
        let mut cmd_warnings = Vec::new();
        for warning in &lint.warnings {
            if warning.ends_with("no check_cmd") {
                cmd_warnings.push(warning.as_str());
            }
        }
        assert_eq!(
            cmd_warnings,
            vec![
                "node sim has a sim check but no check_cmd",
                "node code has a code check but no check_cmd",
                "node build has a build check but no check_cmd",
            ]
        );
    }

    #[test]
    fn three_node_covers_cycle_is_an_error() {
        let mut text = module("a", 0);
        text.push_str(
            "[[node]]\nid = \"a.1\"\ntitle = \"T\"\nmodule = \"a\"\ncovers = { \"a.2\" = 0.5 }\n",
        );
        text.push_str(
            "[[node]]\nid = \"a.2\"\ntitle = \"T\"\nmodule = \"a\"\ncovers = { \"a.3\" = 0.5 }\n",
        );
        text.push_str(
            "[[node]]\nid = \"a.3\"\ntitle = \"T\"\nmodule = \"a\"\ncovers = { \"a.1\" = 0.5 }\n",
        );
        text.push_str("[[node]]\nid = \"a.4\"\ntitle = \"T\"\nmodule = \"a\"\n");
        let lint = lint_text(&text);
        assert_eq!(
            lint.errors,
            vec!["cycle in covers: a.1 -> a.2 -> a.3 -> a.1"]
        );
    }

    #[test]
    fn extreme_or_excessive_covers_weights_warn() {
        let mut text = module("a", 6);
        text.push_str(
            "[[node]]\nid = \"a.7\"\ntitle = \"T\"\nmodule = \"a\"\n\
             covers = { \"a.1\" = 0.9, \"a.2\" = 0.1, \"a.3\" = 0.7, \"a.4\" = 0.7, \"a.5\" = 0.7 }\n",
        );
        let lint = lint_text(&text);
        assert!(lint.errors.is_empty(), "{:?}", lint.errors);
        assert!(
            lint.warnings
                .iter()
                .any(|w| w.contains("a.1") && w.contains("0.9")),
            "{:?}",
            lint.warnings
        );
        assert!(
            lint.warnings
                .iter()
                .any(|w| w.contains("a.2") && w.contains("0.1")),
            "{:?}",
            lint.warnings
        );
        assert!(
            lint.warnings
                .iter()
                .any(|w| w.contains("sum") && w.contains("3.0")),
            "{:?}",
            lint.warnings
        );
    }

    #[test]
    fn capstone_lint_enforces_at_most_one_last_and_warns_below_half() {
        let ok_text = r#"
keep_fresh = true
[[module]]
id = "m"
title = "M"
[[node]]
id = "m.1"
title = "One"
module = "m"
[[node]]
id = "m.2"
title = "Two"
module = "m"
[[node]]
id = "m.3"
title = "Three"
module = "m"
[[node]]
id = "m.4"
title = "Capstone"
module = "m"
capstone = true
requires = ["m.1", "m.2", "m.3"]
covers = { "m.1" = 0.6, "m.2" = 0.5, "m.3" = 0.4 }
"#;
        let graph: Graph = toml::from_str(ok_text).unwrap();
        assert!(graph.keep_fresh);
        assert!(graph.node("m.4").unwrap().capstone);
        let lint = lint_text(ok_text);
        assert!(lint.errors.is_empty(), "{:?}", lint.errors);
        assert_eq!(
            lint.warnings,
            vec![
                "capstone m.4 covers module lesson m.3 below 0.5; passing it will not confirm m.3"
            ]
        );

        // Two capstones and a non-last capstone are errors.
        let bad_text = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "m.1"
title = "One"
module = "m"
[[node]]
id = "m.2"
title = "CapA"
module = "m"
capstone = true
covers = { "m.1" = 0.6, "m.3" = 0.6, "m.4" = 0.6 }
[[node]]
id = "m.3"
title = "Three"
module = "m"
[[node]]
id = "m.4"
title = "CapB"
module = "m"
capstone = true
covers = { "m.1" = 0.6, "m.2" = 0.6, "m.3" = 0.6 }
"#;
        let bad = lint_text(bad_text);
        assert!(
            bad.errors
                .iter()
                .any(|e| e.contains("more than one capstone")),
            "{:?}",
            bad.errors
        );
        assert!(
            bad.errors
                .iter()
                .any(|e| e.contains("must be the last node")),
            "{:?}",
            bad.errors
        );
    }
}
