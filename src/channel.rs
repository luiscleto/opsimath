//! The learner channel: what agent sessions tell and ask the learner, and the learner's
//! replies, kept in `.opsimath/messages.jsonl`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::attach::{Attachment, Staged, one_line};
use crate::blocks::Block;
use crate::clock::Time;
use crate::host::{self, Host, Sent};
use crate::jsonl;
use crate::note;
use crate::registry::{self, Entry};
use crate::runs;
use crate::vault;

/// What `opsi poke` types into a session with an open question.
const POKE_ASKED: &str = "[poke] The learner pressed poke because they see nothing from you. \
Tell them where things stand with `opsi say`, and that your question is still open, without \
asking it again.";

/// What `opsi poke` types into a session with no open question.
const POKE_UNASKED: &str = "[poke] The learner pressed poke because they see nothing from you. \
Tell them where things stand with `opsi say`, and if you need an answer, end with `opsi ask`.";

/// How often `opsi reply --wait` asks the host whether the session has stopped working.
pub const WAIT_STEP: Duration = Duration::from_millis(250);

/// What a send may take beyond `--wait`: `reply`, `tell` and `poke` return within their
/// wait plus this, whatever the host does. It covers waiting for the sends lock while
/// another send holds it, and then holding it.
pub const MARGIN: Duration =
    Duration::from_secs(registry::LOCK_WAIT.as_secs() + registry::SEND_HOLD.as_secs());

/// How long after it was registered a session that reports no status may still be starting.
/// An agent CLI loads and reports its first status within seconds, and within half a minute
/// on a slow machine or with many plugins to load.
const STARTING: chrono::TimeDelta = chrono::TimeDelta::seconds(60);

/// hc holds a send for about this long until the terminal is quiet; a send held longer is
/// held by unsent text in the terminal.
const QUIET: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Say,
    Ask,
    Reply,
    Poke,
    Tell,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Say => "say",
            Kind::Ask => "ask",
            Kind::Reply => "reply",
            Kind::Poke => "poke",
            Kind::Tell => "tell",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    /// `m` and a number, unique in the vault.
    pub id: String,
    pub ts: Time,
    /// The agent session it came from, or went to for a reply, a poke or a tell.
    pub session: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    pub kind: Kind,
    pub text: String,
    /// For a reply, the ask it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
    /// For a reply or a tell, whether it reached the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<bool>,
    /// For a reply or a tell that did not reach the session, why not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Logged just before a send. The next line with the same id says how the send went;
    /// with none, opsi stopped while sending, so nobody knows.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pending: bool,
    /// The start of the registered run it came from or went to, which with `session` names
    /// the run, whatever the clock said. None in message files written before messages
    /// named their run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Time>,
    /// An examiner's feedback on its questions, which ends its exam: `opsi say --results`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub results: bool,
    /// Files the learner attached to a reply or a tell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Message {
    fn new(entry: &Entry, kind: Kind, text: &str, now: Time) -> Message {
        Message {
            id: String::new(),
            ts: now,
            session: entry.id.clone(),
            role: entry.role.clone(),
            topic: entry.topic.clone(),
            node: entry.node.clone(),
            kind,
            text: text.to_string(),
            answers: None,
            delivered: None,
            reason: None,
            pending: false,
            run: Some(entry.started),
            results: false,
            attachments: Vec::new(),
        }
    }
}

fn path(root: &Path) -> PathBuf {
    root.join(".opsimath").join("messages.jsonl")
}

pub fn read(root: &Path) -> Result<Vec<Message>> {
    jsonl::read(&path(root))
}

/// Whether `message` belongs to the run `entry`: by the run it names, else by its time,
/// from the run's start on.
pub fn in_run(message: &Message, entry: &Entry) -> bool {
    message.session == entry.id
        && match message.run {
            Some(run) => run == entry.started,
            None => message.ts >= entry.started,
        }
}

/// Appends the message under the log lock, with the next free id unless it has one, and
/// returns it as written.
fn append(root: &Path, message: Message) -> Result<Message> {
    append_checked(root, message, None, Copies::None)
}

/// What happens to a message's copied files as its line is written, under the log's lock,
/// so that the copies and the log agree and no other message takes their folder meanwhile.
enum Copies<'s> {
    None,
    /// Move them to the message's folder, which its line names. If the line cannot be
    /// written, they go.
    Place(&'s mut Staged),
    /// Remove them once the line, which names no copy, is written. If it cannot be written,
    /// they stay, since the message's earlier line names them.
    Remove(&'s mut Staged),
}

/// `append`, for a post of the run `poster`: under the same lock, refused while its
/// question waits for the learner, and with the message's `copies` settled.
fn append_checked(
    root: &Path,
    mut message: Message,
    poster: Option<&Entry>,
    copies: Copies,
) -> Result<Message> {
    let _lock = vault::lock(root, "messages")?;
    let path = path(root);
    let log: Vec<Message> = jsonl::read(&path)?;
    if let Some(run) = poster {
        crate::guard::check_post(&log, run)?;
        if message.results && posted_results(&log, run) {
            bail!(
                "this examiner has sent its results already, and an exam has one results \
                 message; send anything further with plain `opsi say`"
            );
        }
    }
    if message.id.is_empty() {
        message.id = next_id(&log)?;
    }
    let written = match copies {
        Copies::None => jsonl::append(&path, &message),
        Copies::Place(staged) => {
            message.attachments = staged.place(root, &message.id)?;
            let written = jsonl::append(&path, &message);
            if written.is_err() {
                staged.remove();
            }
            written
        }
        Copies::Remove(staged) => {
            let written = jsonl::append(&path, &message);
            if written.is_ok() {
                staged.remove();
            }
            written
        }
    };
    if let Some(note) = written? {
        eprintln!("warning: {note}");
    }
    Ok(message)
}

fn next_id(log: &[Message]) -> Result<String> {
    let mut top: u64 = 0;
    for message in log {
        if let Some(number) = message.id.strip_prefix('m').and_then(|n| n.parse().ok()) {
            top = top.max(number);
        }
    }
    match top.checked_add(1) {
        Some(next) => Ok(format!("m{next}")),
        None => bail!("the message log has used every message id up to m{top}"),
    }
}

/// Where a question stands.
#[derive(Debug, Clone, PartialEq)]
enum AskState {
    Open,
    Answered { reply: String },
    Superseded { by: String },
}

impl AskState {
    fn name(&self) -> &'static str {
        match self {
            AskState::Open => "open",
            AskState::Answered { .. } => "answered",
            AskState::Superseded { .. } => "superseded",
        }
    }
}

/// The state of the ask at `index`: answered by the first delivered reply to it, or
/// superseded by the session's next ask, whichever the log holds first.
fn ask_state(log: &[Message], index: usize) -> AskState {
    let ask = &log[index];
    for later in &log[index + 1..] {
        let answers = later.answers.as_deref() == Some(ask.id.as_str());
        if later.kind == Kind::Reply && answers && later.delivered == Some(true) {
            return AskState::Answered {
                reply: later.id.clone(),
            };
        }
        // A question of a later run of the id replaces nothing of this one's.
        let same_run = match (later.run, ask.run) {
            (Some(later_run), Some(run)) => later_run == run,
            _ => true,
        };
        if later.kind == Kind::Ask && later.session == ask.session && same_run {
            return AskState::Superseded {
                by: later.id.clone(),
            };
        }
    }
    AskState::Open
}

/// The id of the run's open question, if it has one.
pub fn open_question(log: &[Message], run: &Entry) -> Option<String> {
    let index = log
        .iter()
        .rposition(|message| message.kind == Kind::Ask && in_run(message, run))?;
    if ask_state(log, index) == AskState::Open {
        Some(log[index].id.clone())
    } else {
        None
    }
}

/// A session's text without the blank lines around it, and with the indentation of its
/// first line, which can make that line code.
fn check_text(text: &str) -> Result<&str> {
    let text = text.trim_end();
    if text.is_empty() {
        bail!("the message is empty; give it as an argument or on stdin");
    }
    let words = text.len() - text.trim_start().len();
    let first_line = text[..words].rfind('\n').map_or(0, |at| at + 1);
    Ok(&text[first_line..])
}

/// The learner's text as typed, from the line where the words begin to the line where
/// they end, without the blank lines around them. It may be empty when they attach files.
fn check_words<'t>(text: &'t str, staged: &Option<Staged>) -> Result<&'t str> {
    let text = between_blank_lines(text);
    if text.is_empty() && staged.is_none() {
        bail!("the message is empty; give it as an argument or on stdin, or attach a file");
    }
    Ok(text)
}

