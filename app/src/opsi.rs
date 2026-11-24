//! Runs the `opsi` binary. Every call blocks, so the window runs them on GPUI's
//! background executor.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;

use crate::views::{
    Delivery, LogEntry, MapTopic, Message, Reading, Session, Source, Started, Today, parse,
};

/// How long `opsi reply` and `opsi tell` wait for a working session to stop.
const SEND_WAIT_SECONDS: &str = "30";

const INSTALL: &str = "opsi is not installed. Install it with: cargo install --git https://github.com/luiscleto/opsimath";

#[derive(Debug, Clone)]
pub struct Opsi {
    vault: PathBuf,
}

/// What `opsi` printed, and whether it exited 0.
struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Opsi {
    pub fn new(vault: PathBuf) -> Opsi {
        Opsi { vault }
    }

    pub fn vault(&self) -> &Path {
        &self.vault
    }

    // The app is not an agent session. A variable inherited from a terminal it was
    // launched in would make opsi treat that terminal as the caller, and `opsi start`
    // closes its caller.
    fn run(&self, args: &[&str]) -> Result<Ran> {
        let output: Output = Command::new("opsi")
            .arg("--vault")
            .arg(&self.vault)
            .args(args)
            .env_remove("HC_TERMINAL_ID")
            .env_remove("OPSI_SESSION")
            .env_remove("OPSI_ROLE")
            .env_remove("OPSI_VAULT")
            .output()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => anyhow!(INSTALL),
                _ => anyhow!("opsi could not be run: {error}"),
            })?;
        Ok(Ran {
            ok: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn view<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T> {
        let mut full = args.to_vec();
        full.push("--json");
        let ran = self.run(&full)?;
        if !ran.ok {
            bail!("{}", first_line(&ran.stderr));
        }
        parse(args[0], &ran.stdout)
    }

    pub fn today(&self) -> Result<Today> {
        self.view(&["today"])
    }

    pub fn set_minutes(&self, minutes: u32) -> Result<Today> {
        self.view(&["today", "--minutes", &minutes.to_string()])
    }

    pub fn sessions(&self) -> Result<Vec<Session>> {
        self.view(&["sessions"])
    }

    pub fn messages(&self) -> Result<Vec<Message>> {
        self.view(&["messages"])
    }

    pub fn map(&self) -> Result<Vec<MapTopic>> {
        self.view(&["map"])
    }

    /// The newest records, `count` of them, of one subject or all.
    pub fn log(&self, topic: Option<&str>, count: usize) -> Result<Vec<LogEntry>> {
        let count = count.to_string();
        let mut args = vec!["log", "-n", &count];
        args.extend(topic);
        self.view(&args)
    }

    /// The sources listed for the lesson `topic/node`.
    pub fn reading(&self, key: &str) -> Result<Vec<Source>> {
        let Some((topic, node)) = key.split_once('/') else {
            bail!("{key} names no lesson");
        };
        let sections: Vec<Reading> = self.view(&["resources", topic, node])?;
        Ok(sections.into_iter().flat_map(|s| s.items).collect())
    }

    pub fn start(&self, args: &[String]) -> Result<Started> {
        let mut full: Vec<&str> = vec!["start"];
        full.extend(args.iter().map(String::as_str));
        full.push("--json");
        let ran = self.run(&full)?;
        match parse::<Started>("start", &ran.stdout) {
            Ok(started) => Ok(started),
            Err(_) if !ran.ok => bail!("{}", first_line(&ran.stderr)),
            Err(error) => Err(error),
        }
    }

    /// Answers a question, or tells a session something unasked. `None` when opsi gave
    /// no answer to read; the message log then says what became of the text.
    pub fn send(&self, question: Option<&str>, session: &str, text: &str) -> Option<Delivery> {
        let how = match question {
            Some(question) => ["reply", question],
            None => ["tell", session],
        };
        let args = [
            how[0],
            how[1],
            "--wait",
            SEND_WAIT_SECONDS,
            "--json",
            "--",
            text,
        ];
        let ran = self.run(&args).ok()?;
        if let Ok(delivery) = parse::<Delivery>(how[0], &ran.stdout) {
            return Some(delivery);
        }
        let reason = first_line(&ran.stderr);
        (!ran.ok && !reason.is_empty()).then_some(Delivery {
            delivered: false,
            reason: Some(reason),
        })
    }
}

fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("").trim();
    line.strip_prefix("error: ").unwrap_or(line).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_read_as_their_first_line_without_the_prefix() {
        assert_eq!(
            first_line("error: no vault here\n  hint: run opsi init\n"),
            "no vault here"
        );
        assert_eq!(first_line(""), "");
    }
}
