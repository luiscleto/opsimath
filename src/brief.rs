//! `opsi brief <topic> [node...]`: one read-only tutor briefing with exam isolation.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Result, bail};
use serde::Serialize;

use crate::appeal;
use crate::clock::Time;
use crate::config::Config;
use crate::graph::{self, node_key};
use crate::lab;
use crate::note;
use crate::pace;
use crate::plan::{self, Taken};
use crate::resources;
use crate::state::{Freshness, State, level_words};
use crate::vault::{RESUME_TEMPLATE, Topic, Vault};

#[derive(Debug, Serialize)]
pub struct Brief {
    pub topic: String,
    pub topic_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub constraints: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resume: Vec<String>,
    pub lessons: Vec<LessonBrief>,
}

#[derive(Debug, Serialize)]
pub struct LessonBrief {
    pub node: String,
    pub id: String,
    pub title: String,
    pub module: String,
    pub module_title: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capstone: bool,
    pub level: u8,
    pub state: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub provisional: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness: Option<Freshness>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub recap: bool,
    pub estimate_minutes: u32,
    pub spent_minutes: u32,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub unmeasured_sittings: u32,
    pub has_lab: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_check: Option<CheckSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_exam: Option<ExamSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<resources::Item>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub misconceptions: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub foundations: Vec<FoundationBrief>,
}

#[derive(Debug, Serialize)]
pub struct CheckSummary {
    pub at: String,
    pub passed: bool,
    pub assisted: bool,
}

#[derive(Debug, Serialize)]
pub struct ExamSummary {
    pub kind: &'static str,
    pub passed: bool,
    pub date: String,
}