/// `text` from the start of the line its words begin on to the end of the line they end
/// on; empty when it holds none.
fn between_blank_lines(text: &str) -> &str {
    let words = |c: char| !c.is_whitespace();
    let (Some(first), Some(last)) = (text.find(words), text.rfind(words)) else {
        return "";
    };
    let start = text[..first].rfind(['\n', '\r']).map_or(0, |at| at + 1);
    let after = last + text[last..].chars().next().map_or(0, char::len_utf8);
    let end = text[after..]
        .find(['\n', '\r'])
        .map_or(text.len(), |at| after + at);
    &text[start..end]
}

/// Records what the session this process runs in tells (`say`) or asks (`ask`) the learner,
/// with the files `attached` for it. A new ask supersedes the session's open one.
pub fn post(
    root: &Path,
    host: Option<&dyn Host>,
    kind: Kind,
    text: &str,
    attached: Option<Staged>,
    now: Time,
) -> Result<Message> {
    post_message(root, host, kind, false, text, attached, now)
}

/// Records the examiner's feedback on its questions, which tells the learner's surface that
/// the exam is over.
pub fn post_results(
    root: &Path,
    host: Option<&dyn Host>,
    text: &str,
    attached: Option<Staged>,
    now: Time,
) -> Result<Message> {
    post_message(root, host, Kind::Say, true, text, attached, now)
}

/// Whether the run has posted its results, which ends its exam.
pub fn posted_results(log: &[Message], run: &Entry) -> bool {
    log.iter()
        .any(|message| message.results && in_run(message, run))
}

fn post_message(
    root: &Path,
    host: Option<&dyn Host>,
    kind: Kind,
    results: bool,
    text: &str,
    mut attached: Option<Staged>,
    now: Time,
) -> Result<Message> {
    let files = attached
        .as_ref()
        .map(Staged::attachments)
        .unwrap_or_default();
    if let Some(reason) = attached.as_ref().and_then(Staged::refused_for_session) {
        bail!("{reason}");
    }
    let text = check_placed(text, &files)?;
    let Some(host) = host else {
        bail!(
            "{}, so opsi cannot tell which session is speaking",
            host::MISSING
        );
    };
    let Some(terminal) = host.current()? else {
        bail!(
            "this process does not run in a session opsi can see: opsi {} is for the \
             sessions of this vault, which come from `opsi start` or `opsi role claim dean`",
            kind.name()
        );
    };
    let Some(entry) = registry::caller(root, host.name(), &terminal)? else {
        bail!(
            "this session ({}) is not a session of this vault: opsi {} is for the \
             sessions that come from `opsi start` or `opsi role claim dean`",
            terminal.id,
            kind.name()
        );
    };
    let entry = &entry;
    if !note::LEARNER_ROLES.contains(&entry.role.as_str()) {
        bail!(
            "a {} works without the learner: opsi {} is for the dean, tutors and examiners. \
             Write open questions in your session note instead",
            entry.role,
            kind.name()
        );
    }
    if results && entry.role != "examiner" {
        bail!(
            "only an examiner posts with --results, which tells the learner's surface that \
             the exam is over; a {} sends its message with plain `opsi say`",
            entry.role
        );
    }
    let mut message = Message::new(entry, kind, text, now);
    message.results = results;
    let copies = match attached.as_mut() {
        Some(staged) => Copies::Place(staged),
        None => Copies::None,
    };
    append_checked(root, message, Some(entry), copies)
}

/// A session's text, which says what its `files` show and places each at most once. No
/// two of a session's files share a name, as `attach::stage` refuses them.
fn check_placed<'t>(text: &'t str, files: &[Attachment]) -> Result<&'t str> {
    let text = match files.first() {
        Some(first) if text.trim().is_empty() => bail!(
            "the message has files but no words; say what each file shows, and place it with \
             a line of its own such as ![what it shows]({})",
            one_line(&first.name)
        ),
        _ => check_text(text)?,
    };
    let placed = crate::blocks::placed(text);
    for (index, name) in placed.iter().enumerate() {
        if !files.iter().any(|file| file.name == *name) {
            bail!(
                "the text places {}, which is not attached; attach it with --attach, or take \
                 out its line",
                one_line(name)
            );
        }
        if placed[..index].contains(name) {
            bail!(
                "the text places {} twice; a file shows in one place, so take out one of its \
                 lines",
                one_line(name)
            );
        }
    }
    Ok(text)
}

/// What `opsi reply` did.
#[derive(Debug, Serialize)]
pub struct Delivery {
    pub delivered: bool,
    pub reason: Option<String>,
}

/// Delivers the learner's reply, with the files `attached` for it, to the session that
/// asked, if the question is still open and that session can take it. While the session is
/// working, waits up to `wait` for it to stop, and returns within `wait` and `MARGIN`. Every
/// reply to a known question is logged, delivered or not, and keeps its files only if
/// delivered.
pub fn reply(
    root: &Path,
    host: Option<&dyn Host>,
    ask_id: &str,
    text: &str,
    mut attached: Option<Staged>,
    wait: Duration,
    now: Time,
) -> Result<Delivery> {
    let text = check_words(text, &attached)?;
    let begun = Instant::now();
    loop {
        // Held from the check through the send, so two replies to one question cannot both
        // get through, and let go while waiting, so replies to other sessions go on.
        let lock = registry::try_hold(root)?;
        let deadline = Instant::now() + registry::SEND_HOLD;
        let log = read(root)?;
        let Some(index) = log
            .iter()
            .position(|message| message.id == ask_id && message.kind == Kind::Ask)
        else {
            return Ok(Delivery {
                delivered: false,
                reason: Some("there is no such question".to_string()),
            });
        };
        let ask = &log[index];
        if lock.is_none() {
            return log_reply(root, ask, text, &attached, Some(busy(Retry::Answer)), now);
        }
        let refusal = match recipient(root, host, &log, index, now) {
            Ok((host, entry, seen)) => {
                // A question from before messages named their run takes the one it reaches.
                let mut reply = reply_message(ask, text, now);
                reply.run = reply.run.or(Some(entry.started));
                let sending = Sending {
                    host,
                    entry: &entry,
                    seen: &seen,
                    deadline,
                    retry: Retry::Answer,
                };
                let reply = deliver(root, sending, reply, attached.as_mut())?;
                return Ok(delivery(&reply));
            }
            Err(Refusal::Working(_) | Refusal::Silent(_)) if Instant::now() < begun + wait => {
                drop(lock);
                std::thread::sleep(WAIT_STEP);
                continue;
            }
            Err(Refusal::Working(who)) => Some(still_working(&who, wait, Retry::Answer)),
            Err(Refusal::Silent(reason) | Refusal::Other(reason)) => Some(reason),
        };
        return log_reply(root, ask, text, &attached, refusal, now);
    }
}

/// A session ready to take a message: the host, the run, the status it waits in, and when
/// the send must be over.
struct Sending<'a> {
    host: &'a dyn Host,
    entry: &'a Entry,
    seen: &'a str,
    deadline: Instant,
    retry: Retry,
}

/// Logs `message` as pending, with its files `staged` placed in its folder, types it into
/// the session by the deadline or not at all, and logs under the same id how it went. The
/// files stay unless the log says it was not delivered. If opsi dies between the two lines,
/// the send dies with it and the message reads as unconfirmed, never as not sent.
fn deliver(
    root: &Path,
    sending: Sending,
    mut message: Message,
    mut staged: Option<&mut Staged>,
) -> Result<Message> {
    let Sending {
        host,
        entry,
        seen,
        deadline,
        retry,
    } = sending;
    let what = retry.noun();
    let again = retry.again();
    let who = who(&entry.role);
    message.pending = true;
    let copies = match staged.as_deref_mut() {
        Some(staged) => Copies::Place(staged),
        None => Copies::None,
    };
    let mut message = append_checked(root, message, None, copies)?;
    let typed = typed_text(&copy_paths_only(message.clone()));
    let refusal = match host.send(entry.terminal(), &typed, seen, deadline) {
        Ok(Sent::Delivered) => None,
        Ok(Sent::Replaced) => Some(closed(&entry.role)),
        Ok(Sent::Held(held)) if held >= QUIET => Some(format!(
            "there is unsent text in {who}'s terminal; send or clear it there, then {again}"
        )),
        Ok(Sent::Held(_)) => Some(match retry {
            Retry::Start => format!("{who} did not take your {what} in time; {again}"),
            _ => format!("{who} did not take your {what} in time; send it again"),
        }),
        Err(_) => Some(format!("{who} could not be reached; {again} shortly")),
    };
    message.pending = false;
    message.delivered = Some(refusal.is_none());
    let copies = match staged {
        Some(staged) if refusal.is_some() => {
            for attachment in &mut message.attachments {
                attachment.path = None;
            }
            Copies::Remove(staged)
        }
        _ => Copies::None,
    };
    message.reason = refusal;
    append_checked(root, message, None, copies)
}

