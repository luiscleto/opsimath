//! First open and Settings, without a window: what opens at launch, where a new vault
//! goes, and what is sent to opsi for the learner's choice of agents. The agents and
//! what each can take come from `opsi config show`; nothing here lists them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::opsi::Opsi;
use crate::views::{Config, KnownAgent};

/// The roles a vault starts sessions for, in the order Settings lists them.
pub const ROLES: [&str; 5] = ["dean", "tutor", "examiner", "builder", "scout"];

/// What the window shows when the app starts.
#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    Open(PathBuf),
    /// The first-open screens: no vault given, and none remembered or, named here, the
    /// one remembered is no longer a vault.
    FirstOpen(Option<PathBuf>),
}

/// The folder given on the command line opens; without one, the vault the app last
/// opened, if it is still a vault; otherwise the first-open screens.
pub fn launch(
    given: Option<PathBuf>,
    remembered: Option<PathBuf>,
    is_vault: impl Fn(&Path) -> bool,
) -> Result<Launch> {
    if let Some(dir) = given {
        if !is_vault(&dir) {
            bail!(
                "{} is not a study folder: it has no opsimath.toml",
                dir.display()
            );
        }
        return Ok(Launch::Open(dir));
    }
    Ok(match remembered {
        Some(dir) if is_vault(&dir) => Launch::Open(dir),
        gone => Launch::FirstOpen(gone),
    })
}

pub fn is_vault(dir: &Path) -> bool {
    dir.join("opsimath.toml").is_file()
}

/// Where a new vault goes unless the learner picks another folder.
pub fn default_folder(home: &Path) -> PathBuf {
    home.join("opsimath")
}

/// The folder the learner typed: `~` stands for their home, and a relative path is read
/// from it too; `.` and `..` are resolved. `~name`, another person's home, is refused
/// rather than made into a folder of that name.
pub fn typed_folder(text: &str, home: &Path) -> Result<PathBuf, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Write the folder where your studies should live.".to_string());
    }
    let path = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        Some(_) => {
            let name = text.split('/').next().unwrap_or(text);
            return Err(format!(
                "{name} names another person's home. Write the whole path, such as /home/{}/study.",
                name.trim_start_matches('~')
            ));
        }
        None => PathBuf::from(text),
    };
    let path = if path.is_absolute() {
        path
    } else {
        home.join(path)
    };
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

/// What a folder chosen for a vault holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    /// Not there yet: opsi makes it.
    Missing,
    Empty,
    Vault,
    /// Other files, which opsi's go beside.
    Files,
    /// A file, or anything else that is not a folder.
    File,
}

/// Looks at the folder, which reads the disk: run it away from the window.
pub fn folder_kind(dir: &Path) -> Folder {
    match std::fs::metadata(dir) {
        Err(_) => Folder::Missing,
        Ok(meta) if !meta.is_dir() => Folder::File,
        Ok(_) if is_vault(dir) => Folder::Vault,
        Ok(_) => match std::fs::read_dir(dir).map(|mut entries| entries.next().is_none()) {
            Ok(true) => Folder::Empty,
            _ => Folder::Files,
        },
    }
}

/// A folder as the learner reads it: under their home, from `~`.
pub fn shown(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// The agent a role runs: one opsi knows, by name, or a whole command of the learner's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agent {
    Known(String),
    Command(String),
}

/// An agent and the model it is told to use; an empty model leaves it to the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub agent: Agent,
    pub model: String,
}

impl Pick {
    /// A choice as the form holds it: the model trimmed, and kept only for a known agent
    /// that takes one.
    pub fn new(agent: Agent, model: &str, names_model: bool) -> Pick {
        let model = match agent {
            Agent::Known(_) if names_model => model.trim().to_string(),
            _ => String::new(),
        };
        let agent = match agent {
            Agent::Command(command) => Agent::Command(command.trim().to_string()),
            known => known,
        };
        Pick { agent, model }
    }

    /// The agent's name or the whole command.
    fn word(&self) -> &str {
        match &self.agent {
            Agent::Known(name) => name,
            Agent::Command(command) => command,
        }
    }

    /// The model as an argument, joined to its flag so a model that starts with `-` is
    /// still the model.
    fn model_arg(&self) -> Option<String> {
        (!self.model.is_empty()).then(|| format!("--model={}", self.model))
    }

    /// The agent and model as `--agent=` and `--model=` arguments.
    fn agent_args(&self) -> Vec<String> {
        let mut args = vec![format!("--agent={}", self.word())];
        args.extend(self.model_arg());
        args
    }