#[derive(Debug, Serialize)]
pub struct FoundationBrief {
    pub node: String,
    pub title: String,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_weight: Option<f64>,
    pub level: u8,
    pub state: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub provisional: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness: Option<Freshness>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub absorbed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_exam: Option<ExamSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub misconceptions: Vec<String>,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// Builds a tutor briefing for `topic_name` and `node_ids` (or the subject's current focus
/// when `node_ids` is empty). Never reads examiner session notes, past exam questions, lab
/// checker source, or unrelated due reviews.
pub fn build(
    vault: &Vault,
    topics: &[Topic],
    state: &State,
    config: &Config,
    now: Time,
    topic_name: &str,
    node_ids: &[String],
) -> Result<Brief> {
    let Some(topic) = topics.iter().find(|t| t.name == topic_name) else {
        bail!("no subject {topic_name:?} in this vault; `opsi map` lists the subjects");
    };
    let target_ids: Vec<String> = if node_ids.is_empty() {
        let Some(focus) = plan::focus(std::slice::from_ref(topic), state, config) else {
            bail!(
                "subject {topic_name} has no open focus lesson; name one or more lessons: \
                 `opsi brief {topic_name} <node>...`"
            );
        };
        let key = focus.node();
        let id = key.split_once('/').map_or(key, |(_, id)| id);
        vec![id.to_string()]
    } else {
        let mut unique = Vec::new();
        for id in node_ids {
            if topic.graph.node(id).is_none() {
                bail!(
                    "subject {topic_name} has no lesson {id:?}; `opsi map {topic_name}` lists \
                     its lessons"
                );
            }
            if !unique.contains(id) {
                unique.push(id.clone());
            }
        }
        unique
    };

    let target_keys: Vec<String> = target_ids
        .iter()
        .map(|id| node_key(topic_name, id))
        .collect();
    let taken = pace::taken(vault, topics, &target_keys, now).unwrap_or_default();
    let resources_text = resources::read(topic).unwrap_or_default();
    let (goal, background, constraints, drawing) = read_brief_sections(&topic.dir.join("brief.md"));
    let resume = read_resume(&topic.dir.join("resume.md"));
    let single_lesson = target_ids.len() == 1;

    let mut lessons = Vec::new();
    for id in &target_ids {
        let node = topic.graph.node(id).expect("validated node");
        let key = node_key(topic_name, id);
        let node_state = state.node(&key).cloned().unwrap_or_default();
        let module_title = topic
            .graph
            .modules
            .iter()
            .find(|m| m.id == node.module)
            .map_or_else(|| node.module.clone(), |m| m.title.clone());
        let estimate_minutes = node.minutes.unwrap_or(config.schedule.lesson_minutes);
        let measured = taken.get(&key).copied().unwrap_or(Taken::default());
        let has_lab = lab::has_lab(topic, node);
        let last_check = lab::last(&vault.root, topic_name, id)
            .ok()
            .flatten()
            .map(|c| CheckSummary {
                at: c
                    .at
                    .with_timezone(now.offset())
                    .format("%Y-%m-%d %H:%M")
                    .to_string(),
                passed: c.passed,
                assisted: c.assisted,
            });
        let last_exam = last_exam_summary(topic, id, now);
        let items = resources::sections(topic_name, &topic.graph, &resources_text, Some(id))
            .into_iter()
            .next()
            .map(|s| s.items)
            .unwrap_or_default();
        let misconceptions = read_misconceptions(&topic.dir, topic_name, id);

        let foundations = if single_lesson {
            let unheld = crate::vault::unheld(topics, now);
            let absorbed_set: BTreeSet<String> = plan::absorbed_foundations(&unheld, state, &key)
                .into_iter()
                .collect();
            let mut list = Vec::new();
            for foundation in graph::foundations(topic_name, node) {
                let Some((f_topic, f_node)) = plan::find_node(topics, &foundation.key) else {
                    continue;
                };
                let f_state = state.node(&foundation.key).cloned().unwrap_or_default();
                let f_misc = read_misconceptions(&f_topic.dir, &f_topic.name, &f_node.id);
                let f_exam = last_exam_summary(f_topic, &f_node.id, now);
                list.push(FoundationBrief {
                    node: foundation.key.clone(),
                    title: f_node.title.clone(),
                    required: foundation.required,
                    cover_weight: foundation.cover_weight,
                    level: f_state.level,
                    state: level_words(f_state.level),
                    provisional: f_state.progress.provisional,
                    freshness: f_state.freshness,
                    absorbed: !f_state.progress.provisional
                        && absorbed_set.contains(&foundation.key),
                    last_exam: f_exam,
                    misconceptions: f_misc,
                });
            }
            // Show absorbed foundations first, then required, then cover weight.
            list.sort_by(|a, b| {
                b.absorbed
                    .cmp(&a.absorbed)
                    .then_with(|| b.required.cmp(&a.required))
                    .then_with(|| {
                        b.cover_weight
                            .unwrap_or(0.0)
                            .total_cmp(&a.cover_weight.unwrap_or(0.0))
                    })
                    .then_with(|| a.node.cmp(&b.node))
            });
            list
        } else {
            Vec::new()
        };

        lessons.push(LessonBrief {
            node: key,
            id: id.clone(),
            title: node.title.clone(),
            module: node.module.clone(),
            module_title,
            capstone: node.capstone,
            level: node_state.level,
            state: level_words(node_state.level),
            provisional: node_state.progress.provisional,
            freshness: node_state.freshness,
            recap: node_state.needs_recap() || node_state.level >= 3,
            estimate_minutes,
            spent_minutes: measured.in_all,
            unmeasured_sittings: measured.unmeasured,
            has_lab,
            last_check,
            last_exam,
            resources: items,
            misconceptions,
            foundations,
        });
    }

    Ok(Brief {
        topic: topic.name.clone(),
        topic_title: topic.title().to_string(),
        goal,
        background,
        constraints,
        drawing,
        resume,
        lessons,
    })
}

/// Renders `brief` as plain text for a tutor sitting.
pub fn text(brief: &Brief) -> String {
    let mut out = String::new();
    let subject = if brief.topic_title == brief.topic {
        brief.topic.clone()
    } else {
        format!("{} ({})", brief.topic_title, brief.topic)
    };
    out.push_str(&format!("Brief: {subject}\n"));
    if let Some(goal) = &brief.goal {
        out.push_str(&format!("\nGoal\n  {}\n", indent_rest(goal)));
    }
    if let Some(background) = &brief.background {
        out.push_str(&format!("\nBackground\n  {}\n", indent_rest(background)));
    }
    if let Some(constraints) = &brief.constraints {
        out.push_str(&format!("\nConstraints\n  {}\n", indent_rest(constraints)));
    }
    if let Some(drawing) = &brief.drawing {
        out.push_str(&format!("\nDrawing\n  {}\n", indent_rest(drawing)));
    }
    if !brief.resume.is_empty() {
        out.push_str("\nResume\n");
        for line in &brief.resume {
            out.push_str(&format!("  {line}\n"));
        }
    }

    for lesson in &brief.lessons {
        out.push_str(&format!(
            "\nLesson: {} {} (part {}: {})\n",
            lesson.node, lesson.title, lesson.module, lesson.module_title
        ));
        let mut status = format!("  Status: {}", lesson.state);
        if lesson.capstone {
            status.push_str(", part project");
        }
        if lesson.provisional {
            status.push_str(", placed, unconfirmed");
        }
        if let Some(freshness) = lesson.freshness {
            status.push_str(&format!(", {}", freshness.word()));
        }
        if lesson.recap {
            status.push_str(", recap");
        }
        out.push_str(&status);
        out.push('\n');

        let mut time = format!(
            "  Time: {} min spent / {} min estimate",
            lesson.spent_minutes, lesson.estimate_minutes
        );
        if lesson.unmeasured_sittings > 0 {
            time.push_str(&format!(
                " ({} unmeasured)",
                crate::render::count(lesson.unmeasured_sittings as usize, "sitting")
            ));
        }
        out.push_str(&time);
        out.push('\n');

        if lesson.has_lab {
            match &lesson.last_check {
                Some(check) => {
                    let verdict = if check.passed { "passed" } else { "failed" };
                    let help = if check.assisted { ", assisted" } else { "" };
                    out.push_str(&format!(
                        "  Lab: yes (last check {verdict}{help} on {})\n",
                        check.at
                    ));
                }
                None => out.push_str("  Lab: yes (no check yet)\n"),
            }
        } else {
            out.push_str("  Lab: no\n");
        }

        if let Some(exam) = &lesson.last_exam {
            let verdict = if exam.passed { "passed" } else { "missed" };
            out.push_str(&format!(
                "  Last check: {} {verdict} on {}\n",
                exam.kind, exam.date
            ));
        }

        if !lesson.resources.is_empty() {
            out.push_str("  Resources:\n");
            for item in &lesson.resources {
                let mut line = format!("    - {}", item.text);
                if let Some(url) = &item.url {
                    line.push_str(&format!(" ({url})"));
                }
                if let Some(note) = &item.note {
                    line.push_str(&format!(" — {note}"));
                }
                out.push_str(&line);
                out.push('\n');
            }
        }

        if !lesson.misconceptions.is_empty() {
            out.push_str("  Misconceptions:\n");
            for line in &lesson.misconceptions {
                out.push_str(&format!("    {line}\n"));
            }
        }

        if !lesson.foundations.is_empty() {
            out.push_str("  Foundations:\n");
            for f in &lesson.foundations {
                let mut rel = Vec::new();
                if f.required {
                    rel.push("requires".to_string());
                }
                if let Some(w) = f.cover_weight {
                    rel.push(format!("covers {w:.1}"));
                }
                let mut line = format!(
                    "    - {} {} [{}]: {}",
                    f.node,
                    f.title,
                    rel.join(", "),
                    f.state
                );
                if f.provisional {
                    line.push_str(", placed, unconfirmed");
                }
                if let Some(freshness) = f.freshness {
                    line.push_str(&format!(", {}", freshness.word()));
                }
                if f.absorbed {
                    line.push_str(" — check cold first");
                }
                if let Some(exam) = &f.last_exam {
                    let verdict = if exam.passed { "passed" } else { "missed" };
                    line.push_str(&format!(" (last {} {verdict} {})", exam.kind, exam.date));
                }
                out.push_str(&line);
                out.push('\n');
                for misc in &f.misconceptions {
                    out.push_str(&format!("      misconception: {misc}\n"));
                }
            }
        }
    }
    out
}

fn indent_rest(text: &str) -> String {
    text.lines().collect::<Vec<_>>().join("\n  ")
}

/// Last counted exam verdict and date on `node_id`, omitting question text and examiner notes.
fn last_exam_summary(topic: &Topic, node_id: &str, now: Time) -> Option<ExamSummary> {
    let rulings = appeal::rulings(&topic.records);
    let latest = topic
        .records
        .iter()
        .filter(|r| r.node == node_id && r.kind.is_exam())
        .filter_map(|r| appeal::as_counted(r, &rulings))
        .max_by_key(|r| r.ts)?;
    Some(ExamSummary {
        kind: latest.kind.word(),
        passed: latest.passed(),
        date: latest
            .ts
            .with_timezone(now.offset())
            .format("%Y-%m-%d")
            .to_string(),
    })
}

/// Extracts `## Goal`, `## Background` / `## Starting point`, `## Constraints` and `## Drawing`
/// from `<topic>/brief.md`, skipping template placeholders.
fn read_brief_sections(
    path: &Path,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (None, None, None, None);
    };
    let mut section = "";
    let mut goal = Vec::new();
    let mut background = Vec::new();
    let mut constraints = Vec::new();
    let mut drawing = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            section = heading.trim();
            continue;
        }
        if line.starts_with("# ") {
            section = "";
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match section.to_ascii_lowercase().as_str() {
            "goal" => goal.push(trimmed),
            "background" | "starting point" => background.push(trimmed),
            "constraints" => constraints.push(trimmed),
            "drawing" => drawing.push(trimmed),
            _ => {}
        }
    }
    let clean = |lines: Vec<&str>, placeholder: &str| {
        let joined = lines.join("\n");
        if joined.is_empty() || joined == placeholder {
            None
        } else {
            Some(joined)
        }
    };
    (
        clean(goal, "What they want to be able to do when they finish."),
        clean(background, "What they already know, and how they know it."),
        clean(
            constraints,
            "Time per week, deadlines, tools they must use.",
        ),
        clean(drawing, ""),
    )
}

