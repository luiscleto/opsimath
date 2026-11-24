//! First open and Settings, without a window: what opens at launch, where a new vault
//! goes, and what is sent to opsi for the learner's choice of agents. The agents and
//! what each can take come from `opsi config show`; nothing here lists them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::views::Config;

/// The roles a vault starts sessions for, in the order Settings lists them.
pub const ROLES: [&str; 5] = ["dean", "tutor", "examiner", "builder", "scout"];

/// What the window shows when the app starts.
#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    Open(PathBuf),
    /// The first-open screens: no vault given and none remembered.
    FirstOpen,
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
                "{} is not an opsimath vault: it has no opsimath.toml",
                dir.display()
            );
        }
        return Ok(Launch::Open(dir));
    }
    Ok(remembered
        .filter(|dir| is_vault(dir))
        .map_or(Launch::FirstOpen, Launch::Open))
}

pub fn is_vault(dir: &Path) -> bool {
    dir.join("opsimath.toml").is_file()
}

/// Where a new vault goes unless the learner picks another folder.
pub fn default_folder(home: &Path) -> PathBuf {
    home.join("opsimath")
}

/// The folder the learner typed: `~` stands for their home, and a relative path is read
/// from it too. None for nothing typed.
pub fn typed_folder(text: &str, home: &Path) -> Option<PathBuf> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let path = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(text),
    };
    Some(if path.is_absolute() {
        path
    } else {
        home.join(path)
    })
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

    /// The agent and model as `--agent` and `--model` arguments.
    fn agent_args(&self) -> Vec<String> {
        let mut args = vec!["--agent".to_string()];
        match &self.agent {
            Agent::Known(name) => args.push(name.clone()),
            Agent::Command(command) => args.push(command.clone()),
        }
        if !self.model.is_empty() {
            args.extend(["--model".to_string(), self.model.clone()]);
        }
        args
    }
}

/// One agent for every role, and the roles that have their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    pub every: Pick,
    pub own: BTreeMap<String, Pick>,
}

/// `opsi init` for a new vault in `dir` with the agent every role shares, the learner
/// channel on, and its answer as JSON.
pub fn init_args(dir: &Path, choices: &Choices) -> Vec<String> {
    let mut args = vec!["init".to_string(), dir.display().to_string()];
    args.extend(choices.every.agent_args());
    args.extend(["--channel".to_string(), "--json".to_string()]);
    args
}

/// `opsi config role` giving `role` its own agent, or with none, the shared one again.
pub fn role_args(role: &str, pick: Option<&Pick>) -> Vec<String> {
    let mut args = vec!["config".to_string(), "role".to_string(), role.to_string()];
    match pick {
        None => args.push("--default".to_string()),
        Some(Pick {
            agent: Agent::Command(command),
            ..
        }) => args.push(command.clone()),
        Some(known) => args.extend(known.agent_args()),
    }
    args
}

/// `opsi config agent`: the agent every role without its own runs.
fn every_args(pick: &Pick) -> Vec<String> {
    let mut args = vec!["config".to_string(), "agent".to_string()];
    let agent = pick.agent_args();
    args.extend(agent.into_iter().skip(1));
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

/// What to run to turn the vault's choices `now` into `wanted`: the shared agent first,
/// then each role whose own agent changed, was given, or was taken away.
pub fn changes(now: &Choices, wanted: &Choices) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    if now.every != wanted.every {
        out.push(every_args(&wanted.every));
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
/// shared agent is read from a role that has no command of its own, the dean, tutor or
/// examiner first, since builder and scout run it unattended.
pub fn current(config: &Config) -> Option<Choices> {
    let roles = config.roles.as_ref()?;
    let pick = |role: &crate::views::RoleCommand| Pick {
        agent: match &role.agent {
            Some(name) => Agent::Known(name.clone()),
            None => Agent::Command(role.command.clone()),
        },
        model: role.model.clone().unwrap_or_default(),
    };
    let shared = roles
        .iter()
        .filter(|r| !r.own)
        .min_by_key(|r| !matches!(r.role.as_str(), "dean" | "tutor" | "examiner"))
        .or_else(|| roles.first())?;
    Some(Choices {
        every: pick(shared),
        own: roles
            .iter()
            .filter(|r| r.own)
            .map(|r| (r.role.clone(), pick(r)))
            .collect(),
    })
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

#[cfg(test)]
mod tests {
    use super::{
        Agent, Choices, Launch, Pick, after_init, changes, current, first_choice, init_args,
        launch, role_args, shown, typed_folder,
    };
    use crate::views::{Config, parse};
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
        assert_eq!(launch(None, None, is_vault).unwrap(), Launch::FirstOpen);
        assert_eq!(
            launch(None, Some("/gone".into()), is_vault).unwrap(),
            Launch::FirstOpen,
            "a remembered folder that is no longer a vault"
        );
        let error = launch(Some("/notes".into()), b(), is_vault).unwrap_err();
        assert!(
            format!("{error}").contains("not an opsimath vault"),
            "{error}"
        );
    }

    #[test]
    fn a_typed_folder_reads_from_home() {
        let home = Path::new("/home/a");
        assert_eq!(
            typed_folder(" ~/study ", home),
            Some("/home/a/study".into())
        );
        assert_eq!(typed_folder("~", home), Some("/home/a".into()));
        assert_eq!(typed_folder("study", home), Some("/home/a/study".into()));
        assert_eq!(typed_folder("/srv/v", home), Some("/srv/v".into()));
        assert_eq!(typed_folder("~bob/x", home), Some("/home/a/~bob/x".into()));
        assert_eq!(typed_folder("  ", home), None);
        assert_eq!(shown(Path::new("/home/a/opsimath"), home), "~/opsimath");
        assert_eq!(shown(Path::new("/srv/v"), home), "/srv/v");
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
            every: known("claude", "sonnet"),
            own,
        };
        assert_eq!(
            init_args(Path::new("/home/a/opsimath"), &choices),
            strings(&[
                "init",
                "/home/a/opsimath",
                "--agent",
                "claude",
                "--model",
                "sonnet",
                "--channel",
                "--json"
            ])
        );
        assert_eq!(
            after_init(&choices),
            [
                strings(&[
                    "config", "role", "examiner", "--agent", "codex", "--model", "gpt-5"
                ]),
                strings(&["config", "role", "scout", "mycli --flag {message}"]),
            ]
        );
        let plain = Choices {
            every: known("opencode", ""),
            own: BTreeMap::new(),
        };
        assert_eq!(
            init_args(Path::new("/v"), &plain),
            strings(&["init", "/v", "--agent", "opencode", "--channel", "--json"])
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
            every: known("claude", ""),
            own,
        };
        assert!(changes(&now, &now).is_empty());

        let mut wanted = now.clone();
        wanted.every = known("gemini", "pro");
        wanted.own.remove("examiner");
        wanted.own.insert("tutor".into(), known("claude", "opus"));
        assert_eq!(
            changes(&now, &wanted),
            [
                strings(&["config", "agent", "gemini", "--model", "pro"]),
                strings(&[
                    "config", "role", "tutor", "--agent", "claude", "--model", "opus"
                ]),
                strings(&["config", "role", "examiner", "--default"]),
            ]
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
        assert_eq!(choices.every, known("claude", "sonnet"));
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
}