    /// A model or a command is one line: a line break would end the value early in the
    /// file opsi writes.
    pub fn check(&self) -> Result<(), String> {
        if self.word().contains(['\n', '\r']) || self.model.contains(['\n', '\r']) {
            return Err("A model or a command is one line.".to_string());
        }
        Ok(())
    }
}

/// One agent for every role, and the roles that have their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    /// None for a vault with no agent set yet.
    pub every: Option<Pick>,
    pub own: BTreeMap<String, Pick>,
}

/// `opsi init` for a new vault in `dir` with the agent every role shares, the learner
/// channel on, and its answer as JSON.
pub fn init_args(dir: &Path, choices: &Choices) -> Vec<String> {
    let mut args = vec!["init".to_string()];
    args.extend(choices.every.iter().flat_map(Pick::agent_args));
    args.extend(["--channel".to_string(), "--json".to_string()]);
    args.extend(["--".to_string(), dir.display().to_string()]);
    args
}

/// `opsi config role` giving `role` its own agent, or with none, the shared one again.
pub fn role_args(role: &str, pick: Option<&Pick>) -> Vec<String> {
    let mut args = vec!["config".to_string(), "role".to_string(), role.to_string()];
    match pick {
        None => args.push("--default".to_string()),
        // After `--`, a command that starts with `-` is still the command.
        Some(Pick {
            agent: Agent::Command(command),
            ..
        }) => args.extend(["--".to_string(), command.clone()]),
        Some(known) => args.extend(known.agent_args()),
    }
    args
}

/// `opsi config agent`: the agent every role without its own runs.
fn every_args(pick: &Pick) -> Vec<String> {
    let mut args = vec!["config".to_string(), "agent".to_string()];
    args.extend(pick.model_arg());
    args.extend(["--".to_string(), pick.word().to_string()]);
    args
}

/// What to run after `opsi init` so each role with its own agent gets it.
pub fn after_init(choices: &Choices) -> Vec<Vec<String>> {
    ROLES
        .iter()
        .filter_map(|role| {
            choices
                .own
                .get(*role)
                .map(|pick| role_args(role, Some(pick)))
        })
        .collect()
}

/// What to run after `opsi init` to finish setting up: the changes from what the vault
/// holds, `left`, which a failed earlier attempt may have left, to `wanted`; each role's
/// own choice when the vault could not be read back.
pub fn finish_steps(left: Option<&Choices>, wanted: &Choices) -> Vec<Vec<String>> {
    match left {
        Some(left) => changes(left, wanted),
        None => after_init(wanted),
    }
}

/// What to run to turn the vault's choices `now` into `wanted`: the shared agent first,
/// then each role whose own agent changed, was given, or was taken away.
pub fn changes(now: &Choices, wanted: &Choices) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    if let Some(every) = wanted
        .every
        .as_ref()
        .filter(|every| now.every.as_ref() != Some(every))
    {
        out.push(every_args(every));
    }
    for role in ROLES {
        let wanted_own = wanted.own.get(role);
        if now.own.get(role) != wanted_own {
            out.push(role_args(role, wanted_own));
        }
    }
    out
}

/// The vault's choices as `opsi config show` gives them; none outside a vault. The
/// shared agent is opsi's `agent`; from an opsi that does not give it, it is read from a
/// role with no command of its own, the dean, tutor or examiner first, since builder and
/// scout run it unattended.
pub fn current(config: &Config) -> Option<Choices> {
    let roles = config.roles.as_ref()?;
    let pick = |role: &crate::views::RoleCommand| {
        let agent = match (&role.agent, &role.command) {
            (Some(name), _) => Agent::Known(name.clone()),
            (None, Some(command)) => Agent::Command(command.clone()),
            (None, None) => return None,
        };
        Some(Pick {
            agent,
            model: role.model.clone().unwrap_or_default(),
        })
    };
    let shared = roles
        .iter()
        .filter(|r| !r.own)
        .min_by_key(|r| !matches!(r.role.as_str(), "dean" | "tutor" | "examiner"))
        .or_else(|| roles.first());
    let every = match &config.agent {
        Some(agent) => match (&agent.agent, &agent.command) {
            (Some(name), _) => Some(Pick {
                agent: Agent::Known(name.clone()),
                model: agent.model.clone().unwrap_or_default(),
            }),
            (None, Some(command)) => Some(Pick {
                agent: Agent::Command(command.clone()),
                model: String::new(),
            }),
            (None, None) => None,
        },
        None => shared.and_then(pick),
    };
    Some(Choices {
        every,
        own: roles
            .iter()
            .filter(|r| r.own)
            .filter_map(|r| Some((r.role.clone(), pick(r)?)))
            .collect(),
    })
}

