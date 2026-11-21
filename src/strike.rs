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

/// A time as the dean gives it to `--since`: RFC 3339, or `YYYY-MM-DD HH:MM` in the offset
/// of `now`.
pub fn parse_time(text: &str, now: Time) -> Result<Time> {
    if let Ok(time) = chrono::DateTime::parse_from_rfc3339(text) {
        return Ok(time);
    }
    let local = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M")
        .with_context(|| format!("--since {text:?} is not a time such as 2026-11-14T19:00:00Z"))?;
    local
        .and_local_timezone(*now.offset())
        .single()
        .with_context(|| format!("--since {text:?} is not a time"))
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

/// The run of the session `session` to strike. With `since`, the run that began then, or
/// the session's records from then up to its next run that opsi knows. Without, its one
/// run, when opsi knows when it began and it has no other; otherwise this refuses and lists
/// what the session recorded and when, so the dean can name the start.
pub fn resolve(
    topics: &[Topic],
    runs: &[Run],
    session: &str,
    since: Option<Time>,
) -> Result<Target> {
    let known: Vec<&Run> = runs.iter().filter(|run| run.entry.id == session).collect();
    if let Some(since) = since {
        if let Some(run) = known.iter().find(|run| run.entry.started == since) {
            return Ok(Target::of_run(runs, run));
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
            target.describe(run.entry.started),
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
/// which gets back the text it replaced. A misconception line opsi has no record of stays,
/// and those the run could have written are named for the dean to read. Returns what was
/// done, a line each. The caller holds the `notes` lock.
pub fn take_back(
    vault: &Vault,
    topics: &[Topic],
    target: &Target,
    at: Time,
) -> Result<Vec<String>> {
    let written = note::written(&vault.root)?;
    let mine: Vec<&Written> = written
        .iter()
        .filter(|entry| entry.session == target.session && target.covers(entry.ts, at))
        .collect();
    let mut said = Vec::new();
    for topic in topics {
        let here: Vec<&Written> = mine
            .iter()
            .copied()
            .filter(|entry| entry.topic == topic.name)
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
        take_back_misconceptions(topic, &written, &here, &records, &mut said)?;
        move_session_notes(vault, topic, &here, &mut said)?;
        put_back_resume(topic, &written, &here, &records, &mut said)?;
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
        let which = match unknown.len() {
            1 => "this line",
            _ => "these lines",
        };
        let mut text = format!(
            "opsi has no record of who wrote {which} of {}/misconceptions.md, so it stays; \
             read it:",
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

fn move_session_notes(
    vault: &Vault,
    topic: &Topic,
    here: &[&Written],
    said: &mut Vec<String>,
) -> Result<()> {
    let to = vault
        .root
        .join(".opsimath")
        .join("struck")
        .join(&topic.name);
    let mut moved = 0;
    for entry in here {
        let Some(name) = entry.file.strip_prefix(note::SESSIONS) else {
            continue;
        };
        let from = topic.dir.join("sessions").join(name);
        if !from.exists() {
            continue;
        }
        std::fs::create_dir_all(&to).with_context(|| format!("creating {}", to.display()))?;
        std::fs::rename(&from, to.join(name))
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

fn put_back_resume(
    topic: &Topic,
    written: &[Written],
    here: &[&Written],
    records: &[&Record],
    said: &mut Vec<String>,
) -> Result<()> {
    let is_resume = |entry: &&Written| entry.topic == topic.name && entry.file == "resume.md";
    let Some(current) = written.iter().rfind(is_resume) else {
        let text = std::fs::read_to_string(topic.dir.join("resume.md")).unwrap_or_default();
        if !records.is_empty() && !text.is_empty() && text != vault::RESUME_TEMPLATE {
            said.push(format!(
                "opsi does not know who wrote the resume note of {0}: read it, and rewrite it \
                 with `opsi note resume {0}` if this session did",
                topic.name
            ));
        }
        return Ok(());
    };
    if !here.iter().any(|mine| std::ptr::eq(*mine, current)) {
        return Ok(());
    }
    let first = here.iter().find(|entry| entry.file == "resume.md");
    match first.and_then(|entry| entry.replaced.as_deref()) {
        Some(text) => {
            vault::write_atomic(&topic.dir.join("resume.md"), text)?;
            said.push(format!(
                "put back the resume note of {} it replaced",
                topic.name
            ));
        }
        None => said.push(format!(
            "it wrote the current resume note of {0}, and opsi does not know what it \
             replaced: rewrite it with `opsi note resume {0}`",
            topic.name
        )),
    }
    Ok(())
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
            at("2026-11-14T19:00:00+01:00")
        );
    }
}
