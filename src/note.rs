//! `opsi note`: the resume note, session notes and misconceptions that agents write.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::graph;
use crate::jsonl;
use crate::registry::Entry;

/// The most lines a resume note may hold, so `opsi today` shows all of it.
pub const RESUME_LINES: usize = 8;

const RESUME_HEADING: &str = "# Resume";

/// The lines of a resume note, without the `# Resume` heading and the blank lines around it.
pub fn resume_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    while lines
        .first()
        .is_some_and(|line| line.is_empty() || line.trim() == RESUME_HEADING)
    {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

/// `resume.md` holding `note` under its heading. A heading already in the note is dropped.
pub fn resume_text(note: &str) -> Result<String> {
    let lines = resume_lines(note);
    if lines.is_empty() {
        bail!("the resume note is empty; give it on stdin");
    }
    if lines.len() > RESUME_LINES {
        bail!(
            "the resume note has {} lines; keep it to {RESUME_LINES} or fewer",
            lines.len()
        );
    }
    Ok(format!("{RESUME_HEADING}\n\n{}\n", lines.join("\n")))
}

/// Who writes a session note: the role, the day the session started, the node or module,
/// and the session as it appears on records.
#[derive(Debug)]
pub struct Writer {
    pub role: String,
    pub started: Time,
    pub name: String,
    pub session: String,
    /// It writes for a run opsi registered, whose start names the note.
    pub registered: bool,
}

impl Writer {
    /// From the registered session, else from `OPSI_ROLE` and now. `--name` wins over the
    /// registered node.
    /// `current` is the host's id for the session this process runs in, looked up in the
    /// registry for `entry`.
    pub fn resolve(
        entry: Option<&Entry>,
        current: Option<&str>,
        role: Option<String>,
        name: Option<String>,
        session: &str,
        now: Time,
    ) -> Result<Writer> {
        let Some(role) = role.or_else(|| entry.map(|entry| entry.role.clone())) else {
            match current {
                Some(id) => bail!(
                    "this session ({id}) is not a session of this vault: \
                     set OPSI_ROLE and give --name <node or module>"
                ),
                None => bail!(
                    "not in a session opsi started: set OPSI_ROLE and give --name <node or module>"
                ),
            }
        };
        let Some(name) = name.or_else(|| entry.and_then(|entry| entry.node.clone())) else {
            bail!("this session has no lesson: give --name <node or module>");
        };
        check_slug("--name", &name)?;
        check_slug("the session id", session)?;
        let started = match entry {
            Some(entry) => entry.started.with_timezone(now.offset()),
            None => now,
        };
        Ok(Writer {
            role,
            started,
            name,
            session: session.to_string(),
            registered: entry.is_some(),
        })
    }

    /// `YYYY-MM-DD-HHMMSS-<role>-<name>-<session>.md` for a run opsi registered, named by
    /// its start, so each run keeps a note of its own though a host reuses ids. Elsewhere
    /// `YYYY-MM-DD-<role>-<name>-<session>.md`, one note per session and day.
    pub fn file_name(&self) -> String {
        let when = match self.registered {
            true => self.started.format("%Y-%m-%d-%H%M%S"),
            false => self.started.format("%Y-%m-%d"),
        };
        format!("{when}-{}-{}-{}.md", self.role, self.name, self.session)
    }
}

/// The roles that talk to the learner, and so own the resume note.
pub const LEARNER_ROLES: [&str; 3] = ["dean", "tutor", "examiner"];

/// Refuses the resume note to a known role that works out of the learner's sight.
pub fn check_resume_role(role: Option<&str>, topic: &str) -> Result<()> {
    if let Some(role @ ("builder" | "scout")) = role {
        bail!(
            "a {role} does not write the resume note: the sessions that talk to the learner \
             ({}) own it. Put what comes next in your session note: \
             `opsi note session {topic} --name <node or module>`",
            LEARNER_ROLES.join(", ")
        );
    }
    Ok(())
}

fn check_slug(what: &str, text: &str) -> Result<()> {
    if !graph::is_slug(text) {
        bail!("{what} {text:?} cannot name a file: {}", graph::SLUG_RULE);
    }
    Ok(())
}

/// A session note as written, ending in one newline.
pub fn session_text(note: &str) -> Result<String> {
    let note = note.trim_end();
    if note.trim().is_empty() {
        bail!("the session note is empty; give it on stdin");
    }
    Ok(format!("{note}\n"))
}

/// `- YYYY-MM-DD <node>: "<words>"`.
pub fn misconception_line(now: Time, node: &str, words: &str) -> Result<String> {
    let words = words.trim();
    if words.is_empty() {
        bail!("give the learner's words");
    }
    if words.contains('\n') {
        bail!("the learner's words must fit on one line");
    }
    Ok(format!(
        "- {} {node}: \"{words}\"\n",
        now.format("%Y-%m-%d")
    ))
}

/// Who wrote a topic's notes: the resume note, a session note or a misconception. A strike
/// takes back what one run wrote, and only this says which run that was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Written {
    pub ts: Time,
    pub session: String,
    /// The start of the registered run that wrote it, which with `session` names the run,
    /// whatever the clock said. None for a session opsi did not start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Time>,
    /// The role of the session that wrote it, when it had one. None in lines written before
    /// opsi kept it, where the run names the role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub topic: String,
    /// `resume.md`, `misconceptions.md` or `sessions/<file>`, in the topic's folder.
    pub file: String,
    /// For a misconception, the line as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// For a resume note, the text it replaced, so a strike can put it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<String>,
    /// For a resume or session note, `hash` of the text written, so a strike can tell
    /// whether the file still holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// A strike wrote it, putting back what stood before the struck run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub put_back: bool,
    /// For a put-back: whose state it put back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restores: Option<Restores>,
}

