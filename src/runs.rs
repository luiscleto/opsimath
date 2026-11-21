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

pub fn path(root: &Path) -> PathBuf {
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

/// Records a new run as it was registered, and closes at its start every run of the same id
/// still open. Only the very same registration replaces a run. The caller holds the
/// `sessions` lock.
pub fn opened(root: &Path, entry: &Entry) -> Result<()> {
    let mut runs = kept(root)?;
    runs.retain(|run| !run.is(entry));
    for run in &mut runs {
        if run.entry.id == entry.id && run.entry.host == entry.host && run.closed.is_none() {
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
                && holds_time(runs, run)
                && run.entry.started <= to
                && end(runs, run).is_none_or(|end| end >= from)
        })
        .collect()
}

/// Whether a run holds any time. Of two runs of one id begun in the same second, the second
/// is the newer one's, and the older, which opsi closed in the second it began, holds
/// nothing: no time resolves to it, and a strike cannot name it. `runs` are oldest first.
pub fn holds_time(runs: &[Run], run: &Run) -> bool {
    let at = runs.iter().position(|other| std::ptr::eq(other, run));
    !at.is_some_and(|at| {
        runs[at + 1..].iter().any(|later| {
            later.entry.id == run.entry.id
                && later.entry.host == run.entry.host
                && later.entry.started == run.entry.started
        })
    })
}

/// Whether `run` is the newest unclosed run of its id. A closed run that began later,
/// before the clock stepped back, does not count against it.
pub fn latest(runs: &[Run], run: &Run) -> bool {
    runs.iter()
        .rfind(|other| {
            other.entry.id == run.entry.id
                && other.entry.host == run.entry.host
                && other.closed.is_none()
        })
        .is_some_and(|newest| std::ptr::eq(newest, run))
}

/// The run a line of `session` belongs to, if opsi knows it: the run the line names, else
/// the one its time falls in.
pub fn of_line<'a>(runs: &'a [Run], session: &str, run: Option<Time>, ts: Time) -> Option<&'a Run> {
    match run {
        Some(start) => runs
            .iter()
            .rfind(|run| run.entry.id == session && run.entry.started == start),
        None => of(runs, session, ts),
    }
}

/// The run of `session` that `ts` falls in, if opsi knows it.
pub fn of<'a>(runs: &'a [Run], session: &str, ts: Time) -> Option<&'a Run> {
    within(runs, session, ts, ts).pop()
}

/// The last moment of a run that has ended: its close, which a clock stepped back can put
/// before its start, so never before the start; and always before the next run of its id
/// began, which a line without its run would otherwise share with it. A run opsi did not see
/// close ends before that next run. A run that had closed before this one began is no next
/// run of it.
pub fn end(runs: &[Run], run: &Run) -> Option<Time> {
    let next = runs
        .iter()
        .filter(|other| {
            other.entry.id == run.entry.id
                && other.entry.host == run.entry.host
                && other.entry.started > run.entry.started
                && other.closed.is_none_or(|closed| closed > run.entry.started)
        })
        .map(|other| other.entry.started - Duration::seconds(1))
        .min();
    let closed = run.closed.map(|closed| closed.max(run.entry.started));
    match (closed, next) {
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
        opened(root, &entry("t1", at(0))).unwrap();
        opened(root, &entry("t2", at(1))).unwrap();
        opened(root, &entry("t1", at(10))).unwrap();
        let runs = all(root).unwrap();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].closed, Some(at(10)));
        // A closed run ends a second before the next run of its id began.
        assert_eq!(end(&runs, &runs[0]), Some(at(10) - Duration::seconds(1)));
        assert_eq!(of(&runs, "t1", at(5)), Some(&runs[0]));
        assert_eq!(of(&runs, "t1", at(10)), Some(&runs[2]));
        assert_eq!(of(&runs, "t1", at(0) - Duration::seconds(1)), None);
        assert_eq!(end(&runs, &runs[2]), None);

        // A run of the same id begun in the same second holds that second; the older none.
        let mut again = entry("t1", at(10));
        again.role = "examiner".to_string();
        opened(root, &again).unwrap();
        let runs = all(root).unwrap();
        assert_eq!(of(&runs, "t1", at(10)).unwrap().entry.role, "examiner");
        assert_eq!(within(&runs, "t1", at(0), at(30)).len(), 2);
        let older = runs
            .iter()
            .find(|run| run.entry.role == "tutor" && run.entry.started == at(10));
        assert!(!holds_time(&runs, older.unwrap()));
        assert!(latest(&runs, of(&runs, "t1", at(10)).unwrap()));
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
