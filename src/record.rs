//! The rules a new evidence record must pass before it is appended.

use anyhow::{Result, bail};
use chrono::Duration;

use crate::appeal::{self, Bar};
use crate::clock::Time;
use crate::config::Config;
use crate::evidence::{self, Grade, Grader, Kind, Record};
use crate::graph::{self, node_key};
use crate::guard;
use crate::host;
use crate::lab::LevelLine;
use crate::note::LEARNER_ROLES;
use crate::registry::{self, Entry, Sessions};
use crate::session;
use crate::state::{self, State};
use crate::vault::{self, Topic, Vault};

/// Who is recording: the session opsi registered for the host's session this process runs
/// in, else `OPSI_SESSION` and `OPSI_ROLE`, else the learner by hand.
pub struct Source {
    pub session: String,
    pub role: Option<String>,
    /// The registered run this process belongs to.
    pub run: Option<Entry>,
    /// The host's id for the session this process runs in, registered or not.
    pub current: Option<String>,
}

impl Source {
    /// A registered session is who it was registered as: `OPSI_SESSION` and `OPSI_ROLE`
    /// name sessions opsi did not start, so inside one they may only agree with it. Outside
    /// one, the session is `OPSI_SESSION`, else the host's id for it, else "manual".
    pub fn resolve(
        opsi_session: Option<String>,
        opsi_role: Option<String>,
        current: Option<String>,
        registered: Option<&Entry>,
    ) -> Result<Source> {
        if let Some(entry) = registered {
            let other_session = opsi_session
                .as_ref()
                .filter(|session| **session != entry.id);
            let other_role = opsi_role.as_ref().filter(|role| **role != entry.role);
            if other_session.is_some() || other_role.is_some() {
                bail!(
                    "this is session {} of this vault; OPSI_SESSION and OPSI_ROLE are for \
                     sessions opsi did not start, so unset them here",
                    entry.id
                );
            }
            return Ok(Source {
                session: entry.id.clone(),
                role: Some(entry.role.clone()),
                run: Some(entry.clone()),
                current,
            });
        }
        check_role_name(opsi_role.as_deref())?;
        let session = match (opsi_session, &current) {
            (Some(session), _) => session,
            (None, Some(id)) => id.clone(),
            (None, None) => MANUAL_SESSION.to_string(),
        };
        Ok(Source {
            session,
            role: opsi_role,
            run: None,
            current,
        })
    }
}

pub struct Request {
    pub topic: String,
    pub node: String,
    pub kind: Kind,
    pub grade: Option<Grade>,
    pub level: Option<u8>,
    pub assisted: bool,
    pub grader: Option<Grader>,
    pub question: Option<String>,
    pub note: Option<String>,
}

/// The grader of a record written by hand. Only `opsi check` writes `machine`.
pub fn default_grader(kind: Kind) -> Grader {
    match kind {
        Kind::Review | Kind::Gate | Kind::Teach => Grader::Examiner,
        Kind::Override | Kind::Appeal => Grader::Learner,
        Kind::Diagnostic | Kind::Ruling | Kind::Strike => Grader::Dean,
        Kind::Lesson | Kind::Practice | Kind::Lab => Grader::Tutor,
    }
}

/// The kinds each known role records. Builders and scouts record none.
fn role_kinds(role: &str) -> Option<&'static [Kind]> {
    let kinds: &'static [Kind] = match role {
        "dean" => &[Kind::Diagnostic],
        "tutor" => &[Kind::Lesson, Kind::Practice, Kind::Lab],
        "examiner" => &[Kind::Review, Kind::Gate, Kind::Teach],
        "builder" | "scout" => &[],
        _ => return None,
    };
    Some(kinds)
}

/// Who records a kind, for the refusal that sends it there.
fn kind_owner(kind: Kind, topic: &str, node: &str) -> String {
    match kind {
        Kind::Diagnostic => "the dean, in a placement check".to_string(),
        Kind::Lesson | Kind::Practice | Kind::Lab => {
            format!("a tutor: `opsi start tutor {topic} {node}`")
        }
        Kind::Review | Kind::Gate | Kind::Teach => "an examiner, since whoever taught a \
                                                    lesson does not examine it: \
                                                    `opsi start examiner`"
            .to_string(),
        Kind::Override => "the learner, by hand".to_string(),
        Kind::Appeal => "the dean, a tutor or an examiner: `opsi appeal`".to_string(),
        Kind::Ruling => "the dean: `opsi rule`".to_string(),
        Kind::Strike => "the dean: `opsi strike`".to_string(),
    }
}

/// Refuses a role no session has, such as a misspelt `OPSI_ROLE`. No role, as by hand, is
/// fine.
pub fn check_role_name(role: Option<&str>) -> Result<()> {
    if let Some(role) = role
        && role_kinds(role).is_none()
    {
        bail!("unknown OPSI_ROLE {role:?}; the roles are dean, tutor, examiner, builder and scout");
    }
    Ok(())
}

