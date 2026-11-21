//! With the learner channel on, opsi knows what the learner sent each session: replies and
//! tells are in the message log with how their delivery went. These checks refuse what a
//! session could only write for a learner who said nothing.

use std::path::Path;

use anyhow::{Result, bail};

use crate::channel::{self, Kind as MessageKind, Message};
use crate::clock::Time;
use crate::evidence::{Grader, Kind, Record};
use crate::registry::{self, Entry};
use crate::vault::Topic;

/// Whether a message from the learner reached `session` at or after `since`: a reply, a
/// tell, or with `pokes` a poke, that was delivered or whose delivery nobody saw end. A
/// send refused before it reached the session does not count.
fn heard(log: &[Message], session: &str, since: Time, pokes: bool) -> bool {
    log.iter().enumerate().any(|(index, first)| {
        let from_learner = matches!(first.kind, MessageKind::Reply | MessageKind::Tell)
            || (pokes && first.kind == MessageKind::Poke);
        let first_line = !log[..index].iter().any(|line| line.id == first.id);
        if !from_learner || !first_line || first.session != session || first.ts < since {
            return false;
        }
        let last = log[index..]
            .iter()
            .rfind(|line| line.id == first.id)
            .unwrap_or(first);
        last.delivered != Some(false)
    })
}

/// A session that asked the learner something posts again only once the learner has
/// said something to it since: an answer, a tell or a poke. Until then its turn is over.
pub fn check_post(log: &[Message], entry: &Entry) -> Result<()> {
    let Some(index) = log
        .iter()
        .rposition(|message| message.kind == MessageKind::Ask && message.session == entry.id)
    else {
        return Ok(());
    };
    let ask = &log[index];
    if heard(&log[index + 1..], &entry.id, ask.ts, true) {
        return Ok(());
    }
    bail!(
        "the learner has not answered your question {} yet. End your turn and wait: their \
         answer arrives as your next message, starting with [{}]",
        ask.id,
        ask.id
    );
}

/// Whether `record` grades what the learner did: a lab result from the checker is the
/// checker's, and a lesson grades nothing.
fn grades_the_learner(record: &Record) -> bool {
    match record.kind {
        Kind::Practice | Kind::Review | Kind::Gate | Kind::Teach | Kind::Diagnostic => true,
        Kind::Lab => record.grader != Grader::Machine,
        Kind::Appeal => true,
        _ => false,
    }
}

/// The registered session a record or note comes from, while the channel is on. Records by
/// hand, or from a session opsi did not start, come from the learner or cannot be checked.
fn channel_session(root: &Path, channel: bool, session: &str) -> Result<Option<Entry>> {
    if !channel {
        return Ok(None);
    }
    Ok(registry::read(root)?
        .into_iter()
        .find(|entry| entry.id == session))
}

/// A record that grades the learner, or files their appeal, needs a message from the
/// learner that reached its session since that session's previous such record, or since
/// the session began. A placement check grades several lessons from one set of answers, so
/// placements in a row share them.
pub fn check_record(root: &Path, channel: bool, topics: &[Topic], record: &Record) -> Result<()> {
    if !grades_the_learner(record) {
        return Ok(());
    }
    let Some(entry) = channel_session(root, channel, &record.session)? else {
        return Ok(());
    };
    let shared =
        |earlier: &Record| record.kind == Kind::Diagnostic && earlier.kind == Kind::Diagnostic;
    let previous = topics
        .iter()
        .flat_map(|topic| topic.records.iter())
        .filter(|earlier| {
            earlier.session == record.session
                && earlier.ts >= entry.started
                && grades_the_learner(earlier)
                && !shared(earlier)
        })
        .map(|earlier| earlier.ts)
        .max();
    let since = previous.unwrap_or(entry.started);
    if heard(&channel::read(root)?, &record.session, since, false) {
        return Ok(());
    }
    let after = match previous {
        Some(_) => "since your last grade",
        None => "since this session began",
    };
    bail!(
        "the learner has not answered {after}, so there is nothing of theirs to record. End \
         your turn and wait for their reply; never write or grade an answer you did not \
         receive"
    );
}

/// A misconception note quotes the learner, so it needs a message from them that reached
/// the session since its previous misconception note, or since it began.
pub fn check_misconception(
    root: &Path,
    channel: bool,
    session: &str,
    previous: Option<Time>,
) -> Result<()> {
    let Some(entry) = channel_session(root, channel, session)? else {
        return Ok(());
    };
    let since = previous
        .filter(|at| *at >= entry.started)
        .unwrap_or(entry.started);
    if heard(&channel::read(root)?, session, since, false) {
        return Ok(());
    }
    bail!(
        "the learner has said nothing to this session since its last misconception note, so \
         there are no words of theirs to note. Wait for their reply"
    );
}
