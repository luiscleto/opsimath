//! A lesson's lab as a surface shows it: the task, the worked example, and the output of
//! the last `opsi check`, which opsi keeps in `.opsimath/checks/`, outside the evidence.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::graph::{self, Check, Node};
use crate::vault::{self, Topic};

/// The task the builder writes in the lab folder.
pub const TASK: &str = "README.md";

/// The worked example a lab may hold beside its task.
pub const EXAMPLE: &str = "example.md";

/// How much of a checker's output opsi keeps: its end, where test runners sum up.
const OUTPUT_KEPT: usize = 64 * 1024;

/// How long opsi waits for the rest of a checker's output once the checker has exited. A
/// process the checker left running can hold its output open for as long as it runs.
const OUTPUT_WAIT: Duration = Duration::from_secs(1);

/// The last `opsi check` of a lesson.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastCheck {
    pub at: Time,
    pub passed: bool,
    /// The checker's exit code.
    pub exit: i32,
    /// What the checker printed, its standard output and error as they came, up to its
    /// last 64 KiB. Bytes that are not UTF-8 are replacement characters.
    pub output: String,
    /// It was logged as a lab record.
    pub recorded: bool,
    pub assisted: bool,
    /// Why it was not logged, where opsi knows: a check kept before opsi said why has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unrecorded: Option<Unrecorded>,
}

/// Why an `opsi check` recorded nothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unrecorded {
    /// It was run with `--no-record`.
    NoRecord,
    /// A tutor for the lesson was open, and the check came from elsewhere. Only the tutor
    /// knows whether it helped, so it records the check.
    Tutor,
    /// The rules refused the record.
    Refused,
    /// The record could not be written.
    Failed,
    /// The checker did not run: it was not found, not executable or stopped by a signal, or
    /// opsi stopped before it. Such a check is never kept.
    CouldNotRun,
}

/// What `opsi check --json` prints. The checker's output is not in it: opsi keeps it for
/// `opsi lab`.
#[derive(Debug, Serialize)]
pub struct CheckView {
    /// The lesson, as a `topic/id` key.
    pub node: String,
    /// The checker ran to its end: false when it was not found, not executable, or stopped
    /// by a signal.
    pub ran: bool,
    /// The checker's exit code; none when a signal stopped it.
    pub exit: Option<i32>,
    pub passed: bool,
    pub recorded: bool,
    pub unrecorded: Option<Unrecorded>,
    /// The name of the open tutor session that records the check instead.
    pub tutor: Option<String>,
    pub assisted: bool,
    /// The lesson's level after the record, as the level line gives it; none when nothing
    /// was recorded.
    pub outcome: Option<LevelLine>,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
    /// What stopped the check or its record. opsi then exits 2; otherwise 0 when the
    /// check passed and 1 when it failed.
    pub error: Option<String>,
}

