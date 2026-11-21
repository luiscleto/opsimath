//! `.opsimath/runs.json`: every session opsi registered, kept after it closes. A host gives
//! a closed session's id to a later one, so "a session" is one run: one id from its start
//! to its close. `sessions.json` holds the runs that may still be open.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Duration;
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::registry::{self, Entry};
use crate::vault;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    #[serde(flatten)]
    pub entry: Entry,
    /// When opsi closed it or saw it gone, or at the latest when the host gave its id to a
    /// later run. None while it may be open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Time>,
}

fn path(root: &Path) -> PathBuf {
    root.join(".opsimath").join("runs.json")
}

/// The runs this file holds, without the registered ones from before it was kept.
pub fn kept(root: &Path) -> Result<Vec<Run>> {
    let path = path(root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))
}

fn write(root: &Path, runs: &[Run]) -> Result<()> {
    let text = serde_json::to_string_pretty(runs)?;
    vault::write_atomic(
        &path(root),
        &(text
            + "
"),
    )
}

impl Run {
    /// Whether this is the run registered as `entry`.
    pub fn is(&self, entry: &Entry) -> bool {
        self.entry == *entry
    }
}

/// Records a new run, keeps `replaced`, the registrations it takes over, as runs too, and
/// closes at its start every run of the same id still open. Only the very same registration
/// replaces a run. Runs of one id begin a second apart at least, so a time falls in one
/// run: a new run in the second of the last one's start begins a second later, and `entry`
/// says so. The caller holds the `sessions` lock.
pub fn opened(root: &Path, entry: &mut Entry, replaced: &[Entry]) -> Result<()> {
    let mut runs = kept(root)?;
    runs.retain(|run| !run.is(entry));
    for old in replaced.iter().filter(|old| *old != entry) {
        if !runs.iter().any(|run| run.is(old)) {
            runs.push(Run {
                entry: old.clone(),
                closed: None,
            });
        }
    }
    let (id, host) = (entry.id.clone(), entry.host.clone());
    let same_id = |run: &Run| run.entry.id == id && run.entry.host == host;
    let latest = runs
        .iter()
        .filter(|run| same_id(run))
        .map(|run| run.entry.started)
        .max();
    if let Some(latest) = latest
        && latest >= entry.started
    {
        entry.started = latest + Duration::seconds(1);
    }
    for run in &mut runs {
        if same_id(run) && run.closed.is_none() {
            run.closed = Some(entry.started);
        }
    }
    runs.push(Run {
        entry: entry.clone(),
        closed: None,
    });
    write(root, &runs)
}

/// Marks the runs of these entries closed at `now`, adding any registered before this file
/// was kept. The caller holds the `sessions` lock and writes the registry after, so a crash
/// between the two leaves a closed run still registered, which `registry::read` hides.
pub fn gone(root: &Path, entries: &[Entry], now: Time) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut runs = kept(root)?;
    for entry in entries {
        match runs.iter_mut().rfind(|run| run.is(entry)) {
            Some(run) => {
                run.closed.get_or_insert(now);
            }
            None => runs.push(Run {
                entry: entry.clone(),
                closed: Some(now),
            }),
        }
    }
    write(root, &runs)
}

/// Every run opsi knows, oldest first: those kept here and the registered ones from
/// before this file was kept.
pub fn all(root: &Path) -> Result<Vec<Run>> {
    let mut runs = kept(root)?;
    for entry in registry::read(root)? {
        if !runs.iter().any(|run| run.is(&entry)) {
            runs.push(Run {
                entry,
                closed: None,
            });
        }
    }
    runs.sort_by_key(|run| run.entry.started);
    Ok(runs)
}

/// The runs of `session` that overlap the times from `from` to `to`, oldest first. This
/// is the one answer to "which run is this": for one time, at most one run.
pub fn within<'a>(runs: &'a [Run], session: &str, from: Time, to: Time) -> Vec<&'a Run> {
    runs.iter()
        .filter(|run| {
            run.entry.id == session
                && run.entry.started <= to
                && end(runs, run).is_none_or(|end| end >= from)
        })
        .collect()
}

/// The run of `session` that `ts` falls in, if opsi knows it.
pub fn of<'a>(runs: &'a [Run], session: &str, ts: Time) -> Option<&'a Run> {
    within(runs, session, ts, ts).pop()
}

/// The last moment of a run that has ended: its close, and before the next run of its id.
pub fn end(runs: &[Run], run: &Run) -> Option<Time> {
    let next = runs
        .iter()
        .filter(|other| other.entry.id == run.entry.id && other.entry.started > run.entry.started)
        .map(|other| other.entry.started - Duration::seconds(1))
        .min();
    match (run.closed, next) {
        (Some(closed), Some(next)) => Some(closed.min(next)),
        (closed, next) => closed.or(next),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn at(minute: u32) -> Time {
        DateTime::parse_from_rfc3339(&format!("2026-11-14T19:{minute:02}:00+00:00")).unwrap()
    }

    fn entry(id: &str, started: Time) -> Entry {
        Entry {
            id: id.to_string(),
            host: "fake".to_string(),
            name: format!("name-{id}"),
            role: "tutor".to_string(),
            topic: Some("rust".to_string()),
            node: None,
            started,
        }
    }

    #[test]
    fn a_reused_id_starts_a_new_run_and_ends_the_last() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        opened(root, &mut entry("t1", at(0)), &[]).unwrap();
        opened(root, &mut entry("t2", at(1)), &[]).unwrap();
        opened(root, &mut entry("t1", at(10)), &[]).unwrap();
        let runs = all(root).unwrap();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].closed, Some(at(10)));
        assert_eq!(end(&runs, &runs[0]), Some(at(10) - Duration::seconds(1)));
        assert_eq!(of(&runs, "t1", at(5)), Some(&runs[0]));
        assert_eq!(of(&runs, "t1", at(10)), Some(&runs[2]));
        assert_eq!(of(&runs, "t1", at(0) - Duration::seconds(1)), None);
        assert_eq!(end(&runs, &runs[2]), None);

        // A run of the same id in the same second begins a second later.
        let mut again = entry("t1", at(10));
        again.role = "examiner".to_string();
        opened(root, &mut again, &[]).unwrap();
        assert_eq!(again.started, at(10) + Duration::seconds(1));
        let runs = all(root).unwrap();
        assert_eq!(of(&runs, "t1", at(10)).unwrap().entry.role, "tutor");
        assert_eq!(within(&runs, "t1", at(10), at(10)).len(), 1);
    }

    #[test]
    fn a_registered_session_from_before_the_file_is_a_known_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(root, entry("t1", at(0))).unwrap();
        std::fs::remove_file(path(root)).unwrap();
        assert_eq!(all(root).unwrap().len(), 1);
        let _lock = vault::lock(root, "sessions").unwrap();
        gone(root, &[entry("t1", at(0))], at(30)).unwrap();
        assert_eq!(kept(root).unwrap()[0].closed, Some(at(30)));
    }
}
