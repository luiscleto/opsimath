//! The vault settings in `opsimath.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::{NaiveTime, Weekday};
use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, Item, Table, Value};

use crate::attach;

pub const ROLE_NAMES: [&str; 5] = ["dean", "tutor", "examiner", "builder", "scout"];

/// Builder and scout work without the learner, so they use `[agent] unattended`.
pub const UNATTENDED_ROLES: [&str; 2] = ["builder", "scout"];

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub target_level: u8,
    pub gate_min_gap_hours: u32,
    pub max_active_modules: usize,
    pub retention: f64,
    pub stale_below: f64,
    pub schedule: Schedule,
    pub agent: AgentConfig,
    pub roles: BTreeMap<String, RoleConfig>,
    pub learner: Learner,
}

/// How sessions reach the learner.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Learner {
    /// The learner reads sessions through a surface, not their terminals, so sessions talk
    /// to them through `opsi say` and `opsi ask`.
    pub channel: bool,
    /// Files one reply or tell may carry.
    pub max_attachments: usize,
    /// The largest file a reply or tell may carry, in megabytes of 1,000,000 bytes.
    pub max_attachment_mb: u64,
}

impl Default for Learner {
    fn default() -> Self {
        Learner {
            channel: false,
            max_attachments: 8,
            max_attachment_mb: 20,
        }
    }
}

impl Learner {
    pub fn attachment_limits(&self) -> attach::Limits {
        attach::Limits {
            max_files: self.max_attachments,
            max_mb: self.max_attachment_mb,
        }
    }
}

