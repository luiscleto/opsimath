//! Striking a run of a session: the dean's line in a topic's log that makes everything the
//! run recorded there count for nothing, and the clean-up of what it wrote elsewhere. The
//! log is never rewritten; the notes are, by opsi, and only where opsi recorded that the
//! run wrote them.

use anyhow::{Context, Result, bail};
use chrono::{Duration, SecondsFormat};

use crate::channel::Struck;
use crate::clock::Time;
use crate::evidence::{self, Grader, Kind, Record};
use crate::note::{self, Written};
use crate::record;
use crate::render;
use crate::runs::{self, Run};
use crate::vault::{self, Topic, Vault};

/// The run a strike takes: the session's records from `since` to `until`, or to the strike.
#[derive(Debug, Clone)]
pub struct Target {
    pub session: String,
    pub since: Time,
    pub until: Option<Time>,
    /// The run as opsi registered it, when it knows it.
    pub run: Option<Run>,
}

impl Target {
    pub fn of_run(runs: &[Run], run: &Run) -> Target {
        Target {
            session: run.entry.id.clone(),
            since: run.entry.started,
            until: runs::end(runs, run),
            run: Some(run.clone()),
        }
    }

    /// Whether `ts`, a time of the session's, falls in the run, struck at `at`.
    pub fn covers(&self, ts: Time, at: Time) -> bool {
        self.since <= ts && ts <= self.until.map_or(at, |until| until.min(at))
    }

    /// The run as the dean reads it: "the tutor of rust/r1.1 that began Sat 2026-11-14 19:00".
    pub fn describe(&self, now: Time) -> String {
        let began = record::when(self.since, now);
        let Some(run) = &self.run else {
            return format!("session {} from {began}", self.session);
        };
        let entry = &run.entry;
        let place = match (&entry.topic, &entry.node) {
            (Some(topic), Some(node)) => format!(" of {topic}/{node}"),
            (Some(topic), None) => format!(" of {topic}"),
            _ => String::new(),
        };
        format!("the {}{place} that began {began}", entry.role)
    }
}

/// A time as the dean gives it to `--since`, as the span it names: RFC 3339 names one
/// second, and `YYYY-MM-DD HH:MM`, in the offset of `now`, as `opsi sessions --past`
/// prints it, names a minute.
pub fn parse_time(text: &str, now: Time) -> Result<(Time, Time)> {
    if let Ok(time) = chrono::DateTime::parse_from_rfc3339(text) {
        return Ok((time, time));
    }
    let local = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M")
        .with_context(|| format!("--since {text:?} is not a time such as 2026-11-14T19:00:00Z"))?;
    let from = local
        .and_local_timezone(*now.offset())
        .single()
        .with_context(|| format!("--since {text:?} is not a time"))?;
    Ok((from, from + Duration::seconds(59)))
}

/// Every record of `session` in the vault, with its topic, oldest first.
fn recorded<'a>(topics: &'a [Topic], session: &str) -> Vec<(&'a str, &'a Record)> {
    let mut found: Vec<(&str, &Record)> = topics
        .iter()
        .flat_map(|topic| topic.log.iter().map(|record| (topic.name.as_str(), record)))
        .filter(|(_, record)| record.kind != Kind::Strike && record.session == session)
        .collect();
    found.sort_by_key(|(_, record)| record.ts);
    found
}

