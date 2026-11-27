//! Striking a run of a session: the dean's line in a topic's log that makes everything the
//! run recorded there count for nothing, and the clean-up of what it wrote elsewhere. The
//! log is never rewritten; the notes are, by opsi, and only where opsi recorded that the
//! run wrote them.

use anyhow::{Context, Result, bail};
use chrono::{Duration, SecondsFormat};

use crate::channel::Struck;
use crate::clock::Time;
use crate::evidence::{self, Grader, Kind, Record};
use crate::note::{self, Restores, Written};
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

    /// Whether a line of the session, struck at `at`, is the run's: by the run it records,
    /// as replay matches it to the strike's `since`, else by its time.
    pub fn takes(&self, run: Option<Time>, ts: Time, at: Time) -> bool {
        match run {
            Some(run) => run == self.since,
            None => self.covers(ts, at),
        }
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
/// known run that time falls in, the one run whose lines fall in it, or else the session's
/// records from then up to its next run that opsi knows. Without, its one run, when opsi knows when it began and it has no
/// other; otherwise this refuses and lists what the session recorded and when, so the dean
/// can name the run.
pub fn resolve(
    topics: &[Topic],
    runs: &[Run],
    session: &str,
    since: Option<(Time, Time)>,
    now: Time,
) -> Result<Target> {
    let known: Vec<&Run> = runs
        .iter()
        .filter(|run| run.entry.id == session && runs::holds_time(runs, run))
        .collect();
    let records = recorded(topics, session);
    if let Some((since, to)) = since {
        let in_span = |start: &Time| since <= *start && *start <= to;
        // A run's recorded start names it first, whatever its close.
        let begun: Vec<&Run> = known
            .iter()
            .copied()
            .filter(|run| in_span(&run.entry.started))
            .collect();
        // Then a run opsi has no entry for, by the start its records name.
        let mut named: Vec<Time> = Vec::new();
        for (_, record) in &records {
            if let Some(start) = record.run
                && in_span(&start)
                && !runs
                    .iter()
                    .any(|run| run.entry.id == session && run.entry.started == start)
                && !named.contains(&start)
            {
                named.push(start);
            }
        }
        let matched: Vec<&Run> = match (begun.as_slice(), named.as_slice()) {
            ([], []) => runs::within(runs, session, since, to),
            _ => begun.clone(),
        };
        let mut starts: Vec<Time> = matched.iter().map(|run| run.entry.started).collect();
        starts.extend(&named);
        // A minute can also hold lines of a run that began before it; a second given to
        // the second names its run by its start alone.
        if since != to {
            for (_, record) in &records {
                let start = runs::of_line(runs, session, record.run, record.ts)
                    .map(|run| run.entry.started)
                    .or(record.run);
                if let Some(start) = start
                    && in_span(&record.ts)
                    && !starts.contains(&start)
                {
                    starts.push(start);
                }
            }
        }
        if starts.len() > 1 {
            starts.sort();
            let starts: Vec<String> = starts.into_iter().map(stamp).collect();
            bail!(
                "{} runs of session {session} fall in that minute, begun at {}; give the \
                 one to strike to the second with --since",
                starts.len(),
                starts.join(" and ")
            );
        }
        if let [run] = matched.as_slice() {
            return Ok(Target::of_run(runs, run));
        }
        // The one run whose lines fall in the minute began before it.
        if matched.is_empty()
            && named.is_empty()
            && let [start] = starts.as_slice()
        {
            if let Some(run) = known.iter().find(|run| run.entry.started == *start) {
                return Ok(Target::of_run(runs, run));
            }
            named.push(*start);
        }
        if let [start] = named.as_slice() {
            // Known only by the start its lines name, it ends before it begins, so the
            // strike takes no line by its time.
            return Ok(Target {
                session: session.to_string(),
                since: *start,
                until: Some(*start - Duration::seconds(1)),
                run: None,
            });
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
    let unknown: Vec<&(&str, &Record)> = records
        .iter()
        .filter(|(_, record)| runs::of_line(runs, session, record.run, record.ts).is_none())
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
            .filter(|(_, record)| runs::of_line(runs, session, record.run, record.ts) == Some(*run))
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
    // Records that name a run opsi has no entry for, by that run's start.
    let mut named: Vec<Time> = Vec::new();
    for (_, record) in &unknown {
        if let Some(start) = record.run
            && !named.contains(&start)
        {
            named.push(start);
        }
    }
    for start in &named {
        let count = unknown
            .iter()
            .filter(|(_, record)| record.run == Some(*start))
            .count();
        text.push_str(&format!(
            "\n  --since {}  a run opsi has no entry for, that began {}: {}",
            stamp(*start),
            record::when(*start, now),
            render::count(count, "record")
        ));
    }
    let timed: Vec<&&(&str, &Record)> = unknown
        .iter()
        .filter(|(_, record)| record.run.is_none())
        .collect();
    if !timed.is_empty() {
        text.push_str(
            "\n  records from runs opsi has no start for; give the time of a run's first record:",
        );
        for (topic, record) in timed {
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
    /// Appeals the run filed that the dean ruled on, which stand whatever strikes the run.
    pub stand: usize,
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
                    && target.takes(record.run, record.ts, at)
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        let struck = mine
            .iter()
            .filter(|record| evidence::is_struck(&topic.log, record))
            .count();
        let stand = mine
            .iter()
            .filter(|record| {
                !evidence::is_struck(&topic.log, record) && evidence::ruled_on(&topic.log, record)
            })
            .count();
        found.push(Found {
            topic: topic.name.clone(),
            counted: mine.len() - struck - stand,
            struck,
            stand,
        });
    }
    found
}

/// Every struck run in the vault, as the message log needs it.
pub fn struck_runs(topics: &[Topic]) -> Vec<Struck> {
    let mut found = Vec::new();
    for topic in topics {
        found.extend(struck_in(&topic.log));
    }
    found
}

/// The struck runs, read from each topic's log alone, so a graph that does not load hides
/// none of them.
pub fn struck_in_logs(vault: &Vault) -> Result<Vec<Struck>> {
    let mut found = Vec::new();
    for name in vault.topic_names()? {
        let log = evidence::read_log(&vault.root.join(&name).join("log.jsonl"))?;
        found.extend(struck_in(&log));
    }
    Ok(found)
}

fn struck_in(log: &[Record]) -> Vec<Struck> {
    let mut found = Vec::new();
    for line in log.iter().filter(|line| line.kind == Kind::Strike) {
        if let Some(session) = &line.struck {
            found.push(Struck {
                session: session.clone(),
                since: line.since,
                until: line.until.map_or(line.ts, |until| until.min(line.ts)),
                at: line.ts,
            });
        }
    }
    found
}

/// The line that strikes the run from one topic's log, recorded by the dean `by`.
pub fn line(target: &Target, reason: &str, by: &record::Source, now: Time) -> Record {
    Record {
        ts: now,
        node: String::new(),
        kind: Kind::Strike,
        grade: None,
        level: None,
        assisted: false,
        grader: Grader::Dean,
        session: by.session.clone(),
        role: Some("dean".to_string()),
        question: None,
        note: Some(reason.to_string()),
        of: None,
        ruling: None,
        struck: Some(target.session.clone()),
        message: None,
        since: Some(target.since),
        until: target.until,
        run: by.run.as_ref().map(|run| run.started),
    }
}

/// Takes back, in every topic, what opsi recorded that the run wrote: its misconception
/// lines, its session notes, which move to `.opsimath/struck/<topic>/`, and the resume note,
/// which goes back by `undo`. A note whose state is not a struck session's stays, and a line
/// says so. A misconception line opsi has no record of stays too, and those the run could
/// have written are named for the dean to read. `by` is the dean, whose session and run a
/// put-back is written as. Returns what was done, a line each. The caller holds the `notes`
/// lock, and `topics` hold the strikes before this one.
pub fn take_back(
    vault: &Vault,
    topics: &[Topic],
    target: &Target,
    at: Time,
    by: &record::Source,
) -> Result<Vec<String>> {
    let written = note::written(&vault.root)?;
    // The strikes before this one. A strike of this same run that stopped before taking
    // its notes back is this one, run again.
    let earlier: Vec<Struck> = struck_runs(topics)
        .into_iter()
        .filter(|run| !(run.session == target.session && run.since == Some(target.since)))
        .collect();
    // A write is the struck run's by the run it records; one from before writes recorded
    // their run, or from a session opsi did not start, goes by its time.
    let mine =
        |entry: &&Written| entry.session == target.session && target.takes(entry.run, entry.ts, at);
    let struck_before = |entry: &Written| {
        earlier
            .iter()
            .any(|run| run.takes_write(&entry.session, entry.run, entry.ts))
    };
    // A write no longer counts once its run is struck: this one, or one struck before. As
    // of a time, by the strikes made by then.
    let struck = |entry: &Written, as_of: Option<Time>| {
        let by_then = |when: Time| as_of.is_none_or(|as_of| when <= as_of);
        (mine(&entry) && by_then(at))
            || earlier
                .iter()
                .any(|run| by_then(run.at) && run.takes_write(&entry.session, entry.run, entry.ts))
    };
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
                    && target.takes(record.run, record.ts, at)
            })
            .collect();
        if here.is_empty() && records.is_empty() {
            continue;
        }
        let in_topic: Vec<&Written> = written
            .iter()
            .filter(|entry| entry.topic == topic.name)
            .collect();
        // Notes from before opsi recorded who wrote them: this run wrote some if it recorded
        // anything by then, and a struck session could have written them if any did.
        let predates = records
            .iter()
            .any(|record| before_tracking(&written, record));
        let before = Before {
            template: Some(vault::RESUME_TEMPLATE),
            struck_could: predates || struck_before_tracking(topic, &written),
        };
        take_back_misconceptions(topic, &written, &mine, &struck_before, &records, &mut said)?;
        move_session_notes(vault, topic, &in_topic, &here, &struck, &mut said)?;
        if predates {
            name_untracked_session_notes(topic, &written, &target.session, &mut said);
        }
        let resume = Resume {
            in_topic: &in_topic,
            here: &here,
            records: &records,
            predates,
            before,
        };
        let put_back = put_back_resume(topic, &resume, &struck, &mut said)?;
        if let Some((text, replaced, restores)) = put_back {
            let mut entry = Written::new(at, &by.session, &topic.name, "resume.md");
            entry.run = by.run.as_ref().map(|run| run.started);
            entry.hash = Some(note::hash(&text));
            entry.replaced = Some(replaced);
            entry.put_back = true;
            entry.restores = Some(restores);
            // Recorded before the file changes, as every note write is.
            if let Some(warning) = note::track(&vault.root, &entry)? {
                eprintln!("warning: {warning}");
            }
            vault::write_atomic(&topic.dir.join("resume.md"), &text)?;
        }
    }
    Ok(said)
}

/// Whether `record` is from before opsi recorded who wrote notes.
fn before_tracking(written: &[Written], record: &Record) -> bool {
    written.first().is_none_or(|first| record.ts < first.ts)
}

/// Whether a session struck so far recorded something in `topic` before opsi recorded who
/// wrote notes, and so could have written a text opsi has no record of.
fn struck_before_tracking(topic: &Topic, written: &[Written]) -> bool {
    topic.log.iter().any(|record| {
        record.kind != Kind::Strike
            && before_tracking(written, record)
            && evidence::is_struck(&topic.log, record)
    })
}

/// The write whose state a topic's resume note holding `text` is in, as a strike reads the
/// note: the session's write that made the state, or for a put-back, the write whose state
/// it put back. A struck session's write that holds the text the note would go back to
/// stands for that earlier state. None when the state is nobody's, as the template or a
/// hand edit is, and when opsi cannot be sure whose it is. `written` is the vault's note
/// writes and `strikes` its struck runs.
pub fn resume_author<'a>(
    written: &'a [Written],
    strikes: &[Struck],
    topic: &Topic,
    text: &str,
) -> Option<&'a Written> {
    let writes: Vec<&Written> = written
        .iter()
        .filter(|entry| entry.topic == topic.name && entry.file == "resume.md")
        .collect();
    let struck = |entry: &Written, as_of: Option<Time>| {
        strikes.iter().any(|run| {
            as_of.is_none_or(|as_of| run.at <= as_of)
                && run.takes_write(&entry.session, entry.run, entry.ts)
        })
    };
    let before = Before {
        template: Some(vault::RESUME_TEMPLATE),
        struck_could: struck_before_tracking(topic, written),
    };
    author(&writes, text, &struck, before).map(|place| writes[place])
}

