//! Choosing the agent CLIs that start sessions: `opsi config show` and the wizard.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::agent;
use crate::attach;
use crate::config::{Change, Config, ROLE_NAMES, UNATTENDED_ROLES};
use crate::host::herdr;
use crate::session::shell_line;
use crate::vault::Vault;

/// Stands for the first message in the command lines `config show` prints.
pub const PLACEHOLDER: &str = "<first message>";

#[derive(Debug, Serialize)]
pub struct RoleLine {
    pub role: String,
    /// The configured command, before the first message is added.
    pub command: Option<String>,
    /// The key it came from: `role`, `agent.unattended` or `agent.command`.
    pub from: Option<String>,
    /// The argv a session starts with, with the placeholder as the first message.
    pub argv: Option<Vec<String>>,
    pub program: Option<String>,
    pub on_path: bool,
    pub problem: Option<String>,
    /// The known agent the command starts, or None for a command opsi did not build.
    pub agent: Option<String>,
    /// The model the command names, when it is a known agent's command with a model.
    pub model: Option<String>,
    /// The role has a command of its own, not the vault's default.
    pub own: bool,
}

/// What `opsi config show --json` prints: the vault's settings for sessions, and what
/// this machine has to run them.
#[derive(Debug, Serialize)]
pub struct View {
    /// The vault's directory, or None where there is no vault yet.
    pub vault: Option<PathBuf>,
    /// None without a vault.
    pub roles: Option<Vec<RoleLine>>,
    /// The vault's `[agent]`, which every role without a command of its own starts with.
    /// None without a vault.
    pub agent: Option<SharedAgent>,
    pub agents: Vec<AgentLine>,
    /// `[learner] channel`, or None without a vault.
    pub channel: Option<bool>,
    /// What a message of the learner's may carry, or None without a vault.
    pub attachments: Option<attach::Limits>,
    pub host: HostLine,
}