impl Delivery {
    /// Whether it was not delivered because the session, of this role, had closed.
    pub fn found_closed(&self, role: &str) -> bool {
        self.reason.as_deref() == Some(closed(role).as_str())
    }
}

/// Why a send did not reach a session of this role that has closed.
fn closed(role: &str) -> String {
    format!("{} has closed", who(role))
}

fn delivery(message: &Message) -> Delivery {
    Delivery {
        delivered: message.delivered == Some(true),
        reason: message.reason.clone(),
    }
}

/// What the learner does again when a send of theirs is refused: send their answer, message
/// or poke, or press Start, which made a request for them.
#[derive(Clone, Copy)]
enum Retry {
    Answer,
    Message,
    Poke,
    Start,
}

impl Retry {
    fn noun(self) -> &'static str {
        match self {
            Retry::Answer => "answer",
            Retry::Message => "message",
            Retry::Poke => "poke",
            Retry::Start => "request",
        }
    }

    /// The advice that ends a refusal, such as "send your answer again".
    fn again(self) -> String {
        match self {
            Retry::Start => "press Start again".to_string(),
            _ => format!("send your {} again", self.noun()),
        }
    }
}

/// Why a send did not get its turn.
fn busy(retry: Retry) -> String {
    format!(
        "opsi is busy with another session; {} shortly",
        retry.again()
    )
}

/// A session as the learner knows it: by its role, such as "the tutor".
pub fn who(role: &str) -> String {
    format!("the {role}")
}

/// A session as a message from the learner names it: by its id or name, and by the start of
/// the run it was written for, when the caller says.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub session: &'a str,
    pub run: Option<Time>,
}

/// Delivers what the learner says unasked, with the files `attached` for it, to a session of
/// this vault, if it talks to the learner and can take it now, as `reply` does. With a run
/// named, it goes only to that run; a later run under the same id or name is refused as an
/// ended one is. A tell to a session of the vault is logged, delivered or not, keeps its files
/// only if delivered, and leaves its open question open.
pub fn tell(
    root: &Path,
    host: Option<&dyn Host>,
    target: Target,
    text: &str,
    attached: Option<Staged>,
    wait: Duration,
    now: Time,
) -> Result<Delivery> {
    let words = Words {
        text,
        attached,
        retry: Retry::Message,
    };
    tell_words(root, host, target, words, wait, now)
}

/// Delivers what a press of Start asks a session for, in the learner's words, as `tell` does.
/// A refusal tells the learner to press Start again, since they wrote nothing to send again.
pub fn tell_for_start(
    root: &Path,
    host: &dyn Host,
    target: Target,
    text: &str,
    wait: Duration,
    now: Time,
) -> Result<Delivery> {
    let words = Words {
        text,
        attached: None,
        retry: Retry::Start,
    };
    tell_words(root, Some(host), target, words, wait, now)
}

/// What the learner says unasked, with its files, and what a refusal tells them to do again.
struct Words<'a> {
    text: &'a str,
    attached: Option<Staged>,
    retry: Retry,
}

fn tell_words(
    root: &Path,
    host: Option<&dyn Host>,
    target: Target,
    words: Words,
    wait: Duration,
    now: Time,
) -> Result<Delivery> {
    let Words {
        text,
        mut attached,
        retry,
    } = words;
    let text = check_words(text, &attached)?;
    let Some(host) = host else {
        return Ok(Delivery {
            delivered: false,
            reason: Some(format!("no session can be reached here: {}", host::MISSING)),
        });
    };
    let Some(entry) = addressed(root, host, target)? else {
        return Ok(Delivery {
            delivered: false,
            reason: Some("there is no such session".to_string()),
        });
    };
    let begun = Instant::now();
    loop {
        let lock = registry::try_hold(root)?;
        let deadline = Instant::now() + registry::SEND_HOLD;
        let status = if lock.is_none() {
            Err(Refusal::Other(busy(retry)))
        } else if !still_registered(root, host, &entry) {
            Err(Refusal::Other(closed(&entry.role)))
        } else if note::LEARNER_ROLES.contains(&entry.role.as_str()) {
            ready(host, &entry, retry, now)
        } else {
            Err(Refusal::Other(format!(
                "{} does not take messages from you",
                who(&entry.role)
            )))
        };
        let refusal = match status {
            Ok(seen) => {
                let message = Message::new(&entry, Kind::Tell, text, now);
                let sending = Sending {
                    host,
                    entry: &entry,
                    seen: &seen,
                    deadline,
                    retry,
                };
                let told = deliver(root, sending, message, attached.as_mut())?;
                return Ok(delivery(&told));
            }
            Err(Refusal::Working(_) | Refusal::Silent(_)) if Instant::now() < begun + wait => {
                drop(lock);
                std::thread::sleep(WAIT_STEP);
                continue;
            }
            Err(Refusal::Working(who)) => Some(still_working(&who, wait, retry)),
            Err(Refusal::Silent(reason) | Refusal::Other(reason)) => Some(reason),
        };
        let mut message = Message::new(&entry, Kind::Tell, text, now);
        message.delivered = Some(refusal.is_none());
        message.reason = refusal.clone();
        message.attachments = unplaced(&attached);
        append(root, message)?;
        return Ok(Delivery {
            delivered: refusal.is_none(),
            reason: refusal,
        });
    }
}

/// The run a tell is for: the one registered under the target's id or name, or with a run
/// named, that run, which may have ended. None when this host has no such run.
fn addressed(root: &Path, host: &dyn Host, target: Target) -> Result<Option<Entry>> {
    let registered = registry::find(root, host, target.session)?;
    let Some(run) = target.run else {
        return Ok(registered);
    };
    if let Some(entry) = registered
        && entry.started == run
    {
        return Ok(Some(entry));
    }
    let ended = runs::all(root)?.into_iter().rev().find(|kept| {
        let entry = &kept.entry;
        entry.host == host.name()
            && (entry.id == target.session || entry.name == target.session)
            && entry.started == run
    });
    Ok(ended.map(|kept| kept.entry))
}

/// Whether `entry` is still the run registered under its id, at the moment of sending: a
/// host can give a closed session's id to a new one while a message waits.
fn still_registered(root: &Path, host: &dyn Host, entry: &Entry) -> bool {
    registry::entry(root, host.name(), &entry.id).is_ok_and(|now| now.as_ref() == Some(entry))
}

/// Why a send did not reach a session that kept working.
fn still_working(who: &str, wait: Duration, retry: Retry) -> String {
    let again = retry.again();
    if wait.is_zero() {
        format!("{who} is still working; {again} shortly")
    } else {
        format!(
            "{who} was still working after {} s; {again} shortly",
            wait.as_secs()
        )
    }
}

/// The files of a message that was not sent, which keeps no copies of them.
fn unplaced(attached: &Option<Staged>) -> Vec<Attachment> {
    attached
        .as_ref()
        .map(Staged::attachments)
        .unwrap_or_default()
}

/// Logs a reply to `ask` that was not sent, and says why.
fn log_reply(
    root: &Path,
    ask: &Message,
    text: &str,
    attached: &Option<Staged>,
    refusal: Option<String>,
    now: Time,
) -> Result<Delivery> {
    let mut reply = reply_message(ask, text, now);
    reply.delivered = Some(refusal.is_none());
    reply.reason = refusal.clone();
    reply.attachments = unplaced(attached);
    append(root, reply)?;
    Ok(Delivery {
        delivered: refusal.is_none(),
        reason: refusal,
    })
}

/// A reply to `ask`, not yet sent.
fn reply_message(ask: &Message, text: &str, now: Time) -> Message {
    Message {
        id: String::new(),
        ts: now,
        session: ask.session.clone(),
        role: ask.role.clone(),
        topic: ask.topic.clone(),
        node: ask.node.clone(),
        kind: Kind::Reply,
        text: text.to_string(),
        answers: Some(ask.id.clone()),
        delivered: None,
        reason: None,
        pending: false,
        run: ask.run,
        results: false,
        attachments: Vec::new(),
    }
}