/// The agent CLI that starts sessions. Nothing is set by default.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentConfig {
    pub command: Option<String>,
    /// Defaults to `command`.
    pub unattended: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Schedule {
    pub profile: Profile,
    pub default_minutes: u32,
    pub review_share: f64,
    pub review_minutes_each: u32,
    /// Estimates for the day's agenda. A node's own `minutes` overrides `lesson_minutes`.
    pub gate_minutes: u32,
    pub teach_minutes: u32,
    pub lesson_minutes: u32,
    pub diagnostic_minutes: u32,
    pub new_per_day: usize,
    pub slots: Vec<String>,
    pub show_streak: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Bursty,
    Fixed,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoleConfig {
    pub command: String,
}

/// A weekly study slot, such as `mon 19:00 45m`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub weekday: Weekday,
    pub start: NaiveTime,
    pub minutes: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            target_level: 4,
            gate_min_gap_hours: 20,
            max_active_modules: 2,
            retention: 0.8,
            stale_below: 0.6,
            schedule: Schedule::default(),
            agent: AgentConfig::default(),
            roles: BTreeMap::new(),
            learner: Learner::default(),
        }
    }
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            profile: Profile::Bursty,
            default_minutes: 45,
            review_share: 0.25,
            review_minutes_each: 2,
            gate_minutes: 10,
            teach_minutes: 10,
            lesson_minutes: 30,
            diagnostic_minutes: 15,
            new_per_day: 4,
            slots: Vec::new(),
            show_streak: false,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Config::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Config> {
        let config: Config = toml::from_str(text)?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<()> {
        if !(1..=5).contains(&self.target_level) {
            bail!("target_level must be between 1 and 5");
        }
        if !(self.retention > 0.0 && self.retention < 1.0) {
            bail!("retention must be between 0 and 1");
        }
        if !(0.0..=1.0).contains(&self.stale_below) {
            bail!("stale_below must be between 0 and 1");
        }
        if !(0.0..=1.0).contains(&self.schedule.review_share) {
            bail!("schedule.review_share must be between 0 and 1");
        }
        let estimates = [
            ("review_minutes_each", self.schedule.review_minutes_each),
            ("gate_minutes", self.schedule.gate_minutes),
            ("teach_minutes", self.schedule.teach_minutes),
            ("lesson_minutes", self.schedule.lesson_minutes),
            ("diagnostic_minutes", self.schedule.diagnostic_minutes),
        ];
        for (key, minutes) in estimates {
            if minutes == 0 {
                bail!("schedule.{key} must be at least 1");
            }
        }
        if !(1..=attach::MOST_FILES).contains(&self.learner.max_attachments) {
            bail!(
                "learner.max_attachments must be from 1 to {}",
                attach::MOST_FILES
            );
        }
        if !(1..=attach::MOST_MB).contains(&self.learner.max_attachment_mb) {
            bail!(
                "learner.max_attachment_mb must be from 1 to {}",
                attach::MOST_MB
            );
        }
        self.slots()?;
        for role in self.roles.keys() {
            if !ROLE_NAMES.contains(&role.as_str()) {
                bail!(
                    "[roles.{role}]: no such role; the roles are {}",
                    ROLE_NAMES.join(", ")
                );
            }
        }
        Ok(())
    }

    pub fn slots(&self) -> Result<Vec<Slot>> {
        let mut slots = Vec::new();
        for text in &self.schedule.slots {
            slots.push(parse_slot(text)?);
        }
        Ok(slots)
    }

    /// `[roles.<role>] command`, else `[agent] unattended` for builder and scout, else
    /// `[agent] command`. None when nothing is set.
    pub fn role_command(&self, role: &str) -> Option<&str> {
        let (command, _) = self.role_source(role)?;
        Some(command)
    }

    /// The config as it reads once these changes are saved.
    pub fn apply(&mut self, changes: &[Change]) {
        for change in changes {
            match change {
                Change::Agent {
                    command,
                    unattended,
                } => {
                    self.agent.command = Some(command.clone());
                    self.agent.unattended = if unattended == command {
                        None
                    } else {
                        Some(unattended.clone())
                    };
                }
                Change::Role {
                    role,
                    command: Some(command),
                } => {
                    let own = RoleConfig {
                        command: command.clone(),
                    };
                    self.roles.insert(role.clone(), own);
                }
                Change::Role {
                    role,
                    command: None,
                } => {
                    self.roles.remove(role);
                }
                Change::Channel(on) => self.learner.channel = *on,
            }
        }
    }

    /// Like `role_command`, but nothing set is an error that says what to run.
    pub fn command_for(&self, role: &str) -> Result<&str> {
        match self.role_command(role) {
            Some(command) => Ok(command),
            None => bail!(
                "no agent CLI is set to start the {role}: run `opsi config`, or `opsi config agent <name>` with one of {}",
                crate::agent::known_names()
            ),
        }
    }

    /// The command for a role and the key it came from.
    pub fn role_source(&self, role: &str) -> Option<(&str, &'static str)> {
        if let Some(own) = self.roles.get(role) {
            return Some((&own.command, "role"));
        }
        if UNATTENDED_ROLES.contains(&role)
            && let Some(unattended) = &self.agent.unattended
        {
            return Some((unattended, "agent.unattended"));
        }
        let command = self.agent.command.as_deref()?;
        Some((command, "agent.command"))
    }
}

/// One change to `opsimath.toml`.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Sets `[agent]`. An `unattended` equal to `command` is left out.
    Agent { command: String, unattended: String },
    /// Sets `[roles.<role>] command`, or removes it with None.
    Role {
        role: String,
        command: Option<String>,
    },
    /// Sets `[learner] channel`. Off adds nothing when there is no `[learner]` table.
    Channel(bool),
}

/// Applies changes to `opsimath.toml`, keeping its comments and layout. The result
/// must still be a valid config, or nothing is written.
pub fn save(path: &Path, changes: &[Change]) -> Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let edited = edit(&text, changes).with_context(|| format!("in {}", path.display()))?;
    crate::vault::write_atomic(path, &edited)
}

