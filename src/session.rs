//! Role prompts, herdr-core templates, and launching agent sessions through `hc`.

use std::collections::BTreeMap;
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

/// The name a session gets when no live terminal holds it.
pub fn base_name(role: &str, topic: &str) -> String {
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

/// Where a new session goes: its hc terminal name, and a herdr-app tab if it gets one.
pub struct Placement {
    pub name: String,
    pub tab: Option<Tab>,
}

/// herdr-app opens a tab id it does not know as a new tab in that space.
pub fn new_tab_id() -> String {
    let high = RandomState::new().build_hasher().finish();
    let low = RandomState::new().build_hasher().finish();
    format!("tb{high:016x}{low:016x}")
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
    placement: &Placement,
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

    let mut labels = vec![
        format!("{VAULT_LABEL}={}", vault.display()),
        format!("{ROLE_LABEL}={role}"),
        format!("{TOPIC_LABEL}={topic}"),
    ];
    if let Some(tab) = &placement.tab {
        labels.push(format!("{SPACE_LABEL}={}", tab.space));
        labels.push(format!("herdr.tab={}", tab.id));
    }
    let mut hc = vec![
        "hc".to_string(),
        "run".to_string(),
        "--bg".to_string(),
        "--outlive-parent".to_string(),
        "--name".to_string(),
        placement.name.clone(),
        "--cwd".to_string(),
        vault.display().to_string(),
    ];
    for label in labels {
        hc.push("--label".to_string());
        hc.push(label);
    }
    hc.push("--".to_string());
    hc.extend(program);
    Ok(Launch { agent, hc })
}

pub const VAULT_LABEL: &str = "opsi_vault";
pub const ROLE_LABEL: &str = "opsi_role";
pub const TOPIC_LABEL: &str = "opsi_topic";
pub const SPACE_LABEL: &str = "herdr.space";

/// A live hc terminal, as `hc get --json` and `hc ls --json` describe it.
#[derive(Debug, Clone, PartialEq)]
pub struct Terminal {
    pub address: String,
    pub name: Option<String>,
    /// Empty when the terminal came from `hc ls`, which does not print labels.
    pub labels: BTreeMap<String, String>,
}

impl Terminal {
    /// A label's value, or None when it is missing or blank.
    pub fn label(&self, key: &str) -> Option<&str> {
        let text = self.labels.get(key)?.trim();
        if text.is_empty() {
            return None;
        }
        Some(text)
    }

    /// Its name, else its address.
    pub fn title(&self) -> &str {
        match &self.name {
            Some(name) => name,
            None => &self.address,
        }
    }
}

fn terminal_from(value: &serde_json::Value) -> Option<Terminal> {
    let address = value.get("address")?.as_str()?.to_string();
    let name = value
        .get("name")
        .and_then(|name| name.as_str())
        .map(str::to_string);
    let mut labels = BTreeMap::new();
    if let Some(map) = value.get("labels").and_then(|labels| labels.as_object()) {
        for (key, value) in map {
            if let Some(text) = value.as_str() {
                labels.insert(key.clone(), text.to_string());
            }
        }
    }
    Some(Terminal {
        address,
        name,
        labels,
    })
}

/// Reads what `hc get --json` prints. An error object gives None.
pub fn parse_get(json: &str) -> Option<Terminal> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    terminal_from(&value)
}

/// Reads what `hc ls --json` prints. Anything unreadable gives no terminals.
pub fn parse_ls(json: &str) -> Vec<Terminal> {
    let mut terminals = Vec::new();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return terminals;
    };
    if let Some(list) = value.get("terminals").and_then(|list| list.as_array()) {
        for item in list {
            if let Some(terminal) = terminal_from(item) {
                terminals.push(terminal);
            }
        }
    }
    terminals
}

/// The base name if no live terminal holds it, else the first free `<base>-2`, `<base>-3`, ...
pub fn free_name(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|name| name == base) {
        return base.to_string();
    }
    let mut n = 2;
    loop {
        let suffix = format!("-{n}");
        let mut name = base.to_string();
        name.truncate(MAX_TERMINAL_NAME.saturating_sub(suffix.len()));
        name.push_str(&suffix);
        if !taken.contains(&name) {
            return name;
        }
        n += 1;
    }
}

/// The sessions a new session replaces.
#[derive(Debug, PartialEq)]
pub struct Retire {
    /// Other live sessions of the same vault, role and topic.
    pub replaced: Vec<Terminal>,
    /// The calling terminal, when it is a tutor or examiner session of the same vault.
    pub caller: Option<Terminal>,
}

