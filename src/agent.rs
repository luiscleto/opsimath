//! Agent CLIs: the table of known ones, and turning a configured command into argv.

use anyhow::{Result, bail};

use crate::session::shell_line;

/// An agent CLI whose `--help` shows how to start an interactive session with a first
/// prompt. No entry names a model, so each CLI's own default applies.
pub struct Known {
    pub name: &'static str,
    pub label: &'static str,
    /// Starts every role.
    pub command: &'static str,
    /// Starts builder and scout, which work without the learner watching.
    pub unattended: &'static str,
    /// The flag its interactive session takes a model with, as its `--help` gives it.
    pub model_flag: Option<&'static str>,
}

pub const KNOWN: [Known; 6] = [
    Known {
        name: "claude",
        label: "Claude Code",
        command: "claude",
        unattended: "claude --permission-mode auto",
        model_flag: Some("--model"),
    },
    Known {
        name: "codex",
        label: "Codex",
        command: "codex --no-daemon",
        unattended: "codex --no-daemon",
        model_flag: Some("--model"),
    },
    Known {
        name: "gemini",
        label: "Gemini CLI",
        command: "gemini",
        unattended: "gemini",
        model_flag: Some("--model"),
    },
    Known {
        name: "pi",
        label: "pi",
        command: "pi",
        unattended: "pi",
        model_flag: Some("--model"),
    },
    Known {
        name: "opencode",
        label: "OpenCode",
        command: "opencode --prompt {message}",
        unattended: "opencode --prompt {message}",
        model_flag: None,
    },
    Known {
        name: "cursor-agent",
        label: "Cursor Agent",
        command: "cursor-agent",
        unattended: "cursor-agent",
        model_flag: Some("--model"),
    },
];

/// Where the first message goes when a command names it.
pub const MESSAGE: &str = "{message}";

pub fn find(name: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.name == name)
}

/// A known name gives its two commands; anything else is one raw command for both.
pub fn choice(name_or_command: &str) -> Result<(String, String)> {
    if let Some(known) = find(name_or_command.trim()) {
        return Ok((known.command.to_string(), known.unattended.to_string()));
    }
    let command = name_or_command.trim();
    if split(command)?.is_empty() {
        bail!("give an agent name ({}) or a command", known_names());
    }
    Ok((command.to_string(), command.to_string()))
}

/// Like `choice`, but a model, when given, needs a known name: opsi builds that
/// agent's two commands with the model in them.
pub fn choice_with_model(name_or_command: &str, model: Option<&str>) -> Result<(String, String)> {
    match model {
        None => choice(name_or_command),
        Some(model) => commands(name_or_command.trim(), Some(model)),
    }
}

/// A known agent's two commands, naming the model when one is given.
pub fn commands(name: &str, model: Option<&str>) -> Result<(String, String)> {
    let Some(known) = find(name) else {
        bail!(
            "no known agent {name:?}; the known ones are {}. For another CLI, give its whole command, with the model in it",
            known_names()
        );
    };
    let Some(model) = model else {
        return Ok((known.command.to_string(), known.unattended.to_string()));
    };
    let Some(flag) = known.model_flag else {
        bail!(
            "opsi does not know how {} takes a model, so it cannot name one: choose the model in {}'s own settings, or give a role the whole command",
            known.label,
            known.label
        );
    };
    let model = model.trim();
    if model.is_empty() {
        bail!("the model is empty");
    }
    let model = shell_line(&[model.to_string()]);
    Ok((
        format!("{} {flag} {model}", known.command),
        format!("{} {flag} {model}", known.unattended),
    ))
}

/// The known agent a command starts and the model it names, when the command is one
/// `commands` builds: a known command, alone or with its model flag and a model.
pub fn recognise(command: &str) -> Option<(&'static Known, Option<String>)> {
    let words = split(command).ok()?;
    for known in &KNOWN {
        let (rest, model) = without_model(&words, known.model_flag);
        for base in [known.command, known.unattended] {
            if split(base).ok()? == rest {
                return Some((known, model));
            }
        }
    }
    None
}

/// The words with the model flag and its value taken out, and that value.
fn without_model(words: &[String], flag: Option<&str>) -> (Vec<String>, Option<String>) {
    let mut rest = words.to_vec();
    let Some(flag) = flag else {
        return (rest, None);
    };
    let with_value = format!("{flag}=");
    let found = rest
        .iter()
        .skip(1)
        .position(|word| word == flag || word.starts_with(&with_value));
    let Some(index) = found.map(|position| position + 1) else {
        return (rest, None);
    };
    let word = rest.remove(index);
    let model = match word.strip_prefix(&with_value) {
        Some(value) => value.to_string(),
        None if index < rest.len() => rest.remove(index),
        None => return (words.to_vec(), None),
    };
    (rest, Some(model))
}

pub fn known_names() -> String {
    let names: Vec<&str> = KNOWN.iter().map(|known| known.name).collect();
    names.join(", ")
}

