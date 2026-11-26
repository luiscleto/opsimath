//! What a tutor cannot see for itself about the lesson it teaches: how long the lesson has
//! taken and how many answers missed. A tutor has no clock and loses count over a long
//! dialogue or a takeover; opsi has every time and every grade.

use std::collections::BTreeMap;

use anyhow::Result;
use chrono::{Duration, NaiveDate};

use crate::appeal;
use crate::channel::{self, Message, Struck};
use crate::clock::Time;
use crate::evidence::{Grade, Kind, Record};
use crate::plan::Taken;
use crate::registry::Entry;
use crate::runs::{self, Run};
use crate::session;
use crate::strike;
use crate::vault::{Topic, Vault};

/// The most a gap between two times of a sitting counts: a longer gap may be time alone on
/// a lab, or a short break, which opsi cannot tell apart.
const LONGEST_GAP_SECONDS: i64 = 15 * 60;

/// A gap longer than this is a break, as overnight, and counts nothing.
const BREAK_SECONDS: i64 = 60 * 60;

/// A sitting that counts less than this has no time to measure: its times are all about
/// one moment, as a lone record soon after the run opened.
const LEAST_MEASURED_SECONDS: i64 = 60;

/// The hour a study day begins, so that work carried on past midnight is the same day's.
const DAY_BEGINS_AT_HOUR: i64 = 4;

/// The lesson time at which a tutor hears it, when the estimate is longer.
const TELL_BY_MINUTES: u32 = 45;

/// How many of the latest graded answers the misses line looks back over.
const LATEST_ANSWERS: usize = 4;

/// The study day `ts` falls in, in the offset of `now`.
pub fn study_day(ts: Time, now: Time) -> NaiveDate {
    (ts.with_timezone(now.offset()) - Duration::hours(DAY_BEGINS_AT_HOUR)).date_naive()
}

/// One tutor run of a lesson: the times of what it did there, in order, and its close.
struct Sitting<'a> {
    run: &'a Run,
    times: Vec<Time>,
    /// The run's close, for a run opened for the lesson.
    close: Option<Time>,
}

impl Sitting<'_> {
    /// Each gap the sitting counts among its times after `after`, as the moment it ends and
    /// its seconds: between consecutive times up to the longest, a break as none, and from
    /// the last time to the close only when that is no longer than the longest, since a
    /// tutor left idle and closed later did nothing in the wait.
    fn gaps(&self, after: Option<Time>) -> Vec<(Time, i64)> {
        let times: Vec<Time> = self
            .times
            .iter()
            .copied()
            .filter(|time| after.is_none_or(|after| *time > after))
            .collect();
        let mut gaps: Vec<(Time, i64)> = times
            .windows(2)
            .map(|pair| (pair[1], gap_seconds(pair[0], pair[1])))
            .collect();
        if let (Some(last), Some(close)) = (times.last(), self.close) {
            let wait = (close - *last).num_seconds();
            if wait > 0 && wait <= LONGEST_GAP_SECONDS {
                gaps.push((close, wait));
            }
        }
        gaps
    }

    /// The seconds the sitting counts in the study day of `now`, through the gaps that end
    /// there, if it did anything there. A run that worked the day before and was only closed
    /// today is none of today's.
    fn today(&self, now: Time) -> Option<i64> {
        let today = study_day(now, now);
        if !self.times.iter().any(|time| study_day(*time, now) == today) {
            return None;
        }
        let seconds = self
            .gaps(None)
            .iter()
            .filter(|(end, _)| study_day(*end, now) == today)
            .map(|(_, seconds)| seconds)
            .sum();
        Some(seconds)
    }
}

/// What the gap from `from` to `to` counts: up to the longest, and nothing for a break.
fn gap_seconds(from: Time, to: Time) -> i64 {
    match (to - from).num_seconds() {
        gap if gap > BREAK_SECONDS => 0,
        gap => gap.clamp(0, LONGEST_GAP_SECONDS),
    }
}

/// What the sittings of a lesson are read from.
struct Sources<'a> {
    runs: &'a [Run],
    strikes: &'a [Struck],
    records: &'a [Record],
    messages: &'a [Message],
}