/// The text of `opsimath.toml` with the changes made.
pub fn edit(text: &str, changes: &[Change]) -> Result<String> {
    let mut document: DocumentMut = text.parse()?;
    let trailing = document.trailing().as_str().unwrap_or("").to_string();
    // The first table this edit adds, as a path of keys.
    let mut first_new: Option<Vec<String>> = None;
    let root = document.as_table_mut();
    for change in changes {
        match change {
            Change::Agent {
                command,
                unattended,
            } => {
                if first_new.is_none() && !root.contains_key("agent") {
                    first_new = Some(vec!["agent".to_string()]);
                }
                let agent = table(root, "agent", false)?;
                set(agent, "command", command.as_str());
                if unattended == command {
                    agent.remove("unattended");
                } else {
                    set(agent, "unattended", unattended.as_str());
                }
            }
            Change::Role {
                role,
                command: Some(command),
            } => {
                let roles = table(root, "roles", true)?;
                if first_new.is_none() && !roles.contains_key(role) {
                    first_new = Some(vec!["roles".to_string(), role.clone()]);
                }
                set(table(roles, role, false)?, "command", command.as_str());
            }
            Change::Role {
                role,
                command: None,
            } => {
                let Some(roles) = root.get_mut("roles").and_then(Item::as_table_mut) else {
                    continue;
                };
                if let Some(own) = roles.get_mut(role).and_then(Item::as_table_mut) {
                    own.remove("command");
                    if own.is_empty() {
                        roles.remove(role);
                    }
                }
                if roles.is_empty() {
                    root.remove("roles");
                }
            }
            Change::Channel(on) => {
                if !root.contains_key("learner") {
                    if !on {
                        continue;
                    }
                    if first_new.is_none() {
                        first_new = Some(vec!["learner".to_string()]);
                    }
                }
                set(table(root, "learner", false)?, "channel", *on);
            }
        }
    }
    // Comments after the last table belong where they were, but toml_edit prints new
    // tables before them, so they move in front of the first new table.
    if let Some(path) = first_new
        && !trailing.trim().is_empty()
    {
        let mut new = document.as_table_mut();
        for key in &path {
            new = table(new, key, false)?;
        }
        new.decor_mut().set_prefix(format!("{trailing}\n"));
        document.set_trailing("");
    }
    let edited = document.to_string();
    Config::parse(&edited)?;
    Ok(edited)
}

/// Sets `key`, keeping the comments around a value it replaces.
fn set(table: &mut Table, key: &str, new: impl Into<Value>) {
    let mut new = new.into();
    if let Some(old) = table.get(key).and_then(Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    table.insert(key, Item::Value(new));
}

/// The table at `key`, made if missing. An implicit table prints no header of its own.
fn table<'a>(parent: &'a mut Table, key: &str, implicit: bool) -> Result<&'a mut Table> {
    if !parent.contains_key(key) {
        let mut new = Table::new();
        new.set_implicit(implicit);
        parent.insert(key, Item::Table(new));
    }
    match parent.get_mut(key).and_then(Item::as_table_mut) {
        Some(table) => Ok(table),
        None => bail!("`{key}` is not a table"),
    }
}

pub fn parse_slot(text: &str) -> Result<Slot> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() != 3 {
        bail!("slot {text:?} should look like \"mon 19:00 45m\"");
    }
    let weekday: Weekday = parts[0]
        .parse()
        .map_err(|_| anyhow::anyhow!("slot {text:?}: {:?} is not a weekday", parts[0]))?;
    let start = NaiveTime::parse_from_str(parts[1], "%H:%M")
        .with_context(|| format!("slot {text:?}: {:?} is not a time like 19:00", parts[1]))?;
    let minutes = parse_minutes(parts[2]).with_context(|| format!("slot {text:?}: bad length"))?;
    Ok(Slot {
        weekday,
        start,
        minutes,
    })
}

