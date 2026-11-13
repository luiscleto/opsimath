//! Role prompts, herdr-core templates, and launching agent sessions through `hc`.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::clock::Time;
use crate::config::Config;

const ROLES: [(&str, &str); 5] = [
    ("lead", include_str!("../roles/lead.md")),
    ("tutor", include_str!("../roles/tutor.md")),
    ("examiner", include_str!("../roles/examiner.md")),
    ("builder", include_str!("../roles/builder.md")),
    ("scout", include_str!("../roles/scout.md")),
];

/// hc terminal names allow 1-32 of a-z 0-9 - _.
const MAX_TERMINAL_NAME: usize = 32;

pub fn role_names() -> Vec<&'static str> {
    let mut names = Vec::new();
    for (name, _) in ROLES {
        names.push(name);
    }
    names
}

pub fn role_text(role: &str) -> Result<&'static str> {
    for (name, text) in ROLES {
        if name == role {
            return Ok(text);
        }
    }
    bail!(
        "no role {role:?}; the roles are {}",
        role_names().join(", ")
    )
}

/// The role file's first line without its leading "# ".
pub fn role_description(role: &str) -> Result<String> {
    let text = role_text(role)?;
    let first = text.lines().next().unwrap_or("");
    Ok(first.trim_start_matches("# ").trim().to_string())
}

pub fn template_text(role: &str, config: &Config) -> Result<String> {
    Ok(format!(
        "---\nname: opsi-{role}\ndescription: {}\ncommand: {}\n---\nRun `opsi role show {role}` and follow it exactly before doing anything else.\n",
        role_description(role)?,
        config.role_command(role)?
    ))
}

pub fn templates_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(Path::new(&home)
        .join(".config")
        .join("herdr-core")
        .join("templates"))
}

#[derive(Debug, PartialEq)]
pub enum Install {
    Created,
    Replaced,
    Unchanged,
    /// The file differs and `--overwrite` was not given.
    Kept,
}

/// Writes one template per role except `lead` into `dir`.
pub fn install(
    dir: &Path,
    config: &Config,
    dry_run: bool,
    overwrite: bool,
) -> Result<Vec<(PathBuf, Install)>> {
    let mut results = Vec::new();
    for role in role_names() {
        if role == "lead" {
            continue;
        }
        let path = dir.join(format!("opsi-{role}.md"));
        let text = template_text(role, config)?;
        let action = if path.exists() {
            let current = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            if current == text {
                Install::Unchanged
            } else if overwrite {
                Install::Replaced
            } else {
                Install::Kept
            }
        } else {
            Install::Created
        };
        let writes = matches!(action, Install::Created | Install::Replaced);
        if writes && !dry_run {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            std::fs::write(&path, &text).with_context(|| format!("writing {}", path.display()))?;
        }
        results.push((path, action));
    }
    Ok(results)
}

pub fn first_message(role: &str, topic: &str, node: Option<&str>) -> String {
    let subskill = match node {
        Some(node) => format!(", subskill `{node}`"),
        None => String::new(),
    };
    format!(
        "You are the {role} for the topic `{topic}`{subskill} in this opsimath vault. Run `opsi role show {role}` and follow it exactly before doing anything else."
    )
}

pub fn session_id(role: &str, topic: &str, now: Time) -> String {
    format!("{role}-{topic}-{}", now.format("%Y%m%d-%H%M%S"))
}

fn terminal_name(role: &str, topic: &str) -> String {
    let mut name = String::new();
    for c in format!("opsi-{role}-{topic}").chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' {
            name.push(c);
        } else {
            name.push('-');
        }
    }
    name.truncate(MAX_TERMINAL_NAME);
    name
}

/// Tutor and examiner sessions are the ones the learner works in, so they need a tab.
pub fn talks_to_learner(role: &str) -> bool {
    role == "tutor" || role == "examiner"
}

/// A herdr-app tab to open the session in.
pub struct Tab {
    pub space: String,
    pub id: String,
}

/// herdr-app opens a tab id it does not know as a new tab in that space.
pub fn new_tab_id() -> String {
    let high = RandomState::new().build_hasher().finish();
    let low = RandomState::new().build_hasher().finish();
    format!("tb{high:016x}{low:016x}")
}

pub struct Launch {
    /// The hc terminal name.
    pub name: String,
    /// The agent command with `env` setting its role and session, for running by hand.
    pub agent: Vec<String>,
    /// The `hc run` command. It runs the agent program directly, so hc reports the real
    /// program, and the role travels as the `opsi_role` label instead.
    pub hc: Vec<String>,
}