fn read_resume(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    if text.trim() == RESUME_TEMPLATE.trim() {
        return Vec::new();
    }
    note::resume_lines(&text)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// Lines in `<topic>/misconceptions.md` belonging to `node_id`.
fn read_misconceptions(topic_dir: &Path, topic_name: &str, node_id: &str) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(topic_dir.join("misconceptions.md")) else {
        return Vec::new();
    };
    let full = node_key(topic_name, node_id);
    let mut found = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        else {
            continue;
        };
        let Some((head, _)) = rest.split_once(':') else {
            continue;
        };
        let tokens: Vec<&str> = head.split_whitespace().collect();
        let matches = match tokens.as_slice() {
            [id] => *id == node_id || *id == full,
            [_, id] => *id == node_id || *id == full,
            _ => false,
        };
        if matches {
            found.push(trimmed.to_string());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::{Grade, Grader, Kind, Record};
    use crate::state;
    use chrono::DateTime;

    fn at(ts: &str) -> Time {
        DateTime::parse_from_rfc3339(ts).unwrap()
    }

    fn rec(ts: &str, node: &str, kind: Kind, grade: Option<Grade>) -> Record {
        Record {
            ts: at(ts),
            node: node.to_string(),
            kind,
            grade,
            level: None,
            assisted: false,
            grader: Grader::Examiner,
            session: "s1".to_string(),
            role: Some("examiner".to_string()),
            question: Some("SECRET EXAM QUESTION".to_string()),
            note: Some("SECRET EXAM RUBRIC".to_string()),
            of: None,
            ruling: None,
            struck: None,
            message: None,
            since: None,
            until: None,
            run: None,
        }
    }

    #[test]
    fn brief_includes_foundations_and_excludes_exam_secrets_checker_and_unrelated_due() {
        let dir = tempfile::tempdir().unwrap();
        crate::vault::init(dir.path()).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault.create_topic("rust", Some("Rust")).unwrap();
        let topic_dir = dir.path().join("rust");
        std::fs::write(
            topic_dir.join("graph.toml"),
            r#"
title = "Rust"
[[module]]
id = "r1"
title = "Ownership"
[[node]]
id = "r1.1"
title = "Moves"
module = "r1"
[[node]]
id = "r1.2"
title = "Placed"
module = "r1"
[[node]]
id = "r1.3"
title = "Unrelated"
module = "r1"
[[node]]
id = "r1.4"
title = "Borrowing"
module = "r1"
requires = ["r1.1", "r1.2"]
check = "code"
check_cmd = "sh check.sh"
"#,
        )
        .unwrap();
        std::fs::write(
            topic_dir.join("brief.md"),
            "# Brief\n\n## Goal\nBuild CLI tools in Rust.\n\n## Constraints\n45 minutes a day.\n",
        )
        .unwrap();
        std::fs::write(
            topic_dir.join("resume.md"),
            "# Resume\n\nFinished Moves; next up is Borrowing.\n",
        )
        .unwrap();
        std::fs::write(
            topic_dir.join("resources.md"),
            "# Resources\n\n## r1.4 Borrowing\n- The Rust Book 4.2 https://doc.rust-lang.org/book/ch04-02.html\n",
        )
        .unwrap();
        std::fs::write(
            topic_dir.join("misconceptions.md"),
            "# Misconceptions\n\n\
             - 2026-11-05 r1.1: \"thought Copy applied to String\"\n\
             - 2026-11-06 r1.4: \"confused &mut with mut binding\"\n",
        )
        .unwrap();
        // Examiner session note and lab checker source that must NEVER appear in brief.
        std::fs::write(
            topic_dir.join("sessions/2026-11-05-examiner-r1.1-e1.md"),
            "EXAMINER_SECRET_NOTE_DO_NOT_LEAK\n",
        )
        .unwrap();
        let lab_dir = topic_dir.join("labs/r1.4");
        std::fs::create_dir_all(&lab_dir).unwrap();
        std::fs::write(lab_dir.join("README.md"), "# Lab task\n").unwrap();
        std::fs::write(lab_dir.join("check.sh"), "echo CHECKER_SOURCE_SECRET\n").unwrap();

        let mut records = Vec::new();
        // r1.1 confirmed and due -> absorbed foundation.
        let mut ov = rec("2026-11-01T09:00:00+00:00", "r1.1", Kind::Override, None);
        ov.level = Some(4);
        ov.note = Some("done".to_string());
        records.push(ov);
        records.push(rec(
            "2026-11-02T09:00:00+00:00",
            "r1.1",
            Kind::Gate,
            Some(Grade::Good),
        ));
        // r1.2 provisional and due -> shown for awareness only, NEVER absorbed.
        let mut diag = rec("2026-11-01T09:00:00+00:00", "r1.2", Kind::Diagnostic, None);
        diag.level = Some(4);
        records.push(diag);
        // r1.3 unrelated due node -> must not appear.
        let mut ov3 = rec("2026-11-01T09:00:00+00:00", "r1.3", Kind::Override, None);
        ov3.level = Some(4);
        ov3.note = Some("done".to_string());
        records.push(ov3);

        for r in &records {
            crate::evidence::append(&topic_dir.join("log.jsonl"), r).unwrap();
        }
        let topics = vault.load_topics().unwrap();
        let now = at("2026-11-25T12:00:00+00:00");
        let state = state::derive(&topics, &vault.config, now);
        let brief = build(
            &vault,
            &topics,
            &state,
            &vault.config,
            now,
            "rust",
            &["r1.4".to_string()],
        )
        .unwrap();

        assert_eq!(brief.goal.as_deref(), Some("Build CLI tools in Rust."));
        assert_eq!(brief.constraints.as_deref(), Some("45 minutes a day."));
        assert_eq!(brief.resume, vec!["Finished Moves; next up is Borrowing."]);
        assert_eq!(brief.lessons.len(), 1);
        let lesson = &brief.lessons[0];
        assert!(lesson.has_lab);
        assert_eq!(lesson.resources.len(), 1);
        assert_eq!(lesson.misconceptions.len(), 1);
        assert_eq!(lesson.foundations.len(), 2);

        let f1 = lesson
            .foundations
            .iter()
            .find(|f| f.node == "rust/r1.1")
            .unwrap();
        assert!(f1.absorbed, "due non-provisional foundation is absorbed");
        assert_eq!(f1.misconceptions.len(), 1);
        let exam = f1.last_exam.as_ref().unwrap();
        assert_eq!(exam.kind, "exam");
        assert!(exam.passed);
        assert_eq!(exam.date, "2026-11-02");

        let f2 = lesson
            .foundations
            .iter()
            .find(|f| f.node == "rust/r1.2")
            .unwrap();
        assert!(f2.provisional);
        assert!(!f2.absorbed, "provisional foundation is never absorbed");

        let rendered = text(&brief);
        let json = serde_json::to_string(&brief).unwrap();
        for forbidden in [
            "EXAMINER_SECRET_NOTE_DO_NOT_LEAK",
            "SECRET EXAM QUESTION",
            "SECRET EXAM RUBRIC",
            "CHECKER_SOURCE_SECRET",
            "r1.3",
            "Unrelated",
        ] {
            assert!(
                !rendered.contains(forbidden),
                "leaked {forbidden} in text:\n{rendered}"
            );
            assert!(
                !json.contains(forbidden),
                "leaked {forbidden} in json:\n{json}"
            );
        }
        assert!(rendered.contains("check cold first"), "{rendered}");
        assert!(rendered.contains("placed, unconfirmed"), "{rendered}");
    }

    #[test]
    fn brief_supports_multiple_nodes_for_a_review_lesson() {
        let dir = tempfile::tempdir().unwrap();
        crate::vault::init(dir.path()).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault.create_topic("rust", Some("Rust")).unwrap();
        std::fs::write(
            dir.path().join("rust/graph.toml"),
            r#"
[[module]]
id = "r1"
title = "Ownership"
[[node]]
id = "r1.1"
title = "Moves"
module = "r1"
[[node]]
id = "r1.2"
title = "Borrowing"
module = "r1"
"#,
        )
        .unwrap();
        let topics = vault.load_topics().unwrap();
        let now = at("2026-11-25T12:00:00+00:00");
        let state = state::derive(&topics, &vault.config, now);
        let brief = build(
            &vault,
            &topics,
            &state,
            &vault.config,
            now,
            "rust",
            &["r1.1".to_string(), "r1.2".to_string()],
        )
        .unwrap();
        assert_eq!(brief.lessons.len(), 2);
        assert_eq!(brief.lessons[0].id, "r1.1");
        assert_eq!(brief.lessons[1].id, "r1.2");
    }

    #[test]
    fn brief_does_not_absorb_due_foundations_in_held_subjects() {
        let dir = tempfile::tempdir().unwrap();
        crate::vault::init(dir.path()).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault.create_topic("a", Some("Topic A")).unwrap();
        vault.create_topic("b", Some("Topic B")).unwrap();
        std::fs::write(
            dir.path().join("a/graph.toml"),
            r#"
hold = {}
[[module]]
id = "m1"
title = "M1"
[[node]]
id = "a1"
title = "A1"
module = "m1"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("b/graph.toml"),
            r#"
[[module]]
id = "m1"
title = "M1"
[[node]]
id = "b1"
title = "B1"
module = "m1"
requires = ["a/a1"]
"#,
        )
        .unwrap();
        let ov = Record {
            ts: at("2026-11-01T09:00:00+00:00"),
            node: "a1".to_string(),
            kind: Kind::Override,
            grade: None,
            level: Some(4),
            assisted: false,
            grader: Grader::Learner,
            session: "manual".to_string(),
            role: None,
            question: None,
            note: Some("done".to_string()),
            of: None,
            ruling: None,
            struck: None,
            message: None,
            since: None,
            until: None,
            run: None,
        };
        crate::evidence::append(&dir.path().join("a/log.jsonl"), &ov).unwrap();
        let topics = vault.load_topics().unwrap();
        let now = at("2026-11-20T09:00:00+00:00");
        let state = state::derive(&topics, &vault.config, now);
        let brief = build(
            &vault,
            &topics,
            &state,
            &vault.config,
            now,
            "b",
            &["b1".to_string()],
        )
        .unwrap();
        let f = brief.lessons[0]
            .foundations
            .iter()
            .find(|f| f.node == "a/a1")
            .unwrap();
        assert!(
            !f.absorbed,
            "held topic foundation must not be absorbed in brief"
        );
    }

    #[test]
    fn brief_includes_drawing_and_background_from_brief_md() {
        let dir = tempfile::tempdir().unwrap();
        crate::vault::init(dir.path()).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault.create_topic("elec", Some("Electronics")).unwrap();
        std::fs::write(
            dir.path().join("elec/graph.toml"),
            r#"
[[module]]
id = "e1"
title = "DC Circuits"
[[node]]
id = "e1.1"
title = "Ohm's law"
module = "e1"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("elec/brief.md"),
            r#"# Brief

## Goal
Build and debug simple analog boards.

## Starting point
Comfortable with algebra and basic programming.

## Constraints
Evenings only, 45 minutes.

## Drawing
- Circuits: `schemdraw` to SVG, then `cairosvg` to `@2x.png`.
"#,
        )
        .unwrap();
        let topics = vault.load_topics().unwrap();
        let now = at("2026-11-25T12:00:00+00:00");
        let state = state::derive(&topics, &vault.config, now);
        let brief = build(
            &vault,
            &topics,
            &state,
            &vault.config,
            now,
            "elec",
            &["e1.1".to_string()],
        )
        .unwrap();
        let rendered = text(&brief);
        let json = serde_json::to_value(&brief).unwrap();
        assert!(
            rendered.contains("Background\n  Comfortable with algebra"),
            "{rendered}"
        );
        assert!(
            rendered.contains("Drawing\n  - Circuits: `schemdraw`"),
            "{rendered}"
        );
        assert_eq!(
            json["background"],
            "Comfortable with algebra and basic programming."
        );
        assert_eq!(
            json["drawing"],
            "- Circuits: `schemdraw` to SVG, then `cairosvg` to `@2x.png`."
        );
    }
}
