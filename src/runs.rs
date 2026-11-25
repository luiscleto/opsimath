//! `.opsimath/runs.json`: every session opsi registered, kept after it closes. A host gives
//! a closed session's id to a later one, so "a session" is one run: one id from its start
//! to its close. `sessions.json` holds the runs that may still be open.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Duration;
use serde::{Deserialize, Serialize};

use crate::channel::Struck;
use crate::clock::Time;
use crate::registry::{self, Entry};
use crate::session;
use crate::vault;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    #[serde(flatten)]
    pub entry: Entry,
    /// When opsi closed it or saw it gone, or at the latest when the host gave its id to a
    /// later run. None while it may be open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Time>,
    /// The earlier run this one takes over from, for a dean or a tutor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<Follows>,
}

/// A run named as every line names it: by its session id and its start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Follows {
    pub id: String,
    pub run: Time,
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

    /// The name another run keeps of this one.
    pub fn named(&self) -> Follows {
        Follows {
            id: self.entry.id.clone(),
            run: self.entry.started,
        }
    }
}

/// Records a new run as it was registered, and closes at its start every run of the same id
/// still open. Only the very same registration replaces a run. The caller holds the
/// `sessions` lock.
pub fn opened(root: &Path, entry: &Entry, follows: Option<Follows>) -> Result<()> {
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
        follows,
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
                follows: None,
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
                follows: None,
            });
        }
    }
    runs.sort_by_key(|run| run.entry.started);
    Ok(runs)
}

/// The run a new session takes over from. A dean follows the vault's latest dean run, and a
/// tutor the latest run that taught its lesson, so the learner, who sees one dean and one
/// lesson, is understood when they refer to what was said before. A struck run is passed
/// over. An examiner must judge without the lesson's conversation, and builders, scouts and
/// a tutor without a lesson have no conversation to continue, so they follow nothing.
/// `runs` are oldest first.
pub fn followed<'a>(
    runs: &'a [Run],
    strikes: &[Struck],
    role: &str,
    topic: Option<&str>,
    node: Option<&str>,
) -> Option<&'a Run> {
    let same_work = |entry: &Entry| match role {
        session::DEAN => entry.role == session::DEAN,
        session::TUTOR => {
            node.is_some()
                && entry.role == session::TUTOR
                && entry.topic.as_deref() == topic
                && entry.node.as_deref() == node
        }
        _ => false,
    };
    runs.iter().rfind(|run| {
        same_work(&run.entry) && !strikes.iter().any(|strike| strike.takes_run(&run.entry))
    })
}