/// Each field is None when `[agent]` is not set, and `agent` and `model` also when the
/// command is not a known agent's.
#[derive(Debug, Serialize)]
pub struct SharedAgent {
    pub command: Option<String>,
    pub agent: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AgentLine {
    pub name: String,
    pub label: String,
    pub program: String,
    pub installed: bool,
    /// opsi can name a model for it: `--model` on `opsi config agent` and `role`.
    pub names_model: bool,
    pub model_flag: Option<String>,
}

/// The terminal multiplexer that runs sessions in tabs of their own.
#[derive(Debug, Serialize)]
pub struct HostLine {
    pub present: bool,
    /// The program that is not on PATH, when the host is missing.
    pub missing: Option<String>,
}

pub fn view(vault: Option<&Vault>, on_path: fn(&str) -> bool) -> View {
    let mut agents = Vec::new();
    for known in &agent::KNOWN {
        let program = agent::program(known.command).unwrap_or_default();
        agents.push(AgentLine {
            name: known.name.to_string(),
            label: known.label.to_string(),
            installed: on_path(&program),
            program,
            names_model: known.model_flag.is_some(),
            model_flag: known.model_flag.map(str::to_string),
        });
    }
    let present = on_path(herdr::PROGRAM);
    View {
        vault: vault.map(|vault| vault.root.clone()),
        roles: vault.map(|vault| role_lines(&vault.config, on_path)),
        agent: vault.map(|vault| shared_agent(&vault.config)),
        agents,
        channel: vault.map(|vault| vault.config.learner.channel),
        attachments: vault.map(|vault| vault.config.learner.attachment_limits()),
        host: HostLine {
            present,
            missing: (!present).then(|| herdr::PROGRAM.to_string()),
        },
    }
}

fn shared_agent(config: &Config) -> SharedAgent {
    let command = config.agent.command.clone();
    let known = command.as_deref().and_then(agent::recognise);
    SharedAgent {
        agent: known.as_ref().map(|(known, _)| known.name.to_string()),
        model: known.and_then(|(_, model)| model),
        command,
    }
}

pub fn role_lines(config: &Config, on_path: fn(&str) -> bool) -> Vec<RoleLine> {
    let mut lines = Vec::new();
    for role in ROLE_NAMES {
        let mut line = RoleLine {
            role: role.to_string(),
            command: None,
            from: None,
            argv: None,
            program: None,
            on_path: false,
            problem: None,
            agent: None,
            model: None,
            own: false,
        };
        if let Some((command, from)) = config.role_source(role) {
            line.command = Some(command.to_string());
            line.from = Some(from.to_string());
            line.own = from == "role";
            if let Some((known, model)) = agent::recognise(command) {
                line.agent = Some(known.name.to_string());
                line.model = model;
            }
            match agent::argv(command, PLACEHOLDER) {
                Ok(argv) => {
                    line.on_path = on_path(&argv[0]);
                    line.program = Some(argv[0].clone());
                    line.argv = Some(argv);
                }
                Err(err) => line.problem = Some(format!("{err:#}")),
            }
        }
        lines.push(line);
    }
    lines
}

pub fn show_text(lines: &[RoleLine]) -> String {
    let mut text = String::new();
    for line in lines {
        let shown = match (&line.argv, &line.problem) {
            (Some(argv), _) => shell_line(argv),
            (None, Some(problem)) => format!("error: {problem}"),
            (None, None) => "not set: run `opsi config agent <name>`".to_string(),
        };
        text.push_str(&format!("{:<9} {shown}\n", line.role));
        if let Some(program) = &line.program
            && !line.on_path
        {
            text.push_str(&format!("{:<9} warning: {program} is not on PATH\n", ""));
        }
    }
    text
}

/// What `opsi config show` prints: each role's command, the channel and the host, or
/// outside a vault the known agents.
pub fn view_text(view: &View) -> String {
    let mut text = String::new();
    match &view.roles {
        Some(lines) => text.push_str(&show_text(lines)),
        None => {
            text.push_str(
                "No vault here. `opsi init <dir> --agent <name>` makes one, with one of:\n",
            );
            for agent in &view.agents {
                let mark = if agent.installed { "  installed" } else { "" };
                text.push_str(&format!("  {:<13} {}{mark}\n", agent.name, agent.label));
            }
        }
    }
    if let Some(on) = view.channel {
        text.push_str(&format!("{:<9} {}\n", "channel", channel_text(on)));
    }
    let host = match &view.host.missing {
        Some(program) => {
            format!("{program} is not on PATH, so `opsi start` prints a first message to paste")
        }
        None => format!("{}: sessions open in tabs of their own", herdr::PROGRAM),
    };
    text.push_str(&format!("{:<9} {host}\n", "host"));
    text
}

/// What `[learner] channel` means for the learner.
pub fn channel_text(on: bool) -> &'static str {
    if on {
        "on: sessions talk to you through `opsi say` and `opsi ask`"
    } else {
        "off: sessions talk to you in their own terminals"
    }
}

/// One agent the person picked in the wizard.
struct Pick {
    label: String,
    command: String,
    unattended: String,
}

