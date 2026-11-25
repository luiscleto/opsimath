//! `.opsimath/sessions.json`: the sessions opsi started or that claimed a role.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::host::{Host, Live, Registered, herdr};
use crate::instructions;
use crate::runs::{self, Follows};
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
    /// What the host said tells this session's terminal from a later one it gives the same
    /// id, when it could say. Only compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// The session claimed its role, as an agent already running does, rather than being
    /// started by opsi.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub claimed: bool,
}

impl Entry {
    /// Whether `other` registers the same run: this host's session under this id, begun at
    /// the same moment.
    pub fn same_run(&self, other: &Entry) -> bool {
        self.host == other.host && self.id == other.id && self.started == other.started
    }

    /// The terminal this entry registered, for the host to tell it from a later one.
    pub fn terminal(&self) -> Registered<'_> {
        Registered {
            id: &self.id,
            name: &self.name,
            instance: self.instance.as_deref(),
        }
    }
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

/// The lock a send holds while it looks at the registry and the host's list and types into a
/// session. Every change that could make the two disagree holds it too, so a send sees all of
/// such a change or none of it: starting a session and registering it, closing one and
/// unregistering it, claiming and releasing a role, dropping sessions that are gone. It is
/// taken before the registry's own lock, never while that is held.
pub struct Held {
    root: PathBuf,
    _lock: File,
}

const SENDS: &str = "reply";

/// How long one send may hold the sends lock, besides the moment the host takes to read its
/// last call's output: each host call it makes under the lock ends by then.
pub const SEND_HOLD: Duration = Duration::from_secs(7);

/// How long a command waits for the sends lock before it gives up: longer than anything holds
/// it, which for herdr-core is closing a session, up to `herdr::LONGEST_HOLD`, with time left
/// to read and write the vault's own files.
pub const LOCK_WAIT: Duration = Duration::from_secs(11);

/// Why a command that needs the sends lock did not get it. A send, a start or a close may hold
/// it.
pub const BUSY: &str = "opsi is busy with another session; try again in a moment";

/// Waits up to `LOCK_WAIT` for the sends lock of the vault at `root`, and says so if it
/// stays taken.
pub fn hold(root: &Path) -> Result<Held> {
    match try_hold(root)? {
        Some(held) => Ok(held),
        None => anyhow::bail!(BUSY),
    }
}

/// Like `hold`, but gives None when the lock stays taken.
pub fn try_hold(root: &Path) -> Result<Option<Held>> {
    let lock = vault::lock_by(root, SENDS, Instant::now() + LOCK_WAIT)?;
    Ok(lock.map(|lock| Held {
        root: root.to_path_buf(),
        _lock: lock,
    }))
}

/// Adds an entry, replacing any with the same host and id, keeps it as a new run that
/// `follows` an earlier one, if given, and the run it replaces as closed, and returns the registry as written. A run's start names it on
/// every line it writes, so no two runs of one host and id share a start: a registration in
/// a second another run of the id began in begins in the next free second. The very same
/// registration again changes nothing.
///
/// Two files change, in this order, and a crash at any point leaves what the next command
/// reads right:
/// 1. `runs.json` closes the replaced registration's run, adding it first if it was not
///    there. A crash here leaves the old entry in `sessions.json`, which `read` leaves out
///    since its run is closed, and the new session unregistered, as a failed start does.
/// 2. `sessions.json` gets the new entry. A crash here leaves it registered with no run, and
///    `runs::all` counts a registered entry as an open run, so a later close records it.
/// 3. `runs.json` gets the new run.
///
/// If step 2 or 3 fails, the files the steps before it changed go back to what they held,
/// so a replaced session that stays open stays registered, and a start that fails leaves no
/// registration behind. A file that cannot be put back is named in the error.
pub fn add(held: &Held, mut entry: Entry, follows: Option<Follows>) -> Result<Vec<Entry>> {
    let root = held.root.as_path();
    let _lock = lock(root)?;
    let registered = read(root)?;
    if registered.contains(&entry) {
        return Ok(registered);
    }
    let taken: Vec<Time> = runs::all(root)?
        .into_iter()
        .filter(|run| run.entry.id == entry.id && run.entry.host == entry.host)
        .map(|run| run.entry.started)
        .collect();
    while taken.contains(&entry.started) {
        entry.started += chrono::Duration::seconds(1);
    }
    let before = [path(root), runs::path(root)].map(|path| {
        let text = std::fs::read_to_string(&path).ok();
        (path, text)
    });
    let (replaced, mut entries): (Vec<Entry>, Vec<Entry>) = registered
        .into_iter()
        .partition(|old| old.id == entry.id && old.host == entry.host);
    runs::gone(root, &replaced, entry.started)?;
    // The files a step changed; a write that failed changed nothing.
    let mut changed = Vec::new();
    if !replaced.is_empty() {
        changed.push(runs::path(root));
    }
    entries.push(entry.clone());
    let written = match write(root, &entries) {
        Ok(()) => {
            changed.push(path(root));
            runs::opened(root, &entry, follows)
        }
        Err(err) => Err(err),
    };
    let Err(mut err) = written else {
        return Ok(entries);
    };
    for (path, text) in before.iter().filter(|(path, _)| changed.contains(path)) {
        let restored = match text {
            Some(text) => vault::write_atomic(path, text),
            None => {
                std::fs::remove_file(path).with_context(|| format!("removing {}", path.display()))
            }
        };
        if let Err(restore) = restored {
            err = err.context(format!(
                "could not put {} back: {restore:#}",
                path.display()
            ));
        }
    }
    Err(err)
}