pub fn launch(
    vault: &Path,
    config: &Config,
    role: &str,
    topic: &str,
    node: Option<&str>,
    now: Time,
    tab: Option<&Tab>,
) -> Result<Launch> {
    role_text(role)?;
    let command = config.role_command(role)?;
    let mut program = Vec::new();
    for word in command.split_whitespace() {
        program.push(word.to_string());
    }
    program.push(first_message(role, topic, node));

    let mut agent = vec![
        "env".to_string(),
        format!("OPSI_ROLE={role}"),
        format!("OPSI_SESSION={}", session_id(role, topic, now)),
    ];
    agent.extend(program.iter().cloned());

    let name = terminal_name(role, topic);
    let mut hc = vec![
        "hc".to_string(),
        "run".to_string(),
        "--bg".to_string(),
        "--outlive-parent".to_string(),
        "--name".to_string(),
        name.clone(),
        "--cwd".to_string(),
        vault.display().to_string(),
        "--label".to_string(),
        format!("opsi_role={role}"),
        "--label".to_string(),
        format!("opsi_topic={topic}"),
    ];
    if let Some(tab) = tab {
        hc.push("--label".to_string());
        hc.push(format!("herdr.space={}", tab.space));
        hc.push("--label".to_string());
        hc.push(format!("herdr.tab={}", tab.id));
    }
    hc.push("--".to_string());
    hc.extend(program);
    Ok(Launch { name, agent, hc })
}

/// The `opsi_role` label of an hc terminal. Any failure means no role.
pub fn hc_terminal_role(terminal: &str) -> Option<String> {
    label(&hc_get(terminal)?, "opsi_role")
}

/// The herdr-app space an hc terminal is shown in, if any.
pub fn hc_terminal_space(terminal: &str) -> Option<String> {
    label(&hc_get(terminal)?, "herdr.space")
}