/// What opsi doubts about the roles' commands, in the learner's words: one that runs a
/// program not installed here, and one opsi finds a problem with.
pub fn warnings(config: &Config) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for role in config.roles.iter().flatten() {
        let whose = if role.own {
            format!("The {}'s command", role.role)
        } else {
            "The shared command".to_string()
        };
        let line = match (&role.problem, role.on_path, &role.program) {
            (Some(problem), _, _) => format!("{whose}: {}.", problem.trim_end_matches('.')),
            (None, Some(false), Some(program)) => {
                format!("{whose} runs {program}, which is not installed here.")
            }
            _ => continue,
        };
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out
}

/// The agent a new vault starts with: the first known one that is installed, else the
/// first known one, so setup can finish before any is installed.
pub fn first_choice(config: &Config) -> Option<Pick> {
    config
        .agents
        .iter()
        .find(|a| a.installed)
        .or_else(|| config.agents.first())
        .map(|a| Pick {
            agent: Agent::Known(a.name.clone()),
            model: String::new(),
        })
}

/// The learner's home, which `~` stands for; an empty or missing HOME falls back to
/// the working folder, never to a relative path that would land in another folder.
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Readies an existing vault for the app: turns the learner channel on unless it is,
/// so a vault the app cannot write to but that has it on still opens.
pub fn ready_to_open(dir: &std::path::Path) -> anyhow::Result<()> {
    let vault = Opsi::new(dir.to_path_buf());
    if vault.config()?.channel != Some(true) {
        vault.channel_on()?;
    }
    Ok(())
}

/// What the app says when the session host (`hc`) is missing.
pub fn missing_host_message(missing: Option<&str>) -> String {
    let name = match missing {
        None | Some("hc") => "herdr-core (hc)".to_string(),
        Some(other) => format!("herdr-core ({other})"),
    };
    format!(
        "{name}, which runs the agents, is not installed. Lessons and exams cannot start until you install it; you can still finish setting up."
    )
}

/// Checks the shared agent and each role override in order, returning the error message
/// and whether the failure belongs to a per-role override.
pub fn validate_choices(every: Option<&Pick>, own: &[(&str, &Pick)]) -> Result<(), (String, bool)> {
    let every = every.ok_or_else(|| ("Choose the agent every role runs.".to_string(), false))?;
    if every.agent == Agent::Command(String::new()) {
        return Err(("Write the command, or choose an agent.".to_string(), false));
    }
    every.check().map_err(|err| (err, false))?;
    for (role, pick) in own {
        if pick.agent == Agent::Command(String::new()) {
            return Err((
                format!("Write a command for the {role}, or choose an agent."),
                true,
            ));
        }
        pick.check().map_err(|err| (err, true))?;
    }
    Ok(())
}

/// Plain error message when creating or setting up a study folder fails.
pub fn init_failure_message(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    if lower.contains("permission denied")
        || lower.contains("read-only")
        || lower.contains("os error")
        || lower.contains("creating ")
    {
        "Could not create the study folder here. Go back and choose another folder, or check that you have permission to write to it.".to_string()
    } else {
        format!(
            "Could not set up the study folder: {error}. Go back and choose another folder, or check its permissions."
        )
    }
}

/// Plain error message when saving settings fails.
pub fn save_failure_message(error: &str) -> String {
    if is_write_failure(error) {
        "Could not save your settings because the study folder cannot be written to. Check its permissions and try again.".to_string()
    } else {
        format!("Could not save your settings: {error}")
    }
}

/// Plain error message when opening an existing study folder fails.
pub fn open_folder_failure_message(error: &str) -> String {
    if is_write_failure(error) {
        "Could not open that study folder because it cannot be written to. Check its permissions and try again.".to_string()
    } else {
        format!("Could not open that study folder: {error}")
    }
}

/// Plain error message when turning in-app messages on fails.
pub fn channel_failure_message(error: &str) -> String {
    if is_write_failure(error) {
        "Could not turn in-app messages on because the study folder cannot be written to. Check its permissions and try again.".to_string()
    } else {
        format!("Could not turn in-app messages on: {error}")
    }
}

fn is_write_failure(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("permission denied")
        || lower.contains("read-only")
        || lower.contains("os error")
        || lower.contains(".tmp")
}

/// What the Settings form starts showing for `saved`: `saved` as-is when a shared agent
/// is configured, or with `first_choice(config)` pre-selected when none is set yet so an
/// untouched form does not report unsaved changes.
pub fn initial_baseline(config: &Config, saved: &Choices) -> Choices {
    Choices {
        every: saved.every.clone().or_else(|| first_choice(config)),
        own: saved.own.clone(),
    }
}