/// The place among `writes` of the write whose state a note holding `current` is in; see
/// `resume_author`.
fn author(writes: &[&Written], current: &str, struck: &StruckBy, before: Before) -> Option<usize> {
    let states = history(writes, current, before.template);
    let owners = owners(&states, writes, struck, before);
    whose(&states, &owners, writes, struck, states.len() - 1)
}

fn whose(
    states: &[State],
    owners: &[Owner],
    writes: &[&Written],
    struck: &StruckBy,
    at: usize,
) -> Option<usize> {
    match owners[at] {
        Owner::Write(place) => {
            if struck(writes[place], None)
                && states[at].hash.is_some()
                && let Some(back) = restored(owners, writes, struck, None, at)
                && states[back].hash == states[at].hash
            {
                return whose(states, owners, writes, struck, back);
            }
            Some(place)
        }
        Owner::Same(back) => whose(states, owners, writes, struck, back),
        _ => None,
    }
}

fn take_back_misconceptions(
    topic: &Topic,
    written: &[Written],
    mine: &dyn Fn(&&Written) -> bool,
    struck_before: &dyn Fn(&Written) -> bool,
    records: &[&Record],
    said: &mut Vec<String>,
) -> Result<()> {
    let path = topic.dir.join("misconceptions.md");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    // The lines that still stand by opsi's record: not those of runs struck before, which
    // a strike took out already.
    let standing: Vec<&Written> = written
        .iter()
        .filter(|entry| {
            entry.topic == topic.name
                && entry.file == "misconceptions.md"
                && (mine(entry) || !struck_before(entry))
        })
        .collect();
    let lines: Vec<&str> = text.lines().collect();
    // For each text, how many of its lines to take out, and whether some are unrecorded.
    let mut take: Vec<(&str, usize)> = Vec::new();
    let mut unrecorded: Vec<(&str, usize)> = Vec::new();
    let mut cannot_tell: Vec<&str> = Vec::new();
    for line in &lines {
        if take.iter().any(|(text, _)| text == line) || cannot_tell.contains(line) {
            continue;
        }
        let in_file = lines.iter().filter(|other| *other == line).count();
        let wrote = |entry: &&&Written| entry.line.as_deref() == Some(*line);
        let theirs = standing
            .iter()
            .filter(wrote)
            .filter(|entry| mine(entry))
            .count();
        let others = standing
            .iter()
            .filter(wrote)
            .filter(|entry| !mine(entry))
            .count();
        if in_file >= theirs + others {
            take.push((line, theirs));
            unrecorded.push((line, in_file - theirs - others));
        } else if others == 0 {
            // Some were taken out by hand; what is left is this run's.
            take.push((line, theirs.min(in_file)));
        } else if theirs > 0 {
            // Some were taken out by hand, and opsi cannot tell whose are left.
            cannot_tell.push(line);
        }
    }
    let mut kept = String::new();
    let mut removed = 0;
    let mut unknown = Vec::new();
    for line in &lines {
        if let Some((_, left)) = take.iter_mut().find(|(text, _)| text == line)
            && *left > 0
        {
            *left -= 1;
            removed += 1;
            continue;
        }
        if let Some((_, left)) = unrecorded.iter_mut().find(|(text, _)| text == line)
            && *left > 0
        {
            *left -= 1;
            if could_be_theirs(line, records) {
                unknown.push(line.to_string());
            }
        }
        kept.push_str(line);
        kept.push('\n');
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
    for line in cannot_tell {
        said.push(format!(
            "opsi cannot tell whether this line of {}/misconceptions.md is this session's or \
             another's that wrote the same words, so it stays; read it:\n  {line}",
            topic.name
        ));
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

/// What made one state of a note.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Made {
    /// Nobody: the template, or a hand edit.
    Nobody,
    /// A session's write, by its place among the note's writes.
    Write(usize),
    /// A strike's put-back, by its place among the note's writes.
    PutBack(usize),
    /// A hand edit, or the state of the write before, which opsi cannot tell apart because a
    /// write on the way lacks a fingerprint or a record of what it replaced.
    Unknown,
    /// The text before opsi's first record of the note, other than the template: any
    /// session of that time could have written it.
    Untracked,
}

/// What opsi knows of a note's text from before it recorded who wrote notes.
#[derive(Debug, Clone, Copy)]
pub struct Before {
    /// The template a note starts from, which is nobody's.
    pub template: Option<&'static str>,
    /// A session struck, now or before, recorded something before opsi recorded who wrote
    /// notes, so it could have written a text opsi has no record of.
    pub struck_could: bool,
}

/// One state a note held, as its writes show it.
#[derive(Debug)]
struct State {
    /// The fingerprint of its text, when known.
    hash: Option<String>,
    /// Its text, when a later write recorded it as what it replaced, or the file holds it.
    text: Option<String>,
    made: Made,
}

/// The states a note went through, oldest first, from its writes in order and the text the
/// file holds now. Between two writes, a text the second replaced that the first did not
/// write is a hand edit, and so is a file that does not hold the last write's text.
fn history(writes: &[&Written], current: &str, template: Option<&str>) -> Vec<State> {
    let mut states: Vec<State> = Vec::new();
    for (place, write) in writes.iter().enumerate() {
        let replaced = write.replaced.clone();
        let before = replaced.as_deref().map(note::hash);
        match states.last_mut() {
            None => {
                let untracked = template.is_some_and(|template| {
                    replaced.as_deref().is_some_and(|text| text != template)
                });
                states.push(State {
                    hash: before,
                    text: replaced,
                    made: match untracked {
                        true => Made::Untracked,
                        false => Made::Nobody,
                    },
                });
            }
            Some(last) => match (&last.hash, &before) {
                (Some(last_hash), Some(hash)) if last_hash == hash => last.text = replaced,
                (Some(_), Some(_)) => states.push(State {
                    hash: before,
                    text: replaced,
                    made: Made::Nobody,
                }),
                _ => states.push(State {
                    hash: before,
                    text: replaced,
                    made: Made::Unknown,
                }),
            },
        }
        states.push(State {
            hash: write.hash.clone(),
            text: None,
            made: match write.put_back {
                true => Made::PutBack(place),
                false => Made::Write(place),
            },
        });
    }
    let now = note::hash(current);
    let made = match states.last_mut() {
        Some(last) if last.hash.as_deref() == Some(now.as_str()) => {
            last.text = Some(current.to_string());
            return states;
        }
        Some(last) if last.hash.is_none() => Made::Unknown,
        _ => Made::Nobody,
    };
    states.push(State {
        hash: Some(now),
        text: Some(current.to_string()),
        made,
    });
    states
}

/// Whether a write is struck: now with `None`, or as of a time, by the strikes made by then.
/// Only a put-back recorded before put-backs said whose state they restored asks as of a
/// time.
pub type StruckBy<'a> = dyn Fn(&Written, Option<Time>) -> bool + 'a;

/// Whose a state is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Owner {
    /// Nobody's: it always counts.
    Nobody,
    /// The note's write at this place.
    Write(usize),
    /// A hand edit, or the state at this index: it counts only if that state does.
    Maybe(usize),
    /// A hand edit, or the state of the note's write at this place: it counts only while
    /// that write is not struck.
    MaybeWrite(usize),
    /// Whoever's the state at this index is.
    Same(usize),
    /// opsi cannot tell.
    Unknown,
    /// A text from before opsi recorded who wrote notes: it counts unless a struck session
    /// could have written it.
    Untracked { struck_could: bool },
}

/// Whose each state is, oldest first. A put-back names whose state it restored. One
/// recorded before put-backs did is resolved here once: as its strike's walk would have
/// gone, by the strikes made by its time, and only if the state found has its fingerprint.
fn owners(states: &[State], writes: &[&Written], struck: &StruckBy, before: Before) -> Vec<Owner> {
    let untracked = Owner::Untracked {
        struck_could: before.struck_could,
    };
    let mut owners: Vec<Owner> = Vec::with_capacity(states.len());
    for (at, state) in states.iter().enumerate() {
        let owner = match state.made {
            Made::Nobody => Owner::Nobody,
            Made::Write(place) => Owner::Write(place),
            Made::Untracked => untracked,
            Made::Unknown if at == 0 => Owner::Nobody,
            Made::Unknown => Owner::Maybe(at - 1),
            Made::PutBack(place) => match writes[place].restores {
                Some(Restores::Nobody) => Owner::Nobody,
                Some(Restores::Untracked) => untracked,
                Some(Restores::Write(write)) if write < place && !writes[write].put_back => {
                    Owner::Write(write)
                }
                Some(Restores::Maybe(write)) if write < place && !writes[write].put_back => {
                    Owner::MaybeWrite(write)
                }
                Some(_) => Owner::Unknown,
                None => {
                    let as_of = Some(writes[place].ts);
                    match restored(&owners, writes, struck, as_of, at) {
                        Some(back) if state.hash.is_some() && states[back].hash == state.hash => {
                            Owner::Same(back)
                        }
                        _ => Owner::Unknown,
                    }
                }
            },
        };
        owners.push(owner);
    }
    owners
}

/// Whether the state at `at` counts, now or as of a time: it is nobody's, or a session's not
/// struck. None when opsi cannot tell.
fn counts(
    owners: &[Owner],
    writes: &[&Written],
    struck: &StruckBy,
    as_of: Option<Time>,
    at: usize,
) -> Option<bool> {
    match owners[at] {
        Owner::Nobody => Some(true),
        Owner::Write(place) => Some(!struck(writes[place], as_of)),
        Owner::Maybe(before) => {
            counts(owners, writes, struck, as_of, before).filter(|counts| *counts)
        }
        Owner::MaybeWrite(place) => (!struck(writes[place], as_of)).then_some(true),
        Owner::Same(back) => counts(owners, writes, struck, as_of, back),
        Owner::Untracked { struck_could } => (!struck_could).then_some(true),
        Owner::Unknown => None,
    }
}

/// The latest state before `at` that counts; None when opsi cannot tell.
fn restored(
    owners: &[Owner],
    writes: &[&Written],
    struck: &StruckBy,
    as_of: Option<Time>,
    at: usize,
) -> Option<usize> {
    for before in (0..at).rev() {
        if counts(owners, writes, struck, as_of, before)? {
            return Some(before);
        }
    }
    None
}

/// What a put-back of the state at `at` records as whose it was.
fn restores(owners: &[Owner], at: usize) -> Restores {
    match owners[at] {
        Owner::Nobody => Restores::Nobody,
        Owner::Write(place) => Restores::Write(place),
        Owner::MaybeWrite(place) => Restores::Maybe(place),
        Owner::Same(back) => restores(owners, back),
        // Either a hand edit, which is nobody's, or the state before it.
        Owner::Maybe(before) => match restores(owners, before) {
            Restores::Write(place) | Restores::Maybe(place) => Restores::Maybe(place),
            Restores::Nobody => Restores::Nobody,
            Restores::Untracked => Restores::Untracked,
            Restores::Unknown => Restores::Unknown,
        },
        Owner::Untracked { .. } => Restores::Untracked,
        Owner::Unknown => Restores::Unknown,
    }
}

/// What a strike does to a note holding `current`.
#[derive(Debug, PartialEq)]
pub enum Undo {
    /// The text is nobody's, or a session's that is not struck: it changed since.
    Stays,
    /// The text that should stand is the one the file holds already.
    Holds,
    /// A write on the way has no fingerprint, or no record of what it replaced.
    CannotTell,
    /// The text to put back, and whose state it was.
    PutBack(String, Restores),
}

/// What a note goes back to once the writes `struck` marks no longer count. Its states are
/// rebuilt from its writes; each is the session's whose write made it, a put-back's is the
/// state's it put back, and a hand edit's is nobody's. If the file's state is a struck
/// session's, the note goes back to the latest earlier state that is nobody's or a session's
/// not struck; otherwise it stays.
pub fn undo(writes: &[&Written], current: &str, struck: &StruckBy) -> Undo {
    let before = Before {
        template: None,
        struck_could: false,
    };
    undo_from(writes, current, struck, before)
}

/// `undo`, for a note with what opsi knows of it from before it recorded who wrote notes.
pub fn undo_from(writes: &[&Written], current: &str, struck: &StruckBy, before: Before) -> Undo {
    let states = history(writes, current, before.template);
    let owners = owners(&states, writes, struck, before);
    let last = states.len() - 1;
    match counts(&owners, writes, struck, None, last) {
        None => return Undo::CannotTell,
        Some(true) => return Undo::Stays,
        Some(false) => {}
    }
    let Some(back) = restored(&owners, writes, struck, None, last) else {
        return Undo::CannotTell;
    };
    match &states[back].text {
        None => Undo::CannotTell,
        Some(text) if text == current => Undo::Holds,
        Some(text) => Undo::PutBack(text.clone(), restores(&owners, back)),
    }
}

/// Moves each session note whose state is a struck session's to `.opsimath/struck/<topic>/`,
/// never over a note struck before; session notes are taken out, not rewound. `in_topic`
/// are the topic's writes, oldest first, and `here` the struck run's.
fn move_session_notes(
    vault: &Vault,
    topic: &Topic,
    in_topic: &[&Written],
    here: &[&Written],
    struck: &StruckBy,
    said: &mut Vec<String>,
) -> Result<()> {
    let to = vault
        .root
        .join(".opsimath")
        .join("struck")
        .join(&topic.name);
    let mut files: Vec<&str> = Vec::new();
    for entry in here {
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
        let Ok(text) = std::fs::read_to_string(&from) else {
            continue;
        };
        let writes: Vec<&Written> = in_topic
            .iter()
            .copied()
            .filter(|entry| entry.file == file)
            .collect();
        let states = history(&writes, &text, None);
        let before = Before {
            template: None,
            struck_could: false,
        };
        let owners = owners(&states, &writes, struck, before);
        match counts(&owners, &writes, struck, None, states.len() - 1) {
            Some(false) => {}
            None => {
                said.push(format!(
                    "opsi cannot tell whether the session note {}/sessions/{name} still holds \
                     what this session wrote, so it stays; read it",
                    topic.name
                ));
                continue;
            }
            _ => {
                said.push(format!(
                    "the session note {}/sessions/{name} changed after this session wrote it, \
                     so it stays; read it",
                    topic.name
                ));
                continue;
            }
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

/// Session notes in the topic that opsi has no record of writing and whose name ends with
/// the session's id: from before opsi recorded who wrote notes, they may be the session's.
/// They stay, named for the dean to read.
fn name_untracked_session_notes(
    topic: &Topic,
    written: &[Written],
    session: &str,
    said: &mut Vec<String>,
) {
    let Ok(files) = std::fs::read_dir(topic.dir.join("sessions")) else {
        return;
    };
    let mut names: Vec<String> = files
        .flatten()
        .map(|file| file.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(&format!("-{session}.md")))
        .filter(|name| {
            !written.iter().any(|entry| {
                entry.topic == topic.name && entry.file == format!("{}{name}", note::SESSIONS)
            })
        })
        .collect();
    names.sort();
    for name in names {
        said.push(format!(
            "opsi has no record of who wrote {}/sessions/{name}, which may be this session's \
             from before opsi kept one, so it stays; read it",
            topic.name
        ));
    }
}

/// What a strike knows of one topic's resume note.
struct Resume<'a> {
    /// The topic's note writes, oldest first.
    in_topic: &'a [&'a Written],
    /// The struck run's.
    here: &'a [&'a Written],
    /// The struck run's records in the topic.
    records: &'a [&'a Record],
    /// The run recorded something before opsi recorded who wrote notes.
    predates: bool,
    before: Before,
}

