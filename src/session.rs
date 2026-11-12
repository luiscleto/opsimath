//! Role prompts, herdr-core templates, and launching agent sessions through `hc`.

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

pub struct Launch {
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

    let mut hc = vec![
        "hc".to_string(),
        "run".to_string(),
        "--bg".to_string(),
        "--outlive-parent".to_string(),
        "--name".to_string(),
        terminal_name(role, topic),
        "--cwd".to_string(),
        vault.display().to_string(),
        "--label".to_string(),
        format!("opsi_role={role}"),
        "--label".to_string(),
        format!("opsi_topic={topic}"),
        "--".to_string(),
    ];
    hc.extend(program);
    Ok(Launch { agent, hc })
}

/// The `opsi_role` label of an hc terminal. Any failure means no role.
pub fn hc_terminal_role(terminal: &str) -> Option<String> {
    let output = Command::new("hc")
        .args(["get", terminal, "--json"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    role_label(&text)
}

/// Reads `labels.opsi_role` from the JSON that `hc get --json` prints.
pub fn role_label(json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let role = value.get("labels")?.get("opsi_role")?.as_str()?.trim();
    if role.is_empty() {
        return None;
    }
    Some(role.to_string())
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

/// Runs a command and returns its exit code.
pub fn run(argv: &[String]) -> Result<i32> {
    let Some((program, args)) = argv.split_first() else {
        bail!("empty command");
    };
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("running {program}"))?;
    Ok(status.code().unwrap_or(1))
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
        let launch = launch(Path::new("/v"), &config, "tutor", "rust", Some("r1.3"), now).unwrap();
        assert_eq!(
            shell_line(&launch.hc),
            "hc run --bg --outlive-parent --name opsi-tutor-rust --cwd /v --label opsi_role=tutor --label opsi_topic=rust -- claude --model opus 'You are the tutor for the topic `rust`, subskill `r1.3` in this opsimath vault. Run `opsi role show tutor` and follow it exactly before doing anything else.'"
        );
        assert!(shell_line(&launch.agent).starts_with(
            "env OPSI_ROLE=tutor OPSI_SESSION=tutor-rust-20261114-190211 claude --model opus 'You are"
        ));
        assert!(super::launch(Path::new("/v"), &config, "nobody", "rust", None, now).is_err());
    }

    #[test]
    fn the_role_label_is_read_from_hc_get() {
        let shown = r#"{"address":"t133","argv":["claude"],"labels":{"opsi_role":"examiner","opsi_topic":"rust"},"name":"opsi-examiner-rust","state":"running"}"#;
        assert_eq!(role_label(shown).as_deref(), Some("examiner"));
        let unlabelled = r#"{"address":"t12x","argv":["claude"],"labels":{}}"#;
        assert_eq!(role_label(unlabelled), None);
        let blank = r#"{"labels":{"opsi_role":""}}"#;
        assert_eq!(role_label(blank), None);
        let missing = r#"{"error":{"kind":"not_found","message":"no terminal \"x\""}}"#;
        assert_eq!(role_label(missing), None);
        assert_eq!(role_label("not json"), None);
        assert_eq!(role_label(r#"{"labels":{"opsi_role":3}}"#), None);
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