/// Moves `delta` (-1 or +1) from `current` to the next enabled option, wrapping around.
pub fn step_enabled(current: Option<usize>, enabled: &[bool], delta: isize) -> Option<usize> {
    let count = enabled.len();
    if count == 0 || !enabled.iter().any(|&ok| ok) {
        return None;
    }
    let step = if delta < 0 { count - 1 } else { 1 };
    let mut index = match current {
        Some(i) if i < count => (i + step) % count,
        _ if delta < 0 => count - 1,
        _ => 0,
    };
    for _ in 0..count {
        if enabled[index] {
            return Some(index);
        }
        index = (index + step) % count;
    }
    None
}

/// Whether known agent `agents[index]` can be chosen as the shared agent: installed, or
/// when none are installed, or already selected or loaded from the study folder.
pub fn main_choosable(
    agents: &[KnownAgent],
    index: usize,
    selected: Option<&str>,
    loaded: Option<&str>,
) -> bool {
    let Some(agent) = agents.get(index) else {
        return false;
    };
    let none_installed = !agents.iter().any(|agent| agent.installed);
    agent.installed
        || none_installed
        || selected == Some(agent.name.as_str())
        || loaded == Some(agent.name.as_str())
}

/// Whether `agent` shows in a per-role agent list: installed, or selected or loaded for
/// that role.
pub fn role_agent_visible(
    agent: &KnownAgent,
    selected: Option<&str>,
    loaded: Option<&str>,
) -> bool {
    agent.installed || selected == Some(agent.name.as_str()) || loaded == Some(agent.name.as_str())
}