/// The tutor runs of `topic`/`node`, oldest first, each with what it did there: its records
/// of the lesson and, for a run opened for the lesson, the messages it sent and received
/// and its start and close. `caller`, the run running this command, also has now. A struck
/// run, and one that did nothing of its own there, is no sitting. A run opened for a whole
/// subject has only its records of the lesson, since its messages and its span may be
/// another lesson's.
fn sittings<'a>(
    sources: &Sources<'a>,
    topic: &str,
    node: &str,
    caller: Option<(&Entry, Time)>,
) -> Vec<Sitting<'a>> {
    let runs = sources.runs;
    let mut sittings = Vec::new();
    for run in runs {
        let entry = &run.entry;
        let teaches = entry.role == session::TUTOR
            && entry.topic.as_deref() == Some(topic)
            && entry.node.as_deref().is_none_or(|own| own == node);
        let struck = sources.strikes.iter().any(|strike| strike.takes_run(entry));
        if !teaches || struck {
            continue;
        }
        let of_run = |session: &str, line_run: Option<Time>, ts: Time| {
            session == entry.id
                && runs::of_line(runs, session, line_run, ts)
                    .is_some_and(|of| std::ptr::eq(of, run))
        };
        let mut times: Vec<Time> = sources
            .records
            .iter()
            .filter(|record| record.node == node && of_run(&record.session, record.run, record.ts))
            .map(|record| record.ts)
            .collect();
        let for_the_lesson = entry.node.is_some();
        if for_the_lesson {
            times.extend(
                sources
                    .messages
                    .iter()
                    .filter(|message| {
                        !message.pending
                            && message.delivered != Some(false)
                            && of_run(&message.session, message.run, message.ts)
                    })
                    .map(|message| message.ts),
            );
        }
        if times.is_empty() {
            continue;
        }
        let mut close = None;
        if for_the_lesson {
            times.push(entry.started);
            close = run.closed.map(|closed| closed.max(entry.started));
        }
        if let Some((caller, now)) = caller
            && caller.same_run(entry)
        {
            times.push(now);
        }
        times.sort();
        sittings.push(Sitting { run, times, close });
    }
    sittings
}

fn minutes(seconds: i64) -> u32 {
    u32::try_from((seconds + 30) / 60).unwrap_or(u32::MAX)
}

fn estimate(topic: &Topic, node: &str, vault: &Vault) -> u32 {
    topic
        .graph
        .node(node)
        .and_then(|node| node.minutes)
        .unwrap_or(vault.config.schedule.lesson_minutes)
}

/// The lines after `record` was recorded in `topic`, on stderr after the command's own
/// output: the lesson's time today for the tutor run `run` that recorded it, then the
/// lesson's misses today for any tutor. `topics` are as the record left them, and
/// `messages` the message log when the command read it.
pub fn lines(
    vault: &Vault,
    topics: &[Topic],
    messages: &[Message],
    topic: &str,
    record: &Record,
    run: Option<&Entry>,
    now: Time,
) -> Result<Vec<String>> {
    let Some(topic) = topics.iter().find(|candidate| candidate.name == topic) else {
        return Ok(Vec::new());
    };
    let taught = matches!(record.kind, Kind::Lesson | Kind::Practice | Kind::Lab);
    let mut lines = Vec::new();
    if let Some(run) = run
        && taught
        && run.role == session::TUTOR
        && run.topic.as_deref() == Some(topic.name.as_str())
        && run.node.as_deref().is_none_or(|own| own == record.node)
    {
        let runs = runs::all(&vault.root)?;
        let strikes = strike::struck_runs(topics);
        let sources = Sources {
            runs: &runs,
            strikes: &strikes,
            records: &topic.records,
            messages,
        };
        let sittings = sittings(&sources, &topic.name, &record.node, Some((run, now)));
        let estimate = estimate(topic, &record.node, vault);
        lines.extend(time_line(&sittings, estimate, run, now));
    }
    lines.extend(misses_line(&topic.records, record, now));
    Ok(lines)
}

/// The lesson's time in the study day of `now`: in the day's first sitting once it reaches
/// the estimate or `TELL_BY_MINUTES`, and on every record of a later sitting, which takes
/// over from another. A gap counts for the day it ends in. Another sitting that counts
/// under a minute is said to have no time to measure, and adds nothing. From the day's
/// second sitting on, the line also gives the time of the sitting of `run`, so a tutor that
/// agreed a bound when it took over has a clock for it.
fn time_line(sittings: &[Sitting], estimate: u32, run: &Entry, now: Time) -> Option<String> {
    let mut seconds = 0;
    let mut today = Vec::new();
    let mut unmeasured = 0;
    let mut own = None;
    for sitting in sittings {
        let Some(taken) = sitting.today(now) else {
            continue;
        };
        if sitting.run.entry.same_run(run) {
            own = Some(taken);
            seconds += taken;
        } else if taken < LEAST_MEASURED_SECONDS {
            unmeasured += 1;
        } else {
            seconds += taken;
        }
        today.push(sitting);
    }
    let spent = minutes(seconds);
    let later_sitting = today
        .first()
        .is_some_and(|first| !first.run.entry.same_run(run));
    if spent < estimate.min(TELL_BY_MINUTES) && !later_sitting {
        return None;
    }
    let mut taken = match today.len() {
        1 => format!("about {spent} min over 1 sitting"),
        count => format!("about {spent} min over {count} sittings"),
    };
    if unmeasured > 0 {
        taken.push_str(&format!(", {unmeasured} of them with no time to measure"));
    }
    if let Some(own) = own
        && today.len() > 1
    {
        taken.push_str(&format!(", {} min in this one", minutes(own)));
    }
    Some(format!(
        "Lesson time today: {taken}; estimate {estimate} min. Local time {}.",
        now.format("%H:%M")
    ))
}