/// Asks which agent CLIs run the sessions and returns the changes to save: only
/// those that differ from `base`. On a vault that is already set up, Enter at each
/// step keeps the current setting. `installed` says whether a program is on PATH.
pub fn wizard(
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    base: &Config,
    installed: fn(&str) -> bool,
) -> Result<Vec<Change>> {
    let configured = base.agent.command.is_some() || !base.roles.is_empty();
    if configured {
        writeln!(out, "Sessions start with:")?;
        write!(out, "{}", show_text(&role_lines(base, installed)))?;
        writeln!(out)?;
    }
    let mut changes = Vec::new();
    let picks = pick_agents(input, out, installed, configured)?;
    if let Some(first) = picks.first() {
        changes.push(Change::Agent {
            command: first.command.clone(),
            unattended: first.unattended.clone(),
        });
    }
    if picks.len() > 1 {
        let (header, default) = if configured {
            ("Press Enter to keep the current command.", None)
        } else {
            ("Press Enter for the first.", Some(1))
        };
        writeln!(out, "\nWhich agent runs each role? {header}")?;
        for (index, pick) in picks.iter().enumerate() {
            writeln!(out, "  {}. {}", index + 1, pick.label)?;
        }
        for role in ROLE_NAMES {
            let prompt = match default {
                Some(number) => format!("{role} [{number}]: "),
                None => format!("{role} [keep]: "),
            };
            let Some(number) = ask_number(input, out, &prompt, picks.len(), default)? else {
                continue;
            };
            let pick = &picks[number - 1];
            let command = if number == 1 {
                None
            } else if UNATTENDED_ROLES.contains(&role) {
                Some(pick.unattended.clone())
            } else {
                Some(pick.command.clone())
            };
            changes.push(Change::Role {
                role: role.to_string(),
                command,
            });
        }
    }

    loop {
        let mut config = base.clone();
        config.apply(&changes);
        writeln!(out, "\nSessions will start with:")?;
        write!(out, "{}", show_text(&role_lines(&config, installed)))?;
        writeln!(
            out,
            "No model is named, so each CLI starts with its own default model. To pin one:\n  opsi config role dean \"claude --model opus\""
        )?;
        let prompt = "Change a role's command? Type the role and the command, like `examiner codex --no-daemon`, or press Enter to accept: ";
        let Some(answer) = ask(input, out, prompt)? else {
            break;
        };
        if answer.is_empty() {
            break;
        }
        let (role, command) = match answer.split_once(char::is_whitespace) {
            Some((role, command)) => (role, command.trim()),
            None => (answer.as_str(), ""),
        };
        if !ROLE_NAMES.contains(&role) {
            writeln!(
                out,
                "No role {role:?}; the roles are {}.",
                ROLE_NAMES.join(", ")
            )?;
            continue;
        }
        match agent::split(command) {
            Ok(words) if !words.is_empty() => {}
            Ok(_) => {
                writeln!(out, "Type a command after the role.")?;
                continue;
            }
            Err(err) => {
                writeln!(out, "{err:#}")?;
                continue;
            }
        }
        changes.push(Change::Role {
            role: role.to_string(),
            command: Some(command.to_string()),
        });
    }
    Ok(only_changes(base, changes))
}

/// The changes that alter `base`, so that saving writes only what the person changed.
fn only_changes(base: &Config, changes: Vec<Change>) -> Vec<Change> {
    let mut config = base.clone();
    let mut kept = Vec::new();
    for change in changes {
        let before = config.clone();
        config.apply(std::slice::from_ref(&change));
        if config != before {
            kept.push(change);
        }
    }
    kept
}

/// The agents picked, first one first. With `keep`, Enter picks none, which keeps
/// the current setting.
fn pick_agents(
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    installed: fn(&str) -> bool,
    keep: bool,
) -> Result<Vec<Pick>> {
    writeln!(out, "Which agent CLI should run the sessions?")?;
    let mut default = None;
    for (index, known) in agent::KNOWN.iter().enumerate() {
        let program = agent::program(known.command).unwrap_or_default();
        let mark = if installed(&program) {
            if default.is_none() {
                default = Some(index + 1);
            }
            "  installed"
        } else {
            ""
        };
        writeln!(
            out,
            "  {}. {} ({}){mark}",
            index + 1,
            known.label,
            known.command
        )?;
    }
    let other = agent::KNOWN.len() + 1;
    writeln!(out, "  {other}. other: type a command")?;
    let prompt = match default {
        _ if keep => {
            "Pick one or more, like 1 or 1,3, or press Enter to keep the current: ".to_string()
        }
        Some(number) => format!("Pick one or more, like 1 or 1,3 [{number}]: "),
        None => "Pick one or more, like 1 or 1,3: ".to_string(),
    };
    let numbers = loop {
        let answer = ask(input, out, &prompt)?.unwrap_or_default();
        if answer.is_empty() && keep {
            return Ok(Vec::new());
        }
        if answer.is_empty() {
            match default {
                Some(number) => break vec![number],
                None => {
                    if at_end(input)? {
                        bail!("no agent picked");
                    }
                    writeln!(out, "Type a number.")?;
                    continue;
                }
            }
        }
        match parse_numbers(&answer, other) {
            Some(numbers) => break numbers,
            None => writeln!(out, "Type numbers from 1 to {other}, separated by commas.")?,
        }
    };

    let mut picks = Vec::new();
    for number in numbers {
        if number == other {
            let command = loop {
                let Some(command) = ask(input, out, "Command: ")? else {
                    bail!("no command given");
                };
                match agent::split(&command) {
                    Ok(words) if !words.is_empty() => break command,
                    Ok(_) => writeln!(out, "Type the command that starts the agent.")?,
                    Err(err) => writeln!(out, "{err:#}")?,
                }
            };
            picks.push(Pick {
                label: command.clone(),
                command: command.clone(),
                unattended: command,
            });
        } else {
            let known = &agent::KNOWN[number - 1];
            picks.push(Pick {
                label: known.label.to_string(),
                command: known.command.to_string(),
                unattended: known.unattended.to_string(),
            });
        }
    }
    Ok(picks)
}