/// Whether the form's current agent choices differ from the vault's saved `now` choices.
pub fn has_unsaved_changes(now: &Choices, form: Result<&Choices, &str>) -> bool {
    match form {
        Ok(wanted) => !changes(now, wanted).is_empty(),
        Err(_) => now.every.is_some() || !now.own.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Agent, Choices, Folder, Launch, Pick, after_init, changes, channel_failure_message,
        current, finish_steps, first_choice, folder_kind, has_unsaved_changes, init_args,
        init_failure_message, initial_baseline, launch, main_choosable, missing_host_message,
        open_folder_failure_message, role_agent_visible, role_args, save_failure_message, shown,
        step_enabled, typed_folder, validate_choices, warnings,
    };
    use crate::views::{Config, KnownAgent, parse};
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    fn known(name: &str, model: &str) -> Pick {
        Pick {
            agent: Agent::Known(name.into()),
            model: model.into(),
        }
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn launch_opens_the_given_vault_else_the_remembered_one_else_first_open() {
        let vaults = [PathBuf::from("/v/a"), PathBuf::from("/v/b")];
        let is_vault = |dir: &Path| vaults.iter().any(|v| v == dir);
        let a = || Some(PathBuf::from("/v/a"));
        let b = || Some(PathBuf::from("/v/b"));
        assert_eq!(
            launch(a(), b(), is_vault).unwrap(),
            Launch::Open("/v/a".into())
        );
        assert_eq!(
            launch(None, b(), is_vault).unwrap(),
            Launch::Open("/v/b".into())
        );
        assert_eq!(
            launch(None, None, is_vault).unwrap(),
            Launch::FirstOpen(None)
        );
        assert_eq!(
            launch(None, Some("/gone".into()), is_vault).unwrap(),
            Launch::FirstOpen(Some("/gone".into())),
            "a remembered folder that is no longer a vault, which first open names"
        );
        let error = launch(Some("/notes".into()), b(), is_vault).unwrap_err();
        assert!(format!("{error}").contains("not a study folder"), "{error}");
    }

    #[test]
    fn a_typed_folder_reads_from_home() {
        let home = Path::new("/home/a");
        assert_eq!(typed_folder(" ~/study ", home), Ok("/home/a/study".into()));
        assert_eq!(typed_folder("~", home), Ok("/home/a".into()));
        assert_eq!(typed_folder("study", home), Ok("/home/a/study".into()));
        assert_eq!(typed_folder("/srv/v", home), Ok("/srv/v".into()));
        assert_eq!(
            typed_folder("~/notes/../study/./v", home),
            Ok("/home/a/study/v".into())
        );
        assert!(
            typed_folder("~bob/x", home)
                .unwrap_err()
                .contains("another person's home"),
            "never a folder named ~bob"
        );
        assert!(typed_folder("  ", home).is_err());
        assert_eq!(shown(Path::new("/home/a/opsimath"), home), "~/opsimath");
        assert_eq!(shown(Path::new("/srv/v"), home), "/srv/v");
    }

    #[test]
    fn a_folder_says_what_it_holds() {
        let root = std::env::temp_dir().join(format!("opsimath-kind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("empty")).unwrap();
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("notes/a.txt"), "x").unwrap();
        std::fs::create_dir_all(root.join("vault")).unwrap();
        std::fs::write(root.join("vault/opsimath.toml"), "").unwrap();
        std::fs::write(root.join("file"), "x").unwrap();
        assert_eq!(folder_kind(&root.join("none")), Folder::Missing);
        assert_eq!(folder_kind(&root.join("empty")), Folder::Empty);
        assert_eq!(folder_kind(&root.join("notes")), Folder::Files);
        assert_eq!(folder_kind(&root.join("vault")), Folder::Vault);
        assert_eq!(folder_kind(&root.join("file")), Folder::File);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_vault_is_made_with_the_shared_agent_then_each_roles_own() {
        let mut own = BTreeMap::new();
        own.insert("examiner".to_string(), known("codex", "gpt-5"));
        own.insert(
            "scout".to_string(),
            Pick {
                agent: Agent::Command("mycli --flag {message}".into()),
                model: String::new(),
            },
        );
        let choices = Choices {
            every: Some(known("claude", "sonnet")),
            own,
        };
        assert_eq!(
            init_args(Path::new("/home/a/opsimath"), &choices),
            strings(&[
                "init",
                "--agent=claude",
                "--model=sonnet",
                "--channel",
                "--json",
                "--",
                "/home/a/opsimath",
            ])
        );
        assert_eq!(
            after_init(&choices),
            [
                strings(&[
                    "config",
                    "role",
                    "examiner",
                    "--agent=codex",
                    "--model=gpt-5"
                ]),
                strings(&["config", "role", "scout", "--", "mycli --flag {message}"]),
            ]
        );
        let plain = Choices {
            every: Some(known("opencode", "")),
            own: BTreeMap::new(),
        };
        assert_eq!(
            init_args(Path::new("/v"), &plain),
            strings(&[
                "init",
                "--agent=opencode",
                "--channel",
                "--json",
                "--",
                "/v"
            ])
        );
        assert!(after_init(&plain).is_empty());
    }

    #[test]
    fn a_model_is_kept_only_for_an_agent_that_takes_one() {
        assert_eq!(
            Pick::new(Agent::Known("claude".into()), " opus ", true),
            known("claude", "opus")
        );
        assert_eq!(
            Pick::new(Agent::Known("opencode".into()), "opus", false),
            known("opencode", "")
        );
        assert_eq!(
            Pick::new(Agent::Command(" my-cli {message} ".into()), "opus", true),
            Pick {
                agent: Agent::Command("my-cli {message}".into()),
                model: String::new()
            }
        );
        assert_eq!(
            role_args("dean", None),
            strings(&["config", "role", "dean", "--default"])
        );
    }

    #[test]
    fn settings_send_only_what_changed() {
        let mut own = BTreeMap::new();
        own.insert("examiner".to_string(), known("codex", ""));
        let now = Choices {
            every: Some(known("claude", "")),
            own,
        };
        assert!(changes(&now, &now).is_empty());

        let mut wanted = now.clone();
        wanted.every = Some(known("gemini", "pro"));
        wanted.own.remove("examiner");
        wanted.own.insert("tutor".into(), known("claude", "opus"));
        assert_eq!(
            changes(&now, &wanted),
            [
                strings(&["config", "agent", "--model=pro", "--", "gemini"]),
                strings(&["config", "role", "tutor", "--agent=claude", "--model=opus"]),
                strings(&["config", "role", "examiner", "--default"]),
            ]
        );
    }

    #[test]
    fn typed_words_reach_opsi_as_values_never_as_flags() {
        let dashed = |command: &str| Pick {
            agent: Agent::Command(command.into()),
            model: String::new(),
        };
        assert_eq!(
            role_args("examiner", Some(&dashed("--default"))),
            strings(&["config", "role", "examiner", "--", "--default"]),
            "a command that reads like a flag is the command"
        );
        assert_eq!(
            role_args("examiner", Some(&dashed("-mycli"))),
            strings(&["config", "role", "examiner", "--", "-mycli"])
        );
        assert_eq!(
            role_args("tutor", Some(&known("claude", "-fast"))),
            strings(&["config", "role", "tutor", "--agent=claude", "--model=-fast"])
        );
        let mut every = Choices {
            every: Some(dashed("--help")),
            own: BTreeMap::new(),
        };
        let none = Choices {
            every: None,
            own: BTreeMap::new(),
        };
        assert_eq!(
            changes(&none, &every),
            [strings(&["config", "agent", "--", "--help"])]
        );
        every.every = Some(known("claude", "--model opus"));
        assert_eq!(
            changes(&none, &every),
            [strings(&[
                "config",
                "agent",
                "--model=--model opus",
                "--",
                "claude"
            ])]
        );
        assert_eq!(
            init_args(Path::new("-v"), &every),
            strings(&[
                "init",
                "--agent=claude",
                "--model=--model opus",
                "--channel",
                "--json",
                "--",
                "-v"
            ])
        );
        assert_eq!(
            Pick::new(Agent::Known("claude".into()), "opus\n--help", true).check(),
            Err("A model or a command is one line.".to_string())
        );
        assert_eq!(known("claude", "opus").check(), Ok(()));
    }

    #[test]
    fn a_retried_setup_undoes_what_the_failed_attempt_left() {
        let mut own = BTreeMap::new();
        own.insert("examiner".to_string(), known("codex", ""));
        let left = Choices {
            every: Some(known("claude", "")),
            own,
        };
        let mut wanted = Choices {
            every: Some(known("claude", "")),
            own: BTreeMap::new(),
        };
        wanted.own.insert("tutor".into(), known("claude", "opus"));
        assert_eq!(
            finish_steps(Some(&left), &wanted),
            [
                strings(&["config", "role", "tutor", "--agent=claude", "--model=opus"]),
                strings(&["config", "role", "examiner", "--default"]),
            ]
        );
        assert_eq!(
            finish_steps(None, &wanted),
            after_init(&wanted),
            "a vault opsi cannot read back gets each role's own choice"
        );
    }

    #[test]
    fn the_shared_agent_comes_from_opsi_when_it_says() {
        let own = |role: &str, command: &str, agent: &str| {
            format!(
                r#"{{"role":"{role}","command":"{command}","agent":"{agent}","model":null,"own":true}}"#
            )
        };
        let roles = ["dean", "tutor", "examiner", "builder", "scout"]
            .map(|role| own(role, "claude", "claude"))
            .join(",");
        let with = format!(
            r#"{{"vault":"v","host":{{"present":true}},"agents":[],"roles":[{roles}],
              "agent":{{"command":"gemini","agent":"gemini","model":null}}}}"#
        );
        let config: Config = parse("config show", &with).unwrap();
        assert_eq!(
            current(&config).unwrap().every,
            Some(known("gemini", "")),
            "every role has its own, so only opsi knows the shared one"
        );
        let unset = with.replace(
            r#""agent":{"command":"gemini","agent":"gemini","model":null}"#,
            r#""agent":{"command":null,"agent":null,"model":null}"#,
        );
        let config: Config = parse("config show", &unset).unwrap();
        assert_eq!(current(&config).unwrap().every, None);
    }

    #[test]
    fn opsis_doubts_about_a_command_reach_the_learner() {
        let json = r#"{"vault":"v","host":{"present":true},"agents":[],"roles":[
            {"role":"dean","command":"gemini","program":"gemini","on_path":false,"problem":null,"agent":"gemini","own":false},
            {"role":"builder","command":"gemini","program":"gemini","on_path":false,"problem":null,"agent":"gemini","own":false},
            {"role":"tutor","command":"mycli {message}","program":"mycli","on_path":false,"problem":null,"own":true},
            {"role":"scout","command":"x \"unclosed","program":null,"on_path":null,"problem":"the command has an unclosed quote","own":true}]}"#;
        let config: Config = parse("config show", json).unwrap();
        assert_eq!(
            warnings(&config),
            [
                "The shared command runs gemini, which is not installed here.",
                "The tutor's command runs mycli, which is not installed here.",
                "The scout's command: the command has an unclosed quote.",
            ]
        );
    }

    #[test]
    fn clearing_a_model_sends_the_agent_alone() {
        let now = Choices {
            every: Some(known("claude", "opus")),
            own: BTreeMap::new(),
        };
        let wanted = Choices {
            every: Some(known("claude", "")),
            own: BTreeMap::new(),
        };
        assert_eq!(
            changes(&now, &wanted),
            [strings(&["config", "agent", "--", "claude"])]
        );
    }

    #[test]
    fn a_vault_with_no_agent_set_reads_and_saves() {
        let json = r#"{"vault":"v","channel":false,"host":{"present":true},
          "agents":[{"name":"claude","label":"Claude Code","program":"claude","installed":true,"names_model":true}],
          "roles":[
            {"role":"dean","command":null,"agent":null,"model":null,"own":false},
            {"role":"tutor","command":null,"agent":null,"model":null,"own":false},
            {"role":"examiner","command":null,"agent":null,"model":null,"own":false},
            {"role":"builder","command":null,"agent":null,"model":null,"own":false},
            {"role":"scout","command":null,"agent":null,"model":null,"own":false}]}"#;
        let config: Config = parse("config show", json).unwrap();
        let now = current(&config).unwrap();
        assert_eq!(now.every, None, "no agent is set yet");
        let wanted = Choices {
            every: Some(known("claude", "")),
            own: BTreeMap::new(),
        };
        assert_eq!(
            changes(&now, &wanted),
            [strings(&["config", "agent", "--", "claude"])],
            "saving sets the shared agent"
        );
    }

    #[test]
    fn the_vaults_choices_read_from_config_show() {
        let json = r#"{"vault":"v","channel":true,"host":{"present":false,"missing":"hc"},
          "agents":[{"name":"claude","label":"Claude Code","program":"claude","installed":false,"names_model":true,"model_flag":"--model"},
                    {"name":"codex","label":"Codex","program":"codex","installed":true,"names_model":true,"model_flag":"--model"}],
          "roles":[
            {"role":"dean","command":"claude --model sonnet","agent":"claude","model":"sonnet","own":false},
            {"role":"tutor","command":"mycli --flag {message}","agent":null,"model":null,"own":true},
            {"role":"examiner","command":"codex --model gpt-5","agent":"codex","model":"gpt-5","own":true},
            {"role":"builder","command":"claude --permission-mode auto --model sonnet","agent":"claude","model":"sonnet","own":false},
            {"role":"scout","command":"claude --permission-mode auto --model sonnet","agent":"claude","model":"sonnet","own":false}]}"#;
        let config: Config = parse("config show", json).unwrap();
        let choices = current(&config).unwrap();
        assert_eq!(choices.every, Some(known("claude", "sonnet")));
        assert_eq!(
            choices.own.get("tutor"),
            Some(&Pick {
                agent: Agent::Command("mycli --flag {message}".into()),
                model: String::new()
            })
        );
        assert_eq!(choices.own.get("examiner"), Some(&known("codex", "gpt-5")));
        assert_eq!(choices.own.len(), 2);
        assert_eq!(first_choice(&config), Some(known("codex", "")));

        let outside = r#"{"vault":null,"roles":null,"channel":null,"host":{"present":true,"missing":null},
          "agents":[{"name":"claude","label":"Claude Code","program":"claude","installed":false,"names_model":true,"model_flag":"--model"}]}"#;
        let outside: Config = parse("config show", outside).unwrap();
        assert_eq!(current(&outside), None);
        assert_eq!(
            first_choice(&outside),
            Some(known("claude", "")),
            "with none installed, setup can still finish"
        );
    }

    #[test]
    fn arrow_stepping_skips_disabled_options_and_wraps() {
        let enabled = [true, false, true, false, true];
        assert_eq!(step_enabled(Some(0), &enabled, 1), Some(2));
        assert_eq!(step_enabled(Some(2), &enabled, 1), Some(4));
        assert_eq!(step_enabled(Some(4), &enabled, 1), Some(0));
        assert_eq!(step_enabled(Some(0), &enabled, -1), Some(4));
        assert_eq!(step_enabled(Some(4), &enabled, -1), Some(2));
        assert_eq!(step_enabled(None, &enabled, 1), Some(0));
        assert_eq!(step_enabled(None, &enabled, -1), Some(4));
        assert_eq!(step_enabled(Some(0), &[false, false], 1), None);
        assert_eq!(step_enabled(Some(0), &[], 1), None);
        assert_eq!(step_enabled(Some(1), &[false, true, false], 1), Some(1));
    }

    #[test]
    fn unsaved_changes_detects_edits_and_invalid_forms() {
        let now = Choices {
            every: Some(known("claude", "sonnet")),
            own: BTreeMap::new(),
        };
        assert!(!has_unsaved_changes(&now, Ok(&now)));

        let mut edited_model = now.clone();
        edited_model.every = Some(known("claude", "opus"));
        assert!(has_unsaved_changes(&now, Ok(&edited_model)));

        let mut edited_role = now.clone();
        edited_role
            .own
            .insert("examiner".into(), known("codex", ""));
        assert!(has_unsaved_changes(&now, Ok(&edited_role)));

        assert!(
            has_unsaved_changes(&now, Err("Write the command, or choose an agent.")),
            "switching to an empty command differs from the saved agent"
        );

        let unset = Choices {
            every: None,
            own: BTreeMap::new(),
        };
        assert!(
            !has_unsaved_changes(&unset, Err("Write the command, or choose an agent.")),
            "an unset vault with an empty form has nothing unsaved yet"
        );

        let unset_json = r#"{"vault":"v","channel":true,"host":{"present":true,"missing":null},
          "agents":[{"name":"claude","label":"Claude Code","program":"claude","installed":true,"names_model":true,"model_flag":"--model"},
                    {"name":"codex","label":"Codex","program":"codex","installed":true,"names_model":true,"model_flag":"--model"}],
          "roles":[
            {"role":"dean","command":"","agent":null,"model":null,"own":false}]}"#;
        let unset_config: Config = parse("config show", unset_json).unwrap();
        let baseline = initial_baseline(&unset_config, &unset);
        let preselected = Choices {
            every: first_choice(&unset_config),
            own: BTreeMap::new(),
        };
        assert!(
            !has_unsaved_changes(&baseline, Ok(&preselected)),
            "an untouched unset study folder pre-selecting first_choice is not dirty"
        );
        let edited = Choices {
            every: Some(known("codex", "")),
            own: BTreeMap::new(),
        };
        assert!(
            has_unsaved_changes(&baseline, Ok(&edited)),
            "choosing another agent on an unset study folder is dirty"
        );
    }

    #[test]
    fn save_failure_message_hides_temp_file_and_os_errors() {
        let msg = save_failure_message(
            "writing /ro/opsimath.toml.991910.tmp: Permission denied (os error 13)",
        );
        assert!(msg.contains("cannot be written to"));
        assert!(!msg.contains(".tmp"));
        assert!(!msg.contains("os error 13"));
    }

    #[test]
    fn missing_host_names_herdr_core() {
        assert!(
            missing_host_message(Some("hc"))
                .starts_with("herdr-core (hc), which runs the agents, is not installed.")
        );
        assert!(
            missing_host_message(None)
                .starts_with("herdr-core (hc), which runs the agents, is not installed.")
        );
        assert!(
            missing_host_message(Some("hc-dev"))
                .starts_with("herdr-core (hc-dev), which runs the agents, is not installed.")
        );
    }

    #[test]
    fn validate_choices_names_the_role_missing_a_command() {
        let shared = known("claude", "");
        let empty_cmd = Pick {
            agent: Agent::Command(String::new()),
            model: String::new(),
        };
        assert_eq!(
            validate_choices(Some(&empty_cmd), &[("examiner", &empty_cmd)]),
            Err(("Write the command, or choose an agent.".into(), false))
        );
        assert_eq!(
            validate_choices(Some(&shared), &[("examiner", &empty_cmd)]),
            Err((
                "Write a command for the examiner, or choose an agent.".into(),
                true
            ))
        );
        assert_eq!(
            validate_choices(Some(&shared), &[("tutor", &known("codex", ""))]),
            Ok(())
        );
    }

    #[test]
    fn init_failure_message_hides_raw_os_permission_errors() {
        for raw in [
            "creating /ro/study: Permission denied (os error 13)",
            "Read-only file system",
        ] {
            let msg = init_failure_message(raw);
            assert!(msg.contains("Go back and choose another folder"), "{raw}");
            assert!(!msg.contains("os error 13"), "{raw}");
            assert!(!msg.contains("Read-only"), "{raw}");
        }
    }

    #[test]
    fn open_folder_and_channel_failure_messages_name_their_own_action() {
        for raw in [
            "Permission denied (os error 13)",
            "Read-only file system",
            "writing /vault/.opsimath/agents.toml.tmp failed",
        ] {
            let open = open_folder_failure_message(raw);
            assert!(
                open.starts_with("Could not open that study folder because"),
                "{raw}"
            );
            assert!(!open.contains("save your settings"), "{raw}");
            let chan = channel_failure_message(raw);
            assert!(
                chan.starts_with("Could not turn in-app messages on because"),
                "{raw}"
            );
            assert!(!chan.contains("save your settings"), "{raw}");
        }
        assert_eq!(
            open_folder_failure_message("corrupt toml"),
            "Could not open that study folder: corrupt toml"
        );
        assert_eq!(
            channel_failure_message("opsi failed"),
            "Could not turn in-app messages on: opsi failed"
        );
    }

    #[test]
    fn agent_choosability_and_role_visibility_allow_installed_selected_or_loaded() {
        let agent = |name: &str, installed: bool| KnownAgent {
            name: name.into(),
            label: name.into(),
            program: name.into(),
            installed,
            names_model: true,
        };
        let mixed = [agent("claude", true), agent("codex", false)];
        assert!(main_choosable(&mixed, 0, None, None));
        assert!(!main_choosable(&mixed, 1, None, None));
        assert!(main_choosable(&mixed, 1, Some("codex"), None));
        assert!(main_choosable(&mixed, 1, None, Some("codex")));
        assert!(!main_choosable(&mixed, 9, None, None));

        let none = [agent("claude", false), agent("codex", false)];
        assert!(
            main_choosable(&none, 1, None, None),
            "when no agent is installed, every listed agent is choosable"
        );

        assert!(role_agent_visible(&mixed[0], None, None));
        assert!(!role_agent_visible(&mixed[1], None, None));
        assert!(role_agent_visible(&mixed[1], Some("codex"), None));
        assert!(role_agent_visible(&mixed[1], None, Some("codex")));
    }
}
