//! The vault settings in `opsimath.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::{NaiveTime, Weekday};
use serde::{Deserialize, Serialize};

pub const ROLE_NAMES: [&str; 5] = ["dean", "tutor", "examiner", "builder", "scout"];

const DEFAULT_ROLE_COMMAND: &str = "claude --model opus";

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub target_level: u8,
    pub gate_min_gap_hours: u32,
    pub max_active_modules: usize,
    pub retention: f64,
    pub stale_below: f64,
    pub schedule: Schedule,
    pub roles: BTreeMap<String, RoleConfig>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Schedule {
    pub profile: Profile,
    pub default_minutes: u32,
    pub review_share: f64,
    pub review_minutes_each: u32,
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
        let mut roles = BTreeMap::new();
        for name in ROLE_NAMES {
            let role = RoleConfig {
                command: DEFAULT_ROLE_COMMAND.to_string(),
            };
            roles.insert(name.to_string(), role);
        }
        Config {
            target_level: 4,
            gate_min_gap_hours: 20,
            max_active_modules: 2,
            retention: 0.9,
            stale_below: 0.7,
            schedule: Schedule::default(),
            roles,
        }
    }
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            profile: Profile::Bursty,
            default_minutes: 45,
            review_share: 0.25,
            review_minutes_each: 4,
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
        let mut config: Config = toml::from_str(text)?;
        // A vault that configures one role still gets the defaults for the others.
        for (name, role) in Config::default().roles {
            config.roles.entry(name).or_insert(role);
        }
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
        if self.schedule.review_minutes_each == 0 {
            bail!("schedule.review_minutes_each must be at least 1");
        }
        self.slots()?;
        Ok(())
    }

    pub fn slots(&self) -> Result<Vec<Slot>> {
        let mut slots = Vec::new();
        for text in &self.schedule.slots {
            slots.push(parse_slot(text)?);
        }
        Ok(slots)
    }

    /// The command from `[roles.<role>]`, else the default command.
    pub fn role_command(&self, role: &str) -> &str {
        match self.roles.get(role) {
            Some(config) => &config.command,
            None => DEFAULT_ROLE_COMMAND,
        }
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

/// Parses a length such as `45m`, `2h` or `1h30m`.
pub fn parse_minutes(text: &str) -> Result<u32> {
    let mut total = 0;
    let mut digits = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let number: u32 = digits
            .parse()
            .with_context(|| format!("{text:?} should look like 45m, 2h or 1h30m"))?;
        match c {
            'h' => total += number * 60,
            'm' => total += number,
            _ => bail!("{text:?} should look like 45m, 2h or 1h30m"),
        }
        digits.clear();
    }
    if !digits.is_empty() || total == 0 {
        bail!("{text:?} should look like 45m, 2h or 1h30m");
    }
    Ok(total)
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
        assert_eq!(Config::parse(&text).unwrap(), Config::default());
    }

    #[test]
    fn one_role_keeps_the_other_defaults() {
        let config = Config::parse("[roles.tutor]\ncommand = \"x\"\n").unwrap();
        assert_eq!(config.role_command("tutor"), "x");
        assert_eq!(config.role_command("scout"), DEFAULT_ROLE_COMMAND);
        assert_eq!(config.role_command("dean"), DEFAULT_ROLE_COMMAND);
    }

    #[test]
    fn slots_parse() {
        let slot = parse_slot("sat 10:00 2h").unwrap();
        assert_eq!(slot.weekday, Weekday::Sat);
        assert_eq!(slot.minutes, 120);
        assert_eq!(parse_minutes("1h30m").unwrap(), 90);
        assert!(parse_slot("someday 10:00 2h").is_err());
        assert!(parse_minutes("45").is_err());
    }
}