/// What `hc get <terminal> --json` prints, or None if it fails.
fn hc_get(terminal: &str) -> Option<String> {
    let output = Command::new("hc")
        .args(["get", terminal, "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// Reads one non-empty string from `labels` in the JSON that `hc get --json` prints.
pub fn label(json: &str, name: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = value.get("labels")?.get(name)?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.to_string())
}

pub fn hc_on_path() -> bool {
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path) {
        if dir.join("hc").is_file() {
            return true;
        }
    }
    false
}

/// Runs a command with its output captured, returning its exit code and output.
/// Errors from the command still reach the terminal on stderr.
pub fn run_quiet(argv: &[String]) -> Result<(i32, String)> {
    let Some((program, args)) = argv.split_first() else {
        bail!("empty command");
    };
    let output = Command::new(program)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {program}"))?;
    let code = output.status.code().unwrap_or(1);
    Ok((code, String::from_utf8_lossy(&output.stdout).to_string()))
}

/// The line `opsi start` prints once the session is running.
pub fn started_line(role: &str, name: &str, in_tab: bool) -> String {
    if in_tab {
        format!("{name} started in a new tab of this space")
    } else if talks_to_learner(role) {
        format!("{name} started. Open it with: hc attach {name}")
    } else {
        format!("{name} started")
    }
}

/// Quotes a command so it can be pasted into a POSIX shell.
pub fn shell_line(argv: &[String]) -> String {
    let mut words = Vec::new();
    for arg in argv {
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./=:@,+".contains(c));
        if plain {
            words.push(arg.clone());
        } else {
            words.push(format!("'{}'", arg.replace('\'', "'\\''")));
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    #[test]
    fn install_writes_four_templates_and_keeps_edits() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::default();
        let dry = install(dir.path(), &config, true, false).unwrap();
        assert_eq!(dry.len(), 4);
        assert!(!dir.path().join("opsi-tutor.md").exists());

        let first = install(dir.path(), &config, false, false).unwrap();
        assert!(first.iter().all(|(_, action)| *action == Install::Created));
        let text = std::fs::read_to_string(dir.path().join("opsi-tutor.md")).unwrap();
        let header = format!(
            "---\nname: opsi-tutor\ndescription: {}\ncommand: claude --model opus\n---\n",
            role_description("tutor").unwrap()
        );
        assert!(text.starts_with(&header));
        assert!(!dir.path().join("opsi-lead.md").exists());

        std::fs::write(dir.path().join("opsi-scout.md"), "edited").unwrap();
        let second = install(dir.path(), &config, false, false).unwrap();
        assert!(second.contains(&(dir.path().join("opsi-scout.md"), Install::Kept)));
        assert!(second.contains(&(dir.path().join("opsi-tutor.md"), Install::Unchanged)));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("opsi-scout.md")).unwrap(),
            "edited"
        );
        let third = install(dir.path(), &config, false, true).unwrap();
        assert!(third.contains(&(dir.path().join("opsi-scout.md"), Install::Replaced)));
    }

    #[test]
    fn launch_sets_role_and_session() {
        let now = DateTime::parse_from_rfc3339("2026-11-14T19:02:11+00:00").unwrap();
        let config = Config::default();
        let launch = launch(
            Path::new("/v"),
            &config,
            "tutor",
            "rust",
            Some("r1.3"),
            now,
            None,
        )
        .unwrap();
        assert_eq!(launch.name, "opsi-tutor-rust");
        assert_eq!(
            shell_line(&launch.hc),
            "hc run --bg --outlive-parent --name opsi-tutor-rust --cwd /v --label opsi_role=tutor --label opsi_topic=rust -- claude --model opus 'You are the tutor for the topic `rust`, subskill `r1.3` in this opsimath vault. Run `opsi role show tutor` and follow it exactly before doing anything else.'"
        );
        assert!(shell_line(&launch.agent).starts_with(
            "env OPSI_ROLE=tutor OPSI_SESSION=tutor-rust-20261114-190211 claude --model opus 'You are"
        ));
        assert!(
            super::launch(Path::new("/v"), &config, "nobody", "rust", None, now, None).is_err()
        );
    }

    #[test]
    fn a_tab_adds_the_herdr_labels() {
        let now = DateTime::parse_from_rfc3339("2026-11-14T19:02:11+00:00").unwrap();
        let tab = Tab {
            space: "sp7".to_string(),
            id: "tb0123456789abcdef0123456789abcdef".to_string(),
        };
        let launch = launch(
            Path::new("/v"),
            &Config::default(),
            "examiner",
            "rust",
            None,
            now,
            Some(&tab),
        )
        .unwrap();
        assert!(shell_line(&launch.hc).starts_with(
            "hc run --bg --outlive-parent --name opsi-examiner-rust --cwd /v --label opsi_role=examiner --label opsi_topic=rust --label herdr.space=sp7 --label herdr.tab=tb0123456789abcdef0123456789abcdef -- claude "
        ));
        assert!(!shell_line(&launch.agent).contains("herdr"));
    }

    #[test]
    fn only_tutor_and_examiner_get_a_tab() {
        assert!(talks_to_learner("tutor"));
        assert!(talks_to_learner("examiner"));
        assert!(!talks_to_learner("builder"));
        assert!(!talks_to_learner("scout"));
        assert!(!talks_to_learner("lead"));
    }

    #[test]
    fn new_tab_ids_are_tb_and_32_hex() {
        let id = new_tab_id();
        assert_eq!(id.len(), 34);
        assert!(id.starts_with("tb"));
        assert!(
            id[2..]
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        );
        assert_ne!(id, new_tab_id());
    }

    #[test]
    fn the_started_line_says_where_the_session_is() {
        assert_eq!(
            started_line("tutor", "opsi-tutor-rust", true),
            "opsi-tutor-rust started in a new tab of this space"
        );
        assert_eq!(
            started_line("examiner", "opsi-examiner-rust", false),
            "opsi-examiner-rust started. Open it with: hc attach opsi-examiner-rust"
        );
        assert_eq!(
            started_line("builder", "opsi-builder-rust", false),
            "opsi-builder-rust started"
        );
    }

    #[test]
    fn labels_are_read_from_hc_get() {
        let shown = r#"{"address":"t133","argv":["claude"],"labels":{"opsi_role":"examiner","opsi_topic":"rust","herdr.space":"sp7","herdr.tab":"tb1"},"name":"opsi-examiner-rust","state":"running"}"#;
        assert_eq!(label(shown, "opsi_role").as_deref(), Some("examiner"));
        assert_eq!(label(shown, "herdr.space").as_deref(), Some("sp7"));
        let unlabelled = r#"{"address":"t12x","argv":["claude"],"labels":{"herdr.seen":"0"}}"#;
        assert_eq!(label(unlabelled, "opsi_role"), None);
        assert_eq!(label(unlabelled, "herdr.space"), None);
        let blank = r#"{"labels":{"opsi_role":"","herdr.space":"  "}}"#;
        assert_eq!(label(blank, "opsi_role"), None);
        assert_eq!(label(blank, "herdr.space"), None);
        let missing = r#"{"error":{"kind":"not_found","message":"no terminal \"x\""}}"#;
        assert_eq!(label(missing, "herdr.space"), None);
        assert_eq!(label("not json", "opsi_role"), None);
        assert_eq!(label(r#"{"labels":{"opsi_role":3}}"#, "opsi_role"), None);
    }

    #[test]
    fn terminal_names_fit_hc() {
        assert_eq!(
            terminal_name("tutor", "Linear.Algebra"),
            "opsi-tutor-linear-algebra"
        );
        assert_eq!(
            terminal_name("examiner", "a-very-long-topic-name-here").len(),
            32
        );
    }
}