/// Only a new tutor or examiner replaces anything, and only terminals labelled with
/// this vault are ever chosen. `sessions` must carry their labels.
pub fn to_retire(
    role: &str,
    topic: &str,
    vault: &str,
    sessions: &[Terminal],
    caller: Option<&Terminal>,
) -> Retire {
    let mut retire = Retire {
        replaced: Vec::new(),
        caller: None,
    };
    if !talks_to_learner(role) {
        return retire;
    }
    if let Some(caller) = caller
        && caller.label(VAULT_LABEL) == Some(vault)
        && caller.label(ROLE_LABEL).is_some_and(talks_to_learner)
    {
        retire.caller = Some(caller.clone());
    }
    for session in sessions {
        let is_caller = match &retire.caller {
            Some(caller) => caller.address == session.address,
            None => false,
        };
        if !is_caller
            && session.label(VAULT_LABEL) == Some(vault)
            && session.label(ROLE_LABEL) == Some(role)
            && session.label(TOPIC_LABEL) == Some(topic)
        {
            retire.replaced.push(session.clone());
        }
    }
    retire
}

/// What `hc` prints with these arguments, or None if it fails.
fn hc_output(args: &[&str]) -> Option<String> {
    let output = Command::new("hc")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// One terminal with its labels. Any failure gives None.
pub fn hc_get(terminal: &str) -> Option<Terminal> {
    parse_get(&hc_output(&["get", terminal, "--json"])?)
}

/// Live terminals carrying all these `key=value` labels, without their labels.
/// Any failure gives none.
pub fn hc_ls(labels: &[String]) -> Vec<Terminal> {
    let mut args = vec!["ls", "--json"];
    for label in labels {
        args.push("--label");
        args.push(label);
    }
    match hc_output(&args) {
        Some(json) => parse_ls(&json),
        None => Vec::new(),
    }
}

/// Ends a terminal's program. Returns whether hc accepted.
pub fn hc_kill(address: &str) -> bool {
    hc_output(&["kill", address]).is_some()
}

/// The `opsi_role` label of an hc terminal. Any failure means no role.
pub fn hc_terminal_role(terminal: &str) -> Option<String> {
    let terminal = hc_get(terminal)?;
    let role = terminal.label(ROLE_LABEL)?;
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

    fn placement(name: &str, tab: Option<Tab>) -> Placement {
        Placement {
            name: name.to_string(),
            tab,
        }
    }

    #[test]
    fn launch_sets_role_and_session() {
        let now = DateTime::parse_from_rfc3339("2026-11-14T19:02:11+00:00").unwrap();
        let config = Config::default();
        let place = placement("opsi-tutor-rust-2", None);
        let launch = launch(
            Path::new("/v"),
            &config,
            "tutor",
            "rust",
            Some("r1.3"),
            now,
            &place,
        )
        .unwrap();
        assert_eq!(
            shell_line(&launch.hc),
            "hc run --bg --outlive-parent --name opsi-tutor-rust-2 --cwd /v --label opsi_vault=/v --label opsi_role=tutor --label opsi_topic=rust -- claude --model opus 'You are the tutor for the topic `rust`, subskill `r1.3` in this opsimath vault. Run `opsi role show tutor` and follow it exactly before doing anything else.'"
        );
        assert!(shell_line(&launch.agent).starts_with(
            "env OPSI_ROLE=tutor OPSI_SESSION=tutor-rust-20261114-190211 claude --model opus 'You are"
        ));
        assert!(
            super::launch(
                Path::new("/v"),
                &config,
                "nobody",
                "rust",
                None,
                now,
                &place
            )
            .is_err()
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
            &placement("opsi-examiner-rust", Some(tab)),
        )
        .unwrap();
        assert!(shell_line(&launch.hc).starts_with(
            "hc run --bg --outlive-parent --name opsi-examiner-rust --cwd /v --label opsi_vault=/v --label opsi_role=examiner --label opsi_topic=rust --label herdr.space=sp7 --label herdr.tab=tb0123456789abcdef0123456789abcdef -- claude "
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
    fn hc_get_gives_a_terminal_with_labels() {
        let shown = r#"{"address":"t133","argv":["claude"],"labels":{"opsi_role":"examiner","opsi_topic":"rust","herdr.space":"sp7","herdr.tab":"tb1","n":3},"name":"opsi-examiner-rust","state":"running"}"#;
        let terminal = parse_get(shown).unwrap();
        assert_eq!(terminal.address, "t133");
        assert_eq!(terminal.title(), "opsi-examiner-rust");
        assert_eq!(terminal.label("opsi_role"), Some("examiner"));
        assert_eq!(terminal.label("herdr.space"), Some("sp7"));
        assert_eq!(terminal.label("n"), None);

        let unlabelled = parse_get(r#"{"address":"t12x","labels":{"herdr.seen":"0"}}"#).unwrap();
        assert_eq!(unlabelled.title(), "t12x");
        assert_eq!(unlabelled.label("opsi_role"), None);
        let blank = parse_get(r#"{"address":"t1","labels":{"opsi_role":" "}}"#).unwrap();
        assert_eq!(blank.label("opsi_role"), None);
        let missing = r#"{"error":{"kind":"not_found","message":"no terminal \"x\""}}"#;
        assert_eq!(parse_get(missing), None);
        assert_eq!(parse_get("not json"), None);
    }

    #[test]
    fn hc_ls_gives_addresses_and_names() {
        let listed = r#"{"hidden_finished":0,"terminals":[{"address":"t1n","name":"opsi-tutor-rust","state":"live"},{"address":"t1w","state":"live"},{"state":"live"}]}"#;
        let terminals = parse_ls(listed);
        assert_eq!(terminals.len(), 2);
        assert_eq!(terminals[0].title(), "opsi-tutor-rust");
        assert_eq!(terminals[1].name, None);
        assert!(parse_ls(r#"{"terminals":[]}"#).is_empty());
        assert!(parse_ls("hc: core not running").is_empty());
    }

    #[test]
    fn the_first_free_name_is_taken() {
        let taken = vec![
            "opsi-tutor-rust".to_string(),
            "opsi-tutor-rust-2".to_string(),
            "other".to_string(),
        ];
        assert_eq!(free_name("opsi-tutor-python", &taken), "opsi-tutor-python");
        assert_eq!(free_name("opsi-tutor-rust", &taken), "opsi-tutor-rust-3");

        let long = "opsi-examiner-a-very-long-topic-";
        assert_eq!(long.len(), 32);
        let taken = vec![
            long.to_string(),
            "opsi-examiner-a-very-long-topi-2".to_string(),
        ];
        let name = free_name(long, &taken);
        assert_eq!(name, "opsi-examiner-a-very-long-topi-3");
        assert_eq!(name.len(), 32);
    }

    fn session(address: &str, labels: &[(&str, &str)]) -> Terminal {
        let mut map = BTreeMap::new();
        for (key, value) in labels {
            map.insert(key.to_string(), value.to_string());
        }
        Terminal {
            address: address.to_string(),
            name: Some(format!("name-{address}")),
            labels: map,
        }
    }

    #[test]
    fn a_new_tutor_replaces_the_old_ones_of_its_vault_and_topic() {
        let v = [("opsi_vault", "/v")];
        let sessions = vec![
            session(
                "t1",
                &[v[0], ("opsi_role", "tutor"), ("opsi_topic", "rust")],
            ),
            session("t2", &[v[0], ("opsi_role", "tutor"), ("opsi_topic", "go")]),
            session(
                "t3",
                &[v[0], ("opsi_role", "examiner"), ("opsi_topic", "rust")],
            ),
            session(
                "t4",
                &[
                    ("opsi_vault", "/w"),
                    ("opsi_role", "tutor"),
                    ("opsi_topic", "rust"),
                ],
            ),
            session("t5", &[("opsi_role", "tutor"), ("opsi_topic", "rust")]),
            session(
                "t6",
                &[v[0], ("opsi_role", "tutor"), ("opsi_topic", "rust")],
            ),
        ];
        let retire = to_retire("tutor", "rust", "/v", &sessions, None);
        let addresses: Vec<&str> = retire.replaced.iter().map(|t| t.address.as_str()).collect();
        assert_eq!(addresses, vec!["t1", "t6"]);
        assert_eq!(retire.caller, None);

        let none = to_retire("builder", "rust", "/v", &sessions, None);
        assert!(none.replaced.is_empty());
    }

    #[test]
    fn a_tutor_or_examiner_of_the_same_vault_hands_off_and_closes() {
        let tutor = session(
            "t1",
            &[
                ("opsi_vault", "/v"),
                ("opsi_role", "tutor"),
                ("opsi_topic", "rust"),
            ],
        );
        let sessions = vec![tutor.clone()];

        let retire = to_retire("tutor", "rust", "/v", &sessions, Some(&tutor));
        assert!(retire.replaced.is_empty());
        assert_eq!(retire.caller, Some(tutor.clone()));
        let retire = to_retire("examiner", "rust", "/v", &sessions, Some(&tutor));
        assert_eq!(retire.caller, Some(tutor.clone()));

        assert_eq!(
            to_retire("builder", "rust", "/v", &sessions, Some(&tutor)).caller,
            None
        );
        assert_eq!(
            to_retire("tutor", "rust", "/w", &[], Some(&tutor)).caller,
            None
        );
        let lead = session("t9", &[("opsi_vault", "/v"), ("opsi_role", "lead")]);
        assert_eq!(
            to_retire("tutor", "rust", "/v", &[], Some(&lead)).caller,
            None
        );
        let plain = session("t8", &[]);
        assert_eq!(
            to_retire("tutor", "rust", "/v", &[], Some(&plain)).caller,
            None
        );
    }

    #[test]
    fn terminal_names_fit_hc() {
        assert_eq!(
            base_name("tutor", "Linear.Algebra"),
            "opsi-tutor-linear-algebra"
        );
        assert_eq!(
            base_name("examiner", "a-very-long-topic-name-here").len(),
            32
        );
    }
}