/// Numbers like `1` or `1, 3`, each from 1 to `max`, without repeats.
fn parse_numbers(text: &str, max: usize) -> Option<Vec<usize>> {
    let mut numbers = Vec::new();
    for part in text.split(',') {
        let number: usize = part.trim().parse().ok()?;
        if number == 0 || number > max {
            return None;
        }
        if !numbers.contains(&number) {
            numbers.push(number);
        }
    }
    Some(numbers)
}

fn ask_number(
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    prompt: &str,
    max: usize,
    default: Option<usize>,
) -> Result<Option<usize>> {
    loop {
        let answer = ask(input, out, prompt)?.unwrap_or_default();
        if answer.is_empty() {
            return Ok(default);
        }
        match answer.parse::<usize>() {
            Ok(number) if (1..=max).contains(&number) => return Ok(Some(number)),
            _ => writeln!(out, "Type a number from 1 to {max}.")?,
        }
    }
}

/// Prints a prompt and reads one trimmed line; None at the end of input.
fn ask(input: &mut dyn BufRead, out: &mut dyn Write, prompt: &str) -> Result<Option<String>> {
    write!(out, "{prompt}")?;
    out.flush().context("writing the prompt")?;
    let mut line = String::new();
    if input.read_line(&mut line).context("reading the answer")? == 0 {
        writeln!(out)?;
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}

fn at_end(input: &mut dyn BufRead) -> Result<bool> {
    Ok(input.fill_buf().context("reading the answer")?.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only_claude(program: &str) -> bool {
        program == "claude"
    }

    fn claude_and_codex(program: &str) -> bool {
        program == "claude" || program == "codex"
    }

    fn nothing(_: &str) -> bool {
        false
    }

    fn run(answers: &str, installed: fn(&str) -> bool) -> (Result<Vec<Change>>, String) {
        let mut input = answers.as_bytes();
        let mut out = Vec::new();
        let changes = wizard(&mut input, &mut out, &Config::default(), installed);
        (changes, String::from_utf8(out).unwrap())
    }

    fn applied(changes: &[Change]) -> Config {
        let mut config = Config::default();
        config.apply(changes);
        config
    }

    #[test]
    fn show_prints_each_role_and_warns_about_missing_programs() {
        let mut config = Config::default();
        config.apply(&[
            Change::Agent {
                command: "claude".to_string(),
                unattended: "claude --permission-mode auto".to_string(),
            },
            Change::Role {
                role: "examiner".to_string(),
                command: Some("codex --no-daemon".to_string()),
            },
        ]);
        assert_eq!(
            show_text(&role_lines(&config, only_claude)),
            "dean      claude '<first message>'\n\
             tutor     claude '<first message>'\n\
             examiner  codex --no-daemon '<first message>'\n\
             \x20         warning: codex is not on PATH\n\
             builder   claude --permission-mode auto '<first message>'\n\
             scout     claude --permission-mode auto '<first message>'\n"
        );
        let lines = role_lines(&Config::default(), only_claude);
        assert!(
            show_text(&lines).starts_with("dean      not set: run `opsi config agent <name>`\n")
        );
    }

    #[test]
    fn the_view_names_each_role_s_agent_and_model() {
        let mut config = set_up();
        config.apply(&[
            Change::Role {
                role: "tutor".to_string(),
                command: Some("my-agent".to_string()),
            },
            Change::Channel(true),
        ]);
        let vault = Vault {
            root: PathBuf::from("v"),
            config,
        };
        let shown = view(Some(&vault), only_claude);
        let roles = shown.roles.as_ref().unwrap();
        let summary: Vec<(&str, Option<&str>, Option<&str>, bool)> = roles
            .iter()
            .map(|line| {
                (
                    line.role.as_str(),
                    line.agent.as_deref(),
                    line.model.as_deref(),
                    line.own,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("dean", Some("claude"), None, false),
                ("tutor", None, None, true),
                ("examiner", Some("claude"), Some("opus"), true),
                ("builder", Some("claude"), None, false),
                ("scout", Some("claude"), None, false),
            ]
        );
        assert_eq!(shown.channel, Some(true));
        let shared = shown.agent.as_ref().unwrap();
        assert_eq!(shared.command, vault.config.agent.command);
        let limits = shown.attachments.unwrap();
        assert_eq!((limits.max_files, limits.max_mb), (8, 20));
        assert_eq!(shown.agents.len(), agent::KNOWN.len());
        assert!(shown.agents[0].installed && shown.agents[0].names_model);
        let opencode = shown.agents.iter().find(|a| a.name == "opencode").unwrap();
        assert!(!opencode.installed && !opencode.names_model);
        assert!(!shown.host.present);
        assert_eq!(shown.host.missing.as_deref(), Some("hc"));
        let text = view_text(&shown);
        assert!(
            text.contains("\nchannel   on: sessions talk to you through"),
            "{text}"
        );
        assert!(
            text.ends_with(
                "\nhost      hc is not on PATH, so `opsi start` prints a first message to paste\n"
            ),
            "{text}"
        );

        let outside = view(None, only_claude);
        assert!(outside.roles.is_none() && outside.channel.is_none());
        assert!(outside.attachments.is_none() && outside.agent.is_none());
        assert!(view_text(&outside).starts_with(
            "No vault here. `opsi init <dir> --agent <name>` makes one, with one of:\n  claude        Claude Code  installed\n  codex         Codex\n"
        ));
    }

    #[test]
    fn the_wizard_defaults_to_the_first_installed_agent() {
        let (changes, transcript) = run("\n\n", only_claude);
        let config = applied(&changes.unwrap());
        assert_eq!(config.agent.command.as_deref(), Some("claude"));
        assert!(config.roles.is_empty());
        assert!(transcript.starts_with(
            "Which agent CLI should run the sessions?\n  1. Claude Code (claude)  installed\n  2. Codex (codex --no-daemon)\n"
        ));
        assert!(
            transcript
                .contains("  7. other: type a command\nPick one or more, like 1 or 1,3 [1]: ")
        );
        assert!(
            transcript.contains("Sessions will start with:\ndean      claude '<first message>'\n")
        );
        assert!(transcript.contains("opsi config role dean \"claude --model opus\""));
    }

    #[test]
    fn two_agents_are_assigned_per_role_and_a_role_is_edited() {
        let answers = "1,2\n\n2\n\n\n2\nexaminer claude --model opus\n\n";
        let (changes, transcript) = run(answers, claude_and_codex);
        let config = applied(&changes.unwrap());
        assert_eq!(config.agent.command.as_deref(), Some("claude"));
        assert_eq!(config.role_command("dean"), Some("claude"));
        assert_eq!(config.role_command("tutor"), Some("codex --no-daemon"));
        assert_eq!(config.role_command("examiner"), Some("claude --model opus"));
        assert_eq!(
            config.role_command("builder"),
            Some("claude --permission-mode auto")
        );
        assert_eq!(config.role_command("scout"), Some("codex --no-daemon"));
        assert!(transcript.contains("Which agent runs each role? Press Enter for the first.\n  1. Claude Code\n  2. Codex\ndean [1]: tutor [1]: "));
        assert!(transcript.contains("examiner  claude --model opus '<first message>'\n"));
    }

    #[test]
    fn other_takes_a_typed_command_and_bad_answers_ask_again() {
        let answers = "9\n7\nmy-agent --flag 'two words'\n\n";
        let (changes, transcript) = run(answers, nothing);
        let config = applied(&changes.unwrap());
        assert_eq!(
            config.agent.command.as_deref(),
            Some("my-agent --flag 'two words'")
        );
        assert!(transcript.contains("Pick one or more, like 1 or 1,3: "));
        assert!(transcript.contains("Type numbers from 1 to 7, separated by commas."));
        assert!(transcript.contains("dean      my-agent --flag 'two words' '<first message>'\n          warning: my-agent is not on PATH\n"));

        let (nothing_picked, _) = run("", nothing);
        assert!(nothing_picked.is_err());
    }

    /// claude for every role, with the examiner pinned to a model.
    fn set_up() -> Config {
        applied(&[
            Change::Agent {
                command: "claude".to_string(),
                unattended: "claude --permission-mode auto".to_string(),
            },
            Change::Role {
                role: "examiner".to_string(),
                command: Some("claude --model opus".to_string()),
            },
        ])
    }

    fn rerun(answers: &str, base: &Config) -> (Vec<Change>, String) {
        let mut input = answers.as_bytes();
        let mut out = Vec::new();
        let changes = wizard(&mut input, &mut out, base, claude_and_codex).unwrap();
        (changes, String::from_utf8(out).unwrap())
    }

    #[test]
    fn a_rerun_shows_the_current_commands_and_enter_changes_nothing() {
        let base = set_up();
        let (changes, transcript) = rerun("\n\n", &base);
        assert_eq!(changes, Vec::new());
        assert!(transcript.starts_with(
            "Sessions start with:\n\
             dean      claude '<first message>'\n\
             tutor     claude '<first message>'\n\
             examiner  claude --model opus '<first message>'\n"
        ));
        assert!(transcript.contains("or press Enter to keep the current: "));

        let (same_agent, _) = rerun("1\n\n", &base);
        assert_eq!(same_agent, Vec::new());
    }

    #[test]
    fn a_rerun_writes_only_the_role_that_changed() {
        let base = set_up();
        let (changes, _) = rerun("\ntutor codex --no-daemon\n\n", &base);
        assert_eq!(
            changes,
            vec![Change::Role {
                role: "tutor".to_string(),
                command: Some("codex --no-daemon".to_string()),
            }]
        );

        let (assigned, transcript) = rerun("1,2\n\n2\n\n\n\n\n", &base);
        assert_eq!(
            assigned,
            vec![Change::Role {
                role: "tutor".to_string(),
                command: Some("codex --no-daemon".to_string()),
            }]
        );
        assert!(transcript.contains(
            "Press Enter to keep the current command.\n  1. Claude Code\n  2. Codex\ndean [keep]: "
        ));
        let mut config = base.clone();
        config.apply(&assigned);
        assert_eq!(config.role_command("examiner"), Some("claude --model opus"));
    }

    #[test]
    fn numbers_parse() {
        assert_eq!(parse_numbers("1", 7), Some(vec![1]));
        assert_eq!(parse_numbers(" 3, 1 ,3", 7), Some(vec![3, 1]));
        assert_eq!(parse_numbers("0", 7), None);
        assert_eq!(parse_numbers("8", 7), None);
        assert_eq!(parse_numbers("1,,2", 7), None);
    }
}