fn stamp(ts: Time) -> String {
    ts.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// The run of the session `session` to strike. With `since`, a second or a minute, the
/// known run that time falls in, or else the session's records from then up to its next
/// run that opsi knows. Without, its one run, when opsi knows when it began and it has no
/// other; otherwise this refuses and lists what the session recorded and when, so the dean
/// can name the run.
pub fn resolve(
    topics: &[Topic],
    runs: &[Run],
    session: &str,
    since: Option<(Time, Time)>,
    now: Time,
) -> Result<Target> {
    let known: Vec<&Run> = runs.iter().filter(|run| run.entry.id == session).collect();
    if let Some((since, to)) = since {
        match runs::within(runs, session, since, to).as_slice() {
            [] => {}
            [run] => return Ok(Target::of_run(runs, run)),
            several => {
                let starts: Vec<String> =
                    several.iter().map(|run| stamp(run.entry.started)).collect();
                bail!(
                    "{} runs of session {session} fall in that minute, begun at {}; give the \
                     one to strike to the second with --since",
                    several.len(),
                    starts.join(" and ")
                );
            }
        }
        let until = known
            .iter()
            .filter(|run| run.entry.started > since)
            .map(|run| run.entry.started - Duration::seconds(1))
            .min();
        return Ok(Target {
            session: session.to_string(),
            since,
            until,
            run: None,
        });
    }
    let records = recorded(topics, session);
    let unknown: Vec<&(&str, &Record)> = records
        .iter()
        .filter(|(_, record)| runs::of(runs, session, record.ts).is_none())
        .collect();
    match (known.as_slice(), unknown.is_empty()) {
        ([run], true) => return Ok(Target::of_run(runs, run)),
        ([], true) => bail!(
            "session {session} recorded nothing in this vault, so there is nothing to strike; \
             its messages and notes stand"
        ),
        _ => {}
    }
    let mut text = if known.len() > 1 {
        format!("session {session} ran more than once")
    } else {
        format!("opsi does not know when every run of session {session} began")
    };
    text.push_str(", so name the run to strike by its start, with --since:");
    for run in &known {
        let count = records
            .iter()
            .filter(|(_, record)| runs::of(runs, session, record.ts) == Some(*run))
            .count();
        let state = match run.closed {
            Some(_) => "closed",
            None => "open",
        };
        let target = Target::of_run(runs, run);
        text.push_str(&format!(
            "\n  --since {}  {}, {state}: {}",
            stamp(run.entry.started),
            target.describe(now),
            render::count(count, "record")
        ));
    }
    if !unknown.is_empty() {
        text.push_str(
            "\n  records from runs opsi has no start for; give the time of a run's first record:",
        );
        for (topic, record) in unknown {
            text.push_str(&format!(
                "\n    {}  {topic}/{} {}",
                stamp(record.ts),
                record.node,
                record.kind.name()
            ));
        }
    }
    bail!("{text}");
}

/// What the run left in one topic's log.
pub struct Found {
    pub topic: String,
    /// Records of the run that still count.
    pub counted: usize,
    /// Records of the run that a strike already took out.
    pub struck: usize,
}

/// The run's records in each topic where it left any, as of a strike at `at`.
pub fn find(topics: &[Topic], target: &Target, at: Time) -> Vec<Found> {
    let mut found = Vec::new();
    for topic in topics {
        let mine: Vec<&Record> = topic
            .log
            .iter()
            .filter(|record| {
                record.kind != Kind::Strike
                    && record.session == target.session
                    && target.covers(record.ts, at)
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        let struck = mine
            .iter()
            .filter(|record| evidence::is_struck(&topic.log, record))
            .count();
        found.push(Found {
            topic: topic.name.clone(),
            counted: mine.len() - struck,
            struck,
        });
    }
    found
}

/// Every struck run in the vault, as the message log needs it.
pub fn struck_runs(topics: &[Topic]) -> Vec<Struck> {
    let mut found = Vec::new();
    for topic in topics {
        for line in topic.log.iter().filter(|line| line.kind == Kind::Strike) {
            if let Some(session) = &line.struck {
                found.push(Struck {
                    session: session.clone(),
                    since: line.since,
                    until: line.until.map_or(line.ts, |until| until.min(line.ts)),
                    at: line.ts,
                });
            }
        }
    }
    found
}

/// The line that strikes the run from one topic's log.
pub fn line(target: &Target, reason: &str, by: &str, now: Time) -> Record {
    Record {
        ts: now,
        node: String::new(),
        kind: Kind::Strike,
        grade: None,
        level: None,
        assisted: false,
        grader: Grader::Dean,
        session: by.to_string(),
        role: Some("dean".to_string()),
        question: None,
        note: Some(reason.to_string()),
        of: None,
        ruling: None,
        struck: Some(target.session.clone()),
        message: None,
        since: Some(target.since),
        until: target.until,
    }
}

/// Takes back, in every topic, what opsi recorded that the run wrote: its misconception
/// lines, its session notes, which move to `.opsimath/struck/<topic>/`, and the resume note,
/// which gets back what stood before the run's last writes to it. A note that changed since
/// the run wrote it, by hand or by a later session, stays, and a line says so. A
/// misconception line opsi has no record of stays too, and those the run could have written
/// are named for the dean to read. `by` is the dean's session, which a put-back is written
/// as. Returns what was done, a line each. The caller holds the `notes` lock, and `topics`
/// hold the strikes before this one.
pub fn take_back(
    vault: &Vault,
    topics: &[Topic],
    target: &Target,
    at: Time,
    by: &str,
) -> Result<Vec<String>> {
    let written = note::written(&vault.root)?;
    let earlier = struck_runs(topics);
    let struck_before = |entry: &Written| {
        earlier
            .iter()
            .any(|run| run.takes(&entry.session, entry.ts))
    };
    // What earlier strikes took back no longer stands, and a put-back only restores it.
    let standing: Vec<&Written> = written
        .iter()
        .filter(|entry| !entry.put_back && !struck_before(entry))
        .collect();
    let mine = |entry: &&Written| entry.session == target.session && target.covers(entry.ts, at);
    let mut said = Vec::new();
    for topic in topics {
        let here: Vec<&Written> = written
            .iter()
            .filter(|entry| entry.topic == topic.name && mine(entry))
            .collect();
        let records: Vec<&Record> = topic
            .log
            .iter()
            .filter(|record| {
                record.kind != Kind::Strike
                    && record.session == target.session
                    && target.covers(record.ts, at)
            })
            .collect();
        if here.is_empty() && records.is_empty() {
            continue;
        }
        let standing: Vec<&Written> = standing
            .iter()
            .copied()
            .filter(|entry| entry.topic == topic.name)
            .collect();
        take_back_misconceptions(topic, &written, &here, &records, &mut said)?;
        move_session_notes(vault, topic, &standing, &mine, &mut said)?;
        let resume = Resume {
            written: written
                .iter()
                .filter(|entry| {
                    entry.topic == topic.name && entry.file == "resume.md" && !entry.put_back
                })
                .collect(),
            standing: standing
                .iter()
                .copied()
                .filter(|entry| entry.file == "resume.md")
                .collect(),
        };
        let put_back = put_back_resume(topic, &resume, &mine, &struck_before, &records, &mut said)?;
        if let Some((text, replaced)) = put_back {
            let mut entry = Written::new(at, by, &topic.name, "resume.md");
            entry.hash = Some(note::hash(&text));
            entry.replaced = Some(replaced);
            entry.put_back = true;
            note::track(&vault.root, &entry)?;
        }
    }
    Ok(said)
}

fn take_back_misconceptions(
    topic: &Topic,
    written: &[Written],
    here: &[&Written],
    records: &[&Record],
    said: &mut Vec<String>,
) -> Result<()> {
    let path = topic.dir.join("misconceptions.md");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let tracked: Vec<&Written> = written
        .iter()
        .filter(|entry| entry.topic == topic.name && entry.file == "misconceptions.md")
        .collect();
    let mut claimed = vec![false; tracked.len()];
    let mut kept = String::new();
    let mut removed = 0;
    let mut unknown = Vec::new();
    for line in text.lines() {
        let entry = tracked
            .iter()
            .enumerate()
            .find(|(index, entry)| !claimed[*index] && entry.line.as_deref() == Some(line));
        let theirs = match entry {
            Some((index, entry)) => {
                claimed[index] = true;
                here.iter().any(|mine| std::ptr::eq(*mine, *entry))
            }
            None => {
                if could_be_theirs(line, records) {
                    unknown.push(line.to_string());
                }
                false
            }
        };
        if theirs {
            removed += 1;
        } else {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    if removed > 0 {
        vault::write_atomic(&path, &kept)?;
        said.push(format!(
            "removed {} it wrote from {}/misconceptions.md",
            render::count(removed, "misconception"),
            topic.name
        ));
    }
    if !unknown.is_empty() {
        let (which, stays, them) = match unknown.len() {
            1 => ("this line", "it stays", "it"),
            _ => ("these lines", "they stay", "them"),
        };
        let mut text = format!(
            "opsi has no record of who wrote {which} of {}/misconceptions.md, so {stays}; \
             read {them}:",
            topic.name
        );
        for line in unknown {
            text.push_str(&format!("\n  {line}"));
        }
        said.push(text);
    }
    Ok(())
}

/// Whether a misconception line `- YYYY-MM-DD <node>: "..."` falls on a day and lesson
/// of one of `records`.
fn could_be_theirs(line: &str, records: &[&Record]) -> bool {
    let Some(rest) = line.strip_prefix("- ") else {
        return false;
    };
    let Some((date, rest)) = rest.split_once(' ') else {
        return false;
    };
    let Some((node, _)) = rest.split_once(':') else {
        return false;
    };
    records
        .iter()
        .any(|record| record.node == node && record.ts.format("%Y-%m-%d").to_string() == date)
}

/// Whether a file still holds what an entry says was written, when the entry says.
fn still_holds(path: &std::path::Path, entry: &Written) -> Option<bool> {
    let hash = entry.hash.as_deref()?;
    let text = std::fs::read_to_string(path).unwrap_or_default();
    Some(note::hash(&text) == hash)
}

/// A path in `dir` for `name` that holds nothing yet: `name`, else `name` with `-2`, `-3`
/// before its extension.
fn free_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut path = dir.join(name);
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.{extension}"));
        n += 1;
    }
    path
}

/// Moves each session note the run was the last to write, while it still holds what the run
/// wrote, and never over a note struck before.
fn move_session_notes(
    vault: &Vault,
    topic: &Topic,
    standing: &[&Written],
    mine: &dyn Fn(&&Written) -> bool,
    said: &mut Vec<String>,
) -> Result<()> {
    let to = vault
        .root
        .join(".opsimath")
        .join("struck")
        .join(&topic.name);
    let mut files: Vec<&str> = Vec::new();
    for entry in standing.iter().filter(|entry| mine(entry)) {
        if entry.file.starts_with(note::SESSIONS) && !files.contains(&entry.file.as_str()) {
            files.push(&entry.file);
        }
    }
    let mut moved = 0;
    for file in files {
        let Some(name) = file.strip_prefix(note::SESSIONS) else {
            continue;
        };
        let from = topic.dir.join("sessions").join(name);
        if !from.exists() {
            continue;
        }
        let Some(last) = standing.iter().rfind(|entry| entry.file == file) else {
            continue;
        };
        let holds = still_holds(&from, last);
        if !mine(last) || holds == Some(false) {
            said.push(format!(
                "the session note {}/sessions/{name} changed after this session wrote it, so \
                 it stays; read it",
                topic.name
            ));
            continue;
        }
        if holds.is_none() {
            said.push(format!(
                "opsi cannot tell whether the session note {}/sessions/{name} still holds what \
                 this session wrote, so it stays; read it",
                topic.name
            ));
            continue;
        }
        std::fs::create_dir_all(&to).with_context(|| format!("creating {}", to.display()))?;
        std::fs::rename(&from, free_path(&to, name))
            .with_context(|| format!("moving {}", from.display()))?;
        moved += 1;
    }
    if moved > 0 {
        said.push(format!(
            "moved {} it wrote to .opsimath/struck/{}/",
            render::count(moved, "session note"),
            topic.name
        ));
    }
    Ok(())
}

/// One topic's resume note writes, oldest first, put-backs left out: all of them, and those
/// that still stand, without the writes of runs struck before.
struct Resume<'a> {
    written: Vec<&'a Written>,
    standing: Vec<&'a Written>,
}

/// Puts back the resume note when the run wrote the one that stands and the file still holds
/// it. It goes back past every struck writer in an unbroken chain, this run's writes and
/// those of runs struck before, each write's `replaced` being the text the write before it
/// wrote. It stops at the text of a session that is not struck, or at a text nobody recorded
/// writing, such as a hand edit, and puts that back. Returns the text put back and the text
/// it replaced.
fn put_back_resume(
    topic: &Topic,
    resume: &Resume,
    mine: &dyn Fn(&&Written) -> bool,
    struck_before: &dyn Fn(&Written) -> bool,
    records: &[&Record],
    said: &mut Vec<String>,
) -> Result<Option<(String, String)>> {
    let path = topic.dir.join("resume.md");
    let Some(last) = resume.standing.last() else {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if !records.is_empty() && !text.is_empty() && text != vault::RESUME_TEMPLATE {
            said.push(format!(
                "opsi does not know who wrote the resume note of {0}: read it, and rewrite it \
                 with `opsi note resume {0}` if this session did",
                topic.name
            ));
        }
        return Ok(None);
    };
    if !resume.standing.iter().any(mine) {
        return Ok(None);
    }
    let changed = format!(
        "the resume note of {} changed after this session wrote it, so it stays; read it",
        topic.name
    );
    if !mine(last) {
        said.push(changed);
        return Ok(None);
    }
    match still_holds(&path, last) {
        Some(true) => {}
        Some(false) => {
            said.push(changed);
            return Ok(None);
        }
        None => {
            said.push(format!(
                "opsi cannot tell whether the resume note of {} still holds what this session \
                 wrote, so it stays; read it",
                topic.name
            ));
            return Ok(None);
        }
    }
    let Some(mut at) = resume
        .written
        .iter()
        .position(|entry| std::ptr::eq(*entry, *last))
    else {
        return Ok(None);
    };
    while at > 0 {
        let before = resume.written[at - 1];
        let struck = mine(&before) || struck_before(before);
        // A write older than fingerprints is taken to follow on.
        let follows = match (&resume.written[at].replaced, &before.hash) {
            (Some(replaced), Some(hash)) => note::hash(replaced) == *hash,
            _ => true,
        };
        if !struck || !follows {
            break;
        }
        at -= 1;
    }
    let Some(text) = resume.written[at].replaced.clone() else {
        said.push(format!(
            "it wrote the current resume note of {0}, and opsi does not know what it \
             replaced: rewrite it with `opsi note resume {0}`",
            topic.name
        ));
        return Ok(None);
    };
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    vault::write_atomic(&path, &text)?;
    said.push(format!(
        "put back the resume note of {} it replaced",
        topic.name
    ));
    Ok(Some((text, current)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn at(text: &str) -> Time {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn target(until: Option<Time>) -> Target {
        Target {
            session: "t1".to_string(),
            since: at("2026-11-14T19:00:00Z"),
            until,
            run: None,
        }
    }

    #[test]
    fn an_untracked_misconception_could_be_the_runs_by_its_day_and_lesson() {
        let mut record = line(&target(None), "x", "d", at("2026-11-14T19:02:11Z"));
        record.kind = Kind::Practice;
        record.node = "r1.1".to_string();
        let records = [&record];
        assert!(could_be_theirs(
            "- 2026-11-14 r1.1: \"a move copies\"",
            &records
        ));
        assert!(!could_be_theirs(
            "- 2026-11-13 r1.1: \"a move copies\"",
            &records
        ));
        assert!(!could_be_theirs(
            "- 2026-11-14 r1.2: \"a move copies\"",
            &records
        ));
        assert!(!could_be_theirs("# Misconceptions", &records));
    }

    #[test]
    fn a_strike_covers_its_run_and_no_other() {
        let strike = at("2026-11-15T09:00:00Z");
        let ended = target(Some(at("2026-11-14T19:09:59Z")));
        assert!(ended.covers(at("2026-11-14T19:00:00Z"), strike));
        assert!(!ended.covers(at("2026-11-14T18:59:59Z"), strike));
        assert!(!ended.covers(at("2026-11-14T19:10:00Z"), strike));
        let open = target(None);
        assert!(open.covers(strike, strike));
        assert!(!open.covers(strike + Duration::seconds(1), strike));
        assert_eq!(
            parse_time("2026-11-14 19:00", at("2026-11-15T09:00:00+01:00")).unwrap(),
            (
                at("2026-11-14T19:00:00+01:00"),
                at("2026-11-14T19:00:59+01:00")
            )
        );
        let second = at("2026-11-14T19:00:11Z");
        assert_eq!(
            parse_time("2026-11-14T19:00:11Z", second).unwrap(),
            (second, second)
        );
    }
}
