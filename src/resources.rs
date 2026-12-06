//! A topic's `resources.md`: the sources scouts list under one heading per node.

use anyhow::{Context, Result};
use serde::Serialize;

use crate::graph::{Graph, node_key};
use crate::vault::Topic;

#[derive(Debug, PartialEq, Serialize)]
pub struct Section {
    /// The vault-wide key, like `rust/r1.3`.
    pub node: String,
    /// From the graph, not from the heading.
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    /// The bullet up to its first link.
    pub text: String,
    pub url: Option<String>,
    /// What follows the link, like `Free. Checked 2026-11-12.`
    pub note: Option<String>,
}

/// The heading ids in the file, in file order, each with its bullets.
pub fn parse(text: &str) -> Vec<(String, Vec<Item>)> {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let id = heading.split_whitespace().next().unwrap_or("");
            sections.push((id.to_string(), Vec::new()));
            continue;
        }
        let Some((_, bullets)) = sections.last_mut() else {
            continue;
        };
        let trimmed = line.trim();
        if let Some(bullet) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            && !line.starts_with(char::is_whitespace)
        {
            bullets.push(bullet.trim().to_string());
        } else if !trimmed.is_empty()
            && line.starts_with(char::is_whitespace)
            && let Some(last) = bullets.last_mut()
        {
            last.push(' ');
            last.push_str(trimmed);
        }
    }
    let mut parsed = Vec::new();
    for (id, bullets) in sections {
        parsed.push((id, bullets.iter().map(|bullet| item(bullet)).collect()));
    }
    parsed
}

