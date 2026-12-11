//! `.opsimath/instructions.json`: a hash of what each run of a dean, tutor or examiner last
//! read with `opsi role show` for its own role, so that opsi can tell the session when what
//! `role show` prints has changed since, as after an update or a switch of `[learner]
//! channel`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::host;
use crate::note;
use crate::registry::{self, Entry};
use crate::session;
use crate::vault::{self, Vault};

/// What one run read, the run named by its host, id and start as `Entry::same_run` compares
/// them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Read {
    host: String,
    id: String,
    run: Time,
    hash: String,
}

impl Read {
    fn is_of(&self, entry: &Entry) -> bool {
        self.host == entry.host && self.id == entry.id && self.run == entry.started
    }
}

/// The longest `role show` waits for another opsi recording what it read. Past it, nothing is
/// recorded, and the session is told again on its next command.
const LOCK_WAIT: Duration = Duration::from_millis(200);

/// What `opsi role show <role>` prints with `[learner] channel` on or off.
pub fn text(role: &str, channel: bool) -> Result<String> {
    let mut text = session::role_text(role)?.to_string();
    if note::LEARNER_ROLES.contains(&role) {
        text.push('\n');
        text.push_str(session::WORDS_TEXT);
        if channel {
            text.push('\n');
            text.push_str(session::CHANNEL_TEXT);
        }
    }
    Ok(text)
}

/// The line that tells a session to read its instructions again.
pub fn line(role: &str) -> String {
    format!(
        "Your instructions have changed since you read them. Run `opsi role show {role}` and \
         follow what is new."
    )
}

fn path(root: &Path) -> PathBuf {
    root.join(".opsimath").join("instructions.json")
}