fn check_role(record: &Record, topic: &str) -> Result<()> {
    let Some(role) = record.role.as_deref() else {
        return Ok(());
    };
    let Some(kinds) = role_kinds(role) else {
        return check_role_name(Some(role));
    };
    if kinds.contains(&record.kind) {
        return Ok(());
    }
    let mut names = Vec::new();
    for kind in kinds {
        names.push(kind.name());
    }
    let allowed = if role == "tutor" {
        "lesson, practice, lab and cold review".to_string()
    } else {
        match names.as_slice() {
            [] => "notes, not evidence".to_string(),
            [one] => one.to_string(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    };
    bail!(
        "a {role} records only {allowed}; `{}` comes from {}",
        record.kind.name(),
        kind_owner(record.kind, topic, &record.node)
    );
}

/// Maximum number of one-hop foundations a lesson tutor may check cold in one run.
pub const MAX_TUTOR_FOUNDATION_CHECKS: usize = 3;

pub fn build(request: Request, source: &Source, now: Time) -> Record {
    let grader = match request.grader {
        Some(grader) => grader,
        None if request.kind == Kind::Review && source.role.as_deref() == Some("tutor") => {
            Grader::Tutor
        }
        None => default_grader(request.kind),
    };
    Record {
        ts: now,
        node: request.node,
        kind: request.kind,
        grade: request.grade,
        level: request.level,
        assisted: request.assisted,
        grader,
        session: source.session.clone(),
        role: source.role.clone(),
        question: request.question,
        note: request.note,
        of: None,
        ruling: None,
        struck: None,
        message: None,
        since: None,
        until: None,
        run: source.run.as_ref().map(|run| run.started),
    }
}

pub const MANUAL_SESSION: &str = "manual";

/// Checks `record` for `topic` against the state the logs give before it. `run` is
/// the registered run recording it, when run inside one: a host reuses ids, so only
/// records of the session from then on are the same session's. Returns notes for the
/// learner about checks that could not run.
pub fn validate(
    topics: &[Topic],
    state: &State,
    config: &Config,
    topic: &str,
    record: &Record,
    run: Option<&Entry>,
) -> Result<Vec<String>> {
    let run_start = run.map(|run| run.started);
    let same_session = |earlier: &Record| {
        earlier.session == record.session
            && match (earlier.run, run_start) {
                (Some(run), Some(start)) => run == start,
                (_, start) => start.is_none_or(|start| earlier.ts >= start),
            }
    };
    let mut notes = Vec::new();
    let Some(topic_data) = topics.iter().find(|t| t.name == topic) else {
        bail!("no subject {topic:?} in this vault; `opsi map` lists the subjects");
    };
    if topic_data.graph.node(&record.node).is_none() {
        bail!(
            "subject {topic} has no lesson {:?}; `opsi map {topic}` lists its lessons",
            record.node
        );
    }
    check_shape(record)?;
    check_role_name(record.role.as_deref())?;
    let key = node_key(topic, &record.node);
    match record.kind {
        Kind::Appeal => return check_appeal(&topic_data.records, &key, record).map(|_| notes),
        Kind::Ruling => {
            return check_ruling(&topic_data.records, &key, record, &same_session).map(|_| notes);
        }
        kind if kind.is_exam() => {
            // An appeal and its ruling name a result by its time, so it must be the only
            // one of the lesson at that time in the whole log, struck and void lines too.
            let taken = topic_data.log.iter().any(|other| {
                other.kind.is_exam() && other.node == record.node && other.ts == record.ts
            });
            if taken {
                bail!(
                    "{key} already has a result at {}; two results of one lesson cannot share a \
                     time, so record it again a second later",
                    when(record.ts, record.ts)
                );
            }
            if let Some(open) = appeal::open_on(&topic_data.records, &record.node) {
                bail!(
                    "{key} is under appeal against its {} of {}; the dean rules on it before it \
                     is examined again",
                    open.of.kind.word(),
                    when(open.of.ts, record.ts)
                );
            }
        }
        _ => {}
    }

    if record.role.as_deref() == Some("tutor") {
        if matches!(record.kind, Kind::Review | Kind::Lesson | Kind::Practice)
            && record.grader != Grader::Tutor
        {
            bail!(
                "a tutor records {} as grader `tutor`, not `{}`",
                record.kind.name(),
                record.grader.name()
            );
        }
        if record.kind == Kind::Lab && !matches!(record.grader, Grader::Tutor | Grader::Machine) {
            bail!(
                "a tutor records lab as grader `tutor` or `machine`, not `{}`",
                record.grader.name()
            );
        }
    }
    if record.role.as_deref() == Some("tutor") && record.kind == Kind::Review {
        check_tutor_review(topics, state, topic, record, run, &same_session)?;
    } else {
        check_role(record, topic)?;
    }
    let kind = record.kind.word();
    if record.kind == Kind::Practice && record.question.as_deref().unwrap_or("").trim().is_empty() {
        bail!(
            "a practice record needs --question \"<the question, short>\": the question text is \
             what tells one task from another, and only different tasks count toward level 3"
        );
    }
    if record.kind.is_exam() && record.assisted {
        let miss = if record.kind == Kind::Review {
            "again"
        } else {
            "fail"
        };
        bail!(
            "{} cannot be assisted. If the learner needed help, record the grade `{miss}` without --assisted",
            article(kind)
        );
    }
    let separate_session = matches!(record.kind, Kind::Gate | Kind::Teach)
        || (record.kind == Kind::Review && !state::is_tutor_review(record));
    if separate_session && record.session == MANUAL_SESSION {
        notes.push(format!(
            "session is \"{MANUAL_SESSION}\", so the {kind} was accepted without a session check"
        ));
    } else if separate_session {
        for earlier in &topic_data.records {
            let taught_here = matches!(earlier.kind, Kind::Lesson | Kind::Practice | Kind::Lab);
            if taught_here && earlier.node == record.node && same_session(earlier) {
                bail!(
                    "session {} taught {} (a {} record), so it cannot also record its {kind}. \
                     Run the {kind} from a fresh examiner session",
                    record.session,
                    record.node,
                    earlier.kind.word()
                );
            }
        }
    }

    let node = state.node(&key);
    let level = state.level(&key);
    let gap = Duration::hours(i64::from(config.gate_min_gap_hours));
    let tutor_hold = node
        .and_then(|n| n.last_tutored_at)
        .map(|ts| (ts, ts + gap));
    match record.kind {
        Kind::Gate => {
            let graph_node = topic_data.graph.node(&record.node);
            if let Some(cap) = graph_node.filter(|n| n.capstone) {
                if level < 3 {
                    let how = if cap.check_cmd.is_some() {
                        "its check passes without help"
                    } else {
                        "one unassisted practice pass stands"
                    };
                    bail!(
                        "{key} is a part project at level {level}; its walkthrough opens at \
                         level 3, once {how}"
                    );
                }
                let unfinished: Vec<&str> = topic_data
                    .graph
                    .module_nodes(&cap.module)
                    .into_iter()
                    .filter(|other| {
                        other.id != cap.id && state.level(&node_key(topic, &other.id)) < 3
                    })
                    .map(|other| other.id.as_str())
                    .collect();
                if !unfinished.is_empty() {
                    bail!(
                        "{key} is a part project and waits until its part's lessons are worked \
                         through (still open: {})",
                        unfinished.join(", ")
                    );
                }
                if let Some(opens) = node.and_then(|n| n.gate_opens)
                    && record.ts < opens
                {
                    bail!(
                        "{key} opens {} hours after the last sitting, at {}. Spend the time on \
                         another lesson or build",
                        config.gate_min_gap_hours,
                        opens
                            .with_timezone(record.ts.offset())
                            .format("%Y-%m-%d %H:%M")
                    );
                }
                if let Some((tutored_at, hold_at)) = tutor_hold
                    && record.ts < hold_at
                {
                    bail!(
                        "a tutor went over {key} at {}; its walkthrough opens {} hours later, at \
                         {}. Spend the time on review or another lesson",
                        tutored_at
                            .with_timezone(record.ts.offset())
                            .format("%Y-%m-%d %H:%M"),
                        config.gate_min_gap_hours,
                        hold_at
                            .with_timezone(record.ts.offset())
                            .format("%Y-%m-%d %H:%M")
                    );
                }
            } else {
                if level < 3 {
                    bail!(
                        "{key} is at level {level}; an exam needs level 3. Keep practising until \
                         three new tasks are passed unassisted, each at its first answer"
                    );
                }
                if let Some((tutored_at, hold_at)) = tutor_hold
                    && record.ts < hold_at
                    && node
                        .and_then(|n| n.progress.reached_3_at)
                        .is_none_or(|reached| tutored_at >= reached)
                {
                    bail!(
                        "a tutor went over {key} at {}; its exam opens {} hours later, at {}. \
                         Spend the time on review or another lesson",
                        tutored_at
                            .with_timezone(record.ts.offset())
                            .format("%Y-%m-%d %H:%M"),
                        config.gate_min_gap_hours,
                        hold_at
                            .with_timezone(record.ts.offset())
                            .format("%Y-%m-%d %H:%M")
                    );
                }
                if let Some(reached) = node.and_then(|n| n.progress.reached_3_at) {
                    let ready_at = reached + gap;
                    if record.ts < ready_at {
                        bail!(
                            "{key} reached level 3 at {}; its exam opens {} hours later, at {}. \
                             Spend the time on review or another lesson",
                            reached
                                .with_timezone(record.ts.offset())
                                .format("%Y-%m-%d %H:%M"),
                            config.gate_min_gap_hours,
                            ready_at
                                .with_timezone(record.ts.offset())
                                .format("%Y-%m-%d %H:%M")
                        );
                    }
                }
            }
        }
        Kind::Review => {
            if node.and_then(|n| n.card.as_ref()).is_none() {
                bail!(
                    "{key} has no review card yet; a card starts when the lesson reaches level 3. \
                     Record practice instead"
                );
            }
            if let Some((tutored_at, hold_at)) = tutor_hold
                && record.ts < hold_at
            {
                bail!(
                    "a tutor went over {key} at {}; its review opens {} hours later, at {}. \
                     Spend the time on review or another lesson",
                    tutored_at
                        .with_timezone(record.ts.offset())
                        .format("%Y-%m-%d %H:%M"),
                    config.gate_min_gap_hours,
                    hold_at
                        .with_timezone(record.ts.offset())
                        .format("%Y-%m-%d %H:%M")
                );
            }
            let capstone_confirmed = topic_data
                .graph
                .node(&record.node)
                .filter(|graph_node| !graph_node.capstone)
                .and_then(|graph_node| topic_data.graph.module_capstone(&graph_node.module))
                .is_some_and(|cap| state.level(&node_key(topic, &cap.id)) >= 4);
            if !state::is_tutor_review(record)
                && level == 3
                && capstone_confirmed
                && let Some(missed_at) = node.and_then(|n| n.last_miss_at)
            {
                let hold_at = missed_at + gap;
                if record.ts < hold_at {
                    bail!(
                        "{key} missed a check at {}; its confirming check opens {} hours later, \
                         at {}. Spend the time on review or another lesson",
                        missed_at
                            .with_timezone(record.ts.offset())
                            .format("%Y-%m-%d %H:%M"),
                        config.gate_min_gap_hours,
                        hold_at
                            .with_timezone(record.ts.offset())
                            .format("%Y-%m-%d %H:%M")
                    );
                }
            }
        }
        Kind::Teach => {
            if level < 4 {
                bail!("{key} is at level {level}; a teach-back needs level 4, after its exam");
            }
            if let Some((tutored_at, hold_at)) = tutor_hold
                && record.ts < hold_at
            {
                bail!(
                    "a tutor went over {key} at {}; its teach-back opens {} hours later, at {}. \
                     Spend the time on review or another lesson",
                    tutored_at
                        .with_timezone(record.ts.offset())
                        .format("%Y-%m-%d %H:%M"),
                    config.gate_min_gap_hours,
                    hold_at
                        .with_timezone(record.ts.offset())
                        .format("%Y-%m-%d %H:%M")
                );
            }
        }
        _ => {}
    }
    Ok(notes)
}

/// A tutor opened on a lesson may record cold `review` checks on up to three non-provisional
/// one-hop foundations before teaching (`lesson`, `practice` or `lab`) in the run, or a cold
/// `review good` on its own lesson when already at level 3 or above before teaching it. A
/// subject-scoped review tutor or a tutor outside `hc` (`OPSI_ROLE=tutor` with `OPSI_SESSION`)
/// may record cold `review` checks on any non-provisional card-bearing lesson once per node
/// per sitting, before teaching that node.
fn check_tutor_review(
    topics: &[Topic],
    state: &State,
    topic: &str,
    record: &Record,
    run: Option<&Entry>,
    same_session: &dyn Fn(&Record) -> bool,
) -> Result<()> {
    let key = node_key(topic, &record.node);
    if state
        .node(&key)
        .is_some_and(|node| node.progress.provisional)
    {
        bail!("{key} is an unconfirmed placement, so only an examiner confirms or reviews it");
    }
    if state.level(&key) < 3 {
        bail!(
            "{key} is at level {}; only a lesson already worked through takes a cold review",
            state.level(&key)
        );
    }
    let check_node_order = || -> Result<()> {
        if let Some(topic_data) = topics.iter().find(|t| t.name == topic) {
            for earlier in &topic_data.records {
                if !same_session(earlier) || earlier.node != record.node {
                    continue;
                }
                if earlier.kind == Kind::Review {
                    bail!("{key} was already checked in this sitting");
                }
                if matches!(earlier.kind, Kind::Lesson | Kind::Practice | Kind::Lab) {
                    bail!(
                        "a cold review of {key} comes before lesson, practice or lab on it in \
                         this sitting"
                    );
                }
            }
        }
        Ok(())
    };
    let Some(run) = run.filter(|entry| entry.role == "tutor") else {
        if record.session == MANUAL_SESSION {
            bail!("set OPSI_SESSION to record a tutor's cold review outside hc");
        }
        return check_node_order();
    };
    let Some(run_topic) = run.topic.as_deref() else {
        return check_node_order();
    };
    if let Some(lesson_id) = run.node.as_deref() {
        let own = node_key(run_topic, lesson_id);
        if key == own {
            if record.grade != Some(Grade::Good) {
                bail!(
                    "a tutor on {own} records only cold `review good` on it; if the learner \
                     missed it, teach it with `lesson`"
                );
            }
            return check_node_order();
        }
        let is_foundation = topics
            .iter()
            .find(|t| t.name == run_topic)
            .and_then(|t| t.graph.node(lesson_id))
            .is_some_and(|node| {
                graph::foundations(run_topic, node)
                    .iter()
                    .any(|f| f.key == key)
            });
        if !is_foundation {
            bail!(
                "a tutor on {own} records a cold review only on its one-hop foundations \
                 (requires, or covers 0.4 and up); {key} is not one"
            );
        }
        let mut reviews_in_run = 0usize;
        for candidate in topics {
            for earlier in &candidate.records {
                if !same_session(earlier) {
                    continue;
                }
                if matches!(earlier.kind, Kind::Lesson | Kind::Practice | Kind::Lab) {
                    bail!(
                        "a tutor's cold foundation check comes before lesson, practice or lab in \
                         the sitting"
                    );
                }
                if earlier.kind == Kind::Review {
                    if candidate.name == topic && earlier.node == record.node {
                        bail!("{key} was already checked in this sitting");
                    }
                    if !(candidate.name == run_topic && earlier.node == lesson_id) {
                        reviews_in_run += 1;
                    }
                }
            }
        }
        if reviews_in_run >= MAX_TUTOR_FOUNDATION_CHECKS {
            bail!(
                "a tutor on a lesson records at most {MAX_TUTOR_FOUNDATION_CHECKS} foundation \
                 checks per sitting"
            );
        }
    } else {
        if topic != run_topic {
            bail!("this review tutor is opened on {run_topic}, not {topic}");
        }
        check_node_order()?;
    }
    Ok(())
}

/// A tutor opsi started teaches one lesson, so it records the lesson, practice and labs
/// only there.
pub fn check_own_lesson(run: &Entry, topic: &str, record: &Record) -> Result<()> {
    let taught = matches!(record.kind, Kind::Lesson | Kind::Practice | Kind::Lab);
    if run.role != "tutor" || !taught {
        return Ok(());
    }
    let own_topic = run.topic.as_deref() == Some(topic);
    let own_node = run.node.as_deref().is_none_or(|node| node == record.node);
    if own_topic && own_node {
        return Ok(());
    }
    let place = match (&run.topic, &run.node) {
        (Some(topic), Some(node)) => format!("{topic}/{node}"),
        (Some(topic), None) => topic.clone(),
        _ => "no subject".to_string(),
    };
    bail!(
        "this tutor teaches {place}, so it records {} only there; another lesson goes to its \
         own tutor: `opsi start tutor {topic} {}`",
        article(record.kind.word()),
        record.node
    );
}

/// A record the rules turn away, as against one that could not be read or written.
#[derive(Debug)]
pub struct Refusal(String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

fn refused(err: anyhow::Error) -> anyhow::Error {
    Refusal(format!("{err:#}")).into()
}

/// An unassisted practice or lab from anyone but the tutor open for the lesson. Only that
/// tutor knows whether it helped, so only it records them.
#[derive(Debug)]
pub struct TutorOpen {
    /// The tutor's session name.
    pub tutor: String,
    /// The lesson, as a `topic/id` key.
    pub key: String,
    /// Why opsi could not ask the host whether the tutor is still open, when it could not.
    pub unlisted: Option<String>,
}

impl std::fmt::Display for TutorOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{} is open for {} and records its practice and labs, since only it knows whether \
             it helped. Tell it what you did, or add --assisted to record it as helped; \
             `opsi sessions` shows where it is.",
            self.tutor, self.key
        )?;
        if let Some(reason) = &self.unlisted {
            write!(
                f,
                " opsi counts it as open because it cannot list the open sessions: {reason}."
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for TutorOpen {}

/// The tutor that keeps `record` from the log, if one does. A registered tutor counts as
/// open unless the host lists the open sessions without it: a record held back can still
/// be made, an unassisted pass made in error cannot be taken back.
fn tutor_open(
    vault: &Vault,
    topic: &str,
    record: &Record,
    run: Option<&Entry>,
) -> Result<Option<TutorOpen>> {
    if record.assisted || !matches!(record.kind, Kind::Practice | Kind::Lab) {
        return Ok(None);
    }
    let mut others = registry::read(&vault.root)?;
    others.retain(|entry| run != Some(entry));
    let Some(registered) = session::teaching(&others, topic, &record.node) else {
        return Ok(None);
    };
    let held = |entry: &Entry, unlisted: Option<String>| TutorOpen {
        tutor: entry.name.clone(),
        key: node_key(topic, &record.node),
        unlisted,
    };
    let Some(host) = host::find() else {
        return Ok(Some(held(registered, Some(host::MISSING.to_string()))));
    };
    match Sessions::load(&vault.root, host.as_ref()) {
        Ok(sessions) => {
            let mut open = sessions.entries;
            open.retain(|entry| run != Some(entry));
            let teaching = session::teaching(&open, topic, &record.node);
            Ok(teaching.map(|entry| held(entry, None)))
        }
        Err(err) => Ok(Some(held(registered, Some(err.root_cause().to_string())))),
    }
}

/// A record's time as the learner reads it, in the offset of `now`.
pub fn when(ts: Time, now: Time) -> String {
    ts.with_timezone(now.offset())
        .format("%a %Y-%m-%d %H:%M")
        .to_string()
}

/// An appeal contests the node's latest exam, review or teach-back, once, and comes from a
/// session that talks to the learner, or from the learner by hand.
fn check_appeal(records: &[Record], key: &str, record: &Record) -> Result<()> {
    if let Some(role) = record.role.as_deref()
        && !LEARNER_ROLES.contains(&role)
    {
        bail!(
            "a {role} works without the learner, so it files no appeal; the dean, a tutor or \
             an examiner files the learner's"
        );
    }
    if record.note.as_deref().unwrap_or("").trim().is_empty() {
        bail!("an appeal needs the learner's objection, in their words");
    }
    let Some(latest) = appeal::latest_exam(records, &record.node) else {
        bail!("{key} has no exam, review or teach-back to appeal");
    };
    if record.of != Some(latest.ts) {
        bail!(
            "an appeal contests {key}'s latest result, its {} of {}",
            latest.kind.word(),
            when(latest.ts, record.ts)
        );
    }
    let same_time = records
        .iter()
        .filter(|other| other.kind.is_exam() && other.node == record.node && other.ts == latest.ts)
        .count();
    if same_time > 1 {
        bail!(
            "{key} has two results at {}, so an appeal cannot tell them apart",
            latest.ts
        );
    }
    let result = format!(
        "{key}'s {} of {}",
        latest.kind.word(),
        when(latest.ts, record.ts)
    );
    match appeal::bar(records, latest) {
        None => Ok(()),
        Some(Bar::Passed) => {
            bail!("{result} passed; only a result that did not pass can be appealed")
        }
        Some(Bar::Appealed(None)) => {
            bail!("{result} is under appeal already; the dean rules on it")
        }
        Some(Bar::Appealed(Some(outcome))) => bail!(
            "{result} was ruled on ({}) and cannot be appealed again",
            outcome.word()
        ),
        Some(Bar::NotLatest) => bail!("an appeal contests {key}'s latest result"),
    }
}

/// A ruling comes from the dean, on the node's open appeal, with a reason, and never from
/// the session that gave the grade.
fn check_ruling(
    records: &[Record],
    key: &str,
    record: &Record,
    same_session: &dyn Fn(&Record) -> bool,
) -> Result<()> {
    if record.role.as_deref() != Some("dean") {
        bail!("only the dean rules on an appeal");
    }
    let Some(open) = appeal::open_on(records, &record.node) else {
        bail!("{key} has no open appeal to rule on");
    };
    if record.of != Some(open.of.ts) {
        bail!(
            "the open appeal on {key} concerns its {} of {}",
            open.of.kind.word(),
            when(open.of.ts, record.ts)
        );
    }
    if record.ruling.is_none() {
        bail!("a ruling is upheld, regraded or set-aside");
    }
    if same_session(open.of) {
        bail!(
            "session {} graded it, so it cannot rule on the appeal; a dean session that did \
             not grade it rules",
            record.session
        );
    }
    if record.note.as_deref().unwrap_or("").trim().is_empty() {
        bail!("a ruling needs --reason, which the learner is told");
    }
    Ok(())
}

/// "an exam", "a review": the word with its article.
fn article(word: &str) -> String {
    let vowel = word.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {word}", if vowel { "an" } else { "a" })
}

/// The grade and level a kind takes.
fn check_shape(record: &Record) -> Result<()> {
    let kind = record.kind.name();
    let takes_grade = !matches!(
        record.kind,
        Kind::Lesson
            | Kind::Override
            | Kind::Diagnostic
            | Kind::Appeal
            | Kind::Ruling
            | Kind::Strike
    );
    match (takes_grade, record.grade) {
        (false, Some(_)) => bail!("a {kind} takes no grade"),
        (true, None) if record.kind == Kind::Review => {
            bail!("a review takes good or again (pass or fail)")
        }
        (true, None) => bail!("a {kind} needs a grade: again, hard, good or easy"),
        (true, Some(grade))
            if record.kind == Kind::Review && !matches!(grade, Grade::Good | Grade::Again) =>
        {
            bail!(
                "a review takes good or again, not {}: reviews are pass or miss",
                grade.name()
            )
        }
        _ => {}
    }
    let highest = match record.kind {
        Kind::Diagnostic => Some(4),
        Kind::Override => Some(5),
        _ => None,
    };
    let word = record.kind.word();
    match (record.level, highest) {
        (Some(_), None) => {
            bail!("only a diagnostic or override takes --level; a {kind} earns its level")
        }
        (None, Some(highest)) => bail!("{} needs --level 0-{highest}", article(word)),
        (Some(level), Some(highest)) if level > highest => {
            let reason = match record.kind {
                Kind::Diagnostic => {
                    "; level 5 is earned by a teach-back and a review 30 days after an exam"
                }
                _ => "",
            };
            bail!("{} takes --level 0-{highest}{reason}", article(word))
        }
        _ => {}
    }
    let can_be_assisted = matches!(record.kind, Kind::Practice | Kind::Lab);
    if record.assisted && !can_be_assisted && !record.kind.is_exam() {
        bail!("--assisted applies to practice and lab");
    }
    if record.kind == Kind::Override && record.note.as_deref().unwrap_or("").trim().is_empty() {
        bail!("an override needs --note saying why");
    }
    Ok(())
}

/// What the learner sees after a record is appended.
pub struct Outcome {
    pub key: String,
    /// The node's level just before the record and just after it.
    pub level_before: u8,
    pub level_after: u8,
    pub provisional: bool,
    pub next_review: Option<Time>,
    /// After a practice or lab record that leaves the node below level 3, how many more new
    /// tasks passed unassisted would earn it, if none is missed.
    pub passes_to_3: Option<u8>,
    /// The record is such a practice or lab pass, and its task was answered before, so it
    /// adds nothing toward level 3.
    pub answered_before: bool,
    pub notes: Vec<String>,
    /// Problems after the append, which leave the record counted.
    pub warnings: Vec<String>,
    /// Every topic as the record left it, read once for what follows the record.
    pub topics: Vec<Topic>,
    /// The message log, when the record was checked against it.
    pub messages: Option<Vec<crate::channel::Message>>,
}

impl Outcome {
    /// What opsi prints for the record: how the node's level moved, in numbers and in the
    /// learner's words, whether it is a placement not yet confirmed, and its next review.
    pub fn line(&self) -> String {
        let (before, after) = (self.level_before, self.level_after);
        let before_words = state::level_words(before);
        let after_words = state::level_words(after);
        let mut line = if before == after {
            format!("{}: stays at level {after} ({after_words})", self.key)
        } else if before_words == after_words {
            format!("{}: level {before} to {after} ({after_words})", self.key)
        } else {
            format!(
                "{}: level {before} to {after} ({before_words} to {after_words})",
                self.key
            )
        };
        if self.provisional {
            line.push_str(", placed, unconfirmed");
        }
        match self.next_review {
            Some(due) => line.push_str(&format!(", next review {}", due.format("%Y-%m-%d"))),
            None => line.push_str(", no review scheduled yet"),
        }
        let more = match self.passes_shown() {
            Some(1) => Some("one more new task passed without help earns"),
            Some(2) => Some("two more new tasks passed without help earn"),
            Some(3) => Some("three more new tasks passed without help earn"),
            _ => None,
        };
        if more.is_some() && self.answered_before {
            line.push_str(
                "; this task was answered before, so its pass adds nothing toward level 3",
            );
        }
        if let Some(more) = more {
            line.push_str(&format!("; {more} level 3, if none is missed"));
        }
        line
    }

    /// The passes to level 3 that the level line names, if it names them.
    fn passes_shown(&self) -> Option<u8> {
        self.passes_to_3.filter(|passes| (1..=3).contains(passes))
    }

    /// The level line as data, for `--json`.
    pub fn level_line(&self) -> LevelLine {
        let passes_to_3 = self.passes_shown();
        LevelLine {
            level_before: self.level_before,
            level_after: self.level_after,
            provisional: self.provisional,
            next_review: self.next_review,
            passes_to_3,
            answered_before: passes_to_3.map(|_| self.answered_before),
        }
    }
}

/// Validates and appends under the vault's log lock, so validation sees the log it appends
/// to. Then rewrites the state file; failing that is only a warning, since the record is in.
/// Checks and appends `record`, from the registered run `run` if it comes from one. With
/// the learner channel on, a record that rests on the learner names the message it rests on.
/// A record the rules turn away fails with a `Refusal`, or a `TutorOpen`.
pub fn append(
    vault: &Vault,
    topic: &str,
    record: &Record,
    now: Time,
    run: Option<&Entry>,
) -> Result<Outcome> {
    let mut warnings = Vec::new();
    let mut record = record.clone();
    let lock = vault::lock(&vault.root, "log")?;
    let mut topics = vault.load_topics()?;
    let before = state::derive(&topics, &vault.config, now);
    let notes = validate(&topics, &before, &vault.config, topic, &record, run).map_err(refused)?;
    let mut messages = None;
    if let Some(run) = run {
        check_own_lesson(run, topic, &record).map_err(refused)?;
        if vault.config.learner.channel {
            let read = crate::channel::read(&vault.root)?;
            let has_card = before
                .node(&node_key(topic, &record.node))
                .is_some_and(|n| n.card.is_some());
            record.message = guard::check_record(&read, &topics, topic, &record, run, has_card)
                .map_err(refused)?;
            messages = Some(read);
        }
    }
    // Under the lock, so a tutor that opens after this record cannot have helped with it.
    if let Some(open) = tutor_open(vault, topic, &record, run)? {
        return Err(open.into());
    }
    let log = vault.root.join(topic).join("log.jsonl");
    if let Some(repaired) = evidence::append(&log, &record)? {
        warnings.push(repaired);
    }
    drop(lock);

    if let Some(appended) = topics.iter_mut().find(|t| t.name == topic) {
        appended.records.push(record.clone());
        appended.log.push(record.clone());
    }
    let after = state::derive(&topics, &vault.config, now);
    if let Err(err) = crate::render::write_state(vault, &topics, &after, now) {
        warnings.push(format!(
            "could not write {}: {err:#}. The record is in; the next command rewrites the state",
            vault.state_path().display()
        ));
    }
    let key = node_key(topic, &record.node);
    let node = after.node(&key);
    let is_capstone = topics
        .iter()
        .find(|t| t.name == topic)
        .and_then(|t| t.graph.node(&record.node))
        .is_some_and(|n| n.capstone);
    let graded = matches!(record.kind, Kind::Practice | Kind::Lab);
    let passes_to_3 = node
        .filter(|node| graded && !is_capstone && node.level < 3)
        .map(|node| node.progress.passes_to_3());
    let answered_before = !is_capstone
        && before
            .node(&key)
            .is_some_and(|node| graded && node.progress.answered_before(&record));
    Ok(Outcome {
        level_before: before.level(&key),
        level_after: after.level(&key),
        provisional: node.is_some_and(|n| n.progress.provisional),
        next_review: node
            .and_then(|n| n.card.as_ref())
            .map(|card| card.opens(*now.offset())),
        passes_to_3,
        answered_before,
        key,
        notes,
        warnings,
        topics,
        messages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use chrono::DateTime;

    const GRAPH: &str = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
"#;

    fn at(day: u32, hour: u32) -> Time {
        let text = format!("2026-11-{day:02}T{hour:02}:00:00+00:00");
        DateTime::parse_from_rfc3339(&text).unwrap()
    }

    fn rec(ts: Time, kind: Kind, grade: Option<Grade>, session: &str) -> Record {
        Record {
            ts,
            node: "a".to_string(),
            kind,
            grade,
            level: None,
            assisted: false,
            grader: default_grader(kind),
            session: session.to_string(),
            role: None,
            question: None,
            note: None,
            of: None,
            ruling: None,
            struck: None,
            message: None,
            since: None,
            until: None,
            run: None,
        }
    }

    fn practice(day: u32, hour: u32) -> Record {
        let mut record = rec(at(day, hour), Kind::Practice, Some(Grade::Good), "tutor-1");
        record.question = Some(format!("question {day}-{hour}"));
        record
    }

    fn level_3_on_day_1() -> Vec<Record> {
        vec![practice(1, 9), practice(1, 10), practice(1, 11)]
    }

    fn check(records: Vec<Record>, record: &Record) -> Result<Vec<String>> {
        let topic = Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::from("t"),
            graph: toml::from_str::<Graph>(GRAPH).unwrap(),
            log: records.clone(),
            records,
        };
        let config = Config::default();
        let topics = vec![topic];
        let state = state::derive(&topics, &config, record.ts);
        validate(&topics, &state, &config, "t", record, None)
    }

    fn refusal(records: Vec<Record>, record: &Record) -> String {
        format!("{:#}", check(records, record).unwrap_err())
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn a_registered_session_is_who_it_was_registered_as() {
        let registered = Entry {
            id: "t7".to_string(),
            host: "fake".to_string(),
            name: "opsi-examiner-rust".to_string(),
            role: "examiner".to_string(),
            topic: Some("rust".to_string()),
            node: None,
            started: at(1, 9),
            instance: None,
            claimed: false,
        };
        let refused = Source::resolve(some("s1"), None, some("t7"), Some(&registered));
        let error = refused.err().unwrap().to_string();
        assert!(
            error.contains("this is session t7 of this vault"),
            "{error}"
        );
        assert!(Source::resolve(None, some("tutor"), some("t7"), Some(&registered)).is_err());

        let agreeing = Source::resolve(some("t7"), some("examiner"), some("t7"), Some(&registered));
        let source = agreeing.unwrap();
        assert_eq!(source.session, "t7");
        assert_eq!(source.role.as_deref(), Some("examiner"));
        assert_eq!(source.run, Some(registered));

        let source = Source::resolve(some("s1"), some("tutor"), some("t8"), None).unwrap();
        assert_eq!(source.session, "s1");
        assert_eq!(source.role.as_deref(), Some("tutor"));

        let source = Source::resolve(None, None, some("t8"), None).unwrap();
        assert_eq!(source.session, "t8");
        assert_eq!(source.role, None);

        let source = Source::resolve(None, None, None, None).unwrap();
        assert_eq!(source.session, MANUAL_SESSION);
        assert_eq!(source.role, None);
        assert!(Source::resolve(None, some("tuter"), None, None).is_err());
    }

    #[test]
    fn rule_1_unknown_topic_node_and_bad_shapes() {
        let ok = rec(at(1, 9), Kind::Lesson, None, "s");
        assert!(check(Vec::new(), &ok).is_ok());

        let topic = Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::from("t"),
            graph: toml::from_str::<Graph>(GRAPH).unwrap(),
            records: Vec::new(),
            log: Vec::new(),
        };
        let config = Config::default();
        let topics = vec![topic];
        let state = state::derive(&topics, &config, at(1, 9));
        assert!(validate(&topics, &state, &config, "nope", &ok, None).is_err());

        let mut unknown = ok.clone();
        unknown.node = "zz".to_string();
        assert!(refusal(Vec::new(), &unknown).contains("has no lesson"));

        let graded_lesson = rec(at(1, 9), Kind::Lesson, Some(Grade::Good), "s");
        assert!(refusal(Vec::new(), &graded_lesson).contains("takes no grade"));
        let ungraded = rec(at(1, 9), Kind::Practice, None, "s");
        assert!(refusal(Vec::new(), &ungraded).contains("needs a grade"));
        let diagnostic = rec(at(1, 9), Kind::Diagnostic, None, "s");
        assert!(refusal(Vec::new(), &diagnostic).contains("needs --level"));
        let mut graded_diagnostic = rec(at(1, 9), Kind::Diagnostic, Some(Grade::Good), "s");
        graded_diagnostic.level = Some(2);
        assert!(refusal(Vec::new(), &graded_diagnostic).contains("takes no grade"));
        let mut leveled = practice(1, 9);
        leveled.level = Some(3);
        assert!(refusal(Vec::new(), &leveled).contains("only a diagnostic"));
        let mut placed = diagnostic.clone();
        placed.level = Some(2);
        assert!(check(Vec::new(), &placed).is_ok());
        placed.level = Some(6);
        assert!(refusal(Vec::new(), &placed).contains("0-4"));
        let mut override_record = rec(at(1, 9), Kind::Override, None, "s");
        override_record.level = Some(3);
        assert!(refusal(Vec::new(), &override_record).contains("--note"));
        override_record.note = Some("I know this".to_string());
        assert!(check(Vec::new(), &override_record).is_ok());
    }

    #[test]
    fn rule_2_tutor_cannot_examine() {
        let mut gate = rec(at(5, 9), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(check(level_3_on_day_1(), &gate).is_ok());
        gate.role = Some("tutor".to_string());
        assert!(refusal(level_3_on_day_1(), &gate).contains(
            "a tutor records only lesson, practice, lab and cold review; `gate` comes from an \
             examiner"
        ));
        let mut review = rec(at(5, 9), Kind::Review, Some(Grade::Good), "exam-1");
        review.role = Some("tutor".to_string());
        assert!(
            refusal(level_3_on_day_1(), &review)
                .contains("a tutor records review as grader `tutor`, not `examiner`")
        );
        let mut lesson = rec(at(5, 9), Kind::Lesson, None, "exam-1");
        lesson.role = Some("tutor".to_string());
        assert!(check(level_3_on_day_1(), &lesson).is_ok());
    }

    #[test]
    fn rule_3_exams_cannot_be_assisted() {
        let mut review = rec(at(5, 9), Kind::Review, Some(Grade::Good), "exam-1");
        review.assisted = true;
        assert!(refusal(level_3_on_day_1(), &review).contains("cannot be assisted"));
        let mut practice = practice(5, 9);
        practice.assisted = true;
        assert!(check(level_3_on_day_1(), &practice).is_ok());
    }

    #[test]
    fn rule_4_no_gate_from_the_teaching_session() {
        let gate = rec(at(2, 9), Kind::Gate, Some(Grade::Good), "tutor-1");
        assert!(refusal(level_3_on_day_1(), &gate).contains("session tutor-1 taught a"));
        let gate = rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(check(level_3_on_day_1(), &gate).is_ok());

        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1"));
        let teach = rec(at(3, 9), Kind::Teach, Some(Grade::Good), "tutor-1");
        assert!(refusal(records.clone(), &teach).contains("session tutor-1 taught a"));
        let teach = rec(at(3, 9), Kind::Teach, Some(Grade::Good), "exam-2");
        assert_eq!(check(records, &teach).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn rule_4_holds_within_one_run_of_a_reused_id() {
        // The host gave the tutor's id to an examiner that began a day later.
        let records = level_3_on_day_1();
        let gate = rec(at(2, 9), Kind::Gate, Some(Grade::Good), "tutor-1");
        let topics = vec![Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::from("t"),
            graph: toml::from_str::<Graph>(GRAPH).unwrap(),
            records,
            log: Vec::new(),
        }];
        let config = Config::default();
        let state = state::derive(&topics, &config, gate.ts);
        let run_at = |started| Entry {
            id: "tutor-1".to_string(),
            host: "fake".to_string(),
            name: "opsi-examiner".to_string(),
            role: "examiner".to_string(),
            topic: Some("t".to_string()),
            node: None,
            started,
            instance: None,
            claimed: false,
        };
        let fresh = run_at(at(2, 8));
        let same = run_at(at(1, 8));
        assert!(validate(&topics, &state, &config, "t", &gate, Some(&fresh)).is_ok());
        assert!(validate(&topics, &state, &config, "t", &gate, Some(&same)).is_err());
    }

    #[test]
    fn rule_4_is_skipped_for_manual_sessions_with_a_note() {
        let mut records = level_3_on_day_1();
        for record in &mut records {
            record.session = MANUAL_SESSION.to_string();
        }
        let gate = rec(at(2, 9), Kind::Gate, Some(Grade::Good), MANUAL_SESSION);
        let notes = check(records, &gate).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("without a session check"));
    }

    #[test]
    fn the_line_says_what_level_3_still_needs() {
        let outcome = |after: u8, passes_to_3: Option<u8>| Outcome {
            key: "t/a".to_string(),
            level_before: 2,
            level_after: after,
            provisional: false,
            next_review: None,
            passes_to_3,
            answered_before: false,
            notes: Vec::new(),
            warnings: Vec::new(),
            topics: Vec::new(),
            messages: None,
        };
        assert_eq!(
            outcome(2, Some(1)).line(),
            "t/a: stays at level 2 (in progress), no review scheduled yet; \
             one more new task passed without help earns level 3, if none is missed"
        );
        assert!(
            outcome(2, Some(2)).line().ends_with(
                "; two more new tasks passed without help earn level 3, if none is missed"
            )
        );
        assert!(outcome(2, Some(3)).line().ends_with(
            "; three more new tasks passed without help earn level 3, if none is missed"
        ));
        let repeat = Outcome {
            answered_before: true,
            ..outcome(2, Some(1))
        };
        assert_eq!(
            repeat.line(),
            "t/a: stays at level 2 (in progress), no review scheduled yet; \
             this task was answered before, so its pass adds nothing toward level 3; \
             one more new task passed without help earns level 3, if none is missed"
        );
        let first_counted = Outcome {
            level_before: 1,
            answered_before: true,
            ..outcome(2, Some(3))
        };
        assert_eq!(
            first_counted.line(),
            "t/a: level 1 to 2 (in progress), no review scheduled yet; \
             this task was answered before, so its pass adds nothing toward level 3; \
             three more new tasks passed without help earn level 3, if none is missed"
        );
        assert_eq!(
            outcome(3, None).line(),
            "t/a: level 2 to 3 (in progress to worked through), no review scheduled yet"
        );
    }

    #[test]
    fn rule_5_gate_needs_level_3_and_the_gap() {
        let early = rec(at(1, 9), Kind::Gate, Some(Grade::Good), "exam-1");
        let refused = refusal(vec![practice(1, 8)], &early);
        assert!(refused.contains("needs level 3"));
        assert!(
            refused
                .contains("until three new tasks are passed unassisted, each at its first answer")
        );
        let same_day = rec(at(1, 20), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(refusal(level_3_on_day_1(), &same_day).contains("its exam opens 20 hours later"));
        let next_day = rec(at(2, 7), Kind::Gate, Some(Grade::Good), "exam-1");
        assert!(check(level_3_on_day_1(), &next_day).is_ok());
    }

    #[test]
    fn rule_6_review_needs_a_card() {
        let review = rec(at(2, 9), Kind::Review, Some(Grade::Good), "exam-1");
        assert!(refusal(vec![practice(1, 8)], &review).contains("no review card"));
        assert!(check(level_3_on_day_1(), &review).is_ok());
    }

    #[test]
    fn rule_7_teach_needs_level_4() {
        let teach = rec(at(2, 9), Kind::Teach, Some(Grade::Good), "exam-1");
        assert!(refusal(level_3_on_day_1(), &teach).contains("needs level 4"));
        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1"));
        let teach = rec(at(3, 9), Kind::Teach, Some(Grade::Good), "exam-2");
        assert!(check(records, &teach).is_ok());
    }

    #[test]
    fn a_placement_check_takes_levels_0_to_4() {
        let mut placed = rec(at(1, 9), Kind::Diagnostic, None, "s");
        placed.level = Some(4);
        assert!(check(Vec::new(), &placed).is_ok());
        placed.level = Some(5);
        assert!(refusal(Vec::new(), &placed).contains("a placement check takes --level 0-4"));
        placed.level = None;
        assert!(refusal(Vec::new(), &placed).contains("needs --level 0-4"));
        let mut override_record = rec(at(1, 9), Kind::Override, None, "s");
        override_record.note = some("taught it to a class");
        override_record.level = Some(5);
        assert!(check(Vec::new(), &override_record).is_ok());
    }

    #[test]
    fn the_exam_refusal_gives_times_in_the_offset_of_now() {
        let now = DateTime::parse_from_rfc3339("2026-11-02T01:00:00-05:00").unwrap();
        let gate = rec(now, Kind::Gate, Some(Grade::Good), "exam-1");
        let refused = refusal(level_3_on_day_1(), &gate);
        assert!(
            refused.contains(
                "at 2026-11-01 06:00; its exam opens 20 hours later, at 2026-11-02 02:00"
            ),
            "{refused}"
        );
    }

    #[test]
    fn a_placement_is_the_deans_by_default() {
        assert_eq!(default_grader(Kind::Diagnostic), Grader::Dean);
        assert_eq!(Grader::parse("dean").unwrap().name(), "dean");
    }

    #[test]
    fn an_unknown_role_is_refused() {
        let mut lesson = rec(at(1, 9), Kind::Lesson, None, "s");
        lesson.role = some("tuter");
        assert!(refusal(Vec::new(), &lesson).contains(
            "unknown OPSI_ROLE \"tuter\"; the roles are dean, tutor, examiner, builder and scout"
        ));
    }

    fn appeal_of(at_ts: Time, of: Time, role: &str) -> Record {
        let mut appeal = rec(at_ts, Kind::Appeal, None, "s");
        appeal.of = Some(of);
        appeal.note = some("the question was unclear");
        appeal.role = some(role);
        appeal
    }

    #[test]
    fn only_a_result_that_did_not_pass_can_be_appealed() {
        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1"));
        let appeal = appeal_of(at(2, 10), at(2, 9), "examiner");
        assert!(
            refusal(records.clone(), &appeal)
                .contains("only a result that did not pass can be appealed"),
            "{}",
            refusal(records, &appeal)
        );
        let mut failed = level_3_on_day_1();
        failed.push(rec(at(2, 9), Kind::Gate, Some(Grade::Again), "exam-1"));
        assert!(check(failed, &appeal).is_ok());
    }

    #[test]
    fn two_results_of_one_lesson_cannot_share_a_time() {
        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Again), "exam-1"));
        let again = rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-2");
        assert!(refusal(records, &again).contains("already has a result at Mon 2026-11-02 09:00"),);
    }

    #[test]
    fn an_unknown_role_is_refused_the_same_way_for_appeals_and_rulings() {
        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Again), "exam-1"));
        let appeal = appeal_of(at(2, 10), at(2, 9), "tuter");
        let unknown =
            "unknown OPSI_ROLE \"tuter\"; the roles are dean, tutor, examiner, builder and scout";
        assert!(refusal(records.clone(), &appeal).contains(unknown));
        let mut ruling = rec(at(2, 11), Kind::Ruling, None, "d");
        ruling.role = some("tuter");
        ruling.of = Some(at(2, 9));
        ruling.ruling = Some(crate::evidence::Ruling::Upheld);
        ruling.note = some("fair");
        records.push(appeal_of(at(2, 10), at(2, 9), "examiner"));
        assert!(refusal(records, &ruling).contains(unknown));
    }

    #[test]
    fn reviews_take_only_good_or_again() {
        let records = level_3_on_day_1();
        for grade in [Grade::Hard, Grade::Easy] {
            let review = rec(at(9, 9), Kind::Review, Some(grade), "exam-1");
            let err = refusal(records.clone(), &review);
            assert!(
                err.contains("a review takes good or again"),
                "{grade:?}: {err}"
            );
        }
        for grade in [Grade::Good, Grade::Again] {
            let review = rec(at(9, 9), Kind::Review, Some(grade), "exam-1");
            assert!(check(records.clone(), &review).is_ok(), "{grade:?}");
        }
    }

    #[test]
    fn exams_wait_gate_min_gap_hours_after_tutor_teaches_a_card_node() {
        // Level 4 node with a card; tutor records a lesson on day 10 at 09:00.
        let mut records = level_3_on_day_1();
        records.push(rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1"));
        let mut recap = rec(at(10, 9), Kind::Lesson, None, "tutor-2");
        recap.role = some("tutor");
        records.push(recap);

        for (kind, grade) in [
            (Kind::Review, Grade::Good),
            (Kind::Gate, Grade::Good),
            (Kind::Teach, Grade::Good),
        ] {
            let early = rec(at(11, 4), kind, Some(grade), "exam-2");
            let err = refusal(records.clone(), &early);
            assert!(
                err.contains("a tutor went over"),
                "{kind:?} before 20h: {err}"
            );
            let ready = rec(at(11, 5), kind, Some(grade), "exam-2");
            assert!(check(records.clone(), &ready).is_ok(), "{kind:?} at 20h");
        }

        // A solo unassisted lab does not hold exams.
        let mut solo = level_3_on_day_1();
        solo.push(rec(at(2, 9), Kind::Gate, Some(Grade::Good), "exam-1"));
        let mut lab = rec(at(10, 9), Kind::Lab, Some(Grade::Good), "manual");
        lab.grader = Grader::Machine;
        solo.push(lab);
        let review = rec(at(10, 10), Kind::Review, Some(Grade::Good), "exam-2");
        assert!(check(solo, &review).is_ok());
    }

    #[test]
    fn tutor_cold_foundation_checks_and_review_lessons() {
        let graph = r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "f0"
title = "F0"
module = "m"
[[node]]
id = "f1"
title = "F1"
module = "m"
requires = ["f0"]
[[node]]
id = "f2"
title = "F2"
module = "m"
[[node]]
id = "f3"
title = "F3"
module = "m"
[[node]]
id = "f4"
title = "F4"
module = "m"
[[node]]
id = "low"
title = "Low"
module = "m"
[[node]]
id = "prov"
title = "Prov"
module = "m"
[[node]]
id = "nocard"
title = "NoCard"
module = "m"
[[node]]
id = "cur"
title = "Cur"
module = "m"
requires = ["f1", "f2", "prov", "nocard"]
covers = { f3 = 0.4, f4 = 0.5, low = 0.3 }
"#;
        let mut base = Vec::new();
        for id in ["f0", "f1", "f2", "f3", "f4", "low"] {
            let mut r = rec(at(1, 9), Kind::Override, None, "manual");
            r.node = id.to_string();
            r.level = Some(4);
            r.note = some("done");
            base.push(r);
        }
        let mut p = rec(at(1, 9), Kind::Diagnostic, None, "dean-1");
        p.node = "prov".to_string();
        p.level = Some(4);
        base.push(p);

        let make_topic = |records: Vec<Record>| {
            vec![Topic {
                name: "t".to_string(),
                dir: std::path::PathBuf::from("t"),
                graph: toml::from_str::<Graph>(graph).unwrap(),
                log: records.clone(),
                records,
            }]
        };
        let tutor_run = |id: &str, node: Option<&str>| Entry {
            id: id.to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-t".to_string(),
            role: "tutor".to_string(),
            topic: Some("t".to_string()),
            node: node.map(str::to_string),
            started: at(10, 9),
            instance: None,
            claimed: false,
        };
        let tutor_review = |run_id: &str, node: &str, grade: Grade, ts: Time| {
            let mut r = rec(ts, Kind::Review, Some(grade), run_id);
            r.node = node.to_string();
            r.role = some("tutor");
            r.grader = Grader::Tutor;
            r.run = Some(at(10, 9));
            r
        };
        let config = Config::default();
        let lesson_run = tutor_run("t1", Some("cur"));

        // Default grader for tutor review via build() is Tutor.
        let src = Source {
            session: "t1".to_string(),
            role: some("tutor"),
            run: Some(lesson_run.clone()),
            current: some("t1"),
        };
        let built = build(
            Request {
                topic: "t".to_string(),
                node: "f1".to_string(),
                kind: Kind::Review,
                grade: Some(Grade::Good),
                level: None,
                assisted: false,
                grader: None,
                question: some("q"),
                note: None,
            },
            &src,
            at(10, 9),
        );
        assert_eq!(built.grader, Grader::Tutor);

        let topics = make_topic(base.clone());
        let state = state::derive(&topics, &config, at(10, 9));
        // Refuses non-foundation (2-hop f0, covers < 0.4 low, self cur), provisional, no card.
        for bad in ["f0", "low", "cur", "prov", "nocard"] {
            let r = tutor_review("t1", bad, Grade::Good, at(10, 9));
            assert!(
                validate(&topics, &state, &config, "t", &r, Some(&lesson_run)).is_err(),
                "{bad} must be refused"
            );
        }

        // Accepts up to 3 distinct one-hop foundations (requires and covers >= 0.4).
        let mut records = base.clone();
        for (i, id) in ["f1", "f2", "f3"].iter().enumerate() {
            let ts = at(10, 9) + Duration::minutes(i as i64 + 1);
            let r = tutor_review("t1", id, Grade::Good, ts);
            let topics = make_topic(records.clone());
            let state = state::derive(&topics, &config, ts);
            assert!(
                validate(&topics, &state, &config, "t", &r, Some(&lesson_run)).is_ok(),
                "{id} should pass"
            );
            records.push(r);
        }
        // Refuses duplicate node and refuses 4th foundation in the same run.
        let topics = make_topic(records.clone());
        let state = state::derive(&topics, &config, at(10, 10));
        assert!(
            validate(
                &topics,
                &state,
                &config,
                "t",
                &tutor_review("t1", "f1", Grade::Good, at(10, 10)),
                Some(&lesson_run)
            )
            .is_err()
        );
        assert!(
            validate(
                &topics,
                &state,
                &config,
                "t",
                &tutor_review("t1", "f4", Grade::Good, at(10, 10)),
                Some(&lesson_run)
            )
            .is_err()
        );

        // Refuses foundation check after practice in the same run.
        let mut after_practice = base.clone();
        let mut pr = practice(10, 9);
        pr.node = "cur".to_string();
        pr.session = "t1".to_string();
        pr.role = some("tutor");
        pr.run = Some(at(10, 9));
        after_practice.push(pr);
        let topics = make_topic(after_practice);
        let state = state::derive(&topics, &config, at(10, 10));
        assert!(
            validate(
                &topics,
                &state,
                &config,
                "t",
                &tutor_review("t1", "f1", Grade::Good, at(10, 10)),
                Some(&lesson_run)
            )
            .is_err()
        );

        // Subject-scoped review lesson tutor: any card-bearing lesson in subject (even >3),
        // before practice on that node; practicing f1 does not block reviewing f2.
        let subject_run = tutor_run("t2", None);
        let mut s_records = base;
        for (i, id) in ["f0", "f1", "f2", "f3", "f4"].iter().enumerate() {
            let ts = at(10, 9) + Duration::minutes(i as i64 + 1);
            let r = tutor_review("t2", id, Grade::Good, ts);
            let topics = make_topic(s_records.clone());
            let state = state::derive(&topics, &config, ts);
            assert!(
                validate(&topics, &state, &config, "t", &r, Some(&subject_run)).is_ok(),
                "subject tutor should allow {id}"
            );
            s_records.push(r);
        }
        // Duplicate on f1 refused, nocard refused, and after practice on low refused even
        // when gate_min_gap_hours = 0 so tutor_hold cannot mask the rule.
        let mut pr_low = practice(10, 9);
        pr_low.node = "low".to_string();
        pr_low.session = "t2".to_string();
        pr_low.role = some("tutor");
        pr_low.run = Some(at(10, 9));
        s_records.push(pr_low);
        let topics = make_topic(s_records);
        let no_gap = Config {
            gate_min_gap_hours: 0,
            ..Default::default()
        };
        let state = state::derive(&topics, &no_gap, at(10, 10));
        let dup_err = validate(
            &topics,
            &state,
            &no_gap,
            "t",
            &tutor_review("t2", "f1", Grade::Good, at(10, 10)),
            Some(&subject_run),
        )
        .unwrap_err();
        assert!(dup_err.to_string().contains("already checked"), "{dup_err}");
        let order_err = validate(
            &topics,
            &state,
            &no_gap,
            "t",
            &tutor_review("t2", "low", Grade::Good, at(10, 10)),
            Some(&subject_run),
        )
        .unwrap_err();
        assert!(
            order_err
                .to_string()
                .contains("comes before lesson, practice or lab"),
            "{order_err}"
        );
        assert!(
            validate(
                &topics,
                &state,
                &no_gap,
                "t",
                &tutor_review("t2", "nocard", Grade::Good, at(10, 10)),
                Some(&subject_run)
            )
            .is_err()
        );
    }

    #[test]
    fn capstone_gate_requires_level_3_and_respects_tutor_hold() {
        let graph: Graph = toml::from_str(
            r#"
[[module]]
id = "m1"
title = "Part 1"
[[node]]
id = "a"
title = "A"
module = "m1"
[[node]]
id = "cap"
title = "Part project"
module = "m1"
capstone = true
check = "code"
check_cmd = "sh check.sh"
requires = ["a"]
covers = { a = 0.6 }
"#,
        )
        .unwrap();
        let config = Config::default();
        let make = |records: Vec<Record>| {
            vec![Topic {
                name: "t".to_string(),
                dir: std::path::PathBuf::new(),
                graph: graph.clone(),
                log: records.clone(),
                records,
            }]
        };
        let mut ov = rec(at(1, 9), Kind::Override, None, "manual");
        ov.node = "a".to_string();
        ov.level = Some(3);
        ov.note = some("done");
        let mut records = vec![ov];

        // While cap is at level 0, examiner gate is refused even 48h after a reached 3.
        let mut gate = rec(at(3, 9), Kind::Gate, Some(Grade::Good), "e1");
        gate.node = "cap".to_string();
        gate.role = some("examiner");
        let topics = make(records.clone());
        let state = state::derive(&topics, &config, gate.ts);
        let err = validate(&topics, &state, &config, "t", &gate, None).unwrap_err();
        assert!(err.to_string().contains("level 3"), "{err}");

        // Once cap passes its check unassisted, gate waits 20h, then opens.
        let mut lab = rec(at(3, 10), Kind::Lab, Some(Grade::Good), "manual");
        lab.node = "cap".to_string();
        lab.grader = Grader::Machine;
        records.push(lab);
        let mut early = gate.clone();
        early.ts = at(3, 12);
        let topics = make(records.clone());
        let state = state::derive(&topics, &config, early.ts);
        assert!(validate(&topics, &state, &config, "t", &early, None).is_err());

        let mut on_time = gate;
        on_time.ts = at(4, 6);
        let topics = make(records);
        let state = state::derive(&topics, &config, on_time.ts);
        assert!(validate(&topics, &state, &config, "t", &on_time, None).is_ok());
    }

    #[test]
    fn tutor_cold_review_works_outside_hc_on_own_level_3_and_closes_boundary_gaps() {
        let graph: Graph = toml::from_str(
            r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "f1"
title = "F1"
module = "m"
[[node]]
id = "prov"
title = "Prov"
module = "m"
[[node]]
id = "own"
title = "Own"
module = "m"
requires = ["f1", "prov"]
"#,
        )
        .unwrap();
        let make = |records: Vec<Record>| {
            vec![Topic {
                name: "t".to_string(),
                dir: std::path::PathBuf::new(),
                graph: graph.clone(),
                log: records.clone(),
                records,
            }]
        };
        let mut base = Vec::new();
        for id in ["f1", "own"] {
            let mut ov = rec(at(1, 9), Kind::Override, None, "manual");
            ov.node = id.to_string();
            ov.level = Some(4);
            ov.note = some("done");
            base.push(ov);
        }
        let mut diag = rec(at(1, 9), Kind::Diagnostic, None, "dean-1");
        diag.node = "prov".to_string();
        diag.level = Some(4);
        base.push(diag);

        let config = Config {
            gate_min_gap_hours: 0,
            ..Default::default()
        };

        let make_tr = |session: &str, node: &str, grade: Grade, ts: Time, run_ts: Option<Time>| {
            let mut r = rec(ts, Kind::Review, Some(grade), session);
            r.node = node.to_string();
            r.role = some("tutor");
            r.grader = Grader::Tutor;
            r.run = run_ts;
            r
        };

        // Outside hc (run = None, OPSI_ROLE=tutor, OPSI_SESSION=tutor-rev): allowed on f1,
        // refused on provisional, refused if grader != Tutor, refused without OPSI_SESSION,
        // refused after Lesson on f1 in same session.
        let topics = make(base.clone());
        let state = state::derive(&topics, &config, at(10, 9));
        let ok_outside = make_tr("tutor-rev", "f1", Grade::Good, at(10, 9), None);
        assert!(validate(&topics, &state, &config, "t", &ok_outside, None).is_ok());
        assert!(
            validate(
                &topics,
                &state,
                &config,
                "t",
                &make_tr("tutor-rev", "prov", Grade::Good, at(10, 9), None),
                None
            )
            .is_err()
        );
        let mut bad_grader = ok_outside.clone();
        bad_grader.grader = Grader::Examiner;
        assert!(validate(&topics, &state, &config, "t", &bad_grader, None).is_err());
        let no_session = make_tr(MANUAL_SESSION, "f1", Grade::Good, at(10, 9), None);
        assert!(validate(&topics, &state, &config, "t", &no_session, None).is_err());

        let mut after_lesson = base.clone();
        let mut les = rec(at(10, 8), Kind::Lesson, None, "tutor-rev");
        les.node = "f1".to_string();
        les.role = some("tutor");
        after_lesson.push(les);
        let topics_l = make(after_lesson);
        let state_l = state::derive(&topics_l, &config, at(10, 9));
        assert!(validate(&topics_l, &state_l, &config, "t", &ok_outside, None).is_err());

        // Single-lesson tutor on level-3+ node `own`: allows cold `review good` on `own` once
        // before Lesson/Practice/Lab, refuses `review again` on `own`, refuses after Lesson.
        let own_run = Entry {
            id: "t-own".to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-t-own".to_string(),
            role: "tutor".to_string(),
            topic: Some("t".to_string()),
            node: Some("own".to_string()),
            started: at(10, 9),
            instance: None,
            claimed: false,
        };
        let own_good = make_tr("t-own", "own", Grade::Good, at(10, 10), Some(at(10, 9)));
        assert!(validate(&topics, &state, &config, "t", &own_good, Some(&own_run)).is_ok());
        let own_again = make_tr("t-own", "own", Grade::Again, at(10, 10), Some(at(10, 9)));
        assert!(validate(&topics, &state, &config, "t", &own_again, Some(&own_run)).is_err());

        // After recording Lesson on `own`, neither `own` nor foundation `f1` accepts cold review.
        let mut own_taught = base.clone();
        let mut own_les = rec(at(10, 10), Kind::Lesson, None, "t-own");
        own_les.node = "own".to_string();
        own_les.role = some("tutor");
        own_les.run = Some(at(10, 9));
        own_taught.push(own_les);
        let topics_own = make(own_taught);
        let state_own = state::derive(&topics_own, &config, at(10, 11));
        assert!(
            validate(
                &topics_own,
                &state_own,
                &config,
                "t",
                &make_tr("t-own", "own", Grade::Good, at(10, 11), Some(at(10, 9))),
                Some(&own_run)
            )
            .is_err()
        );
        assert!(
            validate(
                &topics_own,
                &state_own,
                &config,
                "t",
                &make_tr("t-own", "f1", Grade::Good, at(10, 11), Some(at(10, 9))),
                Some(&own_run)
            )
            .is_err()
        );

        // Subject-scoped review tutor refuses provisional placement and refuses after Lesson.
        let review_run = Entry {
            id: "t-rev".to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-t".to_string(),
            role: "tutor".to_string(),
            topic: Some("t".to_string()),
            node: None,
            started: at(10, 9),
            instance: None,
            claimed: false,
        };
        assert!(
            validate(
                &topics,
                &state,
                &config,
                "t",
                &make_tr("t-rev", "prov", Grade::Good, at(10, 10), Some(at(10, 9))),
                Some(&review_run)
            )
            .is_err()
        );
        let mut rev_taught = base;
        let mut rev_les = rec(at(10, 10), Kind::Lesson, None, "t-rev");
        rev_les.node = "f1".to_string();
        rev_les.role = some("tutor");
        rev_les.run = Some(at(10, 9));
        rev_taught.push(rev_les);
        let topics_rev = make(rev_taught);
        let state_rev = state::derive(&topics_rev, &config, at(10, 11));
        assert!(
            validate(
                &topics_rev,
                &state_rev,
                &config,
                "t",
                &make_tr("t-rev", "f1", Grade::Good, at(10, 11), Some(at(10, 9))),
                Some(&review_run)
            )
            .is_err()
        );
    }

    #[test]
    fn examiner_review_is_refused_in_the_session_that_taught_practised_or_checked_the_lesson() {
        let graph: Graph = toml::from_str(
            r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "a"
title = "A"
module = "m"
"#,
        )
        .unwrap();
        let config = Config {
            gate_min_gap_hours: 0,
            ..Default::default()
        };
        for taught_kind in [Kind::Lesson, Kind::Practice, Kind::Lab] {
            let mut ov = rec(at(1, 9), Kind::Override, None, "manual");
            ov.node = "a".to_string();
            ov.level = Some(4);
            ov.note = some("done");

            let mut taught = rec(
                at(10, 9),
                taught_kind,
                matches!(taught_kind, Kind::Practice | Kind::Lab).then_some(Grade::Good),
                "shared-1",
            );
            taught.node = "a".to_string();
            if taught_kind == Kind::Practice {
                taught.question = some("q1");
            }
            if taught_kind == Kind::Lab {
                taught.grader = Grader::Machine;
            }
            let records = vec![ov, taught];
            let topics = vec![Topic {
                name: "t".to_string(),
                dir: std::path::PathBuf::new(),
                graph: graph.clone(),
                log: records.clone(),
                records,
            }];
            let state = state::derive(&topics, &config, at(10, 10));

            let mut rev = rec(at(10, 10), Kind::Review, Some(Grade::Good), "shared-1");
            rev.node = "a".to_string();
            rev.role = some("examiner");
            rev.grader = Grader::Examiner;
            let err = validate(&topics, &state, &config, "t", &rev, None)
                .expect_err("same-session examiner review must be refused");
            assert!(
                err.to_string().contains("fresh examiner session"),
                "unexpected error for {taught_kind:?}: {err}"
            );

            // A fresh examiner session passes.
            let mut fresh = rev;
            fresh.session = "exam-2".to_string();
            assert!(validate(&topics, &state, &config, "t", &fresh, None).is_ok());
        }
    }

    #[test]
    fn tutor_cold_review_refuses_level_2_lesson_with_leftover_card() {
        let graph: Graph = toml::from_str(
            r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "f1"
title = "F1"
module = "m"
[[node]]
id = "own"
title = "Own"
module = "m"
requires = ["f1"]
"#,
        )
        .unwrap();
        let config = Config {
            gate_min_gap_hours: 0,
            ..Default::default()
        };
        // Diagnostic places f1 provisionally at level 3 (creating a review card), then examiner
        // review `again` drops f1 to level 2 while keeping the card and clearing provisional.
        let mut diag = rec(at(1, 9), Kind::Diagnostic, None, "dean-1");
        diag.node = "f1".to_string();
        diag.level = Some(3);
        let mut drop = rec(at(2, 9), Kind::Review, Some(Grade::Again), "exam-1");
        drop.node = "f1".to_string();
        drop.role = some("examiner");
        drop.grader = Grader::Examiner;
        let records = vec![diag, drop];
        let topics = vec![Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::new(),
            graph,
            log: records.clone(),
            records,
        }];
        let state = state::derive(&topics, &config, at(10, 9));
        assert_eq!(state.level("t/f1"), 2);
        assert!(state.node("t/f1").and_then(|n| n.card.as_ref()).is_some());

        let make_tr = |session: &str, run_ts: Option<Time>| {
            let mut r = rec(at(10, 10), Kind::Review, Some(Grade::Good), session);
            r.node = "f1".to_string();
            r.role = some("tutor");
            r.grader = Grader::Tutor;
            r.run = run_ts;
            r
        };

        // Outside hc, review tutor, and lesson tutor foundation check must all refuse.
        assert!(
            validate(&topics, &state, &config, "t", &make_tr("t-out", None), None).is_err(),
            "outside-hc tutor cold review must refuse level 2"
        );
        let review_run = Entry {
            id: "t-rev".to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-t".to_string(),
            role: "tutor".to_string(),
            topic: Some("t".to_string()),
            node: None,
            started: at(10, 9),
            instance: None,
            claimed: false,
        };
        assert!(
            validate(
                &topics,
                &state,
                &config,
                "t",
                &make_tr("t-rev", Some(at(10, 9))),
                Some(&review_run)
            )
            .is_err(),
            "review tutor cold review must refuse level 2"
        );
        let own_run = Entry {
            id: "t-own".to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-t-own".to_string(),
            role: "tutor".to_string(),
            topic: Some("t".to_string()),
            node: Some("own".to_string()),
            started: at(10, 9),
            instance: None,
            claimed: false,
        };
        assert!(
            validate(
                &topics,
                &state,
                &config,
                "t",
                &make_tr("t-own", Some(at(10, 9))),
                Some(&own_run)
            )
            .is_err(),
            "lesson tutor foundation check must refuse level 2"
        );
    }

    #[test]
    fn tutor_own_lesson_cold_review_does_not_count_against_foundation_cap() {
        let graph: Graph = toml::from_str(
            r#"
[[module]]
id = "m"
title = "M"
[[node]]
id = "f1"
title = "F1"
module = "m"
[[node]]
id = "f2"
title = "F2"
module = "m"
[[node]]
id = "f3"
title = "F3"
module = "m"
[[node]]
id = "f4"
title = "F4"
module = "m"
[[node]]
id = "own"
title = "Own"
module = "m"
requires = ["f1", "f2", "f3", "f4"]
"#,
        )
        .unwrap();
        let config = Config {
            gate_min_gap_hours: 0,
            ..Default::default()
        };
        let mut base = Vec::new();
        for id in ["f1", "f2", "f3", "f4", "own"] {
            let mut ov = rec(at(1, 9), Kind::Override, None, "manual");
            ov.node = id.to_string();
            ov.level = Some(4);
            ov.note = some("done");
            base.push(ov);
        }
        let own_run = Entry {
            id: "t-own".to_string(),
            host: "fake".to_string(),
            name: "opsi-tutor-t-own".to_string(),
            role: "tutor".to_string(),
            topic: Some("t".to_string()),
            node: Some("own".to_string()),
            started: at(10, 9),
            instance: None,
            claimed: false,
        };
        let make_tr = |node: &str, hour: u32| {
            let mut r = rec(at(10, hour), Kind::Review, Some(Grade::Good), "t-own");
            r.node = node.to_string();
            r.role = some("tutor");
            r.grader = Grader::Tutor;
            r.run = Some(at(10, 9));
            r
        };

        // Check `own` first, then 3 foundations: all 4 succeed, and a 4th foundation is refused.
        let mut records = base;
        for (i, id) in ["own", "f1", "f2", "f3"].iter().enumerate() {
            let r = make_tr(id, 10 + i as u32);
            let topics = vec![Topic {
                name: "t".to_string(),
                dir: std::path::PathBuf::new(),
                graph: graph.clone(),
                log: records.clone(),
                records: records.clone(),
            }];
            let state = state::derive(&topics, &config, r.ts);
            assert!(
                validate(&topics, &state, &config, "t", &r, Some(&own_run)).is_ok(),
                "checking {id} after earlier reviews should succeed"
            );
            records.push(r);
        }
        let fourth = make_tr("f4", 15);
        let topics = vec![Topic {
            name: "t".to_string(),
            dir: std::path::PathBuf::new(),
            graph,
            log: records.clone(),
            records,
        }];
        let state = state::derive(&topics, &config, fourth.ts);
        assert!(validate(&topics, &state, &config, "t", &fourth, Some(&own_run)).is_err());
    }
}
