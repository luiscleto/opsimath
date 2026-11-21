//! Striking a session: the dean's line in a topic's log that makes everything one session
//! recorded there count for nothing, and the clean-up of what it wrote elsewhere. The log
//! is never rewritten; the notes are, by opsi.

use anyhow::{Context, Result};

use crate::clock::Time;
use crate::evidence::{self, Grader, Kind, Record};
use crate::note;
use crate::vault::{self, Topic, Vault};

/// What a session left in one topic's log.
pub struct Found {
    pub topic: String,
    /// Records of the session that still count.
    pub counted: usize,
    /// Records of the session that a strike already took out.
    pub struck: usize,
}

/// The session's records in each topic where it left any.
pub fn find(topics: &[Topic], session: &str) -> Vec<Found> {
    let mut found = Vec::new();
    for topic in topics {
        let mine: Vec<&Record> = topic
            .log
            .iter()
            .filter(|record| record.kind != Kind::Strike && record.session == session)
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

/// The line that strikes `session` from one topic's log.
pub fn line(session: &str, reason: &str, by: &str, now: Time) -> Record {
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
        struck: Some(session.to_string()),
    }
}

/// Removes from `misconceptions.md` the lines the session wrote, and returns how many.
/// opsi has recorded who wrote each line since it began to; a line from before that is
/// taken as the session's when its date and lesson match a record the session left in
/// the topic.
pub fn remove_misconceptions(
    topic: &Topic,
    session: &str,
    written: &[note::Written],
) -> Result<usize> {
    let path = topic.dir.join("misconceptions.md");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(0);
    };
    let mine: Vec<&Record> = topic
        .log
        .iter()
        .filter(|record| record.session == session && record.kind != Kind::Strike)
        .collect();
    let tracked: Vec<&note::Written> = written
        .iter()
        .filter(|entry| entry.topic == topic.name && entry.file == "misconceptions.md")
        .collect();
    let mut claimed = vec![false; tracked.len()];
    let mut kept = String::new();
    let mut removed = 0;
    for line in text.lines() {
        let entry = tracked
            .iter()
            .enumerate()
            .find(|(index, entry)| !claimed[*index] && entry.line.as_deref() == Some(line));
        let theirs = match entry {
            Some((index, entry)) => {
                claimed[index] = true;
                entry.session == session
            }
            None => untracked_match(line, &mine),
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
    }
    Ok(removed)
}

/// Whether a misconception line `- YYYY-MM-DD <node>: "..."` falls on a day and lesson
/// of one of `records`.
fn untracked_match(line: &str, records: &[&Record]) -> bool {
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

/// Moves the session's notes out of `<topic>/sessions/` into `.opsimath/struck/<topic>/`,
/// so no later session reads them as what happened, and returns how many.
pub fn move_session_notes(vault: &Vault, topic: &Topic, session: &str) -> Result<usize> {
    let dir = topic.dir.join("sessions");
    let Ok(files) = std::fs::read_dir(&dir) else {
        return Ok(0);
    };
    let suffix = format!("-{session}.md");
    let to = vault
        .root
        .join(".opsimath")
        .join("struck")
        .join(&topic.name);
    let mut moved = 0;
    for file in files.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if !name.ends_with(&suffix) {
            continue;
        }
        std::fs::create_dir_all(&to).with_context(|| format!("creating {}", to.display()))?;
        std::fs::rename(file.path(), to.join(&name))
            .with_context(|| format!("moving {}", file.path().display()))?;
        moved += 1;
    }
    Ok(moved)
}

/// Whether the session wrote the topic's current resume note: Some(true) or Some(false)
/// when opsi recorded who wrote it, None when it was written before opsi kept track.
pub fn wrote_resume(topic: &Topic, session: &str, written: &[note::Written]) -> Option<bool> {
    written
        .iter()
        .rfind(|entry| entry.topic == topic.name && entry.file == "resume.md")
        .map(|entry| entry.session == session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    #[test]
    fn an_untracked_misconception_is_the_sessions_by_its_day_and_lesson() {
        let mut record = line(
            "t1",
            "x",
            "d",
            DateTime::parse_from_rfc3339("2026-11-14T19:02:11Z").unwrap(),
        );
        record.kind = Kind::Practice;
        record.node = "r1.1".to_string();
        let records = [&record];
        assert!(untracked_match(
            "- 2026-11-14 r1.1: \"a move copies\"",
            &records
        ));
        assert!(!untracked_match(
            "- 2026-11-13 r1.1: \"a move copies\"",
            &records
        ));
        assert!(!untracked_match(
            "- 2026-11-14 r1.2: \"a move copies\"",
            &records
        ));
        assert!(!untracked_match("# Misconceptions", &records));
    }
}