/// What goes back into the resume note by `undo`, when the struck run wrote to it, or may
/// have before opsi recorded who wrote notes: the text, the text it replaces and whose state
/// it was. The caller records it, then writes it.
fn put_back_resume(
    topic: &Topic,
    resume: &Resume,
    struck: &StruckBy,
    said: &mut Vec<String>,
) -> Result<Option<(String, String, Restores)>> {
    let path = topic.dir.join("resume.md");
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    let writes: Vec<&Written> = resume
        .in_topic
        .iter()
        .copied()
        .filter(|entry| entry.file == "resume.md")
        .collect();
    let cannot_tell = format!(
        "opsi cannot tell whether the resume note of {} holds what a struck session wrote, so \
         it stays; read it",
        topic.name
    );
    if writes.is_empty() {
        if !resume.records.is_empty() && !current.is_empty() && current != vault::RESUME_TEMPLATE {
            said.push(format!(
                "opsi does not know who wrote the resume note of {0}: read it, and rewrite it \
                 with `opsi note resume {0}` if this session did",
                topic.name
            ));
        }
        return Ok(None);
    }
    // A put-back the run made as a dean is not a resume note it wrote.
    let wrote = resume
        .here
        .iter()
        .any(|entry| entry.file == "resume.md" && !entry.put_back);
    let undone = undo_from(&writes, &current, struck, resume.before);
    if !wrote {
        // It may have written the note before opsi kept a record; say so only if that
        // leaves opsi unable to tell.
        if resume.predates && undone == Undo::CannotTell {
            said.push(cannot_tell);
        }
        return Ok(None);
    }
    match undone {
        Undo::Stays => {
            said.push(format!(
                "the resume note of {} changed after this session wrote it, so it stays; read it",
                topic.name
            ));
            Ok(None)
        }
        Undo::Holds => {
            said.push(format!(
                "the resume note of {} already holds the text it would go back to, so it stays",
                topic.name
            ));
            Ok(None)
        }
        Undo::CannotTell => {
            said.push(cannot_tell);
            Ok(None)
        }
        Undo::PutBack(text, restores) => {
            let whose = match restores {
                Restores::Untracked => {
                    "; opsi has no record of who wrote that text, from before it kept one, so \
                     read it"
                }
                _ => "",
            };
            said.push(format!(
                "put back the resume note of {} it replaced{whose}",
                topic.name
            ));
            Ok(Some((text, current, restores)))
        }
    }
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
        let dean =
            record::Source::resolve(Some("d".to_string()), Some("dean".to_string()), None, None)
                .unwrap();
        let mut record = line(&target(None), "x", &dean, at("2026-11-14T19:02:11Z"));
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

    /// A small seeded generator, so the sequences are the same on every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % sides
        }
    }

    fn write(session: &str, text: &str, replaced: &str, ts: Time) -> Written {
        let mut written = Written::new(ts, session, "rust", "resume.md");
        written.hash = Some(note::hash(text));
        written.replaced = Some(replaced.to_string());
        written
    }

    #[test]
    fn a_session_note_edited_by_hand_after_an_old_unstruck_write_stays() {
        let base = at("2026-11-14T19:00:00Z");
        let mut old = write("1", "N1", "", base);
        old.hash = None;
        old.replaced = None;
        let mut newer = write("2", "N2", "", base + Duration::seconds(1));
        newer.replaced = None;
        let writes = [&old, &newer];
        let struck = |written: &Written, _: Option<Time>| written.session == "2";
        for (current, expected) in [("my own words", Some(true)), ("N2", Some(false))] {
            let states = history(&writes, current, None);
            let before = Before {
                template: None,
                struck_could: false,
            };
            let owners = owners(&states, &writes, &struck, before);
            let last = states.len() - 1;
            assert_eq!(counts(&owners, &writes, &struck, None, last), expected);
        }
    }

    #[test]
    fn a_put_back_of_an_unstruck_old_write_or_a_hand_edit_keeps_both_readings() {
        let t = |second: i64| at("2026-11-14T20:00:00Z") + Duration::seconds(second);
        let mut old = write("t5", "R5", "template", t(0));
        old.hash = None;
        let mut writes = vec![old, write("t1", "R1", "R5", t(1))];
        let struck_now = |sessions: &'static [&'static str]| {
            move |written: &Written, _: Option<Time>| sessions.contains(&written.session.as_str())
        };
        let all: Vec<&Written> = writes.iter().collect();
        let Undo::PutBack(text, restores) = undo(&all, "R1", &struck_now(&["t1"])) else {
            panic!("t1's note stays");
        };
        assert_eq!((text.as_str(), restores), ("R5", Restores::Maybe(0)));
        let mut back = old_put_back("R5", "R1", t(2));
        back.restores = Some(restores);
        writes.push(back);
        writes.push(write("t2", "R2", "R5", t(3)));
        let all: Vec<&Written> = writes.iter().collect();
        assert_eq!(
            undo(&all, "R2", &struck_now(&["t1", "t2"])),
            Undo::PutBack("R5".to_string(), Restores::Maybe(0))
        );
        // Once t5 is struck, the state could be its, so opsi cannot tell.
        assert_eq!(
            undo(&all, "R2", &struck_now(&["t1", "t2", "t5"])),
            Undo::CannotTell
        );
    }

    /// A put-back recorded before put-backs said whose state they restored.
    fn old_put_back(text: &str, replaced: &str, ts: Time) -> Written {
        let mut back = write("dean", text, replaced, ts);
        back.put_back = true;
        back
    }

    /// Strikes as (run, time), struck as of a time by those made by then.
    fn struck_by<'a>(
        strikes: &'a [(&'static str, Time)],
    ) -> impl Fn(&Written, Option<Time>) -> bool + 'a {
        move |written: &Written, as_of: Option<Time>| {
            strikes.iter().any(|(run, when)| {
                written.session == *run && as_of.is_none_or(|as_of| *when <= as_of)
            })
        }
    }

    #[test]
    fn the_resume_notes_author_is_the_write_whose_state_it_holds() {
        let t = |second: i64| at("2026-11-14T20:00:00Z") + Duration::seconds(second);
        let before = Before {
            template: Some("template"),
            struck_could: false,
        };
        let session = |writes: &[Written], current: &str, strikes: &[(&'static str, Time)]| {
            let all: Vec<&Written> = writes.iter().collect();
            author(&all, current, &struck_by(strikes), before)
                .map(|place| all[place].session.clone())
        };
        let put_back = |text: &str, replaced: &str, ts: Time, restores: Restores| {
            let mut back = old_put_back(text, replaced, ts);
            back.restores = Some(restores);
            back
        };

        let writes = [
            write("t1", "A", "template", t(0)),
            write("t2", "B", "A", t(1)),
            put_back("A", "B", t(2), Restores::Write(0)),
        ];
        let struck = [("t2", t(2))];
        assert_eq!(
            session(&writes, "A", &struck).as_deref(),
            Some("t1"),
            "put back to t1's"
        );
        assert_eq!(session(&writes[..2], "B", &[]).as_deref(), Some("t2"));
        assert_eq!(session(&writes[..2], "C", &[]), None, "a hand edit");
        assert_eq!(session(&[], "template", &[]), None, "the template");

        // Two sessions wrote the same text and the later one is struck: the note already
        // holds what it would go back to, which is the earlier one's.
        let same = [
            write("t1", "S", "template", t(0)),
            write("e1", "S", "S", t(1)),
        ];
        assert_eq!(session(&same, "S", &[]).as_deref(), Some("e1"));
        assert_eq!(session(&same, "S", &[("e1", t(2))]).as_deref(), Some("t1"));

        // A hand edit back to an earlier session's text is nobody's.
        assert_eq!(session(&writes[..2], "A", &[]), None);

        // A put-back of a hand edit or an old write without a fingerprint, which opsi
        // cannot tell apart.
        let mut old = write("t1", "T", "template", t(0));
        old.hash = None;
        let maybe = [
            old,
            write("e1", "E", "H", t(1)),
            put_back("H", "E", t(2), Restores::Maybe(0)),
        ];
        assert_eq!(session(&maybe, "H", &[("e1", t(2))]), None);

        // A put-back recorded before put-backs said whose state they restored.
        let old_back = [
            write("t1", "A", "template", t(0)),
            write("t2", "B", "A", t(1)),
            old_put_back("A", "B", t(10)),
        ];
        assert_eq!(
            session(&old_back, "A", &[("t2", t(10))]).as_deref(),
            Some("t1")
        );
    }

    #[test]
    fn an_old_put_back_is_resolved_once_by_its_strike_and_checked_by_its_fingerprint() {
        let t = |second: i64| at("2026-11-14T20:00:00Z") + Duration::seconds(second);
        let writes = [
            write("dean", "R0", "template", t(0)),
            write("t1", "RA1", "R0", t(1)),
            write("t2", "RB", "RA1", t(2)),
            old_put_back("RA1", "RB", t(10)),
            write("t1", "RA2", "RA1", t(11)),
        ];
        let all: Vec<&Written> = writes.iter().collect();
        // Struck t2, then t1 later: the put-back held t1's state, so it goes too.
        let strikes = [("t2", t(10)), ("t1", t(20))];
        assert_eq!(
            undo(&all, "RA2", &struck_by(&strikes)),
            Undo::PutBack("R0".to_string(), Restores::Write(0))
        );
        // Struck in the same second: the walk by time finds R0, whose fingerprint is not the
        // put-back's, so opsi cannot tell rather than guess.
        let writes = [
            write("dean", "R0", "template", t(0)),
            write("t1", "RA", "R0", t(1)),
            write("t2", "RB", "RA", t(2)),
            old_put_back("RA", "RB", t(10)),
        ];
        let all: Vec<&Written> = writes.iter().collect();
        let strikes = [("t2", t(10)), ("t1", t(10))];
        assert_eq!(undo(&all, "RA", &struck_by(&strikes)), Undo::CannotTell);
    }

    #[test]
    fn a_long_chain_of_put_backs_is_quick() {
        let t = |second: i64| at("2026-11-14T20:00:00Z") + Duration::seconds(second);
        let runs: Vec<String> = (0..60).map(|run| run.to_string()).collect();
        let mut writes = vec![write("dean", "R0", "template", t(0))];
        let mut file = "R0".to_string();
        for (n, run) in runs.iter().enumerate() {
            let text = format!("text {n}");
            writes.push(write(run, &text, &file, t(1 + n as i64)));
            file = text;
        }
        let started = std::time::Instant::now();
        let mut strikes: Vec<(String, Time)> = Vec::new();
        for (step, run) in runs.iter().rev().enumerate() {
            let when = t(100 + step as i64);
            strikes.push((run.clone(), when));
            let is_struck = |written: &Written, as_of: Option<Time>| {
                strikes.iter().any(|(struck, at)| {
                    written.session == *struck && as_of.is_none_or(|as_of| *at <= as_of)
                })
            };
            let all: Vec<&Written> = writes.iter().collect();
            let Undo::PutBack(text, _) = undo(&all, &file, &is_struck) else {
                panic!("run {run} put nothing back");
            };
            // Recorded as before put-backs said whose state they held.
            writes.push(old_put_back(&text, &file, when));
            file = text;
        }
        assert_eq!(file, "R0");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    /// A text for a write or a hand edit: fresh, from a small pool, or the one the file holds.
    fn draw(dice: &mut Dice, fresh: &mut u32, file: &str) -> String {
        match dice.roll(5) {
            0 | 1 => {
                *fresh += 1;
                format!("text {fresh}")
            }
            2 => file.to_string(),
            pick => format!("pool {}", pick - 3),
        }
    }

    /// What made one state of a note in the model: the template, a run's write, a hand edit,
    /// or a put-back of a state, which is whoever's that state was.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum By {
        Template,
        Run(usize),
        Hand,
        PutBack(Option<usize>),
    }

    impl By {
        fn run(self) -> Option<usize> {
            match self {
                By::Run(run) | By::PutBack(Some(run)) => Some(run),
                _ => None,
            }
        }
    }

    /// Writes by three runs, hand edits and strikes in any order, checked after each strike
    /// against a model of its own: the file's states in order, each with what made it, so a
    /// state is the run's whose write made it, a put-back's is the restored state's, and a
    /// hand edit's or the template's is nobody's. After a strike the file holds what it held
    /// unless its state is a struck run's; then it holds the latest earlier state that is
    /// nobody's or a run's not struck, which is no change when that is the text it holds.
    /// Texts come fresh, from a small pool, or as the text the file holds, so runs write the
    /// same text, a hand edit can repeat a run's text, and a write can replace its own.
    #[test]
    fn a_strike_puts_back_what_the_history_of_the_note_says() {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let (mut put_backs, mut stays, mut cannot_tell) = (0, 0, 0);
        // Writers 0 and 1 are two runs of one session id, begun a minute apart; 2 another.
        let session = |writer: usize| ["a", "a", "b"][writer];
        let run_of = |writer: usize| at("2026-11-14T18:00:00Z") + Duration::minutes(writer as i64);
        for _ in 0..800 {
            let mut writes: Vec<Written> = Vec::new();
            let mut file = "template".to_string();
            let mut states: Vec<(String, By)> = vec![(file.clone(), By::Template)];
            let mut struck: [Option<Time>; 3] = [None; 3];
            let mut fresh = 0;
            // With a write without a fingerprint, opsi may say it cannot tell, but whatever it
            // puts back must be what the model says.
            let mut unfingerprinted = false;
            // The clock repeats seconds and sometimes steps back, strikes included.
            let mut now = at("2026-11-14T19:00:00Z");
            for _ in 0..(4 + dice.roll(24)) {
                now += Duration::seconds(match dice.roll(6) {
                    0 | 1 => 0,
                    2 => -(dice.roll(5) as i64) - 1,
                    _ => 1,
                });
                let run = dice.roll(3) as usize;
                match dice.roll(4) {
                    0 | 1 if struck[run].is_none() => {
                        let text = draw(&mut dice, &mut fresh, &file);
                        let mut written = write(session(run), &text, &file, now);
                        written.run = Some(run_of(run));
                        if dice.roll(12) == 0 {
                            written.hash = None;
                            unfingerprinted = true;
                        }
                        writes.push(written);
                        file = text;
                        states.push((file.clone(), By::Run(run)));
                    }
                    2 => {
                        // Hand edits between two writes are one change, seen only by where
                        // it ends; one that ends where it began changes nothing.
                        let text = draw(&mut dice, &mut fresh, &file);
                        if matches!(states.last(), Some((_, By::Hand))) {
                            states.pop();
                        }
                        if states.last().is_none_or(|(last, _)| *last != text) {
                            states.push((text.clone(), By::Hand));
                        }
                        file = text;
                    }
                    3 if struck[run].is_none() => {
                        struck[run] = Some(now);
                        let is_struck = |written: &Written, as_of: Option<Time>| {
                            (0..3)
                                .find(|writer| {
                                    written.session == session(*writer)
                                        && written.run == Some(run_of(*writer))
                                })
                                .is_some_and(|writer| {
                                    struck[writer]
                                        .is_some_and(|when| as_of.is_none_or(|as_of| when <= as_of))
                                })
                        };
                        let all: Vec<&Written> = writes.iter().collect();
                        let undone = undo(&all, &file, &is_struck);
                        let counts =
                            |at: usize| states[at].1.run().is_none_or(|run| struck[run].is_none());
                        let last = states.len() - 1;
                        // None: it stays; else the state that goes back, which holds already
                        // when it is the text the file holds.
                        let restored = match counts(last) {
                            true => None,
                            false => (0..last)
                                .rev()
                                .find(|at| counts(*at))
                                .map(|at| (states[at].0.clone(), states[at].1.run())),
                        };
                        match (undone, restored) {
                            (Undo::Stays, None) => stays += 1,
                            (Undo::Holds, Some((model, _))) if model == file => stays += 1,
                            (Undo::PutBack(text, restores), Some((model, owner)))
                                if model != file =>
                            {
                                assert_eq!(text, model, "{states:?}");
                                let mut back = write("dean", &text, &file, now);
                                back.put_back = true;
                                back.restores = Some(restores);
                                writes.push(back);
                                file = text;
                                states.push((file.clone(), By::PutBack(owner)));
                                put_backs += 1;
                            }
                            (Undo::CannotTell, _) if unfingerprinted => cannot_tell += 1,
                            (undone, expected) => {
                                panic!("code {undone:?}, model {expected:?}: {states:?}")
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        assert!(
            put_backs > 100 && stays > 100 && cannot_tell > 10,
            "{put_backs} {stays} {cannot_tell}"
        );
    }
}