/// Why a message from the learner cannot go to a session, now.
enum Refusal {
    /// The session, as the learner knows it, is working and may take the reply once it
    /// stops.
    Working(String),
    /// The session reports no status, and was registered within `STARTING`, so it may not
    /// have started far enough to report one yet.
    Silent(String),
    Other(String),
}

/// What opsi types into the session for a message from the learner. Its head is opsi's: the
/// id of the question it answers, so the session can tell an answer to an older question
/// from one to its latest, or `[tell]`. For a message with files, the head also gives the
/// message's id and how many files it has, and is a line of its own; a line per file follows,
/// then the learner's words. What the learner wrote thus never stands where opsi's lines do.
fn typed_text(message: &Message) -> String {
    let mark = match (&message.kind, &message.answers) {
        (Kind::Poke, _) => return message.text.clone(),
        (Kind::Reply, Some(ask)) => ask.as_str(),
        _ => "tell",
    };
    if message.attachments.is_empty() {
        return format!("[{mark}] {}", message.text);
    }
    let files = crate::render::count(message.attachments.len(), "file");
    let mut typed = format!("[{mark}; message {} has {files}]", message.id);
    for attachment in &message.attachments {
        typed.push('\n');
        typed.push_str(&attachment.typed_line());
    }
    if !message.text.is_empty() {
        typed.push('\n');
        typed.push_str(&message.text);
    }
    typed
}

/// `message` with no path for a file whose path in the log is not one opsi gives a copy of
/// that message, so whoever reads it opens nothing else; the file then reads as not kept.
fn copy_paths_only(mut message: Message) -> Message {
    let mut foreign = false;
    for attachment in &mut message.attachments {
        if let Some(path) = &attachment.path
            && !crate::attach::is_copy_path(path, &message.id)
        {
            attachment.path = None;
            foreign = true;
        }
    }
    if foreign {
        eprintln!(
            "warning: message {} names an attached file at a path opsi does not write, so it \
             shows as not kept",
            one_line(&message.id)
        );
    }
    message
}

/// Whether this registry entry is the session that asked. The same id with another role or a
/// later start is a different session.
fn asked_by(entry: &Entry, ask: &Message) -> bool {
    entry.role == ask.role && in_run(ask, entry)
}

/// The session that asked and the status it waits in, if the ask is open and that session is
/// registered, live and idle or done; otherwise why not.
fn recipient<'h>(
    root: &Path,
    host: Option<&'h dyn Host>,
    log: &[Message],
    index: usize,
    now: Time,
) -> Result<(&'h dyn Host, Entry, String), Refusal> {
    let ask = &log[index];
    match ask_state(log, index) {
        AskState::Open => {}
        AskState::Answered { .. } => {
            return Err(Refusal::Other(
                "that question was already answered".to_string(),
            ));
        }
        AskState::Superseded { .. } => {
            return Err(Refusal::Other(format!(
                "{} has asked a newer question since; answer that one",
                who(&ask.role)
            )));
        }
    }
    let Some(host) = host else {
        return Err(Refusal::Other(format!(
            "no session can be reached here: {}",
            host::MISSING
        )));
    };
    let entries = registry::read(root).map_err(|_| {
        Refusal::Other(
            "the list of sessions could not be read; send your answer again shortly".to_string(),
        )
    })?;
    let Some(entry) = entries
        .into_iter()
        .find(|entry| entry.host == host.name() && asked_by(entry, ask))
    else {
        return Err(Refusal::Other(format!(
            "{} that asked has closed",
            who(&ask.role)
        )));
    };
    let seen = ready(host, &entry, Retry::Answer, now)?;
    Ok((host, entry, seen))
}

/// The status a live session waits in, if it is idle or done and so can take what the learner
/// sends; otherwise why not.
fn ready(host: &dyn Host, entry: &Entry, retry: Retry, now: Time) -> Result<String, Refusal> {
    let again = retry.again();
    let who = who(&entry.role);
    let live = host
        .live()
        .map_err(|_| Refusal::Other(format!("{who} could not be checked on; {again} shortly")))?;
    // A terminal that only holds the id now is another session.
    let Some(session) = entry.terminal().in_list(&live) else {
        return Err(Refusal::Other(closed(&entry.role)));
    };
    match session.status.as_deref() {
        Some(status @ ("idle" | "done")) => Ok(status.to_string()),
        Some("blocked") => Err(Refusal::Other(format!(
            "{who} is waiting on a prompt in its own terminal; answer that there first"
        ))),
        Some("working") => Err(Refusal::Working(who)),
        Some(status) => Err(Refusal::Other(format!(
            "{who} is not waiting for you right now ({status}); {again} shortly"
        ))),
        None if may_be_starting(entry, now) => Err(Refusal::Silent(format!(
            "{who} has not said yet when it is waiting, as it may still be starting; {again} in \
             a moment"
        ))),
        None => Err(Refusal::Other(format!(
            "{who} does not say when it is waiting, so it cannot take messages from you"
        ))),
    }
}

/// How far ahead of the clock a run's start may be and still be taken for now: the registry
/// moves a run a second ahead of each run of its id that began in the same second.
const MOVED_AHEAD: chrono::TimeDelta = chrono::TimeDelta::seconds(10);

/// Whether a session that reports no status may still be starting: opsi started it within
/// `STARTING`. One that claimed its role was running already. A start the clock puts further
/// in the future than the registry moves one says nothing about how long ago it was.
fn may_be_starting(entry: &Entry, now: Time) -> bool {
    let age = now.signed_duration_since(entry.started);
    !entry.claimed && age >= -MOVED_AHEAD && age < STARTING
}

/// This host's registered sessions that are live, for `select` to tell which open asks are
/// closed. None when the host cannot say, so no ask is called closed on a guess.
pub fn reachable(root: &Path, host: Option<&dyn Host>) -> Result<Option<Vec<Entry>>> {
    let Some(host) = host else {
        return Ok(None);
    };
    let Ok(live) = host.live() else {
        return Ok(None);
    };
    let mut entries = registry::read(root)?;
    entries.retain(|entry| entry.host == host.name() && entry.terminal().in_list(&live).is_some());
    Ok(Some(entries))
}

/// Types a fixed line into a session of this vault, by id or name, if the host reports it
/// idle or done: `POKE_UNASKED` when it has no open question, else `POKE_ASKED`.
pub fn poke(root: &Path, host: Option<&dyn Host>, target: &str, now: Time) -> Result<Message> {
    let Some(host) = host else {
        bail!("no session can be reached here: {}", host::MISSING);
    };
    let Some(entry) = registry::find(root, host, target)? else {
        bail!("there is no such session");
    };
    if !note::LEARNER_ROLES.contains(&entry.role.as_str()) {
        bail!("{} does not take messages from you", who(&entry.role));
    }
    // Held through the send, as `reply` and `tell` hold it, so a poke cannot land in the
    // middle of another message being typed into the same session.
    let Some(_lock) = registry::try_hold(root)? else {
        bail!("{}", busy(Retry::Poke));
    };
    let deadline = Instant::now() + registry::SEND_HOLD;
    if !still_registered(root, host, &entry) {
        bail!("{}", closed(&entry.role));
    }
    let seen = match ready(host, &entry, Retry::Poke, now) {
        Ok(status) => status,
        Err(Refusal::Working(who)) => {
            bail!("{who} is still working; it writes to you when it has something")
        }
        Err(Refusal::Silent(reason) | Refusal::Other(reason)) => bail!("{reason}"),
    };
    let text = match open_question(&read(root)?, &entry) {
        Some(_) => POKE_ASKED,
        None => POKE_UNASKED,
    };
    let message = Message::new(&entry, Kind::Poke, text, now);
    let sending = Sending {
        host,
        entry: &entry,
        seen: &seen,
        deadline,
        retry: Retry::Poke,
    };
    let poke = deliver(root, sending, message, None)?;
    if let Some(reason) = &poke.reason {
        bail!("{reason}");
    }
    Ok(poke)
}

/// A message as `opsi messages` shows it: as its last line in the log, where it first
/// appears, with the state of each ask.
#[derive(Debug, Serialize)]
pub struct MessageView {
    #[serde(flatten)]
    pub message: Message,
    /// Its text and files as surfaces draw them.
    pub blocks: Vec<Block>,
    /// `"delivered": null` for a send nobody saw end.
    #[serde(rename = "delivered", skip_serializing_if = "Option::is_none")]
    pub unconfirmed: Option<Option<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<&'static str>,
    /// The start of the run of its session it belongs to, when opsi knows it: a host gives
    /// a closed session's id to later ones.
    pub run: Option<Time>,
    /// Its run was struck by the dean, so what it said counts for nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
}

