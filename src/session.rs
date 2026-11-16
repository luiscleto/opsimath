//! Role prompts, herdr-core templates, and launching agent sessions through `hc`.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::agent;
use crate::clock::Time;
use crate::config::Config;

const ROLES: [(&str, &str); 5] = [
    ("dean", include_str!("../roles/dean.md")),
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
        config.command_for(role)?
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

/// Writes one template per role except `dean` into `dir`; the dean is started with
/// `opsi start dean` or claimed by an agent opened in the vault.
pub fn install(
    dir: &Path,
    config: &Config,
    dry_run: bool,
    overwrite: bool,
) -> Result<Vec<(PathBuf, Install)>> {
    let mut results = Vec::new();
    for role in role_names() {
        if role == DEAN {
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

pub const DEAN: &str = "dean";

pub fn first_message(role: &str, topic: Option<&str>, node: Option<&str>) -> String {
    let follow =
        format!("Run `opsi role show {role}` and follow it exactly before doing anything else.");
    let Some(topic) = topic else {
        return format!("You are the {role} of this opsimath vault. {follow}");
    };
    let subskill = match node {
        Some(node) => format!(", subskill `{node}`"),
        None => String::new(),
    };
    format!("You are the {role} for the topic `{topic}`{subskill} in this opsimath vault. {follow}")
}

/// `<role>-<topic>-<YYYYMMDD-HHMMSS>`, or `<role>-<YYYYMMDD-HHMMSS>` without a topic.
pub fn session_id(role: &str, topic: Option<&str>, now: Time) -> String {
    let time = now.format("%Y%m%d-%H%M%S");
    match topic {
        Some(topic) => format!("{role}-{topic}-{time}"),
        None => format!("{role}-{time}"),
    }
}

/// The name a session gets when no live terminal holds it.
pub fn base_name(role: &str, topic: Option<&str>) -> String {
    let full = match topic {
        Some(topic) => format!("opsi-{role}-{topic}"),
        None => format!("opsi-{role}"),
    };
    let mut name = String::new();
    for c in full.chars() {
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

/// The herdr-app tab title: `Dean`, `Examiner`, `Tutor rust/r1.1`.
pub fn tab_title(role: &str, topic: Option<&str>, node: Option<&str>) -> String {
    let mut title = String::new();
    let mut chars = role.chars();
    if let Some(first) = chars.next() {
        title.push(first.to_ascii_uppercase());
        title.push_str(chars.as_str());
    }
    if role == DEAN || role == "examiner" {
        return title;
    }
    if let Some(topic) = topic {
        title.push(' ');
        title.push_str(topic);
        if let Some(node) = node {
            title.push('/');
            title.push_str(node);
        }
    }
    title
}

/// The learner works in dean, tutor and examiner sessions, so they get a tab.
pub fn talks_to_learner(role: &str) -> bool {
    role == DEAN || role == "tutor" || role == "examiner"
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
    topic: Option<&str>,
    node: Option<&str>,
    now: Time,
    placement: &Placement,
) -> Result<Launch> {
    role_text(role)?;
    let command = config.command_for(role)?;
    let program = agent::argv(command, &first_message(role, topic, node))?;

    let mut agent = vec![
        "env".to_string(),
        format!("OPSI_ROLE={role}"),
        format!("OPSI_SESSION={}", session_id(role, topic, now)),
    ];
    agent.extend(program.iter().cloned());

    let mut labels = vec![
        format!("{VAULT_LABEL}={}", vault.display()),
        format!("{ROLE_LABEL}={role}"),
    ];
    if let Some(topic) = topic {
        labels.push(format!("{TOPIC_LABEL}={topic}"));
    }
    if let Some(tab) = &placement.tab {
        labels.push(format!("{SPACE_LABEL}={}", tab.space));
        labels.push(format!("{TAB_LABEL}={}", tab.id));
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
pub const TAB_LABEL: &str = "herdr.tab";
/// Where herdr-app shows a terminal, like `learning / 2`.
const PLACE_LABEL: &str = "where";

/// A live hc terminal, as `hc get --json` and `hc ls --json` describe it.
#[derive(Debug, Clone, PartialEq)]
pub struct Terminal {
    pub address: String,
    pub name: Option<String>,
    /// Empty when the terminal came from `hc ls`, which does not print labels.
    pub labels: BTreeMap<String, String>,
    /// The agent's state, like `working` or `idle`.
    pub status: Option<String>,
    /// Where herdr-app shows it, like `learning / 2`.
    pub place: Option<String>,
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
    // `hc ls` prints status as a string and `where` as a field; `hc get` prints
    // status as an object and `where` as a label.
    let status = match value.get("status") {
        Some(serde_json::Value::String(state)) => Some(state.clone()),
        Some(status) => status
            .get("state")
            .and_then(|state| state.as_str())
            .map(str::to_string),
        None => None,
    };
    let place = match labels.get(PLACE_LABEL) {
        Some(place) => Some(place.clone()),
        None => value
            .get(PLACE_LABEL)
            .and_then(|place| place.as_str())
            .map(str::to_string),
    };
    Some(Terminal {
        address,
        name,
        labels,
        status,
        place,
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
    /// The calling terminal, when the new session takes over from it.
    pub caller: Option<Terminal>,
}

/// What `opsi start` does.
#[derive(Debug, PartialEq)]
pub enum Decision {
    Start(Retire),
    /// A dean of this vault is already open: show it rather than start a second.
    ShowDean {
        dean: Terminal,
        caller: Option<Terminal>,
    },
}

/// Only terminals labelled with this vault are ever chosen. `sessions` and `caller`
/// must carry their labels.
pub fn decide(
    role: &str,
    topic: Option<&str>,
    vault: &str,
    sessions: &[Terminal],
    caller: Option<&Terminal>,
) -> Decision {
    let caller_address = caller.map(|caller| caller.address.as_str());
    let mut retire = Retire {
        replaced: Vec::new(),
        caller: None,
    };
    if role == DEAN {
        retire.caller = caller_of_vault(caller, vault, &[DEAN, "tutor", "examiner"]);
        for session in sessions {
            if Some(session.address.as_str()) != caller_address
                && session.label(VAULT_LABEL) == Some(vault)
                && session.label(ROLE_LABEL) == Some(DEAN)
            {
                return Decision::ShowDean {
                    dean: session.clone(),
                    caller: retire.caller,
                };
            }
        }
    } else if talks_to_learner(role) {
        retire.caller = caller_of_vault(caller, vault, &["tutor", "examiner"]);
        for session in sessions {
            if Some(session.address.as_str()) != caller_address
                && session.label(VAULT_LABEL) == Some(vault)
                && session.label(ROLE_LABEL) == Some(role)
                && session.label(TOPIC_LABEL) == topic
            {
                retire.replaced.push(session.clone());
            }
        }
    }
    Decision::Start(retire)
}

/// The caller, when it is a session of this vault in one of these roles.
fn caller_of_vault(caller: Option<&Terminal>, vault: &str, roles: &[&str]) -> Option<Terminal> {
    let caller = caller?;
    if caller.label(VAULT_LABEL) != Some(vault) {
        return None;
    }
    let role = caller.label(ROLE_LABEL)?;
    if roles.contains(&role) {
        return Some(caller.clone());
    }
    None
}

/// Live dean sessions of this vault other than `except`.
pub fn other_deans<'a>(sessions: &'a [Terminal], vault: &str, except: &str) -> Vec<&'a Terminal> {
    let mut deans = Vec::new();
    for session in sessions {
        if session.address != except
            && session.label(VAULT_LABEL) == Some(vault)
            && session.label(ROLE_LABEL) == Some(DEAN)
        {
            deans.push(session);
        }
    }
    deans
}

#[derive(Serialize)]
pub struct SessionView {
    pub address: String,
    pub name: Option<String>,
    pub role: Option<String>,
    pub topic: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "where")]
    pub place: Option<String>,
}

/// The sessions of this vault, dean first, then by role, topic and name.
pub fn session_views(sessions: &[Terminal], vault: &str) -> Vec<SessionView> {
    let mut views = Vec::new();
    for session in sessions {
        if session.label(VAULT_LABEL) != Some(vault) {
            continue;
        }
        views.push(SessionView {
            address: session.address.clone(),
            name: session.name.clone(),
            role: session.label(ROLE_LABEL).map(str::to_string),
            topic: session.label(TOPIC_LABEL).map(str::to_string),
            status: session.status.clone(),
            place: session.place.clone(),
        });
    }
    views.sort_by_key(|view| {
        (
            view.role.as_deref() != Some(DEAN),
            view.role.clone(),
            view.topic.clone(),
            view.name.clone(),
        )
    });
    views
}

pub fn sessions_text(views: &[SessionView]) -> String {
    if views.is_empty() {
        return "no live sessions in this vault\n".to_string();
    }
    let mut text = String::new();
    for view in views {
        let name = match &view.name {
            Some(name) => name.as_str(),
            None => view.address.as_str(),
        };
        let line = format!(
            "{:<9} {:<14} {:<26} {:<8} {}",
            view.role.as_deref().unwrap_or("-"),
            view.topic.as_deref().unwrap_or("-"),
            name,
            view.status.as_deref().unwrap_or("-"),
            view.place.as_deref().unwrap_or("")
        );
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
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

/// Sets `key=value` labels on a terminal. Returns whether hc accepted.
pub fn hc_label(terminal: &str, labels: &[String]) -> bool {
    let mut args = vec!["label", terminal];
    for label in labels {
        args.push(label);
    }
    hc_output(&args).is_some()
}

/// Every live session of this vault, with labels.
pub fn hc_vault_sessions(vault: &str) -> Vec<Terminal> {
    let mut sessions = Vec::new();
    for listed in hc_ls(&[format!("{VAULT_LABEL}={vault}")]) {
        if let Some(terminal) = hc_get(&listed.address) {
            sessions.push(terminal);
        }
    }
    sessions
}

/// Runs `herdr-app do <command> <args>`. Returns whether it succeeded.
fn herdr_app_do(args: &[&str]) -> bool {
    let status = Command::new("herdr-app")
        .arg("do")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(status) => status.success(),
        Err(_) => false,
    }
}

/// Names a new tab and brings it forward. herdr-app learns of the tab only once it sees
/// the new terminal, so the rename is retried for a short while.
pub fn name_and_show_tab(tab: &str, title: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !herdr_app_do(&["tab.rename", "--id", tab, "--name", title]) {
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    show_tab(tab);
}

pub fn show_tab(tab: &str) -> bool {
    herdr_app_do(&["tab.select", "--id", tab])
}

/// The `opsi_role` label of an hc terminal. Any failure means no role.
pub fn hc_terminal_role(terminal: &str) -> Option<String> {
    let terminal = hc_get(terminal)?;
    let role = terminal.label(ROLE_LABEL)?;
    Some(role.to_string())
}

/// Whether a program can be run: a path to a file, or a name found on PATH.
pub fn on_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path) {
        if dir.join(program).is_file() {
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
pub fn started_line(role: &str, title: &str, name: &str, in_tab: bool) -> String {
    if in_tab {
        format!("{title} started in a new tab")
    } else if talks_to_learner(role) {
        format!("{title} started. Open it with: hc attach {name}")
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
    use crate::config::Change;
    use chrono::DateTime;

    fn configured(command: &str) -> Config {
        let mut config = Config::default();
        config.apply(&[Change::Agent {
            command: command.to_string(),
            unattended: command.to_string(),
        }]);
        config
    }

    #[test]
    fn install_writes_four_templates_and_keeps_edits() {
        let dir = tempfile::tempdir().unwrap();
        let config = configured("claude --model opus");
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
        assert!(!dir.path().join("opsi-dean.md").exists());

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

    fn now() -> Time {
        DateTime::parse_from_rfc3339("2026-11-14T19:02:11+00:00").unwrap()
    }

    #[test]
    fn launch_sets_role_and_session() {
        let config = configured("claude --model opus");
        let place = placement("opsi-tutor-rust-2", None);
        let topic = Some("rust");
        let launch = launch(
            Path::new("/v"),
            &config,
            "tutor",
            topic,
            Some("r1.3"),
            now(),
            &place,
        );
        let launch = launch.unwrap();
        assert_eq!(
            shell_line(&launch.hc),
            "hc run --bg --outlive-parent --name opsi-tutor-rust-2 --cwd /v --label opsi_vault=/v --label opsi_role=tutor --label opsi_topic=rust -- claude --model opus 'You are the tutor for the topic `rust`, subskill `r1.3` in this opsimath vault. Run `opsi role show tutor` and follow it exactly before doing anything else.'"
        );
        assert!(shell_line(&launch.agent).starts_with(
            "env OPSI_ROLE=tutor OPSI_SESSION=tutor-rust-20261114-190211 claude --model opus 'You are"
        ));
        let nobody = super::launch(
            Path::new("/v"),
            &config,
            "nobody",
            topic,
            None,
            now(),
            &place,
        );
        assert!(nobody.is_err());
    }

    #[test]
    fn the_dean_has_no_topic() {
        let place = placement("opsi-dean", None);
        let launch = launch(
            Path::new("/v"),
            &configured("claude --model opus"),
            DEAN,
            None,
            None,
            now(),
            &place,
        );
        let launch = launch.unwrap();
        assert_eq!(
            shell_line(&launch.hc),
            "hc run --bg --outlive-parent --name opsi-dean --cwd /v --label opsi_vault=/v --label opsi_role=dean -- claude --model opus 'You are the dean of this opsimath vault. Run `opsi role show dean` and follow it exactly before doing anything else.'"
        );
        assert!(
            shell_line(&launch.agent)
                .starts_with("env OPSI_ROLE=dean OPSI_SESSION=dean-20261114-190211 claude ")
        );
        assert_eq!(base_name(DEAN, None), "opsi-dean");
    }

    #[test]
    fn a_session_needs_an_agent_and_may_take_its_message_by_flag() {
        let place = placement("opsi-dean", None);
        let none = launch(
            Path::new("/v"),
            &Config::default(),
            DEAN,
            None,
            None,
            now(),
            &place,
        );
        let err = format!("{:#}", none.err().unwrap());
        assert!(err.contains("run `opsi config`"), "{err}");

        let config = configured("opencode --prompt {message}");
        let launch = launch(Path::new("/v"), &config, DEAN, None, None, now(), &place).unwrap();
        assert!(
            shell_line(&launch.hc)
                .ends_with(" -- opencode --prompt 'You are the dean of this opsimath vault. Run `opsi role show dean` and follow it exactly before doing anything else.'")
        );
    }

    #[test]
    fn a_tab_adds_the_herdr_labels() {
        let tab = Tab {
            space: "sp7".to_string(),
            id: "tb0123456789abcdef0123456789abcdef".to_string(),
        };
        let place = placement("opsi-examiner-rust", Some(tab));
        let config = configured("claude --model opus");
        let launch = launch(
            Path::new("/v"),
            &config,
            "examiner",
            Some("rust"),
            None,
            now(),
            &place,
        );
        let launch = launch.unwrap();
        assert!(shell_line(&launch.hc).starts_with(
            "hc run --bg --outlive-parent --name opsi-examiner-rust --cwd /v --label opsi_vault=/v --label opsi_role=examiner --label opsi_topic=rust --label herdr.space=sp7 --label herdr.tab=tb0123456789abcdef0123456789abcdef -- claude "
        ));
        assert!(!shell_line(&launch.agent).contains("herdr"));
    }

    #[test]
    fn dean_tutor_and_examiner_get_a_tab() {
        assert!(talks_to_learner("dean"));
        assert!(talks_to_learner("tutor"));
        assert!(talks_to_learner("examiner"));
        assert!(!talks_to_learner("builder"));
        assert!(!talks_to_learner("scout"));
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
    fn tab_titles() {
        assert_eq!(tab_title("dean", None, None), "Dean");
        assert_eq!(tab_title("examiner", Some("rust"), None), "Examiner");
        assert_eq!(
            tab_title("tutor", Some("rust"), Some("r1.1")),
            "Tutor rust/r1.1"
        );
        assert_eq!(tab_title("tutor", Some("rust"), None), "Tutor rust");
    }

    #[test]
    fn the_started_line_says_where_the_session_is() {
        assert_eq!(
            started_line("tutor", "Tutor rust/r1.1", "opsi-tutor-rust", true),
            "Tutor rust/r1.1 started in a new tab"
        );
        assert_eq!(
            started_line("dean", "Dean", "opsi-dean", false),
            "Dean started. Open it with: hc attach opsi-dean"
        );
        assert_eq!(
            started_line("builder", "Builder rust", "opsi-builder-rust", false),
            "opsi-builder-rust started"
        );
    }

    #[test]
    fn hc_get_gives_a_terminal_with_labels() {
        let shown = r#"{"address":"t133","argv":["claude"],"labels":{"opsi_role":"examiner","opsi_topic":"rust","herdr.space":"sp7","herdr.tab":"tb1","where":"learning / 2","n":3},"name":"opsi-examiner-rust","state":"live","status":{"app":"claude-code","state":"working"}}"#;
        let terminal = parse_get(shown).unwrap();
        assert_eq!(terminal.address, "t133");
        assert_eq!(terminal.title(), "opsi-examiner-rust");
        assert_eq!(terminal.label("opsi_role"), Some("examiner"));
        assert_eq!(terminal.label("herdr.space"), Some("sp7"));
        assert_eq!(terminal.label("n"), None);
        assert_eq!(terminal.status.as_deref(), Some("working"));
        assert_eq!(terminal.place.as_deref(), Some("learning / 2"));

        let unlabelled = parse_get(r#"{"address":"t12x","labels":{"herdr.seen":"0"}}"#).unwrap();
        assert_eq!(unlabelled.title(), "t12x");
        assert_eq!(unlabelled.label("opsi_role"), None);
        assert_eq!(unlabelled.status, None);
        assert_eq!(unlabelled.place, None);
        let blank = parse_get(r#"{"address":"t1","labels":{"opsi_role":" "}}"#).unwrap();
        assert_eq!(blank.label("opsi_role"), None);
        let missing = r#"{"error":{"kind":"not_found","message":"no terminal \"x\""}}"#;
        assert_eq!(parse_get(missing), None);
        assert_eq!(parse_get("not json"), None);
    }

    #[test]
    fn hc_ls_gives_addresses_names_status_and_place() {
        let listed = r#"{"hidden_finished":0,"terminals":[{"address":"t1n","name":"opsi-tutor-rust","state":"live","status":"idle","where":"learning / 1"},{"address":"t1w","state":"live"},{"state":"live"}]}"#;
        let terminals = parse_ls(listed);
        assert_eq!(terminals.len(), 2);
        assert_eq!(terminals[0].title(), "opsi-tutor-rust");
        assert_eq!(terminals[0].status.as_deref(), Some("idle"));
        assert_eq!(terminals[0].place.as_deref(), Some("learning / 1"));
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

    fn session(address: &str, role: &str, topic: &str, vault: &str) -> Terminal {
        let mut labels = BTreeMap::new();
        for (key, value) in [
            ("opsi_role", role),
            ("opsi_topic", topic),
            ("opsi_vault", vault),
        ] {
            if !value.is_empty() {
                labels.insert(key.to_string(), value.to_string());
            }
        }
        Terminal {
            address: address.to_string(),
            name: Some(format!("name-{address}")),
            labels,
            status: None,
            place: None,
        }
    }

    fn started(decision: Decision) -> Retire {
        match decision {
            Decision::Start(retire) => retire,
            Decision::ShowDean { dean, .. } => panic!("showed {}", dean.address),
        }
    }

    fn addresses(terminals: &[Terminal]) -> Vec<&str> {
        terminals.iter().map(|t| t.address.as_str()).collect()
    }

    #[test]
    fn a_new_tutor_replaces_the_old_ones_of_its_vault_and_topic() {
        let sessions = vec![
            session("t1", "tutor", "rust", "/v"),
            session("t2", "tutor", "go", "/v"),
            session("t3", "examiner", "rust", "/v"),
            session("t4", "tutor", "rust", "/w"),
            session("t5", "tutor", "rust", ""),
            session("t6", "tutor", "rust", "/v"),
            session("t7", "dean", "", "/v"),
        ];
        let retire = started(decide("tutor", Some("rust"), "/v", &sessions, None));
        assert_eq!(addresses(&retire.replaced), vec!["t1", "t6"]);
        assert_eq!(retire.caller, None);

        let builder = started(decide("builder", Some("rust"), "/v", &sessions, None));
        assert!(builder.replaced.is_empty());
    }

    #[test]
    fn a_tutor_or_examiner_of_the_same_vault_hands_off_and_closes() {
        let tutor = session("t1", "tutor", "rust", "/v");
        let sessions = vec![tutor.clone()];
        let rust = Some("rust");

        let retire = started(decide("tutor", rust, "/v", &sessions, Some(&tutor)));
        assert!(retire.replaced.is_empty());
        assert_eq!(retire.caller, Some(tutor.clone()));
        let retire = started(decide("examiner", rust, "/v", &sessions, Some(&tutor)));
        assert_eq!(retire.caller, Some(tutor.clone()));

        let builder = started(decide("builder", rust, "/v", &sessions, Some(&tutor)));
        assert_eq!(builder.caller, None);
        let other_vault = started(decide("tutor", rust, "/w", &[], Some(&tutor)));
        assert_eq!(other_vault.caller, None);
        let dean = session("t9", "dean", "", "/v");
        let from_dean = started(decide("tutor", rust, "/v", &[], Some(&dean)));
        assert_eq!(from_dean.caller, None);
        let plain = session("t8", "", "", "");
        let from_plain = started(decide("tutor", rust, "/v", &[], Some(&plain)));
        assert_eq!(from_plain.caller, None);
    }

    #[test]
    fn there_is_one_dean_per_vault() {
        let dean = session("t5", "dean", "", "/v");
        let other_vault = session("t6", "dean", "", "/w");
        let tutor = session("t1", "tutor", "rust", "/v");
        let plain = session("t4", "", "", "");
        let sessions = vec![other_vault.clone(), tutor.clone(), dean.clone()];

        assert_eq!(
            decide("dean", None, "/v", &sessions, Some(&plain)),
            Decision::ShowDean {
                dean: dean.clone(),
                caller: None
            }
        );
        assert_eq!(
            decide("dean", None, "/v", &sessions, Some(&tutor)),
            Decision::ShowDean {
                dean: dean.clone(),
                caller: Some(tutor.clone())
            }
        );

        let handoff = started(decide("dean", None, "/v", &sessions, Some(&dean)));
        assert!(handoff.replaced.is_empty());
        assert_eq!(handoff.caller, Some(dean.clone()));

        let first = started(decide(
            "dean",
            None,
            "/w",
            std::slice::from_ref(&tutor),
            None,
        ));
        assert_eq!(first.caller, None);
        assert_eq!(
            other_deans(&sessions, "/v", "t4")
                .iter()
                .map(|t| t.address.as_str())
                .collect::<Vec<_>>(),
            vec!["t5"]
        );
        assert!(other_deans(&sessions, "/v", "t5").is_empty());
    }

    #[test]
    fn sessions_list_only_this_vault_with_the_dean_first() {
        let mut tutor = session("t1", "tutor", "rust", "/v");
        tutor.status = Some("idle".to_string());
        tutor.place = Some("learning / 3".to_string());
        let sessions = vec![
            tutor,
            session("t6", "dean", "", "/w"),
            session("t5", "dean", "", "/v"),
            session("t2", "examiner", "rust", "/v"),
        ];
        let views = session_views(&sessions, "/v");
        assert_eq!(
            sessions_text(&views),
            "dean      -              name-t5                    -\n\
             examiner  rust           name-t2                    -\n\
             tutor     rust           name-t1                    idle     learning / 3\n"
        );
        let json = serde_json::to_string(&views[2]).unwrap();
        assert_eq!(
            json,
            r#"{"address":"t1","name":"name-t1","role":"tutor","topic":"rust","status":"idle","where":"learning / 3"}"#
        );
        assert_eq!(sessions_text(&[]), "no live sessions in this vault\n");
    }

    #[test]
    fn terminal_names_fit_hc() {
        assert_eq!(
            base_name("tutor", Some("Linear.Algebra")),
            "opsi-tutor-linear-algebra"
        );
        assert_eq!(
            base_name("examiner", Some("a-very-long-topic-name-here")).len(),
            32
        );
    }
}
