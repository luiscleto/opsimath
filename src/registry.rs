//! `.opsimath/sessions.json`: the sessions opsi started or that claimed a role.

use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::host::{Host, Live, herdr};
use crate::runs;
use crate::vault;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The host's id for the session.
    pub id: String,
    /// The name of the host that runs it.
    #[serde(default = "first_host")]
    pub host: String,
    pub name: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub started: Time,
}

/// Registries written before entries named their host held only herdr-core sessions.
fn first_host() -> String {
    herdr::NAME.to_string()
}

pub fn path(root: &Path) -> PathBuf {
    root.join(".opsimath").join("sessions.json")
}

/// The entries of sessions that may still be open, or none when the file does not exist
/// yet. An entry whose run is closed already, as a crash between closing the run and
/// writing this file leaves, is left out, and the next write drops it.
pub fn read(root: &Path) -> Result<Vec<Entry>> {
    let path = path(root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut entries: Vec<Entry> =
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
    let runs = runs::kept(root)?;
    entries.retain(|entry| !runs.iter().any(|run| run.is(entry) && run.closed.is_some()));
    Ok(entries)
}

fn write(root: &Path, entries: &[Entry]) -> Result<()> {
    let text = serde_json::to_string_pretty(entries)?;
    vault::write_atomic(&path(root), &(text + "\n"))
}

fn lock(root: &Path) -> Result<File> {
    vault::lock(root, "sessions")
}

/// Adds an entry, replacing any with the same host and id, keeps it as a new run and the
/// one it replaces as closed, and returns the registry as written. The run is kept first,
/// so when that fails the registry stays as it was; a crash between the two leaves the
/// replaced entry, whose run is closed, which `read` leaves out.
pub fn add(root: &Path, mut entry: Entry) -> Result<Vec<Entry>> {
    let _lock = lock(root)?;
    let (replaced, mut entries): (Vec<Entry>, Vec<Entry>) = read(root)?
        .into_iter()
        .partition(|old| old.id == entry.id && old.host == entry.host);
    runs::opened(root, &mut entry, &replaced)?;
    entries.push(entry);
    write(root, &entries)?;
    Ok(entries)
}

/// Takes this host's session `id` out of the registry as opsi closes it, and closes its run
/// at `now`, in one step under the lock.
pub fn close(root: &Path, host: &str, id: &str, now: Time) -> Result<()> {
    let _lock = lock(root)?;
    let (closed, kept): (Vec<Entry>, Vec<Entry>) = read(root)?
        .into_iter()
        .partition(|entry| entry.id == id && entry.host == host);
    if closed.is_empty() {
        return Ok(());
    }
    runs::gone(root, &closed, now)?;
    write(root, &kept)
}

/// This host's entry with the id `target`, else with the name `target`.
pub fn find(root: &Path, host: &dyn Host, target: &str) -> Result<Option<Entry>> {
    let mut entries = read(root)?;
    entries.retain(|entry| entry.host == host.name());
    let index = entries
        .iter()
        .position(|entry| entry.id == target)
        .or_else(|| entries.iter().position(|entry| entry.name == target));
    Ok(index.map(|index| entries.swap_remove(index)))
}

/// The entry of the session `id` on the host named `host`, if it has one.
pub fn entry(root: &Path, host: &str, id: &str) -> Result<Option<Entry>> {
    let entries = read(root)?;
    Ok(entries
        .into_iter()
        .find(|entry| entry.id == id && entry.host == host))
}

/// What opsi knows about the live sessions of a vault.
pub struct Sessions {
    /// Registry entries of this host whose session is live.
    pub entries: Vec<Entry>,
    /// Every live session on the host, in this vault or not.
    pub live: Vec<Live>,
    /// The registry as read before the host was asked.
    read: Vec<Entry>,
    host: String,
}

impl Sessions {
    /// Reads the registry, then asks the host what is live, and joins the two in memory.
    pub fn load(root: &Path, host: &dyn Host) -> Result<Sessions> {
        let read = read(root)?;
        let live = host.live().context("listing the live sessions")?;
        let mut entries = Vec::new();
        for entry in &read {
            if entry.host == host.name() && live.iter().any(|session| session.id == entry.id) {
                entries.push(entry.clone());
            }
        }
        Ok(Sessions {
            entries,
            live,
            read,
            host: host.name().to_string(),
        })
    }

    /// Removes from the registry the entries of this host that were in it at `load` and are
    /// not live, and keeps their runs as closed at `now`. Entries added since, or of another
    /// host, stay.
    pub fn drop_gone(&self, root: &Path, now: Time) -> Result<()> {
        let _lock = lock(root)?;
        let entries = read(root)?;
        let mut kept = Vec::new();
        let mut dropped = Vec::new();
        for entry in entries {
            let gone = entry.host == self.host
                && self.read.contains(&entry)
                && !self.live.iter().any(|session| session.id == entry.id);
            if gone {
                dropped.push(entry);
            } else {
                kept.push(entry);
            }
        }
        if !dropped.is_empty() {
            runs::gone(root, &dropped, now)?;
            write(root, &kept)?;
        }
        Ok(())
    }

    pub fn live(&self, id: &str) -> Option<&Live> {
        self.live.iter().find(|session| session.id == id)
    }

    /// The names every live session holds.
    pub fn taken_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for session in &self.live {
            if let Some(name) = &session.name {
                names.push(name.clone());
            }
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::FakeHost;
    use chrono::DateTime;

    fn entry(id: &str, role: &str, topic: Option<&str>) -> Entry {
        Entry {
            id: id.to_string(),
            host: "fake".to_string(),
            name: format!("name-{id}"),
            role: role.to_string(),
            topic: topic.map(str::to_string),
            node: None,
            started: DateTime::parse_from_rfc3339("2026-11-14T19:02:11+00:00").unwrap(),
        }
    }

    fn ids(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.id.as_str()).collect()
    }

    #[test]
    fn a_missing_file_is_an_empty_registry_and_entries_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).unwrap().is_empty());
        let mut tutor = entry("t1", "tutor", Some("rust"));
        tutor.node = Some("r1.2".to_string());
        let entries = vec![entry("t5", "dean", None), tutor];
        write(dir.path(), &entries).unwrap();
        assert_eq!(read(dir.path()).unwrap(), entries);
        let text = std::fs::read_to_string(path(dir.path())).unwrap();
        assert!(
            text.contains(r#""started": "2026-11-14T19:02:11Z""#),
            "{text}"
        );
        assert!(text.contains(r#""host": "fake""#), "{text}");
        assert!(!text.contains("topic\": null"), "{text}");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join(".opsimath"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, vec!["sessions.json"]);
    }

    #[test]
    fn an_entry_without_a_host_belongs_to_herdr_core() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".opsimath")).unwrap();
        std::fs::write(
            path(dir.path()),
            r#"[{"id": "t1", "name": "opsi-dean", "role": "dean", "started": "2026-11-14T17:00:00Z"}]"#,
        )
        .unwrap();
        assert_eq!(read(dir.path()).unwrap()[0].host, "herdr-core");
    }

    #[test]
    fn loading_joins_the_live_list_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut other = entry("t1", "tutor", Some("go"));
        other.host = "other".to_string();
        let entries = vec![
            entry("t1", "tutor", Some("rust")),
            entry("t2", "examiner", Some("rust")),
            entry("t5", "dean", None),
            other,
        ];
        write(dir.path(), &entries).unwrap();
        let host = FakeHost::new(&["t1", "t5", "t9"], None);
        let sessions = Sessions::load(dir.path(), &host).unwrap();
        assert_eq!(ids(&sessions.entries), vec!["t1", "t5"]);
        assert_eq!(sessions.entries[0].topic.as_deref(), Some("rust"));
        assert_eq!(
            sessions.taken_names(),
            vec!["name-t1", "name-t5", "name-t9"]
        );
        assert_eq!(read(dir.path()).unwrap(), entries);
        assert!(sessions.live("t9").is_some());
        assert!(sessions.live("t2").is_none());
    }

    #[test]
    fn dropping_gone_sessions_keeps_entries_added_since_and_other_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let mut other = entry("t2", "tutor", Some("go"));
        other.host = "other".to_string();
        write(
            dir.path(),
            &[
                entry("t1", "tutor", None),
                entry("t2", "examiner", None),
                other,
            ],
        )
        .unwrap();
        let host = FakeHost::new(&["t1"], None);
        let sessions = Sessions::load(dir.path(), &host).unwrap();
        add(dir.path(), entry("t7", "dean", None)).unwrap();
        sessions
            .drop_gone(dir.path(), entry("x", "dean", None).started)
            .unwrap();
        let left = read(dir.path()).unwrap();
        assert_eq!(ids(&left), vec!["t1", "t2", "t7"]);
        assert_eq!(left[1].host, "other");
    }

    #[test]
    fn a_host_that_cannot_list_drops_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let entries = vec![entry("t1", "tutor", Some("rust"))];
        write(dir.path(), &entries).unwrap();
        let mut host = FakeHost::new(&[], None);
        host.down = true;
        assert!(Sessions::load(dir.path(), &host).is_err());
        assert_eq!(read(dir.path()).unwrap(), entries);
    }

    #[test]
    fn the_current_entry_is_this_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let mut other = entry("t4", "dean", None);
        other.host = "other".to_string();
        write(dir.path(), &[other]).unwrap();
        assert_eq!(super::entry(dir.path(), "fake", "t4").unwrap(), None);
        add(dir.path(), entry("t4", "tutor", None)).unwrap();
        let found = super::entry(dir.path(), "fake", "t4").unwrap().unwrap();
        assert_eq!(found.role, "tutor");
        assert_eq!(read(dir.path()).unwrap().len(), 2);
    }

    #[test]
    fn adding_replaces_an_entry_with_the_same_id() {
        let dir = tempfile::tempdir().unwrap();
        add(dir.path(), entry("t1", "tutor", Some("rust"))).unwrap();
        add(dir.path(), entry("t4", "tutor", None)).unwrap();
        let entries = add(dir.path(), entry("t4", "dean", None)).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].role, "dean");
        assert_eq!(read(dir.path()).unwrap(), entries);
    }

    #[test]
    fn a_run_that_cannot_be_kept_leaves_the_registry_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        add(root, entry("t1", "tutor", Some("rust"))).unwrap();
        // The temporary file runs.json is written through cannot be made.
        let blocked = format!("runs.json.{}.tmp", std::process::id());
        std::fs::create_dir_all(root.join(".opsimath").join(blocked)).unwrap();
        assert!(add(root, entry("t2", "tutor", Some("go"))).is_err());
        assert_eq!(ids(&read(root).unwrap()), vec!["t1"]);
    }

    #[test]
    fn adds_at_the_same_time_all_land() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                scope.spawn(move || {
                    for n in 0..25 {
                        add(root, entry(&format!("t{thread}-{n}"), "builder", None)).unwrap();
                    }
                });
            }
        });
        assert_eq!(read(root).unwrap().len(), 200);
    }
}