/// One struck run: the session, when the run began if the strike says, its last moment,
/// and when it was struck.
pub struct Struck {
    pub session: String,
    pub since: Option<Time>,
    pub until: Time,
    pub at: Time,
}

impl Struck {
    pub fn covers(&self, message: &Message) -> bool {
        self.takes_write(&message.session, message.run, message.ts)
    }

    /// Whether a line of `session` falls in the struck run: by the run it records, when it
    /// and the strike both name one, else by its time.
    pub fn takes_write(&self, session: &str, run: Option<Time>, ts: Time) -> bool {
        match (run, self.since) {
            (Some(run), Some(since)) => session == self.session && run == since,
            // A strike from before strikes named a run takes the runs begun by its end.
            (Some(run), None) => session == self.session && run <= self.until,
            (None, _) => self.takes(session, ts),
        }
    }

    /// Whether the strike takes the whole run registered as `entry`.
    pub fn takes_run(&self, entry: &Entry) -> bool {
        self.takes_write(&entry.id, Some(entry.started), entry.started)
    }

    /// Whether what `session` did at `ts` falls in the struck run.
    pub fn takes(&self, session: &str, ts: Time) -> bool {
        session == self.session && self.since.is_none_or(|since| since <= ts) && ts <= self.until
    }
}

/// Marks the messages of each struck run as struck, by the run each names, else by its time.
pub fn mark_struck(views: &mut [MessageView], strikes: &[Struck]) {
    for view in views {
        let message = &view.message;
        view.struck = strikes
            .iter()
            .any(|strike| strike.takes_write(&message.session, view.run, message.ts));
    }
}

/// The messages of one session or all, after the message `after` if given. A message
/// begun before that, `after` too, comes again in its latest state while a line about it
/// lies after the first line of `after`, as the outcome of a send pending at the cursor
/// does, and when its id is among `again`, as a message struck since is; no outcome is
/// lost, and a reader replaces messages by id. An open ask whose session is not among
/// `reachable` shows as closed.
pub fn select(
    log: &[Message],
    session: Option<&str>,
    after: Option<&str>,
    again: &[String],
    reachable: Option<&[Entry]>,
) -> Result<Vec<MessageView>> {
    let start = match after {
        Some(after) => match log.iter().position(|message| message.id == after) {
            Some(index) => index + 1,
            None => bail!("no message {after} in this vault"),
        },
        None => 0,
    };
    let mut views = Vec::new();
    for (index, first) in log.iter().enumerate() {
        let earlier = log[..index].iter().any(|line| line.id == first.id);
        let changed =
            log[start..].iter().any(|line| line.id == first.id) || again.contains(&first.id);
        if earlier || !changed || session.is_some_and(|session| session != first.session) {
            continue;
        }
        let Some(message) = log[index..].iter().rfind(|line| line.id == first.id) else {
            continue;
        };
        let state = match message.kind {
            Kind::Ask => {
                let state = ask_state(log, index);
                let gone = reachable
                    .is_some_and(|entries| !entries.iter().any(|entry| asked_by(entry, message)));
                if state == AskState::Open && gone {
                    Some("closed")
                } else {
                    Some(state.name())
                }
            }
            _ => None,
        };
        let mut message = copy_paths_only(message.clone());
        let unconfirmed = message.pending.then_some(None);
        message.pending = false;
        // The view says the run once, null when nobody knows it.
        let run = message.run.take();
        views.push(MessageView {
            blocks: blocks_of(&message),
            message,
            unconfirmed,
            state,
            run,
            struck: false,
        });
    }
    Ok(views)
}

/// A message as blocks: a session's text read for its code and the files it places, and the
/// learner's words as they wrote them.
fn blocks_of(message: &Message) -> Vec<Block> {
    match message.kind {
        Kind::Say | Kind::Ask => {
            let names: Vec<&str> = message
                .attachments
                .iter()
                .map(|file| file.name.as_str())
                .collect();
            crate::blocks::session(&message.text, &names)
        }
        Kind::Reply | Kind::Tell | Kind::Poke => {
            crate::blocks::learner(&message.text, message.attachments.len())
        }
    }
}