/// Splits a command line into words the way a POSIX shell does for quotes and
/// backslashes: `'single'` is literal, `"double"` allows `\"` and `\\`.
pub fn split(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => bail!("unclosed ' in {line:?}"),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c) if c == '"' || c == '\\' || c == '$' || c == '`' => {
                                word.push(c)
                            }
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => bail!("unclosed \" in {line:?}"),
                        },
                        Some(c) => word.push(c),
                        None => bail!("unclosed \" in {line:?}"),
                    }
                }
            }
            '\\' => {
                in_word = true;
                match chars.next() {
                    Some(c) => word.push(c),
                    None => bail!("{line:?} ends with a lone \\"),
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

/// The argv a session starts with: the command's words, with the first message put
/// where `{message}` stands, or added as the last argument.
pub fn argv(command: &str, message: &str) -> Result<Vec<String>> {
    let mut words = split(command)?;
    if words.is_empty() {
        bail!("the agent command is empty");
    }
    let mut placed = false;
    for word in &mut words {
        if word.contains(MESSAGE) {
            *word = word.replace(MESSAGE, message);
            placed = true;
        }
    }
    if !placed {
        words.push(message.to_string());
    }
    Ok(words)
}

/// The program a command runs: its first word.
pub fn program(command: &str) -> Option<String> {
    split(command).ok()?.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_group_words() {
        assert_eq!(
            split(r#"my-cli --system 'be brief' --name "a \"b\" c" x\ y"#).unwrap(),
            vec![
                "my-cli",
                "--system",
                "be brief",
                "--name",
                r#"a "b" c"#,
                "x y"
            ]
        );
        assert_eq!(
            split("  claude   --model opus ").unwrap(),
            vec!["claude", "--model", "opus"]
        );
        assert_eq!(split(r#"a "" b"#).unwrap(), vec!["a", "", "b"]);
        assert!(split("claude 'open").is_err());
        assert!(split(r#"claude "open"#).is_err());
        assert!(split("").unwrap().is_empty());
    }

    #[test]
    fn the_message_goes_last_or_where_named() {
        assert_eq!(
            argv("claude --model opus", "hi there").unwrap(),
            vec!["claude", "--model", "opus", "hi there"]
        );
        assert_eq!(
            argv("opencode --prompt {message} --auto", "hi").unwrap(),
            vec!["opencode", "--prompt", "hi", "--auto"]
        );
        assert_eq!(
            argv("tool --prompt={message}", "say 'x'").unwrap(),
            vec!["tool", "--prompt=say 'x'"]
        );
        assert!(argv("  ", "hi").is_err());
    }

    #[test]
    fn a_command_opsi_builds_is_recognised() {
        let name_and_model =
            |command: &str| recognise(command).map(|(known, model)| (known.name, model));
        assert_eq!(name_and_model("claude"), Some(("claude", None)));
        assert_eq!(
            name_and_model("claude --permission-mode auto --model opus"),
            Some(("claude", Some("opus".to_string())))
        );
        assert_eq!(
            name_and_model("claude --model=opus"),
            Some(("claude", Some("opus".to_string())))
        );
        assert_eq!(
            name_and_model("codex --no-daemon --model 'gpt 5'"),
            Some(("codex", Some("gpt 5".to_string())))
        );
        assert_eq!(
            name_and_model("opencode --prompt {message}"),
            Some(("opencode", None))
        );
        for custom in [
            "claude --model",
            "claude --verbose",
            "codex",
            "/usr/bin/claude",
            "opencode --prompt {message} --model x",
            "my-agent",
            "claude 'open",
        ] {
            assert_eq!(name_and_model(custom), None, "{custom}");
        }
        for known in &KNOWN {
            let (command, unattended) = commands(known.name, None).unwrap();
            assert_eq!(name_and_model(&command), Some((known.name, None)));
            assert_eq!(name_and_model(&unattended), Some((known.name, None)));
            if known.model_flag.is_some() {
                let (command, _) = commands(known.name, Some("m 1")).unwrap();
                assert_eq!(
                    name_and_model(&command),
                    Some((known.name, Some("m 1".to_string())))
                );
            }
        }
    }

    #[test]
    fn known_names_and_raw_commands() {
        assert_eq!(
            choice("claude").unwrap(),
            (
                "claude".to_string(),
                "claude --permission-mode auto".to_string()
            )
        );
        assert_eq!(
            choice("codex").unwrap(),
            (
                "codex --no-daemon".to_string(),
                "codex --no-daemon".to_string()
            )
        );
        assert_eq!(
            choice("claude --model opus").unwrap(),
            (
                "claude --model opus".to_string(),
                "claude --model opus".to_string()
            )
        );
        assert!(choice(" ").is_err());
        assert_eq!(
            choice_with_model("claude", Some("opus")).unwrap(),
            (
                "claude --model opus".to_string(),
                "claude --permission-mode auto --model opus".to_string()
            )
        );
        assert_eq!(
            commands("cursor-agent", Some("claude-opus[effort=high]")).unwrap(),
            (
                "cursor-agent --model 'claude-opus[effort=high]'".to_string(),
                "cursor-agent --model 'claude-opus[effort=high]'".to_string()
            )
        );
        let refused = commands("opencode", Some("x")).unwrap_err().to_string();
        assert!(refused.contains("does not know how OpenCode takes a model"));
        assert!(choice_with_model("my-agent --x", Some("x")).is_err());
        assert!(commands("claude", Some(" ")).is_err());
        assert_eq!(program("codex --no-daemon").as_deref(), Some("codex"));
        for known in &KNOWN {
            assert!(!known.command.contains("--model"), "{}", known.name);
            assert_eq!(program(known.command).as_deref(), Some(known.name));
            if known.name != "claude" {
                assert_eq!(known.command, known.unattended, "{}", known.name);
            }
        }
    }
}
