//! A topic's prerequisite graph in `graph.toml`, and the checks `opsi graph lint` runs on it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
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
}

/// The vault-wide key of a node: `topic/id`. A reference with a slash already names its topic.
pub fn node_key(topic: &str, reference: &str) -> String {
    if reference.contains('/') {
        reference.to_string()
    } else {
        format!("{topic}/{reference}")
    }
}

/// Checks one topic's graph. `known` holds the keys of every node in the vault, so that
/// references into other topics can be checked too.
pub fn lint(topic: &str, graph: &Graph, known: &BTreeSet<String>) -> Lint {
    let mut lint = Lint::default();

    let mut module_ids = BTreeSet::new();
    for module in &graph.modules {
        if !module_ids.insert(module.id.as_str()) {
            lint.errors
                .push(format!("duplicate module id {}", module.id));
        }
    }
    let mut node_ids = BTreeSet::new();
    for node in &graph.nodes {
        if !node_ids.insert(node.id.as_str()) {
            lint.errors.push(format!("duplicate node id {}", node.id));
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
            if !known.contains(&node_key(topic, required)) {
                lint.errors
                    .push(format!("node {} requires unknown node {required}", node.id));
            }
        }
        for (covered, weight) in &node.covers {
            if !known.contains(&node_key(topic, covered)) {
                lint.errors
                    .push(format!("node {} covers unknown node {covered}", node.id));
            }
            if !(0.0..=1.0).contains(weight) {
                lint.errors.push(format!(
                    "node {} covers {covered} with weight {weight}, outside 0-1",
                    node.id
                ));
            }
        }
        let needs_cmd = matches!(node.check, Check::Sim | Check::Code | Check::Build);
        if needs_cmd && node.check_cmd.is_none() {
            lint.warnings.push(format!(
                "node {} has a {} check but no check_cmd",
                node.id,
                node.check.name()
            ));
        }
    }

    for node in &graph.nodes {
        for covered in node.covers.keys() {
            let Some(other) = graph.node(covered) else {
                continue;
            };
            if node.id < other.id && other.covers.contains_key(&node.id) {
                lint.warnings.push(format!(
                    "nodes {} and {} cover each other; a review of either can stand in for \
                     both, so keep the cover one way",
                    node.id, other.id
                ));
            }
        }
    }

    if let Some(cycle) = find_cycle(graph) {
        lint.errors
            .push(format!("cycle in requires: {}", cycle.join(" -> ")));
    }

    for module in &graph.modules {
        let count = graph.module_nodes(&module.id).len();
        if !(4..=10).contains(&count) {
            lint.warnings.push(format!(
                "module {} has {count} nodes; 4 to 10 keeps a module teachable",
                module.id
            ));
        }
    }

    lint
}

#[derive(Clone, Copy, PartialEq)]
enum Visit {
    InProgress,
    Done,
}

/// Finds a cycle among the `requires` edges that stay inside this topic.
fn find_cycle(graph: &Graph) -> Option<Vec<String>> {
    let mut visits: HashMap<&str, Visit> = HashMap::new();
    for node in &graph.nodes {
        let mut path = Vec::new();
        if let Some(cycle) = visit(graph, &node.id, &mut visits, &mut path) {
            return Some(cycle);
        }
    }
    None
}

fn visit<'a>(
    graph: &'a Graph,
    id: &'a str,
    visits: &mut HashMap<&'a str, Visit>,
    path: &mut Vec<&'a str>,
) -> Option<Vec<String>> {
    match visits.get(id) {
        Some(Visit::Done) => return None,
        Some(Visit::InProgress) => {
            let start = path.iter().position(|step| *step == id).unwrap_or(0);
            let mut cycle: Vec<String> = Vec::new();
            for step in &path[start..] {
                cycle.push(step.to_string());
            }
            cycle.push(id.to_string());
            return Some(cycle);
        }
        None => {}
    }
    let node = graph.node(id)?;
    visits.insert(id, Visit::InProgress);
    path.push(id);
    for required in &node.requires {
        if required.contains('/') {
            continue;
        }
        if let Some(cycle) = visit(graph, required, visits, path) {
            return Some(cycle);
        }
    }
    path.pop();
    visits.insert(id, Visit::Done);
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
        let graph: Graph = toml::from_str(text).unwrap();
        let mut known = BTreeSet::new();
        for node in &graph.nodes {
            known.insert(node_key("t", &node.id));
        }
        known.insert("other/x1".to_string());
        lint("t", &graph, &known)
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
    fn nodes_that_cover_each_other_are_a_warning() {
        let mut text = module("a", 2);
        text.push_str("[[node]]\nid = \"a.3\"\ntitle = \"T\"\nmodule = \"a\"\n");
        text.push_str("covers = { \"a.4\" = 0.5, \"a.1\" = 0.2 }\n");
        text.push_str("[[node]]\nid = \"a.4\"\ntitle = \"T\"\nmodule = \"a\"\n");
        text.push_str("covers = { \"a.3\" = 0.3 }\n");
        let lint = lint_text(&text);
        assert!(lint.errors.is_empty(), "{:?}", lint.errors);
        assert_eq!(
            lint.warnings,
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
}