impl CheckView {
    /// A check that has not run yet, of the lesson `topic/node`.
    pub fn new(topic: &str, node: &str, assisted: bool) -> CheckView {
        CheckView {
            node: graph::node_key(topic, node),
            ran: false,
            exit: None,
            passed: false,
            recorded: false,
            unrecorded: None,
            tutor: None,
            assisted,
            outcome: None,
            notes: Vec::new(),
            warnings: Vec::new(),
            error: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LevelLine {
    /// The lesson's level just before the check's record and just after it.
    pub level_before: u8,
    pub level_after: u8,
    /// Placed by a diagnostic and not yet confirmed.
    pub provisional: bool,
    pub next_review: Option<Time>,
    /// How many more new tasks passed without help earn level 3, if none is missed; present
    /// when the level line says so, after a practice or lab record below level 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passes_to_3: Option<u8>,
    /// Present with `passes_to_3`: the record is a pass of a task answered before, so it adds
    /// nothing toward level 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_before: Option<bool>,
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
    /// The lesson has a lab: a folder, a `check_cmd`, or a check other than `question`.
    pub has_lab: bool,
    /// `opsi check` would run the checker now: the lesson has a `check_cmd` and a folder.
    pub can_check: bool,
    /// Why the lab cannot be worked or checked yet, as `opsi lab` says it; none when
    /// nothing is missing.
    pub waiting: Option<String>,
    /// How the lesson is checked, from `graph.toml`: `question` for a lesson without a lab.
    pub check: Check,
    pub check_cmd: Option<String>,
    /// The task, from the folder's `README.md`.
    pub task: Option<String>,
    /// The worked example, from the folder's `example.md`.
    pub example: Option<String>,
    /// The worked example as surfaces draw it: prose and code.
    pub example_blocks: Option<Vec<crate::blocks::Block>>,
    pub last_check: Option<LastCheck>,
}

fn check_path(root: &Path, topic: &str, node: &str) -> Result<PathBuf> {
    for (what, name) in [("subject", topic), ("lesson", node)] {
        if !graph::is_slug(name) {
            bail!("{what} {name:?} cannot name a file: {}", graph::SLUG_RULE);
        }
    }
    Ok(root
        .join(".opsimath")
        .join("checks")
        .join(topic)
        .join(format!("{node}.json")))
}

/// Keeps `check` as the lesson's last, in place of the one before.
pub fn keep(root: &Path, topic: &str, node: &str, check: &LastCheck) -> Result<()> {
    let path = check_path(root, topic, node)?;
    let text = serde_json::to_string_pretty(check)?;
    vault::write_atomic(&path, &(text + "\n"))
}

/// The lesson's last check, if opsi has kept one.
pub fn last(root: &Path, topic: &str, node: &str) -> Result<Option<LastCheck>> {
    let path = check_path(root, topic, node)?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    let check =
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
    Ok(Some(check))
}

/// Runs `command` with `sh -c` in `dir`, its output piped. What it prints goes to opsi's
/// own output as it comes, or all of it to opsi's standard error with `all_to_stderr`, and
/// its last 64 KiB is returned too. Once the checker exits, output still coming is waited
/// for only `OUTPUT_WAIT`.
pub fn run(command: &str, dir: &Path, all_to_stderr: bool) -> Result<(ExitStatus, String)> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running `{command}` in {}", dir.display()))?;
    let kept = Arc::new(Mutex::new(Vec::new()));
    let (ended, ends) = mpsc::channel();
    let mut copies = 0;
    if let Some(stdout) = child.stdout.take() {
        match all_to_stderr {
            true => copy(stdout, std::io::stderr(), Arc::clone(&kept), ended.clone()),
            false => copy(stdout, std::io::stdout(), Arc::clone(&kept), ended.clone()),
        }
        copies += 1;
    }
    if let Some(stderr) = child.stderr.take() {
        copy(stderr, std::io::stderr(), Arc::clone(&kept), ended.clone());
        copies += 1;
    }
    let status = child
        .wait()
        .with_context(|| format!("running `{command}` in {}", dir.display()))?;
    let deadline = Instant::now() + OUTPUT_WAIT;
    for _ in 0..copies {
        let left = deadline.saturating_duration_since(Instant::now());
        if ends.recv_timeout(left).is_err() {
            break;
        }
    }
    let bytes = std::mem::take(&mut *kept.lock().unwrap_or_else(PoisonError::into_inner));
    Ok((status, tail(&bytes)))
}

/// Copies what `from` gives to `to` and onto the end of `kept`, until `from` ends, then
/// says so on `ended`. A terminal that stops taking output does not stop the copy, so the
/// checker never blocks on it. `kept` holds at most `2 * OUTPUT_KEPT` and one read more.
fn copy<R, W>(mut from: R, mut to: W, kept: Arc<Mutex<Vec<u8>>>, ended: Sender<()>)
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
                if kept.len() > 2 * OUTPUT_KEPT {
                    kept.drain(..OUTPUT_KEPT);
                }
            }
        }
        let _ = ended.send(());
    });
}

/// The last `OUTPUT_KEPT` bytes of `bytes` as text of at most `OUTPUT_KEPT` bytes, starting
/// on a whole character. Bytes that are not UTF-8 become replacement characters, which are
/// longer, so the text may start later than the bytes do.
fn tail(bytes: &[u8]) -> String {
    let mut start = bytes.len().saturating_sub(OUTPUT_KEPT);
    if start > 0 {
        // The rest of a character the cut splits: at most three bytes that continue one.
        start += bytes[start..]
            .iter()
            .take(3)
            .take_while(|byte| *byte & 0xC0 == 0x80)
            .count();
    }
    let text = String::from_utf8_lossy(&bytes[start..]);
    let cut = text.ceil_char_boundary(text.len().saturating_sub(OUTPUT_KEPT));
    text[cut..].to_string()
}

/// Whether `node` has a lab, as `opsi lab` says: a folder, a `check_cmd`, or a check other
/// than `question`.
pub fn has_lab(topic: &Topic, node: &Node) -> bool {
    let folder = || topic.dir.join("labs").join(&node.id).is_dir();
    lab_of(node, graph::is_slug(&node.id) && folder())
}

fn lab_of(node: &Node, folder_exists: bool) -> bool {
    folder_exists || node.check_cmd.is_some() || node.check != Check::Question
}