/// Whose state a put-back put back.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Restores {
    /// Nobody's: the template, or a hand edit.
    Nobody,
    /// The state a session's write made: the write's place among the writes to the same
    /// note, counted from 0.
    Write(usize),
    /// Either the state the write at this place made or a hand edit after it, which opsi
    /// cannot tell apart; it counts while that write is not struck.
    Maybe(usize),
    /// opsi could not tell whose it was.
    Unknown,
    /// A text from before opsi recorded who wrote notes, which any session of that time
    /// could have written.
    Untracked,
}

/// A fingerprint of a note's text: 64-bit FNV-1a, in hex. Stable across builds, unlike the
/// standard library's hasher.
pub fn hash(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

impl Written {
    pub fn new(ts: Time, session: &str, topic: &str, file: &str) -> Written {
        Written {
            ts,
            session: session.to_string(),
            run: None,
            role: None,
            topic: topic.to_string(),
            file: file.to_string(),
            line: None,
            replaced: None,
            hash: None,
            put_back: false,
            restores: None,
        }
    }
}

/// The write whose text a topic's resume note holds: the latest recorded write of `text`,
/// or for a put-back, the write whose state it put back. None when opsi has no record of
/// who wrote the text, as for the template or a hand edit.
pub fn resume_author<'a>(written: &'a [Written], topic: &str, text: &str) -> Option<&'a Written> {
    let writes: Vec<&Written> = written
        .iter()
        .filter(|entry| entry.topic == topic && entry.file == "resume.md")
        .collect();
    let now = hash(text);
    let place = writes
        .iter()
        .rposition(|write| write.hash.as_deref() == Some(now.as_str()))?;
    let write = writes[place];
    if !write.put_back {
        return Some(write);
    }
    match write.restores {
        Some(Restores::Write(made) | Restores::Maybe(made))
            if made < place && !writes[made].put_back =>
        {
            Some(writes[made])
        }
        _ => None,
    }
}

/// The folder of a topic's session notes, as `Written::file` names them.
pub const SESSIONS: &str = "sessions/";

fn written_path(root: &Path) -> std::path::PathBuf {
    root.join(".opsimath").join("written.jsonl")
}

/// Records who wrote to a topic's notes. The caller holds the `notes` lock.
pub fn track(root: &Path, written: &Written) -> Result<()> {
    jsonl::append(&written_path(root), written)?;
    Ok(())
}

/// Everything `track` recorded, oldest first.
pub fn written(root: &Path) -> Result<Vec<Written>> {
    jsonl::read(&written_path(root))
}