/// The misses among the tutors' practice and lab grades of the lesson in the study day of
/// `now`, after `record`, a tutor's, recorded the second or a later one. `records` are those
/// that count.
fn misses_line(records: &[Record], record: &Record, now: Time) -> Option<String> {
    let graded_by_tutor = matches!(record.kind, Kind::Practice | Kind::Lab)
        && record.role.as_deref() == Some(session::TUTOR);
    if !graded_by_tutor || record.grade != Some(Grade::Again) {
        return None;
    }
    let today = study_day(now, now);
    let mut graded: Vec<&Record> = records
        .iter()
        .filter(|graded| {
            graded.node == record.node
                && matches!(graded.kind, Kind::Practice | Kind::Lab)
                && graded.grade.is_some()
                && graded.role.as_deref() == Some(session::TUTOR)
                && study_day(graded.ts, now) == today
        })
        .collect();
    graded.sort_by_key(|graded| graded.ts);
    let missed = |answers: &[&Record]| answers.iter().filter(|graded| !graded.passed()).count();
    let misses = missed(&graded);
    if misses < 2 {
        return None;
    }
    let mut line = format!(
        "Misses in this lesson today: {misses} of {} graded answers",
        graded.len()
    );
    if graded.len() >= LATEST_ANSWERS {
        let latest = missed(&graded[graded.len() - LATEST_ANSWERS..]);
        line.push_str(&format!("; {latest} of the last {LATEST_ANSWERS}"));
    }
    let row = graded
        .iter()
        .rev()
        .take_while(|graded| !graded.passed())
        .count();
    if row > 1 {
        line.push_str(&format!("; the last {row} in a row"));
    }
    line.push('.');
    Some(line)
}

/// What each of the lessons `keys` that a tutor has recorded anything of has taken since it
/// was last examined, in every sitting on every day, up to the last thing that happened: in
/// all, and before the plan's day of `now` began, with the closed sittings that had no time
/// to measure counted apart. A lesson taught again after an exam, review or teach-back
/// starts again from nothing, unless that exam was set aside on appeal.
pub fn taken(
    vault: &Vault,
    topics: &[Topic],
    keys: &[String],
    now: Time,
) -> Result<BTreeMap<String, Taken>> {
    let mut taken = BTreeMap::new();
    if keys.is_empty() {
        return Ok(taken);
    }
    let runs = runs::all(&vault.root)?;
    let messages = match vault.config.learner.channel {
        true => channel::read(&vault.root)?,
        false => Vec::new(),
    };
    let strikes = strike::struck_runs(topics);
    let day = now.date_naive();
    for key in keys {
        let Some((name, node)) = key.split_once('/') else {
            continue;
        };
        let Some(topic) = topics.iter().find(|topic| topic.name == name) else {
            continue;
        };
        let of_lesson = topic.records.iter().filter(|record| record.node == node);
        if !of_lesson
            .clone()
            .any(|record| record.role.as_deref() == Some(session::TUTOR))
        {
            continue;
        }
        let rulings = appeal::rulings(&topic.records);
        let examined = of_lesson
            .filter(|record| {
                record.kind.is_exam() && appeal::as_counted(record, &rulings).is_some()
            })
            .map(|record| record.ts)
            .max();
        let sources = Sources {
            runs: &runs,
            strikes: &strikes,
            records: &topic.records,
            messages: &messages,
        };
        let (mut before_today, mut in_all, mut unmeasured) = (0, 0, 0);
        for sitting in sittings(&sources, &topic.name, node, None) {
            let since_examined = |time: &Time| examined.is_none_or(|examined| *time > examined);
            if !sitting.times.iter().any(since_examined) {
                continue;
            }
            let gaps = sitting.gaps(examined);
            let seconds: i64 = gaps.iter().map(|(_, seconds)| seconds).sum();
            // A run still open counts nothing until it passes a minute, so a time it shows
            // stays when it closes.
            if seconds < LEAST_MEASURED_SECONDS {
                if sitting.run.closed.is_some() {
                    unmeasured += 1;
                }
                continue;
            }
            for (end, seconds) in gaps {
                in_all += seconds;
                if end.with_timezone(now.offset()).date_naive() < day {
                    before_today += seconds;
                }
            }
        }
        let measured = Taken {
            before_today: minutes(before_today),
            in_all: minutes(in_all),
            unmeasured,
        };
        taken.insert(key.clone(), measured);
    }
    Ok(taken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn at(text: &str) -> Time {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    #[test]
    fn the_study_day_turns_at_four_in_the_offset_of_now() {
        let now = at("2026-11-15T10:00:00+01:00");
        let day = |text: &str| study_day(at(text), now).to_string();
        assert_eq!(day("2026-11-15T03:59:00+01:00"), "2026-11-14");
        assert_eq!(day("2026-11-15T04:00:00+01:00"), "2026-11-15");
        assert_eq!(day("2026-11-15T02:30:00+00:00"), "2026-11-14");
        assert_eq!(day("2026-11-15T03:00:00+00:00"), "2026-11-15");
    }
}