/// The lab of `node` in `topic`, as it stands, with times in the offset of `now`.
pub fn view(root: &Path, topic: &Topic, node: &Node, now: Time) -> Result<LabView> {
    let folder = topic.dir.join("labs").join(&node.id);
    let folder =
        std::path::absolute(&folder).with_context(|| format!("resolving {}", folder.display()))?;
    let exists = folder.is_dir();
    let read = |name: &str| -> Result<Option<String>> {
        if !exists {
            return Ok(None);
        }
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
    let has_checker = node.check_cmd.is_some();
    let has_lab = lab_of(node, exists);
    let waiting = if has_lab && !exists {
        Some("No lab yet: the builder creates its folder.")
    } else if exists && !has_checker && node.check != Check::Question {
        Some("No checker yet: the builder sets its check_cmd in graph.toml.")
    } else {
        None
    };
    let example = read(EXAMPLE)?;
    Ok(LabView {
        node: crate::graph::node_key(&topic.name, &node.id),
        title: node.title.clone(),
        exists,
        has_lab,
        can_check: exists && has_checker,
        waiting: waiting.map(str::to_string),
        check: node.check,
        check_cmd: node.check_cmd.clone(),
        task: read(TASK)?,
        example_blocks: example
            .as_deref()
            .map(|text| crate::blocks::session(text, &[])),
        example,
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
            let recorded = match (check.recorded, check.unrecorded) {
                (true, _) => "",
                (false, Some(Unrecorded::NoRecord)) => ", not recorded: --no-record",
                (false, Some(Unrecorded::Tutor)) => {
                    ", not recorded: a tutor was open for the lesson and records it"
                }
                (false, Some(Unrecorded::Refused)) => ", not recorded: the record was refused",
                (false, Some(Unrecorded::Failed)) => {
                    ", not recorded: the record could not be written"
                }
                (false, _) => ", not recorded",
            };
            let assisted = match check.assisted {
                true => ", assisted",
                false => "",
            };
            out.push_str(&format!(
                "  last    {verdict} {}{assisted}{recorded}\n",
                check.at.format("%a %Y-%m-%d %H:%M")
            ));
        }
        None => out.push_str("  last    no check yet\n"),
    }
    if !view.has_lab {
        out.push_str("\nThis lesson has no lab: questions check it.\n");
    }
    if let Some(waiting) = &view.waiting {
        out.push_str(&format!("\n{waiting}\n"));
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

    #[test]
    fn output_that_is_not_utf8_is_kept_as_replacement_characters_within_the_cap() {
        let mut bytes = b"a".to_vec();
        bytes.extend(std::iter::repeat_n(0xff, OUTPUT_KEPT - 1));
        let kept = tail(&bytes);
        assert!(kept.len() <= OUTPUT_KEPT, "{} bytes", kept.len());
        assert!(kept.ends_with('\u{FFFD}'));
        assert!(
            kept.chars().all(|c| c == '\u{FFFD}'),
            "the start went first"
        );

        let kept = tail(&vec![0xff; 70_000]);
        assert!(kept.len() <= OUTPUT_KEPT, "{} bytes", kept.len());
        assert!(kept.len() > OUTPUT_KEPT - 3, "{} bytes", kept.len());
        assert!(kept.chars().all(|c| c == '\u{FFFD}'));

        let mut bytes = b"x".repeat(10);
        bytes.extend_from_slice("\u{FFFD}".as_bytes());
        bytes.extend(b"y".repeat(OUTPUT_KEPT - 3));
        assert!(
            tail(&bytes).starts_with("\u{FFFD}y"),
            "a replacement character the checker printed stays"
        );
    }

    #[test]
    fn a_long_output_is_cut_while_it_comes() {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let (ended, ends) = mpsc::channel();
        let output = std::io::repeat(b'x').take(10 * 1024 * 1024);
        copy(output, std::io::sink(), Arc::clone(&kept), ended);
        ends.recv().unwrap();
        let len = kept.lock().unwrap().len();
        assert!(
            len > OUTPUT_KEPT && len <= 2 * OUTPUT_KEPT + 8192,
            "{len} bytes"
        );
    }

    #[test]
    fn a_check_is_kept_only_under_names_that_stay_in_the_vault() {
        let root = Path::new("/vault");
        for (topic, node) in [
            ("..", "r1.1"),
            ("rust", "../x"),
            ("rust", ""),
            ("a/b", "r1"),
        ] {
            assert!(check_path(root, topic, node).is_err(), "{topic} {node}");
        }
        assert_eq!(
            check_path(root, "rust", "r1.1").unwrap(),
            Path::new("/vault/.opsimath/checks/rust/r1.1.json")
        );
    }
}