/// Takes the run `entry` registers out of the registry as opsi closes it, and closes it at
/// `now`, in one step under the lock. A later run registered under the same id since stays.
pub fn close(held: &Held, entry: &Entry, now: Time) -> Result<()> {
    let root = held.root.as_path();
    let _lock = lock(root)?;
    let (closed, kept): (Vec<Entry>, Vec<Entry>) = read(root)?
        .into_iter()
        .partition(|registered| registered.same_run(entry));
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

/// The entry of the session that runs in `terminal`, on the host named `host`: registered
/// under its id, and still that terminal. A command that finds it may end by telling the
/// session its instructions changed.
pub fn caller(root: &Path, host: &str, terminal: &Live) -> Result<Option<Entry>> {
    let registered = entry(root, host, &terminal.id)?;
    let caller = registered.filter(|entry| entry.terminal().holds(terminal));
    if let Some(entry) = &caller {
        instructions::found(root, entry);
    }
    Ok(caller)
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
    /// Registry entries of this host whose terminal is live and still the one registered.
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
            if entry.host == host.name() && entry.terminal().in_list(&live).is_some() {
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
    /// not live, their id gone or held by another terminal, and keeps their runs as closed at
    /// `now`. Entries added since, or of another
    /// host, stay.
    pub fn drop_gone(&self, held: &Held, now: Time) -> Result<()> {
        let root = held.root.as_path();
        let _lock = lock(root)?;
        let entries = read(root)?;
        let mut kept = Vec::new();
        let mut dropped = Vec::new();
        for entry in entries {
            let gone = entry.host == self.host
                && self.read.contains(&entry)
                && !self.entries.contains(&entry);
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

    /// This host's entry with the id `target`, else with the name `target`, in the registry as
    /// `load` read it.
    pub fn find(&self, target: &str) -> Option<&Entry> {
        let entries: Vec<&Entry> = self
            .read
            .iter()
            .filter(|entry| entry.host == self.host)
            .collect();
        let by_id = entries.iter().find(|entry| entry.id == target);
        by_id
            .or_else(|| entries.iter().find(|entry| entry.name == target))
            .copied()
    }

    /// Whether the entry's session is live, as `load` found it.
    pub fn is_open(&self, entry: &Entry) -> bool {
        self.entries.contains(entry)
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
            instance: None,
            claimed: false,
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
        add(&hold(dir.path()).unwrap(), entry("t7", "dean", None), None).unwrap();
        sessions
            .drop_gone(&hold(dir.path()).unwrap(), entry("x", "dean", None).started)
            .unwrap();
        let left = read(dir.path()).unwrap();
        assert_eq!(ids(&left), vec!["t1", "t2", "t7"]);
        assert_eq!(left[1].host, "other");
    }

    #[test]
    fn only_the_terminal_that_was_registered_is_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut tutor = entry("t1", "tutor", Some("rust"));
        tutor.instance = Some("a".to_string());
        add(&hold(root).unwrap(), tutor.clone(), None).unwrap();
        add(&hold(root).unwrap(), entry("t2", "examiner", None), None).unwrap();
        // The host gave t1 to a later terminal, and t2 to one under another name.
        let host = FakeHost::new(&["t1", "t2"], None);
        host.set_instance("t1", "b");
        host.live.borrow_mut()[1].name = Some("another".to_string());

        let sessions = Sessions::load(root, &host).unwrap();
        assert!(sessions.entries.is_empty(), "neither is listed");
        let later = host.live.borrow()[0].clone();
        assert_eq!(caller(root, "fake", &later).unwrap(), None);
        let registered = Live {
            instance: Some("a".to_string()),
            ..later.clone()
        };
        assert_eq!(
            caller(root, "fake", &registered).unwrap(),
            Some(tutor.clone())
        );
        let renamed = Live {
            name: Some("renamed".to_string()),
            ..registered
        };
        assert_eq!(
            caller(root, "fake", &renamed).unwrap(),
            Some(tutor.clone()),
            "the instance decides, not the name"
        );
        // Where the host states no instance, the name decides.
        let unsaid = Live {
            instance: None,
            ..later.clone()
        };
        assert_eq!(caller(root, "fake", &unsaid).unwrap(), Some(tutor.clone()));
        let unsaid_renamed = Live {
            name: Some("renamed".to_string()),
            ..unsaid
        };
        assert_eq!(caller(root, "fake", &unsaid_renamed).unwrap(), None);
        assert!(!host.close(tutor.terminal()).unwrap());
        assert_eq!(host.live.borrow().len(), 2, "nothing is killed");

        sessions
            .drop_gone(&hold(root).unwrap(), tutor.started)
            .unwrap();
        assert!(read(root).unwrap().is_empty(), "both have ended");
    }

    #[test]
    fn an_unnamed_terminal_goes_by_its_id_where_no_instance_decides() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let tutor = entry("t1", "tutor", Some("rust"));
        let mut dean = entry("t2", "dean", None);
        dean.name = "t2".to_string();
        add(&hold(root).unwrap(), tutor.clone(), None).unwrap();
        add(&hold(root).unwrap(), dean.clone(), None).unwrap();
        // The tutor's terminal closed and the host gave t1 to an unnamed one. The dean was
        // claimed in an unnamed terminal, so it was registered under its id.
        let host = FakeHost::new(&["t1", "t2"], None);
        for live in host.live.borrow_mut().iter_mut() {
            live.name = None;
        }

        let sessions = Sessions::load(root, &host).unwrap();
        assert_eq!(ids(&sessions.entries), ["t2"]);
        let unnamed = host.live.borrow()[0].clone();
        assert_eq!(caller(root, "fake", &unnamed).unwrap(), None);
        assert!(!host.close(tutor.terminal()).unwrap());
        assert_eq!(host.live.borrow().len(), 2, "nothing is killed");
        let claimed = host.live.borrow()[1].clone();
        assert_eq!(caller(root, "fake", &claimed).unwrap(), Some(dean));
    }

    #[test]
    fn closing_a_run_leaves_a_later_run_under_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let tutor = entry("t1", "tutor", Some("rust"));
        add(&hold(root).unwrap(), tutor.clone(), None).unwrap();
        let mut dean = entry("t1", "dean", None);
        dean.started += chrono::Duration::hours(1);
        add(&hold(root).unwrap(), dean.clone(), None).unwrap();

        close(&hold(root).unwrap(), &tutor, dean.started).unwrap();
        assert_eq!(read(root).unwrap(), vec![dean.clone()]);
        let open: Vec<_> = runs::all(root)
            .unwrap()
            .into_iter()
            .filter(|run| run.closed.is_none())
            .map(|run| run.entry)
            .collect();
        assert_eq!(open, vec![dean.clone()]);

        close(&hold(root).unwrap(), &dean, dean.started).unwrap();
        assert!(read(root).unwrap().is_empty());
    }

    #[test]
    fn the_sends_lock_is_waited_for_a_bounded_time_and_a_waiter_is_told_why() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let held = hold(root).unwrap();
        let begun = Instant::now();
        let error = std::thread::scope(|scope| scope.spawn(|| hold(root).err()).join())
            .unwrap()
            .unwrap();
        assert_eq!(
            error.to_string(),
            "opsi is busy with another session; try again in a moment"
        );
        assert!(begun.elapsed() >= LOCK_WAIT);
        drop(held);
        assert!(try_hold(root).unwrap().is_some());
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
        add(&hold(dir.path()).unwrap(), entry("t4", "tutor", None), None).unwrap();
        let found = super::entry(dir.path(), "fake", "t4").unwrap().unwrap();
        assert_eq!(found.role, "tutor");
        assert_eq!(read(dir.path()).unwrap().len(), 2);
    }

    #[test]
    fn adding_replaces_an_entry_with_the_same_id() {
        let dir = tempfile::tempdir().unwrap();
        add(
            &hold(dir.path()).unwrap(),
            entry("t1", "tutor", Some("rust")),
            None,
        )
        .unwrap();
        add(&hold(dir.path()).unwrap(), entry("t4", "tutor", None), None).unwrap();
        let entries = add(&hold(dir.path()).unwrap(), entry("t4", "dean", None), None).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].role, "dean");
        assert_eq!(read(dir.path()).unwrap(), entries);
    }

    #[test]
    fn a_run_that_cannot_be_kept_leaves_the_registry_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        add(
            &hold(root).unwrap(),
            entry("t1", "tutor", Some("rust")),
            None,
        )
        .unwrap();
        block(root, "runs.json");
        let error = add(&hold(root).unwrap(), entry("t2", "tutor", Some("go")), None).unwrap_err();
        assert!(!format!("{error:#}").contains("could not put"), "{error:#}");
        assert_eq!(ids(&read(root).unwrap()), vec!["t1"]);
        let raw = std::fs::read_to_string(path(root)).unwrap();
        assert!(!raw.contains("\"t2\""), "{raw}");
    }

    /// Makes the temporary file opsi writes `name` through impossible to create, so that one
    /// write fails.
    fn block(root: &Path, name: &str) {
        let temporary = format!("{name}.{}.tmp", std::process::id());
        std::fs::create_dir_all(root.join(".opsimath").join(temporary)).unwrap();
    }

    #[test]
    fn a_registry_that_cannot_be_written_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        add(
            &hold(root).unwrap(),
            entry("t1", "tutor", Some("rust")),
            None,
        )
        .unwrap();
        let runs_before = std::fs::read_to_string(runs_path(root)).unwrap();
        block(root, "sessions.json");
        let error = add(&hold(root).unwrap(), entry("t2", "tutor", Some("go")), None).unwrap_err();
        assert!(!format!("{error:#}").contains("could not put"), "{error:#}");
        assert_eq!(ids(&read(root).unwrap()), vec!["t1"]);
        assert_eq!(
            std::fs::read_to_string(runs_path(root)).unwrap(),
            runs_before
        );
    }

    #[test]
    fn a_replaced_run_that_cannot_be_closed_leaves_both_files_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        add(
            &hold(root).unwrap(),
            entry("t1", "tutor", Some("rust")),
            None,
        )
        .unwrap();
        let sessions_before = std::fs::read_to_string(path(root)).unwrap();
        block(root, "runs.json");
        let mut dean = entry("t1", "dean", None);
        dean.started += chrono::Duration::hours(1);
        let error = add(&hold(root).unwrap(), dean, None).unwrap_err();
        assert!(!format!("{error:#}").contains("could not put"), "{error:#}");
        assert_eq!(
            std::fs::read_to_string(path(root)).unwrap(),
            sessions_before
        );
        assert_eq!(read(root).unwrap()[0].role, "tutor");
    }

    #[test]
    fn a_replacement_whose_registry_cannot_be_written_leaves_both_files_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        add(
            &hold(root).unwrap(),
            entry("t1", "tutor", Some("rust")),
            None,
        )
        .unwrap();
        let runs_before = std::fs::read_to_string(runs_path(root)).unwrap();
        let sessions_before = std::fs::read_to_string(path(root)).unwrap();
        block(root, "sessions.json");
        let mut dean = entry("t1", "dean", None);
        dean.started += chrono::Duration::hours(1);
        let error = add(&hold(root).unwrap(), dean, None).unwrap_err();
        assert!(!format!("{error:#}").contains("could not put"), "{error:#}");
        assert_eq!(
            std::fs::read_to_string(runs_path(root)).unwrap(),
            runs_before
        );
        assert_eq!(
            std::fs::read_to_string(path(root)).unwrap(),
            sessions_before
        );
        assert_eq!(read(root).unwrap()[0].role, "tutor");
    }

    fn runs_path(root: &Path) -> PathBuf {
        root.join(".opsimath").join("runs.json")
    }

    #[test]
    fn adds_at_the_same_time_all_land() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                scope.spawn(move || {
                    for n in 0..25 {
                        add(
                            &hold(root).unwrap(),
                            entry(&format!("t{thread}-{n}"), "builder", None),
                            None,
                        )
                        .unwrap();
                    }
                });
            }
        });
        assert_eq!(read(root).unwrap().len(), 200);
    }
}