fn item(bullet: &str) -> Item {
    let start = match (bullet.find("https://"), bullet.find("http://")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let Some(start) = start else {
        return Item {
            text: trim_end_punctuation(bullet).to_string(),
            url: None,
            note: None,
        };
    };
    let rest = &bullet[start..];
    let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let url = trim_url(&rest[..token_end]);
    let after =
        rest[url.len()..].trim_start_matches(|c: char| c.is_whitespace() || ".,;:".contains(c));
    let note = if after.is_empty() {
        None
    } else {
        Some(after.to_string())
    };
    Item {
        text: trim_end_punctuation(&bullet[..start]).to_string(),
        url: Some(url.to_string()),
        note,
    }
}

fn trim_end_punctuation(text: &str) -> &str {
    text.trim_end_matches(|c: char| c.is_whitespace() || ".,;:".contains(c))
}

/// Drops sentence punctuation after a link, and a closing parenthesis the link did not open.
fn trim_url(token: &str) -> &str {
    let mut url = token;
    loop {
        let trimmed = url.trim_end_matches(|c: char| ".,;:!?".contains(c));
        let unbalanced =
            trimmed.ends_with(')') && trimmed.matches(')').count() > trimmed.matches('(').count();
        url = if unbalanced {
            &trimmed[..trimmed.len() - 1]
        } else {
            trimmed
        };
        if url.len() == trimmed.len() {
            return url;
        }
    }
}

/// Sections for the nodes of the graph, in graph order. Headings that name no node are left
/// out. With `only`, that one node, with no items when the file has no section for it.
pub fn sections(topic: &str, graph: &Graph, text: &str, only: Option<&str>) -> Vec<Section> {
    let parsed = parse(text);
    let mut sections = Vec::new();
    for node in &graph.nodes {
        if only.is_some_and(|id| id != node.id) {
            continue;
        }
        let mut items = Vec::new();
        let mut found = false;
        for (id, section_items) in &parsed {
            if heading_names(topic, id, &node.id) {
                found = true;
                items.extend(section_items.iter().cloned());
            }
        }
        if found || only.is_some() {
            sections.push(Section {
                node: node_key(topic, &node.id),
                title: node.title.clone(),
                items,
            });
        }
    }
    sections
}

fn heading_names(topic: &str, heading: &str, node: &str) -> bool {
    heading == node || node_key(topic, heading) == node_key(topic, node)
}

/// Heading ids that name neither a node nor a module of the graph.
pub fn unknown_headings(topic: &str, graph: &Graph, text: &str) -> Vec<String> {
    let mut unknown = Vec::new();
    for (id, _) in parse(text) {
        let names_node = graph
            .nodes
            .iter()
            .any(|node| heading_names(topic, &id, &node.id));
        let names_module = graph.modules.iter().any(|module| module.id == id);
        if !names_node && !names_module && !unknown.contains(&id) {
            unknown.push(id);
        }
    }
    unknown
}

/// The text of `resources.md`, or nothing when the topic has none.
pub fn read(topic: &Topic) -> Result<String> {
    let path = topic.dir.join("resources.md");
    if !path.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
}

pub fn text(sections: &[Section]) -> String {
    if sections.is_empty() {
        return "No resources listed.\n".to_string();
    }
    let mut out = String::new();
    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{} {}\n", section.node, section.title));
        if section.items.is_empty() {
            out.push_str("  no resources listed\n");
        }
        for item in &section.items {
            out.push_str(&format!("  {}\n", item.text));
            let mut detail = Vec::new();
            if let Some(url) = &item.url {
                detail.push(url.as_str());
            }
            if let Some(note) = &item.note {
                detail.push(note.as_str());
            }
            if !detail.is_empty() {
                out.push_str(&format!("    {}\n", detail.join("  ")));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAPH: &str = r#"
[[module]]
id = "r1"
title = "Ownership"

[[module]]
id = "r2"
title = "Data and errors"

[[node]]
id = "r1.1"
title = "Ownership and moves"
module = "r1"

[[node]]
id = "r1.3"
title = "Fixing borrow-checker errors"
module = "r1"

[[node]]
id = "r1.4"
title = "Slices"
module = "r1"
"#;

    const FILE: &str = "# Resources

- Book: The Rust Programming Language. https://doc.rust-lang.org/book/

## r1.3 Borrow errors, as the scout titled it
- Brown, 4.3 Fixing Ownership Errors (moving out of a collection). https://rust-book.cs.brown.edu/ch04-03.html. Free. Checked 2026-11-12.
- Wikipedia, Borrow (programming). https://en.wikipedia.org/wiki/Borrow_(programming). Free.
- A talk with no link, from memory.

## r1.1 Ownership and moves
- docs.rs pages. https://docs.rs/anyhow/, https://docs.rs/thiserror/. Free.
- A bullet written over two lines
  https://example.com/two-lines

## r2 Data and errors (module)
- CR, 30 Error Handling. https://google.github.io/comprehensive-rust/error-handling.html. Free.

## r9.9 A node that is gone
- Old. http://example.com/old
";

    fn graph() -> Graph {
        toml::from_str(GRAPH).unwrap()
    }

    #[test]
    fn a_bullet_splits_at_its_first_link() {
        let sections = sections("rust", &graph(), FILE, Some("r1.3"));
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].node, "rust/r1.3");
        assert_eq!(sections[0].title, "Fixing borrow-checker errors");
        let items = &sections[0].items;
        assert_eq!(
            items[0],
            Item {
                text: "Brown, 4.3 Fixing Ownership Errors (moving out of a collection)".to_string(),
                url: Some("https://rust-book.cs.brown.edu/ch04-03.html".to_string()),
                note: Some("Free. Checked 2026-11-12.".to_string()),
            }
        );
        assert_eq!(items[1].text, "Wikipedia, Borrow (programming)");
        assert_eq!(
            items[1].url.as_deref(),
            Some("https://en.wikipedia.org/wiki/Borrow_(programming)")
        );
        assert_eq!(items[1].note.as_deref(), Some("Free."));
        assert_eq!(
            items[2],
            Item {
                text: "A talk with no link, from memory".to_string(),
                url: None,
                note: None,
            }
        );
    }

    #[test]
    fn every_section_comes_in_graph_order_and_unknown_headings_are_skipped() {
        let sections = sections("rust", &graph(), FILE, None);
        let nodes: Vec<&str> = sections.iter().map(|s| s.node.as_str()).collect();
        assert_eq!(nodes, vec!["rust/r1.1", "rust/r1.3"]);
        let first = &sections[0].items;
        assert_eq!(first[0].url.as_deref(), Some("https://docs.rs/anyhow/"));
        assert_eq!(
            first[0].note.as_deref(),
            Some("https://docs.rs/thiserror/. Free.")
        );
        assert_eq!(first[1].text, "A bullet written over two lines");
        assert_eq!(
            first[1].url.as_deref(),
            Some("https://example.com/two-lines")
        );
        assert_eq!(first[1].note, None);
    }

    #[test]
    fn a_node_without_a_section_has_no_items() {
        let sections = sections("rust", &graph(), FILE, Some("r1.4"));
        assert_eq!(sections.len(), 1);
        assert!(sections[0].items.is_empty());
        assert!(super::sections("rust", &graph(), "", None).is_empty());
        assert_eq!(text(&sections), "rust/r1.4 Slices\n  no resources listed\n");
    }

    #[test]
    fn headings_that_name_neither_node_nor_module_are_unknown() {
        assert_eq!(unknown_headings("rust", &graph(), FILE), vec!["r9.9"]);
    }

    #[test]
    fn text_puts_the_link_and_note_beneath_the_source() {
        let sections = sections("rust", &graph(), FILE, Some("r1.3"));
        let text = text(&sections[..1]);
        assert!(
            text.starts_with(
                "rust/r1.3 Fixing borrow-checker errors\n  Brown, 4.3 Fixing Ownership Errors (moving out of a collection)\n    https://rust-book.cs.brown.edu/ch04-03.html  Free. Checked 2026-11-12.\n"
            ),
            "{text}"
        );
        assert_eq!(super::text(&[]), "No resources listed.\n");
    }

    #[test]
    fn a_section_above_the_template_comment_keeps_its_own_lines() {
        const TEMPLATE: &str = include_str!("../templates/topic/resources.md");
        assert!(parse(TEMPLATE).is_empty());
        assert!(unknown_headings("rust", &graph(), TEMPLATE).is_empty());

        let with_section_above = format!(
            "## r1.1 Ownership and moves\n- Book 4.1. https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html. Free.\n\n{TEMPLATE}"
        );
        let parsed = sections("rust", &graph(), &with_section_above, None);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].node, "rust/r1.1");
        assert_eq!(
            parsed[0].items,
            vec![Item {
                text: "Book 4.1".to_string(),
                url: Some(
                    "https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html".to_string()
                ),
                note: Some("Free.".to_string()),
            }]
        );
        assert!(unknown_headings("rust", &graph(), &with_section_above).is_empty());
    }
}