/// Each message with its time in the offset of `now`.
pub fn messages_text(views: &[MessageView], now: Time) -> String {
    if views.is_empty() {
        return "no messages\n".to_string();
    }
    let mut text = String::new();
    for view in views {
        let message = &view.message;
        let place = match (&message.topic, &message.node) {
            (Some(topic), Some(node)) => format!("{topic}/{node}"),
            (Some(topic), None) => topic.clone(),
            _ => "-".to_string(),
        };
        let mut head = format!(
            "{} {} {} {} {} {}",
            message.id,
            message
                .ts
                .with_timezone(now.offset())
                .format("%Y-%m-%d %H:%M"),
            message.session,
            message.role,
            place,
            message.kind.name()
        );
        if message.results {
            head.push_str(", results");
        }
        match view.state {
            Some(_) if view.struck => head.push_str(" (struck)"),
            Some(state) => head.push_str(&format!(" ({state})")),
            None if view.struck => head.push_str(", struck"),
            None => {}
        }
        if let Some(answers) = &message.answers {
            head.push_str(&format!(" to {answers}"));
        }
        if !message.attachments.is_empty() {
            let files = crate::render::count(message.attachments.len(), "file");
            head.push_str(&format!(", {files}"));
        }
        if message.delivered == Some(false) {
            let reason = message.reason.as_deref().unwrap_or("no reason given");
            head.push_str(&format!(", not delivered: {reason}"));
        }
        if view.unconfirmed.is_some() {
            head.push_str(", not confirmed: opsi stopped while sending it");
        }
        text.push_str(&head);
        text.push('\n');
        for attachment in &message.attachments {
            text.push_str(&format!("    {}\n", attachment.typed_line()));
        }
        for line in message.text.lines() {
            let indented = format!("    {line}");
            text.push_str(indented.trim_end());
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Live;
    use crate::host::fake::FakeHost;
    use chrono::DateTime;

    fn at(minute: u32) -> Time {
        let text = format!("2026-11-14T19:{minute:02}:00+00:00");
        DateTime::parse_from_rfc3339(&text).unwrap()
    }

    #[test]
    fn the_learners_words_keep_their_first_lines_indentation_and_last_lines_spaces() {
        for (typed, kept) in [
            (
                "    let x = 1;\n    x + 1   ",
                "    let x = 1;\n    x + 1   ",
            ),
            ("\n  \n\t  indented\nnext  \n \n\n", "\t  indented\nnext  "),
            ("\r\n  a\r\n  b  \r\n", "  a\r\n  b  "),
            ("word", "word"),
        ] {
            assert_eq!(check_words(typed, &None).unwrap(), kept, "{typed:?}");
        }
        assert!(check_words(" \n\t\n  ", &None).is_err());
    }

    fn entry(id: &str, role: &str) -> Entry {
        Entry {
            id: id.to_string(),
            host: "fake".to_string(),
            name: format!("name-{id}"),
            role: role.to_string(),
            topic: Some("rust".to_string()),
            node: Some("r1.2".to_string()),
            started: at(0),
            instance: None,
            claimed: false,
        }
    }

    fn to(session: &str) -> Target<'_> {
        Target { session, run: None }
    }

    /// A fake host whose sessions all report this status.
    fn host_with(ids: &[&str], status: Option<&str>) -> FakeHost {
        let host = FakeHost::new(ids, ids.first().copied());
        for live in host.live.borrow_mut().iter_mut() {
            live.status = status.map(str::to_string);
        }
        host
    }

    fn set_status(host: &FakeHost, status: Option<&str>) {
        for live in host.live.borrow_mut().iter_mut() {
            live.status = status.map(str::to_string);
        }
    }

    fn texts(host: &FakeHost) -> Vec<(String, String)> {
        host.sent.borrow().clone()
    }

    #[test]
    fn an_ask_is_open_until_a_delivered_reply_or_the_next_ask_of_its_session() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        registry::add(
            &registry::hold(root).unwrap(),
            entry("t2", "examiner"),
            None,
        )
        .unwrap();
        let host = host_with(&["t1", "t2"], Some("done"));
        let first = post(root, Some(&host), Kind::Ask, "What moves?", None, at(1)).unwrap();
        assert_eq!(first.id, "m1");
        let log = read(root).unwrap();
        assert_eq!(
            open_question(&log, &entry("t1", "tutor")),
            Some("m1".to_string())
        );
        assert_eq!(open_question(&log, &entry("t2", "tutor")), None);
        let early = post(root, Some(&host), Kind::Ask, "What copies?", None, at(2)).unwrap_err();
        assert!(
            early
                .to_string()
                .starts_with("the learner has not answered your question m1 yet"),
            "{early}"
        );
        let mut told = Message::new(&entry("t1", "tutor"), Kind::Tell, "too hard", at(2));
        told.delivered = Some(true);
        append(root, told).unwrap();

        let second = post(root, Some(&host), Kind::Ask, "What copies?", None, at(2)).unwrap();
        let log = read(root).unwrap();
        assert_eq!(
            ask_state(&log, 0),
            AskState::Superseded {
                by: second.id.clone()
            }
        );
        assert_eq!(
            open_question(&log, &entry("t1", "tutor")),
            Some(second.id.clone())
        );

        let refused = reply(
            root,
            Some(&host),
            "m1",
            "a String",
            None,
            Duration::ZERO,
            at(3),
        )
        .unwrap();
        assert!(!refused.delivered);
        assert!(texts(&host).is_empty());
        let done = reply(
            root,
            Some(&host),
            &second.id,
            "  an i32\n",
            None,
            Duration::ZERO,
            at(4),
        )
        .unwrap();
        assert!(done.delivered, "{done:?}");
        assert_eq!(
            texts(&host),
            [("t1".to_string(), "[m3]   an i32".to_string())],
            "the answer starts with the id of the question it answers"
        );
        let log = read(root).unwrap();
        assert_eq!(open_question(&log, &entry("t1", "tutor")), None);
        let ids: Vec<&str> = log.iter().map(|message| message.id.as_str()).collect();
        assert_eq!(
            ids,
            ["m1", "m2", "m3", "m4", "m5", "m5"],
            "a send is logged before and after"
        );
        assert_eq!(log[3].delivered, Some(false));
        assert!(log[4].pending);
        assert_eq!(log[5].delivered, Some(true));
        assert_eq!(log[5].answers.as_deref(), Some("m3"));
        assert_eq!(
            log[5].text, "  an i32",
            "the log keeps the learner's words as typed"
        );
    }

    #[test]
    fn a_reply_reaches_only_the_session_that_asked_while_it_waits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let host = host_with(&["t1"], Some("idle"));
        post(root, Some(&host), Kind::Ask, "Ready?", None, at(1)).unwrap();

        let refusals = [
            (
                Some("blocked"),
                "the tutor is waiting on a prompt in its own terminal; answer that there first",
            ),
            (
                Some("working"),
                "the tutor is still working; send your answer again shortly",
            ),
            (
                Some("error"),
                "the tutor is not waiting for you right now (error); send your answer again shortly",
            ),
            (
                None,
                "the tutor does not say when it is waiting, so it cannot take messages from you",
            ),
        ];
        for (status, reason) in refusals {
            set_status(&host, status);
            let refused =
                reply(root, Some(&host), "m1", "yes", None, Duration::ZERO, at(2)).unwrap();
            assert_eq!(refused.reason.as_deref(), Some(reason));
        }
        host.live.borrow_mut().clear();
        let ended = reply(root, Some(&host), "m1", "yes", None, Duration::ZERO, at(3)).unwrap();
        assert_eq!(ended.reason.unwrap(), "the tutor has closed");

        // Another session with the same id, started after the ask, is not the one that asked.
        let mut later = entry("t1", "tutor");
        later.started = at(4);
        registry::add(&registry::hold(root).unwrap(), later, None).unwrap();
        host.live.borrow_mut().push(Live {
            id: "t1".to_string(),
            name: None,
            status: Some("idle".to_string()),
            place: None,
            instance: None,
            cwd: None,
            made: None,
        });
        let other = reply(root, Some(&host), "m1", "yes", None, Duration::ZERO, at(5)).unwrap();
        assert_eq!(other.reason.unwrap(), "the tutor that asked has closed");
        assert!(texts(&host).is_empty());

        let unknown = reply(root, Some(&host), "m9", "yes", None, Duration::ZERO, at(6)).unwrap();
        assert_eq!(unknown.reason.unwrap(), "there is no such question");
        assert_eq!(
            read(root).unwrap().len(),
            7,
            "the unknown one is not logged"
        );
    }

    #[test]
    fn only_a_registered_session_speaks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let host = FakeHost::new(&["t1"], Some("t1"));
        let error = post(root, Some(&host), Kind::Say, "hi", None, at(1)).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("this session (t1) is not a session of this vault: opsi say"),
            "{error}"
        );
        let outside = FakeHost::new(&["t1"], None);
        let error = post(root, Some(&outside), Kind::Ask, "hi", None, at(1)).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("this process does not run in a session"),
            "{error}"
        );
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        assert!(post(root, Some(&host), Kind::Say, " \n", None, at(1)).is_err());
        assert!(post(root, None, Kind::Say, "hi", None, at(1)).is_err());
        assert!(read(root).unwrap().is_empty());
    }

    #[test]
    fn only_an_examiner_posts_results_and_they_end_its_exam() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let tutor = FakeHost::new(&["t1"], Some("t1"));
        let error = post_results(root, Some(&tutor), "All passed.", None, at(1)).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("only an examiner posts with --results"),
            "{error}"
        );
        assert!(read(root).unwrap().is_empty());

        let examiner = entry("t2", "examiner");
        registry::add(&registry::hold(root).unwrap(), examiner.clone(), None).unwrap();
        let host = FakeHost::new(&["t2"], Some("t2"));
        post(root, Some(&host), Kind::Say, "First question.", None, at(2)).unwrap();
        assert!(!posted_results(&read(root).unwrap(), &examiner));
        let results = post_results(root, Some(&host), "Both right.", None, at(3)).unwrap();
        assert_eq!((results.kind, results.results), (Kind::Say, true));
        let log = read(root).unwrap();
        assert!(posted_results(&log, &examiner));
        assert!(!log[0].results);

        let again = post_results(root, Some(&host), "And one more.", None, at(4)).unwrap_err();
        assert!(
            again.to_string().contains("has sent its results already"),
            "{again}"
        );
        let text = std::fs::read_to_string(path(root)).unwrap();
        assert_eq!(text.matches("\"results\":true").count(), 1, "{text}");
        let views = select(&read(root).unwrap(), None, None, &[], None).unwrap();
        let shown = messages_text(&views, at(5));
        assert!(
            shown.contains("m2 2026-11-14 19:03 t2 examiner rust/r1.2 say, results\n"),
            "{shown}"
        );
        assert!(
            shown.contains("m1 2026-11-14 19:02 t2 examiner rust/r1.2 say\n"),
            "{shown}"
        );
    }

    #[test]
    fn builders_and_scouts_neither_speak_to_the_learner_nor_take_pokes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (id, role) in [("t1", "builder"), ("t2", "scout")] {
            registry::add(&registry::hold(root).unwrap(), entry(id, role), None).unwrap();
            let host = FakeHost::new(&[id], Some(id));
            for kind in [Kind::Say, Kind::Ask] {
                let error = post(root, Some(&host), kind, "hi", None, at(1)).unwrap_err();
                assert!(
                    error
                        .to_string()
                        .starts_with(&format!("a {role} works without the learner")),
                    "{error}"
                );
            }
            let idle = host_with(&[id], Some("idle"));
            let error = poke(root, Some(&idle), id, at(2)).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("the {role} does not take messages from you")
            );
        }
        assert!(read(root).unwrap().is_empty());
        assert!(FakeHost::new(&["t1"], None).sent.borrow().is_empty());
    }

    #[test]
    fn a_poke_waits_its_turn_behind_another_send() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let host = host_with(&["t1"], Some("idle"));
        let sending = vault::lock(root, "reply").unwrap();
        let error = poke(root, Some(&host), "t1", at(1)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "opsi is busy with another session; send your poke again shortly"
        );
        assert!(texts(&host).is_empty());
        drop(sending);
        poke(root, Some(&host), "t1", at(2)).unwrap();
        assert_eq!(texts(&host).len(), 1);
    }

    #[test]
    fn a_request_a_press_of_start_made_says_to_press_start_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "dean"), None).unwrap();
        let host = host_with(&["t1"], Some("working"));
        let busy = tell_for_start(
            root,
            &host,
            to("t1"),
            "Start the placement check for Ownership in Rust.",
            Duration::ZERO,
            at(2),
        )
        .unwrap();
        assert_eq!(
            busy.reason.as_deref(),
            Some("the dean is still working; press Start again shortly")
        );
        let log = read(root).unwrap();
        assert_eq!(log[0].kind, Kind::Tell);
        assert_eq!(log[0].reason, busy.reason, "the log gives the same advice");
        assert!(texts(&host).is_empty());
    }

    #[test]
    fn the_learner_can_speak_first_and_the_open_question_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        registry::add(&registry::hold(root).unwrap(), entry("t2", "builder"), None).unwrap();
        let host = host_with(&["t1", "t2"], Some("idle"));
        post(root, Some(&host), Kind::Ask, "What moves?", None, at(1)).unwrap();

        let told = tell(
            root,
            Some(&host),
            to("name-t1"),
            "I am lost",
            None,
            Duration::ZERO,
            at(2),
        )
        .unwrap();
        assert!(told.delivered, "{told:?}");
        assert_eq!(
            texts(&host),
            [("t1".to_string(), "[tell] I am lost".to_string())],
            "a tell is marked so it is not taken for an answer"
        );
        let log = read(root).unwrap();
        assert_eq!(log[2].id, "m2");
        assert_eq!(log[2].kind, Kind::Tell);
        assert_eq!(log[2].session, "t1");
        assert_eq!(log[2].delivered, Some(true));
        assert_eq!(
            open_question(&log, &entry("t1", "tutor")),
            Some("m1".to_string())
        );

        set_status(&host, Some("working"));
        let busy = tell(
            root,
            Some(&host),
            to("t1"),
            "slower",
            None,
            Duration::ZERO,
            at(3),
        )
        .unwrap();
        assert_eq!(
            busy.reason.as_deref(),
            Some("the tutor is still working; send your message again shortly")
        );
        let builder = tell(
            root,
            Some(&host),
            to("t2"),
            "hello",
            None,
            Duration::ZERO,
            at(4),
        )
        .unwrap();
        assert_eq!(
            builder.reason.as_deref(),
            Some("the builder does not take messages from you")
        );
        let log = read(root).unwrap();
        assert_eq!(
            log.len(),
            5,
            "every tell to a session of the vault is logged"
        );
        assert_eq!(log[3].delivered, Some(false));

        let unknown = tell(
            root,
            Some(&host),
            to("t9"),
            "hello",
            None,
            Duration::ZERO,
            at(5),
        )
        .unwrap();
        assert_eq!(unknown.reason.as_deref(), Some("there is no such session"));
        assert_eq!(read(root).unwrap().len(), 5);
        assert_eq!(texts(&host).len(), 1);
    }

    #[test]
    fn a_tell_for_a_run_reaches_that_run_and_no_later_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let host = host_with(&["t1"], Some("idle"));
        let for_run = |session, run| Target {
            session,
            run: Some(run),
        };
        let told = tell(
            root,
            Some(&host),
            for_run("t1", at(0)),
            "one",
            None,
            Duration::ZERO,
            at(1),
        );
        assert!(told.unwrap().delivered);

        // The host gives t1 to a later tutor, under the same name.
        let mut later = entry("t1", "tutor");
        later.started = at(2);
        registry::add(&registry::hold(root).unwrap(), later, None).unwrap();
        for target in [for_run("t1", at(0)), for_run("name-t1", at(0))] {
            let refused = tell(
                root,
                Some(&host),
                target,
                "two",
                None,
                Duration::ZERO,
                at(3),
            );
            assert_eq!(refused.unwrap().reason.unwrap(), "the tutor has closed");
        }
        let unknown = tell(
            root,
            Some(&host),
            for_run("t1", at(9)),
            "two",
            None,
            Duration::ZERO,
            at(3),
        );
        assert_eq!(unknown.unwrap().reason.unwrap(), "there is no such session");
        let current = tell(
            root,
            Some(&host),
            for_run("t1", at(2)),
            "three",
            None,
            Duration::ZERO,
            at(4),
        );
        assert!(current.unwrap().delivered);
        let unnamed = tell(
            root,
            Some(&host),
            to("t1"),
            "four",
            None,
            Duration::ZERO,
            at(5),
        );
        assert!(unnamed.unwrap().delivered);

        let sent: Vec<String> = texts(&host).into_iter().map(|(_, text)| text).collect();
        assert_eq!(sent, ["[tell] one", "[tell] three", "[tell] four"]);
        let refused: Vec<Option<Time>> = read(root)
            .unwrap()
            .into_iter()
            .filter(|message| message.text == "two")
            .map(|message| message.run)
            .collect();
        assert_eq!(
            refused,
            [Some(at(0)), Some(at(0))],
            "kept with the run it was for"
        );
    }

    #[test]
    fn a_send_reaches_only_the_terminal_its_session_was_registered_in() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut tutor = entry("t1", "tutor");
        tutor.instance = Some("a".to_string());
        registry::add(&registry::hold(root).unwrap(), tutor, None).unwrap();
        registry::add(&registry::hold(root).unwrap(), entry("t2", "dean"), None).unwrap();
        let mut host = host_with(&["t1", "t2"], Some("idle"));
        host.set_instance("t1", "b");
        host.set_instance("t2", "z");
        let send = |host: &FakeHost, to_whom: &str, text: &str| {
            tell(
                root,
                Some(host),
                to(to_whom),
                text,
                None,
                Duration::ZERO,
                at(1),
            )
            .unwrap()
        };
        assert_eq!(
            send(&host, "t1", "one").reason.unwrap(),
            "the tutor has closed"
        );
        let poked = poke(root, Some(&host), "t1", at(1)).unwrap_err();
        assert_eq!(poked.to_string(), "the tutor has closed");

        host.set_instance("t1", "a");
        assert!(send(&host, "t1", "two").delivered);
        // An entry from before entries named their terminal is taken as it is.
        assert!(send(&host, "t2", "three").delivered);
        // The instance says which terminal it is, whatever name the learner gave it since;
        // without one, a terminal by another name is another session.
        host.live.borrow_mut()[0].name = Some("name-renamed".to_string());
        assert!(send(&host, "t1", "four").delivered);
        host.live.borrow_mut()[1].name = Some("name-other".to_string());
        host.live.borrow_mut()[1].instance = None;
        assert_eq!(
            send(&host, "t2", "not this").reason.unwrap(),
            "the dean has closed"
        );

        // Replaced between the last look and the send.
        host.replaces = Some("c".to_string());
        let late = send(&host, "t1", "five");
        assert_eq!(late.reason.unwrap(), "the tutor has closed");

        let sent: Vec<String> = texts(&host).into_iter().map(|(_, text)| text).collect();
        assert_eq!(sent, ["[tell] two", "[tell] three", "[tell] four"]);
        let five = read(root)
            .unwrap()
            .into_iter()
            .rfind(|message| message.text == "five");
        assert_eq!(five.unwrap().delivered, Some(false));
    }

    #[test]
    fn a_held_send_is_called_off_at_the_deadline_and_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let mut host = host_with(&["t1"], Some("idle"));
        host.holds = true;
        post(root, Some(&host), Kind::Ask, "Ready?", None, at(1)).unwrap();

        assert_eq!(
            MARGIN,
            Duration::from_secs(18),
            "the --help of reply, tell and poke says 18 s"
        );
        let begun = Instant::now();
        let held = reply(root, Some(&host), "m1", "yes", None, Duration::ZERO, at(2)).unwrap();
        let took = begun.elapsed();
        assert!(took >= registry::SEND_HOLD, "{took:?}");
        assert!(
            took < registry::SEND_HOLD + Duration::from_secs(1),
            "a held send lets go of the lock in time: {took:?}"
        );
        assert_eq!(
            held.reason.as_deref(),
            Some(
                "there is unsent text in the tutor's terminal; send or clear it there, then send \
                 your answer again"
            )
        );
        let log = read(root).unwrap();
        let views = select(&log, None, None, &[], None).unwrap();
        assert_eq!(
            views.len(),
            2,
            "the attempt and its outcome show as one message"
        );
        assert_eq!(views[1].message.delivered, Some(false));
        assert_eq!(views[0].state, Some("open"));
    }

    #[test]
    fn unsent_text_is_blamed_only_when_the_send_itself_was_held_that_long() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let mut host = host_with(&["t1"], Some("idle"));
        host.holds = true;
        host.looks_for = registry::SEND_HOLD - QUIET + Duration::from_secs(1);
        post(root, Some(&host), Kind::Ask, "Ready?", None, at(1)).unwrap();

        let held = reply(root, Some(&host), "m1", "yes", None, Duration::ZERO, at(2)).unwrap();
        assert_eq!(
            held.reason.as_deref(),
            Some("the tutor did not take your answer in time; send it again")
        );
    }

    #[test]
    fn after_a_cursor_comes_the_outcome_of_a_send_pending_at_it() {
        let mut pending = Message::new(&entry("t1", "tutor"), Kind::Tell, "hi", at(1));
        pending.id = "m1".to_string();
        pending.pending = true;
        let mut said = Message::new(&entry("t1", "tutor"), Kind::Say, "so", at(2));
        said.id = "m2".to_string();
        let mut done = pending.clone();
        done.pending = false;
        done.delivered = Some(true);
        let ids = |log: &[Message], after: &str| -> Vec<(String, Option<bool>)> {
            select(log, None, Some(after), &[], None)
                .unwrap()
                .iter()
                .map(|view| (view.message.id.clone(), view.message.delivered))
                .collect()
        };

        let mut log = vec![pending.clone()];
        assert!(ids(&log, "m1").is_empty());
        log.push(done.clone());
        assert_eq!(ids(&log, "m1"), [("m1".to_string(), Some(true))]);
        let log = vec![pending, said, done];
        assert_eq!(ids(&log, "m2"), [("m1".to_string(), Some(true))]);
        assert_eq!(
            ids(&log, "m1"),
            [("m1".to_string(), Some(true)), ("m2".to_string(), None)]
        );
    }

    #[test]
    fn a_send_with_no_outcome_reads_as_unconfirmed() {
        let mut attempt = Message::new(&entry("t1", "tutor"), Kind::Tell, "lost", at(1));
        attempt.id = "m1".to_string();
        attempt.pending = true;
        let log = vec![attempt];
        let views = select(&log, None, None, &[], None).unwrap();
        assert_eq!(views[0].unconfirmed, Some(None));
        let json = serde_json::to_value(&views[0]).unwrap();
        assert_eq!(json["delivered"], serde_json::Value::Null);
        assert_eq!(json.get("pending"), None);
        assert!(
            messages_text(&views, at(2)).contains(", not confirmed: opsi stopped while sending it")
        );
    }

    #[test]
    fn the_view_names_ask_states_and_closes_asks_whose_session_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let host = host_with(&["t1"], Some("idle"));
        post(
            root,
            Some(&host),
            Kind::Say,
            "Line one\nline two",
            None,
            at(1),
        )
        .unwrap();
        post(root, Some(&host), Kind::Ask, "Which?", None, at(2)).unwrap();
        let log = read(root).unwrap();
        let views = select(&log, Some("t1"), Some("m1"), &[], None).unwrap();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].state, Some("open"));
        assert_eq!(
            messages_text(&select(&log, None, None, &[], None).unwrap(), at(3)),
            "m1 2026-11-14 19:01 t1 tutor rust/r1.2 say\n    Line one\n    line two\n\
             m2 2026-11-14 19:02 t1 tutor rust/r1.2 ask (open)\n    Which?\n"
        );
        let east = DateTime::parse_from_rfc3339("2026-11-14T21:03:00+02:00").unwrap();
        assert!(
            messages_text(&views, east).starts_with("m2 2026-11-14 21:02 "),
            "times show in the offset of now"
        );
        assert!(select(&log, None, Some("m7"), &[], None).is_err());
        assert!(
            select(&log, Some("t2"), None, &[], None)
                .unwrap()
                .is_empty()
        );

        let live = reachable(root, Some(&host)).unwrap().unwrap();
        let views = select(&log, None, None, &[], Some(&live)).unwrap();
        assert_eq!(views[1].state, Some("open"));
        host.live.borrow_mut().clear();
        let live = reachable(root, Some(&host)).unwrap().unwrap();
        let views = select(&log, None, None, &[], Some(&live)).unwrap();
        assert_eq!(views[1].state, Some("closed"));
        let mut down = host_with(&["t1"], Some("idle"));
        down.down = true;
        assert_eq!(
            reachable(root, Some(&down)).unwrap(),
            None,
            "a host that cannot say closes nothing"
        );
        assert_eq!(reachable(root, None).unwrap(), None);
    }

    #[test]
    fn ids_count_past_any_fixed_width_and_stop_at_the_last() {
        let logged = |id: &str| {
            let mut message = Message::new(&entry("t1", "tutor"), Kind::Say, "hi", at(1));
            message.id = id.to_string();
            message
        };
        assert_eq!(next_id(&[logged("m2147483647")]).unwrap(), "m2147483648");
        assert!(next_id(&[logged(&format!("m{}", u64::MAX))]).is_err());
    }

    #[test]
    fn copies_whose_line_is_not_written_go_before_the_lock_is_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("drawing.txt");
        std::fs::write(&file, "a box").unwrap();
        let limits = crate::attach::Limits {
            max_files: 8,
            max_mb: 20,
        };
        // The log reads but cannot be written.
        std::fs::create_dir_all(root.join(".opsimath")).unwrap();
        std::fs::write(path(root), "").unwrap();
        let mut permissions = std::fs::metadata(path(root)).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(path(root), permissions).unwrap();
        let mut staged = crate::attach::stage(
            root,
            std::slice::from_ref(&file),
            limits,
            crate::attach::Sender::Learner,
        )
        .unwrap()
        .unwrap()
        .unwrap();
        let message = Message::new(&entry("t1", "tutor"), Kind::Tell, "", at(1));
        assert!(append_checked(root, message, None, Copies::Place(&mut staged)).is_err());
        assert!(
            !root.join(".opsimath/attachments/m1").exists(),
            "gone while the lock is held, not later, when m1 may be another message's"
        );
    }

    #[test]
    fn copies_stay_while_the_log_still_names_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let mut host = host_with(&["t1"], Some("idle"));
        host.breaks = Some(path(root));
        let file = root.join("drawing.txt");
        std::fs::write(&file, "a box").unwrap();
        let limits = crate::attach::Limits {
            max_files: 8,
            max_mb: 20,
        };
        let staged = crate::attach::stage(
            root,
            std::slice::from_ref(&file),
            limits,
            crate::attach::Sender::Learner,
        )
        .unwrap()
        .unwrap();
        let failed = tell(
            root,
            Some(&host),
            to("t1"),
            "",
            staged,
            Duration::ZERO,
            at(1),
        );
        assert!(failed.is_err());
        std::fs::remove_dir(path(root)).unwrap();
        std::fs::rename(root.join(".opsimath/messages.jsonl.aside"), path(root)).unwrap();
        let log = read(root).unwrap();
        assert!(log[0].pending, "{log:?}");
        assert_eq!(
            log[0].attachments[0].path.as_deref(),
            Some(".opsimath/attachments/m1/drawing.txt")
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".opsimath/attachments/m1/drawing.txt")).unwrap(),
            "a box",
            "the line that names the copy is the last word on it"
        );
    }

    #[test]
    fn the_copy_and_the_log_line_succeed_or_fail_together() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        registry::add(&registry::hold(root).unwrap(), entry("t1", "tutor"), None).unwrap();
        let host = host_with(&["t1"], Some("idle"));
        let file = root.join("drawing.txt");
        std::fs::write(&file, "a box").unwrap();
        let limits = crate::attach::Limits {
            max_files: 8,
            max_mb: 20,
        };
        let attachments = root.join(".opsimath").join("attachments");

        // The log cannot be written: nothing is sent and no copy stays.
        std::fs::create_dir_all(path(root)).unwrap();
        let staged = crate::attach::stage(
            root,
            std::slice::from_ref(&file),
            limits,
            crate::attach::Sender::Learner,
        )
        .unwrap()
        .unwrap();
        let failed = tell(
            root,
            Some(&host),
            to("t1"),
            "",
            staged,
            Duration::ZERO,
            at(1),
        );
        assert!(failed.is_err());
        assert!(!attachments.join("m1").exists());
        assert_eq!(
            std::fs::read_dir(attachments.join(".incoming"))
                .unwrap()
                .count(),
            0
        );
        assert!(texts(&host).is_empty());

        std::fs::remove_dir(path(root)).unwrap();
        let staged = crate::attach::stage(
            root,
            std::slice::from_ref(&file),
            limits,
            crate::attach::Sender::Learner,
        )
        .unwrap()
        .unwrap();
        let told = tell(
            root,
            Some(&host),
            to("t1"),
            "",
            staged,
            Duration::ZERO,
            at(2),
        )
        .unwrap();
        assert!(told.delivered, "{told:?}");
        assert_eq!(
            std::fs::read_to_string(attachments.join("m1").join("drawing.txt")).unwrap(),
            "a box"
        );
    }
}
