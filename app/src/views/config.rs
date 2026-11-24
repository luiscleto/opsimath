//! `opsi config show` and `init`: the vault's agents, the limits on attached files, and
//! the session host.

use serde::Deserialize;

/// `opsi config show --json`: inside a vault, each role's command; anywhere, the agents
/// opsi knows and whether the session host is there.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub vault: Option<String>,
    #[serde(default)]
    pub roles: Option<Vec<RoleCommand>>,
    pub agents: Vec<KnownAgent>,
    #[serde(default)]
    pub channel: Option<bool>,
    pub host: Host,
    /// How many files a message may carry and how large each; none outside a vault, or
    /// from an opsi that cannot attach files.
    #[serde(default)]
    pub attachments: Option<Limits>,
    /// The shared agent; none outside a vault, or from an opsi that does not say.
    #[serde(default)]
    pub agent: Option<SharedAgent>,
}

/// opsi's limits on what one reply or tell carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Limits {
    pub max_files: usize,
    /// In megabytes of 1,000,000 bytes.
    pub max_mb: u64,
}

/// The command one role starts with.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RoleCommand {
    pub role: String,
    /// None while the vault has no agent set.
    #[serde(default)]
    pub command: Option<String>,
    /// The known agent the command runs, if it is one.
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The role has a command of its own rather than the shared one.
    #[serde(default)]
    pub own: bool,
    /// The program the command runs, and whether it is found on PATH.
    #[serde(default)]
    pub program: Option<String>,
    #[serde(default)]
    pub on_path: Option<bool>,
    /// What opsi finds wrong with the command, such as an unclosed quote.
    #[serde(default)]
    pub problem: Option<String>,
}

/// The vault's shared agent, as opsi gives it: each part none when it is not set, or,
/// for the agent and model, when the command is not a known agent's.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SharedAgent {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

/// An agent CLI opsi knows how to start.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct KnownAgent {
    pub name: String,
    pub label: String,
    pub program: String,
    pub installed: bool,
    /// opsi can pass it a model.
    pub names_model: bool,
}

/// Whether the session host is there, and if not, the program that is missing.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Host {
    pub present: bool,
    #[serde(default)]
    pub missing: Option<String>,
}

/// `opsi init --json`: what it made, and the vault's settings after.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Init {
    pub existed: bool,
    pub settings: Config,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{Session, parse};

    #[test]
    fn init_and_sessions_read_what_surfaces_need() {
        let init = r#"{"existed":false,"created":["v/opsimath.toml"],"kept":[],"picked":null,
          "settings":{"vault":"v","roles":[{"role":"dean","command":null,"own":false}],"agents":[],
          "channel":true,"host":{"present":true,"missing":null}}}"#;
        let init: Init = parse("init", init).unwrap();
        assert!(!init.existed);
        assert_eq!(init.settings.roles.unwrap()[0].command, None);

        let sessions = r#"[
          {"id":"t2","role":"examiner","started":"2026-11-24T17:00:00Z","examining":true},
          {"id":"t3","role":"examiner","started":"2026-11-24T18:00:00Z","examining":false},
          {"id":"t5","role":"dean","started":"2026-11-24T09:00:00Z"}]"#;
        let sessions: Vec<Session> = parse("sessions", sessions).unwrap();
        let marks: Vec<Option<bool>> = sessions.iter().map(|s| s.examining).collect();
        assert_eq!(marks, [Some(true), Some(false), None]);
    }
}