/// Parses a length such as `45m`, `2h` or `1h30m`, from 1 minute to 24 hours.
pub fn parse_minutes(text: &str) -> Result<u32> {
    let number = |digits: &str| {
        let plain = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
        if plain {
            digits.parse::<u64>().ok()
        } else {
            None
        }
    };
    let (hours, rest) = match text.split_once('h') {
        Some((hours, rest)) => (number(hours), rest),
        None => (Some(0), text),
    };
    let minutes = match rest {
        "" => Some(0),
        _ => rest.strip_suffix('m').and_then(number),
    };
    let total = match (hours, minutes) {
        (Some(hours), Some(minutes)) => hours
            .checked_mul(60)
            .and_then(|hours| hours.checked_add(minutes)),
        _ => None,
    };
    let Some(total) = total else {
        bail!("{text:?} should look like 45m, 2h or 1h30m");
    };
    if !(1..=1440).contains(&total) {
        bail!("{text:?} should be from 1 minute to 24 hours");
    }
    Ok(total as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATE: &str = include_str!("../templates/vault/opsimath.toml");

    #[test]
    fn template_parses_to_defaults() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
    }

    #[test]
    fn attachment_limits_are_bounded_and_said_as_set() {
        let with = |line: &str| Config::parse(&format!("[learner]\n{line}\n"));
        for line in [
            "max_attachments = 0",
            "max_attachments = 101",
            "max_attachment_mb = 0",
            "max_attachment_mb = 10001",
            "max_attachment_mb = 9223372036854775807",
        ] {
            let err = with(line).unwrap_err().to_string();
            assert!(err.contains("must be from 1 to"), "{line}: {err}");
        }
        assert!(with("max_attachments = 100\nmax_attachment_mb = 10000").is_ok());
    }

    /// Every value the template shows is the default, except the agent commands,
    /// which are examples: there is no default agent.
    #[test]
    fn uncommented_template_matches_defaults() {
        let mut text = String::new();
        for line in TEMPLATE.lines() {
            match line.strip_prefix("# ") {
                Some(rest) if rest.starts_with('[') || rest.contains(" = ") => {
                    text.push_str(rest);
                    text.push('\n');
                }
                _ => {}
            }
        }
        let mut config = Config::parse(&text).unwrap();
        assert_eq!(config.agent.command.as_deref(), Some("claude"));
        assert_eq!(
            config.agent.unattended.as_deref(),
            Some("claude --permission-mode auto")
        );
        assert!(!config.roles.is_empty());
        config.agent = AgentConfig::default();
        config.roles.clear();
        assert_eq!(config, Config::default());
        assert!((config.retention - 0.8).abs() < 1e-9);
        assert!((config.stale_below - 0.6).abs() < 1e-9);
        assert_eq!(config.schedule.review_minutes_each, 2);
    }

    #[test]
    fn a_role_takes_its_own_command_then_unattended_then_the_agent() {
        assert_eq!(Config::default().role_command("dean"), None);

        let config = Config::parse("[agent]\ncommand = \"a\"\n").unwrap();
        assert_eq!(config.role_command("dean"), Some("a"));
        assert_eq!(config.role_command("scout"), Some("a"));

        let text = "[agent]\ncommand = \"a\"\nunattended = \"u\"\n[roles.tutor]\ncommand = \"t\"\n[roles.scout]\ncommand = \"s\"\n";
        let config = Config::parse(text).unwrap();
        assert_eq!(config.role_source("tutor"), Some(("t", "role")));
        assert_eq!(config.role_source("examiner"), Some(("a", "agent.command")));
        assert_eq!(
            config.role_source("builder"),
            Some(("u", "agent.unattended"))
        );
        assert_eq!(config.role_source("scout"), Some(("s", "role")));

        let only_role = Config::parse("[roles.dean]\ncommand = \"d\"\n").unwrap();
        assert_eq!(only_role.role_command("dean"), Some("d"));
        assert_eq!(only_role.role_command("tutor"), None);
        assert!(Config::parse("[roles.lead]\ncommand = \"x\"\n").is_err());
    }

    const MINE: &str = "# my vault
target_level = 5 # taught deeper

[schedule]
# slots for weekdays
new_per_day = 2

# set by opsi config
[agent]
command = \"claude\"

[roles.dean]
command = \"claude --model opus\" # pinned

[roles.tutor]
command = \"pi\"
# end of file
";

    fn agent(command: &str, unattended: &str) -> Change {
        Change::Agent {
            command: command.to_string(),
            unattended: unattended.to_string(),
        }
    }

    fn role(role: &str, command: Option<&str>) -> Change {
        Change::Role {
            role: role.to_string(),
            command: command.map(str::to_string),
        }
    }

    #[test]
    fn a_save_leaves_unrelated_comments_and_keys_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opsimath.toml");
        std::fs::write(&path, MINE).unwrap();
        let changes = [
            agent("codex --no-daemon", "codex --no-daemon"),
            role("tutor", None),
            role("examiner", Some("claude --model opus")),
        ];
        save(&path, &changes).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# my vault
target_level = 5 # taught deeper

[schedule]
# slots for weekdays
new_per_day = 2

# set by opsi config
[agent]
command = \"codex --no-daemon\"

[roles.dean]
command = \"claude --model opus\" # pinned
# end of file

[roles.examiner]
command = \"claude --model opus\"
"
        );
        save(&path, &changes).unwrap();
        let again = std::fs::read_to_string(&path).unwrap();
        assert_eq!(again, edit(&again, &changes).unwrap());
        assert_eq!(
            Config::load(&path).unwrap().role_command("tutor"),
            Some("codex --no-daemon")
        );
    }

    #[test]
    fn edits_add_after_the_template_comments_and_refuse_a_bad_result() {
        let edited = edit(
            TEMPLATE,
            &[agent("claude", "claude --permission-mode auto")],
        )
        .unwrap();
        assert_eq!(
            edited,
            format!(
                "{TEMPLATE}\n[agent]\ncommand = \"claude\"\nunattended = \"claude --permission-mode auto\"\n"
            )
        );
        let same = edit(&edited, &[agent("pi", "pi")]).unwrap();
        assert!(same.ends_with("\n[agent]\ncommand = \"pi\"\n"), "{same}");
        assert_eq!(edit("", &[role("dean", None)]).unwrap(), "");

        assert!(edit("agent = 3\n", &[agent("pi", "pi")]).is_err());
        assert!(edit("", &[role("lead", Some("pi"))]).is_err());
        assert!(edit("target_level = [", &[agent("pi", "pi")]).is_err());
    }

    #[test]
    fn the_channel_is_set_in_place_or_added_at_the_end() {
        let on = edit(TEMPLATE, &[Change::Channel(true)]).unwrap();
        assert_eq!(on, format!("{TEMPLATE}\n[learner]\nchannel = true\n"));
        assert!(Config::parse(&on).unwrap().learner.channel);
        let off = edit(&on, &[Change::Channel(false)]).unwrap();
        assert_eq!(off, format!("{TEMPLATE}\n[learner]\nchannel = false\n"));
        assert_eq!(edit(TEMPLATE, &[Change::Channel(false)]).unwrap(), TEMPLATE);

        let mine = "# mine\n[learner]\nchannel = false # for now\n\n[schedule]\nnew_per_day = 2\n";
        assert_eq!(
            edit(mine, &[Change::Channel(true)]).unwrap(),
            "# mine\n[learner]\nchannel = true # for now\n\n[schedule]\nnew_per_day = 2\n"
        );
        assert!(edit("learner = 3\n", &[Change::Channel(true)]).is_err());
    }

    #[test]
    fn slots_parse() {
        let slot = parse_slot("sat 10:00 2h").unwrap();
        assert_eq!(slot.weekday, Weekday::Sat);
        assert_eq!(slot.minutes, 120);
        assert_eq!(parse_minutes("1h30m").unwrap(), 90);
        assert!(parse_slot("someday 10:00 2h").is_err());
        assert!(parse_minutes("45").is_err());
        assert_eq!(parse_minutes("24h").unwrap(), 1440);
        for bad in ["999999999h", "25h", "0m", "1h2h", "30m1h", "h", "1h 30m"] {
            assert!(parse_minutes(bad).is_err(), "{bad}");
        }
    }
}