/// Appends one line, starting it on a line of its own.
pub fn append_line(path: &Path, line: &str) -> Result<()> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    let mut text = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    file.write_all(text.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn at(text: &str) -> Time {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn entry(role: &str, node: Option<&str>) -> Entry {
        Entry {
            id: "t1".to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-rust".to_string(),
            role: role.to_string(),
            topic: Some("rust".to_string()),
            node: node.map(str::to_string),
            started: at("2026-11-14T23:30:00+00:00"),
        }
    }

    #[test]
    fn a_resume_note_goes_under_one_heading_and_holds_at_most_eight_lines() {
        assert_eq!(
            resume_text("Stopped at r1.3.\nNext: the lab.\n").unwrap(),
            "# Resume\n\nStopped at r1.3.\nNext: the lab.\n"
        );
        assert_eq!(
            resume_text("# Resume\n\nStopped at r1.3.  \n\n").unwrap(),
            "# Resume\n\nStopped at r1.3.\n"
        );
        let nine = "line\n".repeat(9);
        let error = resume_text(&nine).unwrap_err().to_string();
        assert_eq!(error, "the resume note has 9 lines; keep it to 8 or fewer");
        assert!(resume_text(&"line\n".repeat(8)).is_ok());
        assert!(resume_text("\n# Resume\n").is_err());
    }

    #[test]
    fn a_session_note_is_named_from_the_registered_run() {
        let now = at("2026-11-16T10:00:00-05:00");
        let tutor = entry("tutor", Some("r1.2"));
        let writer = Writer::resolve(Some(&tutor), Some("t1"), None, None, "t1", now).unwrap();
        assert_eq!(writer.file_name(), "2026-11-14-183000-tutor-r1.2-t1.md");

        let examiner = entry("examiner", None);
        let error =
            Writer::resolve(Some(&examiner), Some("t1"), None, None, "t1", now).unwrap_err();
        assert!(error.to_string().contains("give --name"), "{error}");
        let name = Some("r1.1".to_string());
        let writer = Writer::resolve(Some(&examiner), Some("t1"), None, name, "t1", now).unwrap();
        assert_eq!(writer.file_name(), "2026-11-14-183000-examiner-r1.1-t1.md");
    }

    #[test]
    fn outside_a_session_a_note_needs_opsi_role_and_a_name() {
        let now = at("2026-11-16T10:00:00+00:00");
        let dean = Some("dean".to_string());
        let name = Some("r1".to_string());
        let error = Writer::resolve(None, None, None, name.clone(), "manual", now).unwrap_err();
        assert!(error.to_string().contains("set OPSI_ROLE"), "{error}");
        let error = Writer::resolve(None, Some("t14z"), None, name.clone(), "t14z", now)
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("this session (t14z) is not a session of this vault"),
            "{error}"
        );
        let writer =
            Writer::resolve(None, None, dean.clone(), name.clone(), "dean-1", now).unwrap();
        assert_eq!(writer.file_name(), "2026-11-16-dean-r1-dean-1.md");
        for bad in ["../x", "", ".hidden", "a b"] {
            let bad_name = Some(bad.to_string());
            assert!(Writer::resolve(None, None, dean.clone(), bad_name, "s", now).is_err());
            assert!(Writer::resolve(None, None, dean.clone(), name.clone(), bad, now).is_err());
        }
    }

    #[test]
    fn only_the_learners_sessions_write_the_resume_note() {
        for role in [
            None,
            Some("dean"),
            Some("tutor"),
            Some("examiner"),
            Some("lead"),
        ] {
            assert!(check_resume_role(role, "rust").is_ok());
        }
        let error = check_resume_role(Some("scout"), "rust").unwrap_err();
        assert!(
            error.to_string().contains("`opsi note session rust --name"),
            "{error}"
        );
    }

    #[test]
    fn a_misconception_is_one_dated_line() {
        let now = at("2026-11-16T10:00:00+00:00");
        assert_eq!(
            misconception_line(now, "r1.1", " a move copies the heap data ").unwrap(),
            "- 2026-11-16 r1.1: \"a move copies the heap data\"\n"
        );
        assert!(misconception_line(now, "r1.1", "  ").is_err());
    }

    #[test]
    fn appending_starts_a_new_line_and_session_notes_end_in_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("misconceptions.md");
        std::fs::write(&path, "# Misconceptions").unwrap();
        append_line(&path, "- one\n").unwrap();
        append_line(&path, "- two\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# Misconceptions\n- one\n- two\n"
        );
        assert_eq!(session_text("Asked q1.\n\n\n").unwrap(), "Asked q1.\n");
        assert!(session_text(" \n").is_err());
    }

    #[test]
    fn the_resume_notes_author_is_the_write_whose_text_it_holds() {
        let write = |session: &str, text: &str, minute: u32| {
            let ts = at(&format!("2026-11-16T10:{minute:02}:00+00:00"));
            let mut written = Written::new(ts, session, "rust", "resume.md");
            written.hash = Some(hash(text));
            written
        };
        let mut back = write("dean", "# Resume\n\nA\n", 2);
        back.put_back = true;
        back.restores = Some(Restores::Write(0));
        let mut elsewhere = write("t9", "# Resume\n\nA\n", 3);
        elsewhere.topic = "go".to_string();
        let writes = [
            write("t1", "# Resume\n\nA\n", 0),
            write("t2", "# Resume\n\nB\n", 1),
            back,
            elsewhere,
        ];
        let author = |text: &str| resume_author(&writes, "rust", text).map(|w| w.session.as_str());
        assert_eq!(author("# Resume\n\nA\n"), Some("t1"), "put back to t1's");
        assert_eq!(author("# Resume\n\nB\n"), Some("t2"));
        assert_eq!(author("# Resume\n\nC\n"), None, "a hand edit");
    }
}