/// What the runs read. A file that cannot be read counts as empty: every session is then told
/// to read again, and the next `role show` writes the file anew.
fn kept(root: &Path) -> Vec<Read> {
    std::fs::read_to_string(path(root))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Records that the session this process runs in read `text`, when it is a registered dean,
/// tutor or examiner and `role` is its own.
pub fn shown(root: &Path, role: &str, text: &str) -> Result<()> {
    if !note::LEARNER_ROLES.contains(&role) {
        return Ok(());
    }
    let Some(host) = host::find() else {
        return Ok(());
    };
    let Some(terminal) = host.current()? else {
        return Ok(());
    };
    match registry::caller(root, host.name(), &terminal)? {
        Some(entry) if entry.role == role => record(root, &entry, text),
        _ => Ok(()),
    }
}

/// Keeps `text` as what the run of `entry` last read, and drops what runs no longer
/// registered read.
fn record(root: &Path, entry: &Entry, text: &str) -> Result<()> {
    let Some(_lock) = vault::lock_by(root, "instructions", Instant::now() + LOCK_WAIT)? else {
        return Ok(());
    };
    let registered = registry::read(root)?;
    let mut reads = kept(root);
    reads.retain(|read| !read.is_of(entry) && registered.iter().any(|other| read.is_of(other)));
    reads.push(Read {
        host: entry.host.clone(),
        id: entry.id.clone(),
        run: entry.started,
        hash: note::hash(text),
    });
    let json = serde_json::to_string_pretty(&reads)?;
    vault::write_atomic(&path(root), &(json + "\n"))
}

/// Whether the run of `entry` last read something other than `text`, or nothing opsi
/// recorded.
fn changed(root: &Path, entry: &Entry, text: &str) -> bool {
    let hash = note::hash(text);
    !kept(root)
        .iter()
        .any(|read| read.is_of(entry) && read.hash == hash)
}

/// The registered session this process runs in, once a command has found it. Many commands
/// find their caller, and the line comes after each one's own output and only when it
/// succeeded, which only `cli::run` sees.
static CALLER: Mutex<Option<(PathBuf, Entry)>> = Mutex::new(None);

/// Notes the session this process runs in, as `registry::caller` found it in the vault at
/// `root`.
pub fn found(root: &Path, entry: &Entry) {
    if let Ok(mut caller) = CALLER.lock() {
        *caller = Some((root.to_path_buf(), entry.clone()));
    }
}

/// The line for the session this command found as its caller, when that is a dean, tutor or
/// examiner still registered whose instructions changed since it last read them.
pub fn notice() -> Option<String> {
    let (root, entry) = CALLER.lock().ok()?.clone()?;
    if !note::LEARNER_ROLES.contains(&entry.role.as_str()) {
        return None;
    }
    let registered = registry::read(&root).ok()?;
    if !registered.iter().any(|other| other.same_run(&entry)) {
        return None;
    }
    let vault = Vault::open(&root).ok()?;
    let text = text(&entry.role, vault.config.learner.channel).ok()?;
    changed(&root, &entry, &text).then(|| line(&entry.role))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn entry(id: &str, minute: u32) -> Entry {
        Entry {
            id: id.to_string(),
            host: "fake".to_string(),
            name: format!("name-{id}"),
            role: "dean".to_string(),
            topic: None,
            node: None,
            started: DateTime::parse_from_rfc3339(&format!("2026-11-14T19:{minute:02}:00Z"))
                .unwrap(),
            instance: None,
            claimed: false,
        }
    }

    fn register(root: &Path, entry: &Entry) {
        registry::add(&registry::hold(root).unwrap(), entry.clone(), None).unwrap();
    }

    #[test]
    fn what_role_show_prints_follows_the_channel_for_the_learners_sessions_only() {
        for role in ["dean", "tutor", "examiner"] {
            assert_ne!(text(role, false).unwrap(), text(role, true).unwrap());
        }
        for role in ["builder", "scout"] {
            assert_eq!(text(role, false).unwrap(), text(role, true).unwrap());
        }
    }

    #[test]
    fn what_needs_the_channel_is_said_only_with_it_on() {
        for role in ["dean", "tutor", "examiner"] {
            let off = text(role, false).unwrap();
            for needs in ["`hint`", "--attach", "`$$`", "[!warning]", "SVG"] {
                assert!(
                    !off.contains(needs),
                    "{role} says {needs} with the channel off"
                );
            }
            let on = text(role, true).unwrap();
            assert!(on.contains("`$\\text{cost } \\$5$`"), "{role}");
            assert!(on.contains("never SVG"), "{role}");
        }
    }

    #[test]
    fn channel_drawing_mechanics_reach_learner_roles_only_with_the_channel_on() {
        let dean_off = text("dean", false).unwrap().to_lowercase();
        for needs in ["picture", "draw"] {
            assert!(
                !dean_off.contains(needs),
                "dean says {needs} with the channel off"
            );
        }
        for role in ["dean", "tutor", "examiner"] {
            let off = text(role, false).unwrap();
            for needs in ["name what it showed", "a drawing tool that is missing"] {
                assert!(
                    !off.contains(needs),
                    "{role} says {needs} with the channel off"
                );
            }
            let on = text(role, true).unwrap();
            assert!(on.contains("name what it showed"), "{role}");
            assert!(on.contains("a drawing tool that is missing"), "{role}");
        }
    }

    #[test]
    fn the_motion_recipe_fits_in_half_the_pixels_an_animation_may_hold() {
        let motion = session::DRAWING_TEXT.split("**Motion**").nth(1).unwrap();
        let after = |start: &str, end: char| {
            let rest = &motion[motion.find(start).unwrap() + start.len()..];
            rest[..rest.find(end).unwrap()].to_string()
        };
        let size = after("figsize=(", ')');
        let (wide, high) = size.split_once(", ").unwrap();
        let dpi: f64 = after("dpi=", ')').parse().unwrap();
        let frames: f64 = after("frames=", ',').parse().unwrap();
        let width = wide.parse::<f64>().unwrap() * dpi;
        let height = high.parse::<f64>().unwrap() * dpi;
        assert!(
            frames * width * height <= crate::attach::MOST_FRAME_PIXELS as f64 / 2.0,
            "{frames} frames of {width} by {height} pixels"
        );
    }

    #[test]
    fn every_drawing_recipe_ends_in_a_picture_at_twice_its_size() {
        let recipes = session::DRAWING_TEXT.split("## Recipes").nth(1).unwrap();
        let blocks: Vec<&str> = recipes.split("\n**").skip(1).collect();
        assert!(blocks.len() >= 8);
        for block in blocks {
            let code: Vec<&str> = block
                .lines()
                .filter(|line| line.starts_with("    "))
                .collect();
            let last = code.last().unwrap();
            assert!(last.contains("@2x.png\"") || last.trim() == "EOF", "{last}");
            assert!(code.iter().any(|line| line.contains("@2x.")), "{block}");
        }
    }

    #[test]
    fn a_run_is_told_until_it_reads_what_role_show_prints_now() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dean = entry("t5", 0);
        register(root, &dean);
        assert!(changed(root, &dean, "old"), "nothing recorded");
        record(root, &dean, "old").unwrap();
        assert!(!changed(root, &dean, "old"));
        assert!(changed(root, &dean, "new"));
        let mut later = dean.clone();
        later.started += chrono::Duration::hours(1);
        assert!(
            changed(root, &later, "old"),
            "a later run of the id read nothing"
        );
        record(root, &dean, "new").unwrap();
        assert!(!changed(root, &dean, "new"));
    }

    #[test]
    fn what_runs_no_longer_registered_read_is_dropped_on_the_next_write() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (dean, tutor) = (entry("t5", 0), entry("t1", 1));
        register(root, &dean);
        register(root, &tutor);
        record(root, &dean, "dean").unwrap();
        record(root, &tutor, "tutor").unwrap();
        registry::close(&registry::hold(root).unwrap(), &dean, tutor.started).unwrap();
        assert!(!changed(root, &dean, "dean"), "kept until the next write");
        record(root, &tutor, "tutor").unwrap();
        assert!(changed(root, &dean, "dean"));
        assert_eq!(kept(root).len(), 1);
    }

    #[test]
    fn recording_gives_up_at_once_when_another_opsi_holds_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dean = entry("t5", 0);
        register(root, &dean);
        let _held = vault::lock(root, "instructions").unwrap();
        let begun = Instant::now();
        record(root, &dean, "text").unwrap();
        assert!(begun.elapsed() < Duration::from_secs(1));
        assert!(changed(root, &dean, "text"));
    }

    #[test]
    fn a_file_that_cannot_be_read_counts_as_nothing_read_and_is_written_anew() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dean = entry("t5", 0);
        register(root, &dean);
        std::fs::write(path(root), "not json").unwrap();
        assert!(changed(root, &dean, "text"));
        record(root, &dean, "text").unwrap();
        assert!(!changed(root, &dean, "text"));
    }
}
