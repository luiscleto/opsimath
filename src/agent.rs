//! Agent CLIs: the table of known ones, and turning a configured command into argv.

use anyhow::{Result, bail};

/// An agent CLI whose `--help` shows how to start an interactive session with a first
/// prompt. No entry names a model, so each CLI's own default applies.
pub struct Known {
    pub name: &'static str,
    pub label: &'static str,
    /// Starts every role.
    pub command: &'static str,
    /// Starts builder and scout, which work without the learner watching.
    pub unattended: &'static str,
}

pub const KNOWN: [Known; 6] = [
    Known {
        name: "claude",
        label: "Claude Code",
        command: "claude",
        unattended: "claude --permission-mode auto",
    },
    Known {
        name: "codex",
        label: "Codex",
        command: "codex --no-daemon",
        unattended: "codex --no-daemon",
    },
    Known {
        name: "gemini",
        label: "Gemini CLI",
        command: "gemini",
        unattended: "gemini",
    },
    Known {
        name: "pi",
        label: "pi",
        command: "pi",
        unattended: "pi",
    },
    Known {
        name: "opencode",
        label: "OpenCode",
        command: "opencode --prompt {message}",
        unattended: "opencode --prompt {message}",
    },
    Known {
        name: "cursor-agent",
        label: "Cursor Agent",
        command: "cursor-agent",
        unattended: "cursor-agent",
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