/// The run that `follows` names, if opsi knows it.
pub fn named<'a>(runs: &'a [Run], follows: &Follows) -> Option<&'a Run> {
    runs.iter()
        .rfind(|run| run.entry.id == follows.id && run.entry.started == follows.run)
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
            instance: None,
            claimed: false,
        }
    }

    #[test]
    fn a_reused_id_starts_a_new_run_and_ends_the_last() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        opened(root, &entry("t1", at(0)), None).unwrap();
        opened(root, &entry("t2", at(1)), None).unwrap();
        opened(root, &entry("t1", at(10)), None).unwrap();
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
        opened(root, &again, None).unwrap();
        let runs = all(root).unwrap();
        assert_eq!(of(&runs, "t1", at(10)).unwrap().entry.role, "examiner");
        assert_eq!(within(&runs, "t1", at(0), at(30)).len(), 2);
        let older = runs
            .iter()
            .find(|run| run.entry.role == "tutor" && run.entry.started == at(10));
        assert!(!holds_time(&runs, older.unwrap()));
        assert!(latest(&runs, of(&runs, "t1", at(10)).unwrap()));
    }

    fn run(id: &str, role: &str, node: Option<&str>, started: Time) -> Run {
        let mut entry = entry(id, started);
        entry.role = role.to_string();
        entry.node = node.map(str::to_string);
        Run {
            entry,
            closed: None,
            follows: None,
        }
    }

    fn struck(run: &Run) -> Struck {
        Struck {
            session: run.entry.id.clone(),
            since: Some(run.entry.started),
            until: at(59),
            at: at(59),
        }
    }

    #[test]
    fn a_dean_follows_the_latest_dean_that_was_not_struck() {
        let runs = vec![
            run("t5", "dean", None, at(0)),
            run("t1", "tutor", Some("r1.1"), at(1)),
            run("t13", "dean", None, at(2)),
            run("t2", "examiner", None, at(3)),
        ];
        let dean = |strikes: &[Struck]| followed(&runs, strikes, "dean", None, None);
        assert_eq!(dean(&[]), Some(&runs[2]));
        assert_eq!(dean(&[struck(&runs[2])]), Some(&runs[0]));
        assert_eq!(dean(&[struck(&runs[2]), struck(&runs[0])]), None);
    }

    #[test]
    fn a_tutor_follows_only_the_tutor_of_its_lesson_and_the_others_nothing() {
        let runs = vec![
            run("t13", "tutor", Some("r1.1"), at(0)),
            run("t13", "tutor", Some("r1.2"), at(10)),
            run("t2", "examiner", Some("r1.1"), at(11)),
            run("t5", "dean", None, at(12)),
        ];
        let rust = Some("rust");
        assert_eq!(
            followed(&runs, &[], "tutor", rust, Some("r1.1")),
            Some(&runs[0])
        );
        assert_eq!(followed(&runs, &[], "tutor", rust, Some("r1.3")), None);
        assert_eq!(
            followed(&runs, &[], "tutor", Some("go"), Some("r1.1")),
            None
        );
        assert_eq!(followed(&runs, &[], "tutor", rust, None), None);
        for role in ["examiner", "builder", "scout"] {
            assert_eq!(followed(&runs, &[], role, rust, Some("r1.1")), None);
        }
        // Two runs of one id: the strike names the earlier by its start.
        assert_eq!(
            followed(&runs, &[struck(&runs[0])], "tutor", rust, Some("r1.1")),
            None
        );
        assert_eq!(
            followed(&runs, &[struck(&runs[0])], "tutor", rust, Some("r1.2")),
            Some(&runs[1])
        );
    }

    #[test]
    fn a_run_keeps_what_it_follows_and_old_files_without_it_still_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".opsimath")).unwrap();
        std::fs::write(
            path(root),
            r#"[{"id": "t5", "host": "fake", "name": "opsi-dean", "role": "dean",
                "started": "2026-11-14T19:00:00Z", "closed": "2026-11-14T19:05:00Z"}]"#,
        )
        .unwrap();
        let old = kept(root).unwrap();
        assert_eq!(old[0].follows, None);

        let mut dean = entry("t13", at(10));
        dean.role = "dean".to_string();
        opened(root, &dean, Some(old[0].named())).unwrap();
        let runs = kept(root).unwrap();
        assert_eq!(runs[0].follows, None);
        let follows = runs[1].follows.as_ref().unwrap();
        assert_eq!(named(&runs, follows), Some(&runs[0]));
        let text = std::fs::read_to_string(path(root)).unwrap();
        assert_eq!(text.matches("\"follows\"").count(), 1, "{text}");
        assert!(
            text.contains(
                "\"follows\": {\n      \"id\": \"t5\",\n      \"run\": \"2026-11-14T19:00:00Z\"\n    }"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_registered_session_from_before_the_file_is_a_known_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", at(0)), None).unwrap();
        std::fs::remove_file(path(root)).unwrap();
        assert_eq!(all(root).unwrap().len(), 1);
        let _lock = vault::lock(root, "sessions").unwrap();
        gone(root, &[entry("t1", at(0))], at(30)).unwrap();
        assert_eq!(kept(root).unwrap()[0].closed, Some(at(30)));
    }
}
