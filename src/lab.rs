//! A lesson's lab as a surface shows it: the task, the worked example, and the output of
//! the last `opsi check`, which opsi keeps in `.opsimath/checks/`, outside the evidence.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::graph::Node;
use crate::vault::{self, Topic};

/// The task the builder writes in the lab folder.
pub const TASK: &str = "README.md";

/// The worked example a lab may hold beside its task.
pub const EXAMPLE: &str = "example.md";

/// How much of a checker's output opsi keeps: its end, where test runners sum up.
const OUTPUT_KEPT: usize = 64 * 1024;

/// The last `opsi check` of a lesson.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastCheck {
    pub at: Time,
    pub passed: bool,
    /// The checker's exit code.
    pub exit: i32,
    /// What the checker printed, its standard output and error as they came, up to its
    /// last 64 KiB.
    pub output: String,
    /// It was logged as a lab record; false for `--no-record`, or when the record was
    /// refused.
    pub recorded: bool,
    pub assisted: bool,
}

/// What `opsi lab` shows.
#[derive(Debug, Serialize)]
pub struct LabView {
    /// The lesson, as a `topic/id` key.
    pub node: String,
    pub title: String,
    /// The lab folder, `<topic>/labs/<node>/`, as an absolute path.
    pub folder: PathBuf,
    /// The builder has created the folder.
    pub exists: bool,
    pub check_cmd: Option<String>,
    /// The task, from the folder's `README.md`.
    pub task: Option<String>,
    /// The worked example, from the folder's `example.md`.
    pub example: Option<String>,
    pub last_check: Option<LastCheck>,
}

fn check_path(root: &Path, topic: &str, node: &str) -> PathBuf {
    root.join(".opsimath")
        .join("checks")
        .join(topic)
        .join(format!("{node}.json"))
}

/// Keeps `check` as the lesson's last, in place of the one before.
pub fn keep(root: &Path, topic: &str, node: &str, check: &LastCheck) -> Result<()> {
    let text = serde_json::to_string_pretty(check)?;
    vault::write_atomic(&check_path(root, topic, node), &(text + "\n"))
}

/// The lesson's last check, if opsi has kept one.
pub fn last(root: &Path, topic: &str, node: &str) -> Result<Option<LastCheck>> {
    let path = check_path(root, topic, node);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    let check =
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
    Ok(Some(check))
}

/// Runs `command` with `sh -c` in `dir`. What it prints goes to opsi's own output as it
/// comes, and is returned too, cut to its last 64 KiB.
pub fn run(command: &str, dir: &Path) -> Result<(ExitStatus, String)> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running `{command}` in {}", dir.display()))?;
    let kept = Arc::new(Mutex::new(Vec::new()));
    let mut copies = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        copies.push(copy(stdout, std::io::stdout(), Arc::clone(&kept)));
    }
    if let Some(stderr) = child.stderr.take() {
        copies.push(copy(stderr, std::io::stderr(), Arc::clone(&kept)));
    }
    let status = child
        .wait()
        .with_context(|| format!("running `{command}` in {}", dir.display()))?;
    for handle in copies {
        let _ = handle.join();
    }
    let bytes = match kept.lock() {
        Ok(bytes) => bytes.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    Ok((status, tail(&bytes)))
}

/// Copies what `from` gives to `to` and onto `kept`, until `from` ends. A terminal that
/// stops taking output does not stop the copy, so the checker never blocks on it.
fn copy<R, W>(mut from: R, mut to: W, kept: Arc<Mutex<Vec<u8>>>) -> JoinHandle<()>
where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        loop {
            let read = match from.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            let _ = to.write_all(&buffer[..read]);
            let _ = to.flush();
            if let Ok(mut kept) = kept.lock() {
                kept.extend_from_slice(&buffer[..read]);
            }
        }
    })
}

/// The last `OUTPUT_KEPT` bytes of `bytes` as text, starting on a whole character.
fn tail(bytes: &[u8]) -> String {
    let start = bytes.len().saturating_sub(OUTPUT_KEPT);
    let text = String::from_utf8_lossy(&bytes[start..]).into_owned();
    match start {
        0 => text,
        _ => text.trim_start_matches('\u{FFFD}').to_string(),
    }
}

/// The lab of `node` in `topic`, as it stands, with times in the offset of `now`.
pub fn view(root: &Path, topic: &Topic, node: &Node, now: Time) -> Result<LabView> {
    let folder = topic.dir.join("labs").join(&node.id);
    let folder =
        std::path::absolute(&folder).with_context(|| format!("resolving {}", folder.display()))?;
    let read = |name: &str| -> Result<Option<String>> {
        let path = folder.join(name);
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
        }
    };
    let mut last_check = last(root, &topic.name, &node.id)?;
    if let Some(check) = &mut last_check {
        check.at = check.at.with_timezone(now.offset());
    }
    Ok(LabView {
        node: crate::graph::node_key(&topic.name, &node.id),
        title: node.title.clone(),
        exists: folder.is_dir(),
        check_cmd: node.check_cmd.clone(),
        task: read(TASK)?,
        example: read(EXAMPLE)?,
        last_check,
        folder,
    })
}

pub fn text(view: &LabView) -> String {
    let mut out = format!("Lab for {} {}\n", view.node, view.title);
    out.push_str(&format!("  folder  {}\n", view.folder.display()));
    match &view.check_cmd {
        Some(command) => out.push_str(&format!("  check   {command}\n")),
        None => out.push_str("  check   none: the lesson has no check_cmd in graph.toml\n"),
    }
    match &view.last_check {
        Some(check) => {
            let verdict = match check.passed {
                true => "passed".to_string(),
                false => format!("failed (exit {})", check.exit),
            };
            let recorded = match check.recorded {
                true => "",
                false => ", not recorded",
            };
            out.push_str(&format!(
                "  last    {verdict} {}{recorded}\n",
                check.at.format("%a %Y-%m-%d %H:%M")
            ));
        }
        None => out.push_str("  last    no check yet\n"),
    }
    if !view.exists {
        out.push_str("\nNo lab yet: the builder creates its folder.\n");
    }
    let mut section = |heading: &str, body: &Option<String>| {
        if let Some(body) = body {
            out.push_str(&format!("\n{heading}\n\n{}\n", body.trim_end()));
        }
    };
    section("Task", &view.task);
    section("Worked example", &view.example);
    if let Some(check) = &view.last_check
        && !check.output.trim().is_empty()
    {
        section("Last check output", &Some(check.output.clone()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_end_of_a_long_output_is_kept_and_starts_on_a_whole_character() {
        let mut bytes = "é".repeat(OUTPUT_KEPT).into_bytes();
        bytes.extend_from_slice(b"\ntest result: ok\n");
        let kept = tail(&bytes);
        assert!(kept.len() <= OUTPUT_KEPT);
        assert!(kept.starts_with('é'), "{:?}", &kept[..8]);
        assert!(kept.ends_with("test result: ok\n"));
        assert_eq!(tail(b"short"), "short");
    }
}
