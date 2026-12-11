//! Who the reply box writes to, and what becomes of its text: the learner's pick and
//! the pin that hold it, the line above the box, and what stays after a send or an appeal.

use std::time::Duration;

use chrono::{DateTime, Local};

use crate::views::{
    Attachment, Delivery, Kind, Limits, Message, Role, Session, Started, Time, Today,
};

use super::aside::{Aside, Boxed, conversation, same};

/// Who the reply box writes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Recipient {
    Session(Session),
    /// No dean is open: sending starts one first.
    NewDean,
    /// The session the learner was writing to has closed. Nothing is sent until they
    /// choose again.
    Closed(Role),
}

impl Recipient {
    pub fn role(&self) -> Role {
        match self {
            Recipient::Session(session) => session.role,
            Recipient::NewDean => Role::Dean,
            Recipient::Closed(role) => *role,
        }
    }

    pub fn session(&self) -> Option<&Session> {
        match self {
            Recipient::Session(session) => Some(session),
            Recipient::NewDean | Recipient::Closed(_) => None,
        }
    }

    /// The run the box writes to, by session id and start: a host gives ids again.
    pub fn run(&self) -> Option<(String, Time)> {
        self.session().map(|s| (s.id.clone(), s.run))
    }
}

/// Whom the box wrote to when the learner began typing. It holds until the box is empty
/// again, so a session that asks or closes meanwhile does not take their text.
#[derive(Debug, Clone, PartialEq)]
pub enum Pin {
    Run { id: String, run: Time, role: Role },
    NewDean,
}

impl Pin {
    /// None for a recipient that has closed: there is nothing to hold to.
    pub fn from(recipient: &Recipient) -> Option<Pin> {
        match recipient {
            Recipient::Session(session) => Some(Pin::Run {
                id: session.id.clone(),
                run: session.run,
                role: session.role,
            }),
            Recipient::NewDean => Some(Pin::NewDean),
            Recipient::Closed(_) => None,
        }
    }
}

/// How long away from the window ends a stay.
pub const AWAY: Duration = Duration::from_secs(5 * 60);

/// The stay: the run the learner was reading at the thread's end, which closed. Its
/// chapter stays where it was, and the box's place says who closed and who is next.
#[derive(Debug, Clone, PartialEq)]
pub struct Stay {
    pub id: String,
    pub run: Time,
    pub role: Role,
    pub topic: Option<String>,
    pub began: DateTime<Local>,
}

/// What the window knows each time it works the thread out.
pub struct Look<'a> {
    /// The run the box wrote to the last time.
    pub reading: Option<&'a Pin>,
    /// The learner is on the thread, at its end or in the box's chapter, now.
    pub at_end: bool,
    /// The learner went somewhere or started something since the last time.
    pub went: bool,
    /// How long the learner was away from the window, when they have just come back.
    pub away: Option<Duration>,
    pub now: DateTime<Local>,
    pub sessions: &'a [Session],
    pub messages: &'a [Message],
}

/// The stay after `look`, by the one set of rules for it. It begins when the run the
/// learner was reading at the thread's end is no longer open and has words to show. It
/// ends when the learner goes somewhere or starts something, after five minutes away or a
/// change of day, or when that run is struck. One that ends does not begin again.
pub fn stay_after(before: Option<Stay>, look: &Look) -> Option<Stay> {
    let words = |id: &str, run: Time| {
        let mut own = look
            .messages
            .iter()
            .filter(|m| m.session == id && m.run == Some(run));
        let mut said = own.clone().filter(|m| !m.struck);
        (said.next().is_some(), own.any(|m| m.struck))
    };
    if let Some(stay) = before {
        let away = look.away.is_some_and(|away| away >= AWAY);
        let day = stay.began.date_naive() != look.now.date_naive();
        let struck = words(&stay.id, stay.run).1;
        return (!look.went && !away && !day && !struck).then_some(stay);
    }
    let Some(Pin::Run { id, run, role }) = look.reading else {
        return None;
    };
    let open = look
        .sessions
        .iter()
        .any(|s| s.role.speaks() && s.id == *id && s.run == *run);
    let (said, struck) = words(id, *run);
    let topic = look
        .messages
        .iter()
        .find(|m| m.session == *id && m.run == Some(*run))
        .and_then(|m| m.topic.clone());
    (!open && look.at_end && !look.went && said && !struck).then(|| Stay {
        id: id.clone(),
        run: *run,
        role: *role,
        topic,
        began: look.now,
    })
}

/// The stay on an exam whose room closed under the learner, `examiner`'s: it begins as
/// any stay does, but wherever the learner was in the thread, since they were in the room.
pub fn stay_after_exam(
    examiner: &Session,
    sessions: &[Session],
    messages: &[Message],
    now: DateTime<Local>,
) -> Option<Stay> {
    let pin = Pin::Run {
        id: examiner.id.clone(),
        run: examiner.run,
        role: examiner.role,
    };
    stay_after(
        None,
        &Look {
            reading: Some(&pin),
            at_end: true,
            went: false,
            away: None,
            now,
            sessions,
            messages,
        },
    )
}

/// Where the learner goes, from a stay or from wherever they are.
#[derive(Debug, Clone, PartialEq)]
pub enum Leave {
    /// To an open session: the hand-off's button, opening a conversation, an appeal.
    To(Session),
    /// To the dean: the open one, else whichever opens.
    Dean(Option<Session>),
    /// To the next step, by starting it.
    Start,
    Home,
}

/// The box as the learner leaves: whom they picked, whom its draft is held to, the
/// sessions open, whether the learner pressed a control of the thread that takes the draft
/// along, whether the draft was written for where they go, and how many messages the log
/// holds.
pub struct Held<'a> {
    pub pick: Option<Pick>,
    pub pin: Option<Pin>,
    pub sessions: &'a [Session],
    /// The hand-off's button, "Ask the dean" or a Start in the thread, with nothing over
    /// the box.
    pub takes: bool,
    /// The draft is an appeal the learner just put in the box for where they go.
    pub carry: bool,
    /// Drafts move as the learner goes: not while a start is on its way.
    pub moves: bool,
    pub after: usize,
}

/// The thread box's drafts: the one it shows, those put aside, opsi's limits on files, and
/// the sessions open, which say whose a draft for whichever dean opens is.
pub struct Drafts<'a> {
    pub boxed: &'a mut Boxed,
    pub aside: &'a mut Aside,
    pub limits: Option<Limits>,
    pub sessions: &'a [Session],
}

impl Drafts<'_> {
    /// Brings the draft of the conversation `to` into the box, before what it holds.
    fn bring(&mut self, to: &Pin) -> Option<Pin> {
        self.aside.bring(to, self.boxed, self.limits, self.sessions)
    }

    /// Puts the box's draft aside for `pin`'s conversation.
    fn put(&mut self, pin: Pin) {
        self.aside.put(pin, self.boxed, self.limits, self.sessions);
    }
}

/// The box once the learner has left.
#[derive(Debug, Clone, PartialEq)]
pub struct Left {
    pub pick: Option<Pick>,
    pub pin: Option<Pin>,
}

/// Ends the stay, then aims the box where the learner went. In that order, the box is
/// never aimed while the stay still has it writing to nobody. A draft belongs to the
/// conversation it was written in: leaving for another, it is put aside, and the box shows
/// the draft that conversation had, if any. A draft goes with the learner only when it is
/// theirs to take there: an appeal just put in the box, or a draft for a session that has
/// closed, when the learner pressed a control of the thread that takes it along; it then
/// comes after any draft the conversation had. A start puts a draft aside the same way,
/// and holds one it takes where it was, or to the run that closed, until `pin_after_step`
/// knows the session it started. Going Home leaves the box as it was.
pub fn leave_stay(stay: &mut Option<Stay>, held: Held, to: &Leave, mut drafts: Drafts) -> Left {
    let was = stay.take();
    let Held {
        pick,
        pin,
        sessions,
        takes,
        carry,
        moves,
        after,
    } = held;
    let draft = !drafts.boxed.is_empty();
    let chose = |role: Role, session: Option<String>| {
        Some(Pick {
            role,
            session,
            after,
        })
    };
    let (pick, to) = match to {
        Leave::Home => return Left { pick, pin },
        Leave::To(session) => (
            chose(session.role, Some(session.id.clone())),
            Pin::from(&Recipient::Session(session.clone())),
        ),
        Leave::Dean(dean) => (
            chose(Role::Dean, None),
            Some(match dean {
                Some(dean) => Pin::Run {
                    id: dean.id.clone(),
                    run: dean.run,
                    role: Role::Dean,
                },
                None => Pin::NewDean,
            }),
        ),
        Leave::Start => (None, None),
    };
    if !moves {
        return Left { pick, pin };
    }
    let written = pin
        .or_else(|| {
            was.map(|was| Pin::Run {
                id: was.id,
                run: was.run,
                role: was.role,
            })
        })
        .filter(|_| draft);
    let Some(written) = written else {
        // Words held to no one yet, as an appeal just put in the box, go where the
        // learner goes.
        let own = to.as_ref().and_then(|to| drafts.bring(to));
        let pin = if draft { to } else { own };
        return Left { pick, pin };
    };
    let same = to.as_ref().is_some_and(|to| same(to, &written, sessions));
    if !(same || carry || (takes && !is_open(&written, sessions))) {
        drafts.put(written);
        let pin = to.as_ref().and_then(|to| drafts.bring(to));
        return Left { pick, pin };
    }
    match to {
        Some(to) => {
            drafts.bring(&to);
            Left {
                pick,
                pin: Some(to),
            }
        }
        None => Left {
            pick,
            pin: Some(written),
        },
    }
}

/// A conversation open to write to: a session's run still open, or whichever dean opens.
pub fn is_open(pin: &Pin, sessions: &[Session]) -> bool {
    match pin {
        Pin::Run { id, run, .. } => sessions
            .iter()
            .any(|s| s.role.speaks() && s.id == *id && s.run == *run),
        Pin::NewDean => true,
    }
}

/// Whether a draft held to `pin` belongs to the conversation `to`: the same run, or a draft
/// for whichever dean opens, when `to` is a dean's.
pub fn owns(to: &Pin, pin: &Pin) -> bool {
    match (to, pin) {
        (Pin::Run { role, .. }, Pin::NewDean) => *role == Role::Dean,
        _ => to == pin,
    }
}

/// The box's hold once a session has started, `started`: any draft the box shows is put
/// aside with its own conversation, and the box shows the started session's own, then the
/// draft the learner's press of Start took along, `carried`, if any.
pub fn pin_after_step(
    pin: Option<Pin>,
    started: Pin,
    carried: Option<Boxed>,
    mut drafts: Drafts,
) -> Option<Pin> {
    if let Some(pin) = pin {
        drafts.put(pin);
    }
    let own = drafts.bring(&started);
    let Some(carried) = carried else {
        return own;
    };
    let dropped = drafts.boxed.join(carried, drafts.limits);
    drafts.aside.dropped.extend(dropped);
    Some(started)
}

/// Whether the hand-off's button takes the keyboard: not while something covers the
/// thread, not while the box holds words, and not from a field the learner is in.
pub fn handoff_takes_keys(covered: bool, typing: bool, elsewhere: bool) -> bool {
    !covered && !typing && !elsewhere
}

/// Whom the box writes to while a stay holds: nobody, so it never turns to someone else
/// by itself, unless it is `held` to a session with a draft the learner wrote: that
/// session, open or closed.
pub fn while_staying(recipient: Recipient, stay: Option<&Stay>, held: bool) -> Recipient {
    match stay {
        Some(stay) if !held => Recipient::Closed(stay.role),
        _ => recipient,
    }
}

/// What the box's place says while a stay holds, and its one button.
#[derive(Debug, Clone, PartialEq)]
pub struct Handoff {
    pub words: String,
    pub label: String,
    pub go: Go,
}

/// Where the hand-off's button goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Go {
    /// To the session open next, at its newest words.
    To(Session),
    /// To the next step, by starting it: `opsi start`'s arguments.
    Start(Vec<String>),
    /// To the dean, who starts when the learner writes.
    Dean,
}

/// What the box's place says during `stay`, as things are now: who closed, and who is
/// open or opening next, `next`, the session the box would write to without the stay,
/// with whether it has written since. Two sessions of one role are told apart by their
/// subjects, else as "another". With nobody open, the way on is the next step, `step`,
/// by its title, when there is one, else the dean. An examiner that is `exam`ining is
/// gone to in its room.
pub fn handoff(
    stay: &Stay,
    next: &Recipient,
    messages: &[Message],
    step: Option<(String, Vec<String>)>,
    today: Option<&Today>,
    exam: Option<bool>,
) -> Handoff {
    let title = |topic: &str| {
        today
            .and_then(|t| t.topic_titles.get(topic).cloned())
            .unwrap_or_else(|| topic.to_string())
    };
    let Some(session) = next.session() else {
        let closed = format!("The {} has closed.", stay.role.name());
        return match step {
            Some((title, args)) => Handoff {
                words: closed,
                label: format!("Start: {title}"),
                go: Go::Start(args),
            },
            None => Handoff {
                words: closed,
                label: "Write to the dean".into(),
                go: Go::Dean,
            },
        };
    };
    let role = session.role.name();
    let (gone, coming, there) = if session.role != stay.role {
        (
            format!("The {}", stay.role.name()),
            format!("The {role}"),
            format!("the {role}"),
        )
    } else {
        match (stay.topic.as_deref(), session.topic.as_deref()) {
            (Some(was), Some(is)) if was != is => (
                format!("The {role} ({})", title(was)),
                format!("The {role} ({})", title(is)),
                format!("the {role} ({})", title(is)),
            ),
            _ => (
                format!("The {role}"),
                format!("Another {role}"),
                format!("the other {role}"),
            ),
        }
    };
    // The log's order, not the clock's, says what came after: two messages can share a
    // second.
    let last = messages
        .iter()
        .rposition(|m| m.session == stay.id && m.run == Some(stay.run));
    let said = |m: &Message| own(m, session) && matches!(m.kind, Kind::Say | Kind::Ask);
    let wrote = messages
        .iter()
        .enumerate()
        .any(|(index, m)| said(m) && last.is_none_or(|last| index > last));
    let state = if wrote {
        "is open and has written"
    } else if session.blocked() {
        "is open, waiting on a prompt in its own terminal"
    } else if session.working() && !messages.iter().any(said) {
        "is opening"
    } else {
        "is open"
    };
    Handoff {
        words: format!("{gone} has closed. {coming} {state}."),
        label: match exam {
            Some(stepped_out) => super::room::RoomKind::of(today)
                .enter_label(stepped_out)
                .to_string(),
            None => format!("Go to {there}"),
        },
        go: Go::To(session.clone()),
    }
}

/// The learner's own choice of recipient: "Ask the dean".
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub role: Role,
    /// The session chosen, when the learner chose one, such as one of two tutors open;
    /// otherwise the open session of the role.
    pub session: Option<String>,
    /// How many messages the log held when the learner chose.
    pub after: usize,
}

/// The message belongs to this run of the session, as opsi says: a message without a run
/// is no run's.
pub(super) fn own(message: &Message, session: &Session) -> bool {
    message.session == session.id && !message.struck && message.run == Some(session.run)
}

/// The session the box writes to. While the box has text, the one it named when the
/// learner began typing, or none if that one has closed or examines. The learner's pick holds while
/// no other session has spoken since. An examiner that is `examining`, by id, is written to
/// only in its room, so the box never takes it on its own. Otherwise: the session whose question waits, else the one that spoke
/// last, else the newest. With no session open, the dean.
pub fn recipient(
    sessions: &[Session],
    messages: &[Message],
    pick: Option<&Pick>,
    pin: Option<&Pin>,
    examining: Option<&str>,
) -> Recipient {
    let speakers: Vec<&Session> = sessions.iter().filter(|s| s.role.speaks()).collect();
    match pin {
        Some(Pin::Run { id, run, role }) => {
            // Words held to an examiner that examines again wait until it stops: only its
            // room writes to it.
            let found = speakers.iter().find(|s| s.id == *id && s.run == *run);
            return match found.filter(|s| Some(s.id.as_str()) != examining) {
                Some(session) => Recipient::Session((*session).clone()),
                None => Recipient::Closed(*role),
            };
        }
        Some(Pin::NewDean) => {
            return match speakers.iter().find(|s| s.role == Role::Dean) {
                Some(dean) => Recipient::Session((*dean).clone()),
                None => Recipient::NewDean,
            };
        }
        None => {}
    }
    let speakers: Vec<&Session> = speakers
        .into_iter()
        .filter(|s| Some(s.id.as_str()) != examining)
        .collect();
    if let Some(pick) = pick.filter(|pick| !lapsed(pick, messages)) {
        let chosen = |s: &&&Session| match &pick.session {
            Some(id) => &s.id == id,
            None => s.role == pick.role,
        };
        return match speakers.iter().find(chosen) {
            Some(session) => Recipient::Session((*session).clone()),
            None if pick.role == Role::Dean => Recipient::NewDean,
            None => fallback(&speakers, messages),
        };
    }
    fallback(&speakers, messages)
}

/// What the line above the reply box says: whom it writes to, naming the subject when
/// another session of the same role is open, and the one state the box is in.
pub fn to_line(
    recipient: &Recipient,
    question: bool,
    fresh: bool,
    subject: Option<&str>,
) -> (String, Option<&'static str>) {
    let who = match subject {
        Some(subject) => format!("the {} ({subject})", recipient.role().name()),
        None => format!("the {}", recipient.role().name()),
    };
    let note = match (recipient, question, fresh) {
        (Recipient::Closed(_), _, _) => {
            Some("closed; your message stays here: clear the box, or ask the dean")
        }
        (Recipient::NewDean, _, _) => Some("the dean starts when you send"),
        (Recipient::Session(session), _, _) if session.blocked() => {
            Some("waiting on a prompt in its own terminal")
        }
        (Recipient::Session(_), true, false) => Some("answering the question above"),
        (Recipient::Session(_), true, true) => {
            Some("open now, answering its question, not the conversation above")
        }
        (Recipient::Session(_), false, true) => {
            Some("open now; a new message, not a reply to the conversation above")
        }
        (Recipient::Session(_), false, false) => None,
    };
    (who, note)
}

/// The subject to name beside the session the box writes to, when another open session
/// has its role, as two tutors of different subjects do.
pub fn twin_subject(
    recipient: &Recipient,
    sessions: &[Session],
    today: Option<&Today>,
) -> Option<String> {
    let session = recipient.session()?;
    let twins = sessions
        .iter()
        .filter(|s| s.role == session.role && s.id != session.id)
        .count();
    if twins == 0 {
        return None;
    }
    let topic = session.topic.as_deref()?;
    Some(
        today
            .and_then(|t| t.topic_titles.get(topic).cloned())
            .unwrap_or_else(|| topic.to_string()),
    )
}

/// The question a send from the thread's box answers: the open question of the session it
/// writes to, except an examiner's while it examines, which only the room answers, and
/// never for an appeal.
pub fn answers(recipient: &Recipient, examining: Option<&str>, appeal: bool) -> Option<String> {
    let session = recipient.session()?;
    if appeal || Some(session.id.as_str()) == examining {
        return None;
    }
    session.question.clone()
}

/// What came of `opsi start`: the role of the session it started, showed or found open,
/// else why nothing started.
pub fn start_outcome(started: &Started) -> Result<Option<Role>, String> {
    match &started.reason {
        Some(reason) => Err(reason.clone()),
        None if started.started || started.shown || started.id.is_some() => Ok(started.role),
        None => Err(super::NO_REASON.into()),
    }
}

/// Another session has spoken since the learner picked, so the pick no longer holds.
pub fn lapsed(pick: &Pick, messages: &[Message]) -> bool {
    let other = |m: &Message| match &pick.session {
        Some(id) => &m.session != id,
        None => m.role != pick.role,
    };
    messages
        .get(pick.after..)
        .unwrap_or_default()
        .iter()
        .any(|m| other(m) && !m.struck && matches!(m.kind, Kind::Say | Kind::Ask))
}

/// With no pin or pick: the session whose question waits, else the one that spoke last,
/// else the newest; with none open, a new dean.
fn fallback(speakers: &[&Session], messages: &[Message]) -> Recipient {
    let rank = |session: &Session| {
        let last = messages.iter().rposition(|m| own(m, session));
        (session.question.is_some(), last, session.started)
    };
    speakers
        .iter()
        .max_by_key(|session| rank(session))
        .map(|session| Recipient::Session((*session).clone()))
        .unwrap_or(Recipient::NewDean)
}

/// The message in `messages` that `sent` became once opsi logged it: the newest matching
/// non-struck reply or tell to its conversation logged after `sent.after` at or after
/// `sent.since`.
pub fn matched<'a>(
    messages: &'a [Message],
    sessions: &[Session],
    sent: &Sent,
) -> Option<&'a Message> {
    let start = match &sent.after {
        Some(id) => messages.iter().position(|m| m.id == *id)? + 1,
        None => 0,
    };
    let to = conversation(&sent.to, sessions);
    messages[start..].iter().rev().find(|m| {
        if m.struck || m.kind != sent.kind || m.ts < sent.since {
            return false;
        }
        if m.answers.as_deref() != sent.question.as_deref() {
            return false;
        }
        if m.text.trim() != sent.text.trim() || !same_files(&m.attachments, &sent.files) {
            return false;
        }
        match &to {
            Pin::Run { id, run, .. } => {
                m.session == *id
                    && match sent.kind {
                        Kind::Reply => m.run.is_none_or(|r| r == *run),
                        _ => m.run == Some(*run),
                    }
            }
            Pin::NewDean => m.role == Role::Dean,
        }
    })
}

fn same_files(attachments: &[Attachment], names: &[String]) -> bool {
    attachments.len() == names.len()
        && attachments
            .iter()
            .zip(names)
            .all(|(attachment, name)| attachment.name == *name)
}

/// `messages` without the log entry of an in-flight send, so every view reader (thread,
/// exam room, Home's conversations, stay) agrees until delivery finishes.
pub fn without_in_flight(
    messages: &[Message],
    sessions: &[Session],
    sent: Option<&Sent>,
) -> Vec<Message> {
    let Some(id) = sent
        .and_then(|s| matched(messages, sessions, s))
        .map(|m| m.id.as_str())
    else {
        return messages.to_vec();
    };
    messages.iter().filter(|m| m.id != id).cloned().collect()
}

/// The outcome the log holds for a send opsi gave no answer to.
pub fn logged(messages: &[Message], sessions: &[Session], sent: &Sent) -> Option<Delivery> {
    let found = matched(messages, sessions, sent)?;
    Some(Delivery {
        delivered: found.delivered?,
        reason: found.reason.clone(),
    })
}

/// A message on its way, for finding its entry in the log.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    /// The last message id the window had read before sending.
    pub after: Option<String>,
    /// When the send began, to the second, as the log records it.
    pub since: Time,
    /// The conversation it went to: a run, or whichever dean opens.
    pub to: Pin,
    /// The question it answers, for a reply.
    pub question: Option<String>,
    pub kind: Kind,
    pub text: String,
    /// Names of the attached files, in order.
    pub files: Vec<String>,
}

/// What the box holds once `sent` has arrived: empty, or what the learner added after it
/// while it was on its way. None when they changed the text itself, which then stays.
pub fn after_send(current: &str, sent: &str) -> Option<String> {
    let rest = current.trim_start().strip_prefix(sent.trim())?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim().to_string())
}

/// What the box holds after "Appeal this result": the appeal's first words, after an
/// appeal already there. None when it holds a draft to someone else, which stays as it
/// is.
/// `files`: files wait in the box, which are someone else's too unless it holds an
/// appeal already.
pub fn appeal_text(typed: &str, files: bool, draft: &str, appealing: bool) -> Option<String> {
    let typed = typed.trim();
    match (appealing, typed.is_empty()) {
        (true, true) => Some(draft.to_string()),
        (true, false) => Some(format!("{typed}\n\n{draft}")),
        (false, true) if !files => Some(draft.to_string()),
        (false, _) => None,
    }
}

/// The box still holds an appeal it was given: the first words of one are still in it.
pub fn still_appealing(text: &str, drafts: &[String]) -> bool {
    drafts.iter().any(|draft| text.contains(draft.trim()))
}

/// Whether a refusal says the run it was for has closed, as opsi words it: "the tutor has
/// closed", or for an answer, "the tutor that asked has closed".
pub fn says_closed(reason: &str, role: Role) -> bool {
    let who = format!("the {}", role.name());
    reason == format!("{who} has closed") || reason == format!("{who} that asked has closed")
}

/// Whom the box holds to once its draft changed, by typing or by a file. An empty box
/// follows again, and an unheld one with a draft holds to `now`, whom it writes to unheld,
/// or during a `stay`, when it writes to nobody, to the run that closed. A held one stays
/// held.
pub fn pin_after_change(
    pin: Option<Pin>,
    draft: bool,
    now: &Recipient,
    stay: Option<&Stay>,
) -> Option<Pin> {
    match (draft, pin) {
        (false, _) => None,
        (true, Some(pin)) => Some(pin),
        (true, None) => Pin::from(now).or_else(|| {
            stay.map(|stay| Pin::Run {
                id: stay.id.clone(),
                run: stay.run,
                role: stay.role,
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chapters::chapter_key;
    use crate::model::conversation_session;
    use crate::model::fixtures::{at, message, now, session, today, tutor};
    use crate::views::AskState;

    #[test]
    fn the_box_writes_to_the_session_whose_question_waits() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let messages = vec![
            message("m1", &tutor, Kind::Ask, "2026-11-24T17:20:00Z"),
            message("m2", &dean, Kind::Say, "2026-11-24T17:30:00Z"),
        ];
        tutor.question = Some("m1".into());
        let chosen = recipient(&[dean.clone(), tutor.clone()], &messages, None, None, None);
        assert_eq!(chosen, Recipient::Session(tutor.clone()));

        tutor.question = None;
        let chosen = recipient(&[dean.clone(), tutor], &messages, None, None, None);
        assert_eq!(
            chosen,
            Recipient::Session(dean),
            "else the one that spoke last"
        );
    }

    /// The examiner the learner was reading has closed, after saying something; the dean
    /// is open.
    fn closing() -> (Session, Session, Vec<Message>) {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T09:05:00Z"),
            message("m2", &examiner, Kind::Say, "2026-11-24T17:20:00Z"),
        ];
        (examiner, dean, messages)
    }

    fn look<'a>(
        reading: Option<&'a Pin>,
        sessions: &'a [Session],
        messages: &'a [Message],
    ) -> Look<'a> {
        Look {
            reading,
            at_end: true,
            went: false,
            away: None,
            now: now(),
            sessions,
            messages,
        }
    }

    #[test]
    fn a_stay_begins_only_on_a_closed_run_the_learner_reads_at_the_end_with_words_to_show() {
        let (examiner, dean, messages) = closing();
        let reading = Pin::from(&Recipient::Session(examiner.clone()));
        let open = [examiner.clone(), dean.clone()];
        let closed = [dean.clone()];
        assert_eq!(
            stay_after(None, &look(reading.as_ref(), &open, &messages)),
            None
        );
        let stay = stay_after(None, &look(reading.as_ref(), &closed, &messages));
        assert_eq!(
            stay.as_ref().map(|s| (s.id.as_str(), s.role)),
            Some(("t2", Role::Examiner))
        );
        let elsewhere = Look {
            at_end: false,
            ..look(reading.as_ref(), &closed, &messages)
        };
        assert_eq!(
            stay_after(None, &elsewhere),
            None,
            "scrolled up into another chapter, on Home or on Subjects, the box just follows"
        );
        let went = Look {
            went: true,
            ..look(reading.as_ref(), &closed, &messages)
        };
        assert_eq!(
            stay_after(None, &went),
            None,
            "a choice in the same moment wins"
        );
        assert_eq!(
            stay_after(None, &look(reading.as_ref(), &closed, &messages[..1])),
            None,
            "a run that closed having said nothing has nothing to stay on"
        );
        let mut struck = messages.clone();
        struck[1].struck = true;
        assert_eq!(
            stay_after(None, &look(reading.as_ref(), &closed, &struck)),
            None
        );
        assert_eq!(
            while_staying(Recipient::Session(dean), stay.as_ref(), false),
            Recipient::Closed(Role::Examiner),
            "while it holds, the box does not turn to the dean by itself"
        );
    }

    #[test]
    fn a_stay_ends_on_going_away_five_minutes_a_new_day_or_a_strike_whatever_comes_next() {
        let (examiner, dean, messages) = closing();
        let reading = Pin::from(&Recipient::Session(examiner.clone()));
        let tutor = tutor("t1", "2026-11-24T17:30:00Z");
        for open in [
            vec![],
            vec![dean.clone()],
            vec![tutor.clone()],
            vec![dean, tutor],
        ] {
            let base = look(reading.as_ref(), &open, &messages);
            let stay = stay_after(None, &base);
            assert!(stay.is_some(), "{open:?}");
            assert_eq!(stay_after(stay.clone(), &base), stay, "it holds");
            let short = Look {
                away: Some(AWAY - Duration::from_secs(1)),
                ..look(None, &open, &messages)
            };
            assert_eq!(stay_after(stay.clone(), &short), stay);
            let away = Look {
                away: Some(AWAY),
                ..look(reading.as_ref(), &open, &messages)
            };
            assert_eq!(stay_after(stay.clone(), &away), None, "{open:?}");
            let tomorrow = Look {
                now: now() + chrono::Duration::days(1),
                ..look(reading.as_ref(), &open, &messages)
            };
            assert_eq!(stay_after(stay.clone(), &tomorrow), None, "{open:?}");
            let went = Look {
                went: true,
                ..look(reading.as_ref(), &open, &messages)
            };
            assert_eq!(stay_after(stay.clone(), &went), None);
            let mut struck = messages.clone();
            struck[1].struck = true;
            assert_eq!(
                stay_after(stay.clone(), &look(reading.as_ref(), &open, &struck)),
                None
            );
        }
    }

    #[test]
    fn the_box_place_says_who_closed_and_who_is_next_as_things_are_now() {
        let (examiner, dean, mut messages) = closing();
        let reading = Pin::from(&Recipient::Session(examiner));
        let stay = stay_after(None, &look(reading.as_ref(), &[], &messages)).unwrap();
        let next = Recipient::Session(dean.clone());
        let quiet = handoff(&stay, &next, &messages, None, None, None);
        assert_eq!(quiet.words, "The examiner has closed. The dean is open.");
        assert_eq!(quiet.label, "Go to the dean");
        messages.push(message("m3", &dean, Kind::Say, "2026-11-24T17:25:00Z"));
        let wrote = handoff(&stay, &next, &messages, None, None, None);
        assert_eq!(
            wrote.words,
            "The examiner has closed. The dean is open and has written."
        );
        let mut opening = tutor("t1", "2026-11-24T17:30:00Z");
        opening.status = Some(crate::views::Status::Working);
        let tutor_next = handoff(
            &stay,
            &Recipient::Session(opening),
            &messages,
            None,
            None,
            None,
        );
        assert_eq!(
            tutor_next.words,
            "The examiner has closed. The tutor is opening."
        );
        assert_eq!(tutor_next.label, "Go to the tutor");
        let none = handoff(&stay, &Recipient::NewDean, &messages, None, None, None);
        assert_eq!(
            (none.words.as_str(), none.label.as_str(), none.go),
            ("The examiner has closed.", "Write to the dean", Go::Dean)
        );
        let step = Some(("Placement check".to_string(), vec!["go".to_string()]));
        let start = handoff(&stay, &Recipient::NewDean, &messages, step, None, None);
        assert_eq!(
            (start.label.as_str(), start.go),
            ("Start: Placement check", Go::Start(vec!["go".into()]))
        );
    }

    #[test]
    fn two_sessions_of_one_role_are_named_apart() {
        let rust = tutor("t1", "2026-11-24T16:00:00Z");
        let go = Session {
            topic: Some("go".into()),
            ..tutor("t3", "2026-11-24T16:30:00Z")
        };
        let messages = vec![
            message("m2", &go, Kind::Say, "2026-11-24T16:40:00Z"),
            message("m1", &rust, Kind::Say, "2026-11-24T17:00:00Z"),
        ];
        let reading = Pin::from(&Recipient::Session(rust));
        let stay = stay_after(None, &look(reading.as_ref(), &[], &messages)).unwrap();
        let plan = today(vec![]);
        let shown = handoff(
            &stay,
            &Recipient::Session(go.clone()),
            &messages,
            None,
            Some(&plan),
            None,
        );
        assert_eq!(
            (shown.words.as_str(), shown.label.as_str()),
            (
                "The tutor (Rust) has closed. The tutor (Go) is open.",
                "Go to the tutor (Go)"
            )
        );
        let examiner = session("t2", Role::Examiner, "2026-11-24T16:00:00Z");
        let again = session("t4", Role::Examiner, "2026-11-24T17:10:00Z");
        let said = vec![message("m1", &examiner, Kind::Say, "2026-11-24T17:00:00Z")];
        let reading = Pin::from(&Recipient::Session(examiner));
        let stay = stay_after(None, &look(reading.as_ref(), &[], &said)).unwrap();
        let shown = handoff(
            &stay,
            &Recipient::Session(again),
            &said,
            None,
            Some(&plan),
            None,
        );
        assert_eq!(
            (shown.words.as_str(), shown.label.as_str()),
            (
                "The examiner has closed. Another examiner is open.",
                "Go to the other examiner"
            )
        );
    }

    /// A stay on the examiner of `closing`, with words written for it in the box.
    fn staying() -> (Option<Stay>, Pin) {
        let (examiner, _, messages) = closing();
        let pin = Pin::from(&Recipient::Session(examiner)).unwrap();
        let stay = stay_after(None, &look(Some(&pin), &[], &messages));
        assert!(stay.is_some());
        (stay, pin)
    }

    /// The thread box's drafts over `boxed` and `aside`, with no limits on files.
    fn drafts<'a>(boxed: &'a mut Boxed, aside: &'a mut Aside) -> Drafts<'a> {
        Drafts {
            boxed,
            aside,
            limits: None,
            sessions: &[],
        }
    }

    #[test]
    fn leaving_a_stay_ends_it_first_then_aims_the_box_where_the_learner_went() {
        let (stay, written) = staying();
        let dean = session("t5", Role::Dean, "2026-11-24T09:00:00Z");
        let tutor = tutor("t1", "2026-11-24T17:30:00Z");
        let open = [dean.clone(), tutor.clone()];
        let held = |pin: Option<Pin>| Held {
            pick: None,
            pin,
            sessions: &open,
            takes: true,
            carry: false,
            moves: true,
            after: 7,
        };
        for (to, aimed) in [
            (Leave::To(tutor.clone()), Recipient::Session(tutor.clone())),
            (
                Leave::Dean(Some(dean.clone())),
                Recipient::Session(dean.clone()),
            ),
            (Leave::Dean(None), Recipient::NewDean),
        ] {
            for pin in [Some(written.clone()), None] {
                let mut left = stay.clone();
                let (mut boxed, mut aside) = (Boxed::words("for the examiner"), Aside::default());
                let after = leave_stay(
                    &mut left,
                    held(pin.clone()),
                    &to,
                    drafts(&mut boxed, &mut aside),
                );
                assert_eq!(left, None, "the stay ends first");
                assert_eq!(aside.pins().count(), 0, "the closed run's draft goes along");
                assert_eq!(boxed.text, "for the examiner");
                assert_eq!(after.pin, Pin::from(&aimed), "{to:?} with {pin:?}");
                assert_eq!(
                    after.pick.as_ref().map(|p| (p.role, p.after)),
                    Some((aimed.role(), 7))
                );
                let now_open = if aimed == Recipient::NewDean {
                    &open[1..]
                } else {
                    &open[..]
                };
                assert_eq!(
                    recipient(now_open, &[], after.pick.as_ref(), after.pin.as_ref(), None),
                    aimed,
                    "the box writes there, with what it held"
                );
            }
            let mut left = stay.clone();
            let (mut boxed, mut aside) = (Boxed::default(), Aside::default());
            let after = leave_stay(&mut left, held(None), &to, drafts(&mut boxed, &mut aside));
            assert_eq!(after.pin, None);
        }
    }

    #[test]
    fn leaving_a_stay_for_a_start_holds_the_box_to_the_session_that_starts() {
        let (stay, written) = staying();
        let open = [session("t5", Role::Dean, "2026-11-24T09:00:00Z")];
        let mut left = stay.clone();
        let held = Held {
            pick: None,
            pin: None,
            sessions: &open,
            takes: true,
            carry: false,
            moves: true,
            after: 0,
        };
        let (mut boxed, mut aside) = (Boxed::words("for the examiner"), Aside::default());
        let after = leave_stay(
            &mut left,
            held,
            &Leave::Start,
            drafts(&mut boxed, &mut aside),
        );
        assert_eq!(left, None);
        assert_eq!(after.pick, None);
        assert_eq!(
            after.pin,
            Some(written.clone()),
            "until the start lands, nothing is sent"
        );
        let started = tutor("t1", "2026-11-24T18:00:00Z");
        let to_started = Pin::from(&Recipient::Session(started)).unwrap();
        // The start holds the carried draft apart until it lands.
        let carried = std::mem::take(&mut boxed);
        let landed = pin_after_step(
            None,
            to_started.clone(),
            Some(carried),
            drafts(&mut boxed, &mut aside),
        );
        assert_eq!(
            landed,
            Some(to_started.clone()),
            "the draft the press took along"
        );
        assert_eq!(boxed.text, "for the examiner");
        let to_dean = Pin::from(&Recipient::Session(open[0].clone()));
        let mut shown = Boxed::words("for the dean");
        assert_eq!(
            pin_after_step(
                to_dean.clone(),
                to_started,
                None,
                drafts(&mut shown, &mut aside)
            ),
            None,
            "a draft the box shows for another session stays with it"
        );
        assert!(aside.pins().eq([&to_dean.unwrap()]));
    }

    #[test]
    fn going_home_ends_a_stay_and_leaves_the_box_as_it_was() {
        let (stay, written) = staying();
        let pick = Pick {
            role: Role::Dean,
            session: None,
            after: 3,
        };
        let mut left = stay;
        let held = Held {
            pick: Some(pick.clone()),
            pin: Some(written.clone()),
            sessions: &[],
            takes: false,
            carry: false,
            moves: true,
            after: 9,
        };
        let (mut boxed, mut aside) = (Boxed::words("for the examiner"), Aside::default());
        let after = leave_stay(
            &mut left,
            held,
            &Leave::Home,
            drafts(&mut boxed, &mut aside),
        );
        assert_eq!(left, None);
        assert_eq!((after.pick, after.pin), (Some(pick), Some(written)));
    }

    #[test]
    fn the_hand_off_says_what_is_true_of_the_next_session() {
        let (examiner, mut dean, mut messages) = closing();
        let reading = Pin::from(&Recipient::Session(examiner));
        let stay = stay_after(None, &look(reading.as_ref(), &[], &messages)).unwrap();
        let words = |dean: &Session, messages: &[Message]| {
            handoff(
                &stay,
                &Recipient::Session(dean.clone()),
                messages,
                None,
                None,
                None,
            )
            .words
        };
        dean.status = Some(crate::views::Status::Working);
        assert_eq!(
            words(&dean, &messages),
            "The examiner has closed. The dean is open.",
            "busy, but open since the morning"
        );
        dean.status = Some(crate::views::Status::Blocked);
        assert_eq!(
            words(&dean, &messages),
            "The examiner has closed. The dean is open, waiting on a prompt in its own terminal."
        );
        dean.status = Some(crate::views::Status::Idle);
        let mut same = message("m3", &dean, Kind::Say, "2026-11-24T17:20:00Z");
        same.text = "in the same second".into();
        messages.push(same);
        assert_eq!(
            words(&dean, &messages),
            "The examiner has closed. The dean is open and has written.",
            "written after, in the same second"
        );
        let fresh = session("t6", Role::Dean, "2026-11-24T17:21:00Z");
        assert_eq!(
            words(&fresh, &messages[..2]),
            "The examiner has closed. The dean is open."
        );
        let starting = Session {
            status: Some(crate::views::Status::Working),
            ..fresh
        };
        assert_eq!(
            words(&starting, &messages[..2]),
            "The examiner has closed. The dean is opening."
        );
    }

    #[test]
    fn a_tutor_closing_into_an_exam_offers_the_room() {
        let tutor = tutor("t1", "2026-11-24T16:00:00Z");
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:30:00Z");
        let messages = vec![
            message("m1", &tutor, Kind::Say, "2026-11-24T17:20:00Z"),
            message("m2", &examiner, Kind::Ask, "2026-11-24T17:31:00Z"),
        ];
        let reading = Pin::from(&Recipient::Session(tutor));
        let stay = stay_after(None, &look(reading.as_ref(), &[], &messages)).unwrap();
        let shown = handoff(
            &stay,
            &Recipient::Session(examiner.clone()),
            &messages,
            None,
            None,
            Some(false),
        );
        assert_eq!(
            (shown.words.as_str(), shown.label.as_str(), shown.go),
            (
                "The tutor has closed. The examiner is open and has written.",
                "Go to the exam",
                Go::To(examiner.clone())
            )
        );
        let returned = handoff(
            &stay,
            &Recipient::Session(examiner.clone()),
            &messages,
            None,
            None,
            Some(true),
        );
        assert_eq!(returned.label, "Back to the exam");

        // Walkthrough, confirming check, and quick check handoffs never say "exam".
        let mut walk = crate::model::fixtures::step(
            crate::views::StepKind::Gate,
            crate::views::StepStatus::Today,
            &["rust/r4.3"],
            Some(&["examiner"]),
        );
        walk.capstone = true;
        let walk_plan = crate::model::fixtures::today(vec![walk]);
        let shown = handoff(
            &stay,
            &Recipient::Session(examiner.clone()),
            &messages,
            None,
            Some(&walk_plan),
            Some(false),
        );
        assert_eq!(shown.label, "Go to the walkthrough");
        let returned = handoff(
            &stay,
            &Recipient::Session(examiner.clone()),
            &messages,
            None,
            Some(&walk_plan),
            Some(true),
        );
        assert_eq!(returned.label, "Back to the walkthrough");

        let mut confirm = crate::model::fixtures::step(
            crate::views::StepKind::Reviews,
            crate::views::StepStatus::Today,
            &["rust/r4.2"],
            Some(&["examiner"]),
        );
        confirm.capstone = true;
        let confirm_plan = crate::model::fixtures::today(vec![confirm]);
        let shown = handoff(
            &stay,
            &Recipient::Session(examiner),
            &messages,
            None,
            Some(&confirm_plan),
            Some(false),
        );
        assert_eq!(shown.label, "Go to the check");
    }

    #[test]
    fn the_hand_off_button_takes_keys_only_with_nothing_over_the_thread() {
        assert!(handoff_takes_keys(false, false, false));
        assert!(
            !handoff_takes_keys(true, false, false),
            "Subjects or a picture on top"
        );
        assert!(!handoff_takes_keys(false, true, false), "words in the box");
        assert!(!handoff_takes_keys(false, false, true), "focus elsewhere");
    }

    #[test]
    fn an_exam_that_ends_straight_into_another_session_stays_on_its_results() {
        let (examiner, dean, messages) = closing();
        let stay = stay_after_exam(&examiner, std::slice::from_ref(&dean), &messages, now());
        assert_eq!(stay.map(|s| s.id), Some("t2".to_string()));
        assert_eq!(
            stay_after_exam(&examiner, &[examiner.clone(), dean], &messages, now()),
            None,
            "an examiner still open keeps the box"
        );
    }

    #[test]
    fn words_that_reach_the_box_during_a_stay_stay_with_the_run_that_closed() {
        let (examiner, dean, messages) = closing();
        let reading = Pin::from(&Recipient::Session(examiner));
        let stay = stay_after(
            None,
            &look(reading.as_ref(), std::slice::from_ref(&dean), &messages),
        );
        let now = while_staying(Recipient::Session(dean.clone()), stay.as_ref(), false);
        let pin = pin_after_change(None, true, &now, stay.as_ref());
        assert_eq!(
            pin, reading,
            "words or a file that land now are held to the run that closed"
        );
        assert_eq!(now, Recipient::Closed(Role::Examiner));
        assert_eq!(
            recipient(&[dean], &messages, None, pin.as_ref(), None),
            now,
            "and still are once the stay ends"
        );
        let (who, note) = to_line(&now, false, false, None);
        assert_eq!(who, "the examiner");
        assert!(
            note.is_some_and(|note| note.starts_with("closed;")),
            "{note:?}"
        );
    }

    #[test]
    fn with_no_session_open_the_box_writes_to_a_new_dean() {
        let builder = session("t3", Role::Other, "2026-11-24T17:00:00Z");
        assert_eq!(
            recipient(&[builder], &[], None, None, None),
            Recipient::NewDean
        );
    }

    #[test]
    fn what_an_earlier_run_said_does_not_count_as_the_session_speaking() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:40:00Z");
        let earlier = Session {
            run: at("2026-11-24T16:00:00Z"),
            ..tutor.clone()
        };
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T17:20:00Z"),
            message("m2", &earlier, Kind::Say, "2026-11-24T17:30:00Z"),
        ];
        let chosen = recipient(&[dean.clone(), tutor], &messages, None, None, None);
        assert_eq!(chosen, Recipient::Session(dean));
    }

    #[test]
    fn a_message_without_a_run_is_no_runs_own() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let mut unplaced = message("m2", &tutor, Kind::Say, "2026-11-24T17:30:00Z");
        unplaced.run = None;
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-24T17:20:00Z"),
            unplaced,
        ];
        let chosen = recipient(&[dean.clone(), tutor], &messages, None, None, None);
        assert_eq!(chosen, Recipient::Session(dean));
    }

    #[test]
    fn a_refusal_that_says_the_run_closed_is_told_apart() {
        assert!(says_closed("the tutor has closed", Role::Tutor));
        assert!(says_closed(
            "the examiner that asked has closed",
            Role::Examiner
        ));
        assert!(!says_closed("the dean has closed", Role::Tutor));
        assert!(!says_closed("the tutor is still working", Role::Tutor));
    }

    #[test]
    fn asking_the_dean_holds_until_another_session_speaks() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        tutor.question = Some("m1".into());
        let mut messages = vec![message("m1", &tutor, Kind::Ask, "2026-11-24T17:20:00Z")];
        let pick = Pick {
            role: Role::Dean,
            session: None,
            after: messages.len(),
        };
        let sessions = [dean.clone(), tutor.clone()];
        let chosen = recipient(&sessions, &messages, Some(&pick), None, None);
        assert_eq!(chosen, Recipient::Session(dean.clone()));

        messages.push(message("m2", &tutor, Kind::Say, "2026-11-24T17:25:00Z"));
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), None, None),
            Recipient::Session(tutor.clone()),
            "the tutor spoke since"
        );
        let pinned = Pin::from(&recipient(&sessions, &messages, Some(&pick), None, None)).unwrap();
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), Some(&pinned), None),
            Recipient::Session(tutor.clone()),
            "a pick that lapsed does not come back when the learner types"
        );
        assert_eq!(
            recipient(&[], &messages, Some(&pick), None, None),
            Recipient::NewDean
        );
    }

    #[test]
    fn what_the_learner_types_goes_to_whom_the_box_named_when_they_began() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let messages = vec![message("m1", &dean, Kind::Say, "2026-11-24T17:20:00Z")];
        let sessions = [dean.clone(), tutor.clone()];
        let began = recipient(&sessions, &messages, None, None, None);
        assert_eq!(began, Recipient::Session(dean.clone()));
        let pinned = Pin::from(&began).unwrap();

        tutor.question = Some("m2".into());
        let mut later = messages.clone();
        later.push(message("m2", &tutor, Kind::Ask, "2026-11-24T17:21:00Z"));
        let sessions = [dean.clone(), tutor.clone()];
        assert_eq!(
            recipient(&sessions, &later, None, Some(&pinned), None),
            Recipient::Session(dean.clone()),
            "a question asked while the learner types does not take their text"
        );
        assert_eq!(
            recipient(&sessions, &later, None, None, None),
            Recipient::Session(tutor.clone()),
            "an empty box follows the question"
        );
        assert_eq!(
            recipient(&[tutor.clone()], &later, None, Some(&pinned), None),
            Recipient::Closed(Role::Dean),
            "the dean closed: the text goes nowhere else"
        );
        let reopened = Session {
            run: at("2026-11-24T17:30:00Z"),
            ..dean.clone()
        };
        assert_eq!(
            recipient(
                std::slice::from_ref(&reopened),
                &later,
                None,
                Some(&pinned),
                None
            ),
            Recipient::Closed(Role::Dean),
            "a new run under the same id is another session"
        );
        assert_eq!(
            recipient(
                std::slice::from_ref(&reopened),
                &later,
                None,
                Some(&Pin::NewDean),
                None
            ),
            Recipient::Session(reopened),
            "a new dean the learner was writing to is the one that opened"
        );
        assert_eq!(
            recipient(&[], &later, None, Some(&Pin::NewDean), None),
            Recipient::NewDean
        );
    }

    #[test]
    fn outside_the_room_the_box_never_answers_an_exam_question() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:10:00Z");
        examiner.question = Some("q".into());
        let mut question = message("q", &examiner, Kind::Ask, "2026-11-24T17:20:00Z");
        question.state = Some(AskState::Open);
        let messages = vec![question];
        let sessions = [dean.clone(), examiner.clone()];
        let examining = Some(examiner.id.as_str());
        assert_eq!(
            recipient(&sessions, &messages, None, None, examining),
            Recipient::Session(dean.clone()),
            "stepping out of the room writes to the dean"
        );
        assert_eq!(
            recipient(
                std::slice::from_ref(&examiner),
                &messages,
                None,
                None,
                examining
            ),
            Recipient::NewDean
        );
        let pick = Pick {
            role: Role::Examiner,
            session: None,
            after: 0,
        };
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), None, examining),
            Recipient::Session(dean),
            "not even when picked"
        );
        let to_examiner = Recipient::Session(examiner.clone());
        assert_eq!(answers(&to_examiner, examining, false), None);
        assert_eq!(
            answers(&to_examiner, None, false).as_deref(),
            Some("q"),
            "once it stops examining, its question is the box's"
        );
        assert_eq!(
            answers(&to_examiner, None, true),
            None,
            "an appeal is never sent as an answer"
        );
    }

    #[test]
    fn with_two_tutors_open_the_box_writes_to_the_one_chosen() {
        let go = Session {
            topic: Some("go".into()),
            ..tutor("t1", "2026-11-24T09:00:00Z")
        };
        let rust = Session {
            topic: Some("rust".into()),
            question: Some("m2".into()),
            ..tutor("t2", "2026-11-24T09:30:00Z")
        };
        let messages = vec![
            message("m1", &go, Kind::Say, "2026-11-24T09:05:00Z"),
            message("m2", &rust, Kind::Ask, "2026-11-24T09:35:00Z"),
        ];
        let sessions = [go.clone(), rust.clone()];
        let pick = Pick {
            role: Role::Tutor,
            session: conversation_session(&sessions, &chapter_key("t2", rust.run, false))
                .map(|s| s.id.clone()),
            after: messages.len(),
        };
        assert_eq!(
            recipient(&sessions, &messages, Some(&pick), None, None),
            Recipient::Session(rust.clone()),
            "the Rust tutor, though the Go tutor comes first"
        );
        let mut later = messages.clone();
        later.push(message("m3", &rust, Kind::Say, "2026-11-24T09:40:00Z"));
        assert!(
            !lapsed(&pick, &later),
            "the chosen tutor speaking keeps the choice"
        );
        later.push(message("m4", &go, Kind::Say, "2026-11-24T09:41:00Z"));
        assert!(lapsed(&pick, &later), "the other tutor speaking ends it");
    }

    #[test]
    fn an_appeal_never_takes_up_a_draft_to_someone_else() {
        let draft = "I think the grade on Moves and copies is wrong because";
        assert_eq!(
            appeal_text("", false, draft, false),
            Some(draft.to_string())
        );
        assert_eq!(
            appeal_text("Yes, the second arm.", false, draft, false),
            None,
            "a reply to the tutor stays the tutor's, untouched"
        );
        assert_eq!(
            appeal_text("", true, draft, false),
            None,
            "a file waiting for the tutor is not sent with the appeal"
        );
        assert_eq!(
            appeal_text(
                "I think the grade on Moves is wrong because I",
                false,
                draft,
                true
            ),
            Some(format!(
                "I think the grade on Moves is wrong because I\n\n{draft}"
            )),
            "a second appeal joins the first"
        );
        let drafts = [
            draft.to_string(),
            "I want to appeal the result of the review: ".into(),
        ];
        assert!(still_appealing(&format!("{draft} I said Copy."), &drafts));
        assert!(
            !still_appealing("Actually, the second arm returns Err.", &drafts),
            "the appeals' words were replaced: the box answers again"
        );
    }

    #[test]
    fn a_file_moves_no_draft_and_only_holds_an_unheld_one() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let held = Pin::from(&Recipient::Session(tutor));
        let now = Recipient::Session(dean);
        assert_eq!(
            pin_after_change(held.clone(), true, &now, None),
            held,
            "a held draft stays with whom it was written for, whoever asks meanwhile"
        );
        assert_eq!(pin_after_change(None, true, &now, None), Pin::from(&now));
        assert_eq!(
            pin_after_change(held, false, &now, None),
            None,
            "an emptied box follows again"
        );
        assert_eq!(
            pin_after_change(None, true, &Recipient::Closed(Role::Tutor), None),
            None
        );
    }

    #[test]
    fn the_line_above_the_box_says_one_state_at_a_time() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let open = Recipient::Session(tutor.clone());
        let words = |r: &Recipient, question, fresh| to_line(r, question, fresh, None).1;
        assert_eq!(words(&open, false, false), None);
        assert_eq!(
            words(&open, true, false),
            Some("answering the question above")
        );
        assert_eq!(
            words(&open, true, true),
            Some("open now, answering its question, not the conversation above")
        );
        assert_eq!(
            words(&open, false, true),
            Some("open now; a new message, not a reply to the conversation above")
        );
        assert_eq!(
            words(&Recipient::NewDean, false, true),
            Some("the dean starts when you send"),
            "nothing is open, so nothing reads as open now"
        );
        assert_eq!(
            words(&Recipient::Closed(Role::Tutor), true, true),
            Some("closed; your message stays here: clear the box, or ask the dean"),
            "a closed session is never open now"
        );
        assert_eq!(
            to_line(&open, false, false, Some("Rust")).0,
            "the tutor (Rust)"
        );
        assert_eq!(to_line(&open, false, false, None).0, "the tutor");

        let other = Session {
            topic: Some("go".into()),
            ..crate::model::fixtures::tutor("t2", "2026-11-24T09:10:00Z")
        };
        let rust = Session {
            topic: Some("rust".into()),
            ..tutor.clone()
        };
        let mut plan = today(vec![]);
        plan.topic_titles.insert("rust".into(), "Rust".into());
        let to_rust = Recipient::Session(rust.clone());
        assert_eq!(
            twin_subject(&to_rust, &[rust.clone(), other], Some(&plan)),
            Some("Rust".into())
        );
        assert_eq!(twin_subject(&to_rust, &[rust], Some(&plan)), None);
    }

    #[test]
    fn a_start_that_finds_its_session_open_goes_to_it() {
        let open: Started = serde_json::from_str(
            r#"{"id": "t5", "name": "opsi-dean", "role": "dean", "title": "Dean",
                "started": false, "shown": false, "closed": [], "reason": null}"#,
        )
        .unwrap();
        assert_eq!(start_outcome(&open), Ok(Some(Role::Dean)));
        let refused = Started {
            id: None,
            run: None,
            role: None,
            started: false,
            shown: false,
            reason: Some("the day's limit of new lessons is reached".into()),
            warnings: Vec::new(),
        };
        assert_eq!(
            start_outcome(&refused),
            Err("the day's limit of new lessons is reached".to_string())
        );
        let silent = Started {
            reason: None,
            ..refused
        };
        assert_eq!(
            start_outcome(&silent),
            Err(crate::model::NO_REASON.to_string())
        );
    }

    #[test]
    fn a_send_without_an_answer_reads_its_outcome_from_the_log() {
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:10:00Z");
        let mut earlier = message("m1", &tutor, Kind::Tell, "2026-11-24T17:00:00Z");
        earlier.text = "yes".into();
        let mut refused = message("m3", &tutor, Kind::Tell, "2026-11-24T17:20:00Z");
        refused.text = "yes".into();
        refused.delivered = Some(false);
        refused.reason = Some("the tutor is still working".into());
        let log = vec![
            earlier,
            message("m2", &tutor, Kind::Say, "2026-11-24T17:05:00Z"),
            refused,
        ];
        let sent = Sent {
            after: Some("m2".into()),
            since: at("2026-11-24T17:19:59Z"),
            to: Pin::Run {
                id: "t1".into(),
                run: tutor.run,
                role: Role::Tutor,
            },
            question: None,
            kind: Kind::Tell,
            text: "yes\n".into(),
            files: Vec::new(),
        };
        let sessions = [tutor.clone()];
        let outcome = logged(&log, &sessions, &sent).unwrap();
        assert!(!outcome.delivered);
        assert_eq!(
            outcome.reason.as_deref(),
            Some("the tutor is still working")
        );
        assert_eq!(
            logged(&log[..2], &sessions, &sent),
            None,
            "the same words sent before do not count"
        );
        let reply = Sent {
            kind: Kind::Reply,
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &sessions, &reply),
            None,
            "an answer is not a tell"
        );
        let other = Sent {
            to: Pin::Run {
                id: "t9".into(),
                run: tutor.run,
                role: Role::Tutor,
            },
            ..sent.clone()
        };
        assert_eq!(logged(&log, &sessions, &other), None);
        let gone = Sent {
            after: Some("gone".into()),
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &sessions, &gone),
            None,
            "a log that no longer holds the mark says nothing"
        );
        let unread = Sent {
            after: None,
            ..sent.clone()
        };
        assert!(
            logged(&log, &sessions, &unread).is_some(),
            "with nothing read before, the whole log, from when it was sent"
        );
        let older = Sent {
            after: None,
            since: at("2026-11-24T17:30:00Z"),
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &sessions, &older),
            None,
            "the same words logged before the send began are another message"
        );
        let other_run = Sent {
            to: Pin::Run {
                id: "t1".into(),
                run: at("2026-11-24T18:00:00Z"),
                role: Role::Tutor,
            },
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &sessions, &other_run),
            None,
            "a later run of the session"
        );
        let mut unplaced = log.clone();
        for m in &mut unplaced {
            m.run = None;
        }
        assert_eq!(
            logged(&unplaced, &sessions, &unread),
            None,
            "a tell without a run is no run's"
        );

        let mut answer = message("m4", &tutor, Kind::Reply, "2026-11-24T17:21:00Z");
        answer.text = "B".into();
        answer.answers = Some("q7".into());
        let log = vec![answer.clone()];
        let to = |question: Option<&str>| Sent {
            after: None,
            since: at("2026-11-24T17:20:00Z"),
            to: Pin::Run {
                id: "t1".into(),
                run: tutor.run,
                role: Role::Tutor,
            },
            question: question.map(str::to_string),
            kind: Kind::Reply,
            text: "B".into(),
            files: Vec::new(),
        };
        assert!(logged(&log, &sessions, &to(Some("q7"))).is_some());
        assert_eq!(
            logged(&log, &sessions, &to(Some("q8"))),
            None,
            "the same answer to another question"
        );
        let mut runless_answer = answer;
        runless_answer.run = None;
        assert!(
            logged(&[runless_answer], &sessions, &to(Some("q7"))).is_some(),
            "a reply to a runless ask still matches"
        );
    }

    #[test]
    fn a_stale_cursor_with_an_earlier_tell_still_hides_only_the_in_flight_send() {
        let dean = session("t5", Role::Dean, "2026-11-24T16:00:00Z");
        let sessions = [dean.clone()];
        let say = message("m1", &dean, Kind::Say, "2026-11-24T16:05:00Z");
        let mut outside = message("m2", &dean, Kind::Tell, "2026-11-24T16:06:00Z");
        outside.text = "First tell outside".into();
        outside.delivered = Some(true);
        let mut pending = message("m3", &dean, Kind::Tell, "2026-11-24T16:06:01Z");
        pending.text = "Second tell from app".into();
        pending.delivered = None;

        let sent = Sent {
            after: Some("m1".into()),
            since: at("2026-11-24T16:06:00Z"),
            to: Pin::from(&Recipient::Session(dean.clone())).unwrap(),
            question: None,
            kind: Kind::Tell,
            text: "Second tell from app".into(),
            files: Vec::new(),
        };

        // Before opsi logs m3, the earlier external tell m2 must not match or be hidden.
        let before = [say.clone(), outside.clone()];
        assert_eq!(matched(&before, &sessions, &sent), None);
        let kept: Vec<String> = without_in_flight(&before, &sessions, Some(&sent))
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(kept, ["m1", "m2"]);

        // Once m3 is logged as pending, only m3 matches and is hidden; m2 stays visible.
        let during = [say.clone(), outside.clone(), pending.clone()];
        assert_eq!(
            matched(&during, &sessions, &sent).map(|m| m.id.as_str()),
            Some("m3")
        );
        let kept: Vec<String> = without_in_flight(&during, &sessions, Some(&sent))
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(kept, ["m1", "m2"]);

        // Even with identical text in the same second, reverse scan picks the newest (m3).
        let mut same_outside = outside.clone();
        same_outside.text = "Second tell from app".into();
        let both_same = [say.clone(), same_outside, pending.clone()];
        assert_eq!(
            matched(&both_same, &sessions, &sent).map(|m| m.id.as_str()),
            Some("m3")
        );

        // Files-only sends are distinguished by attachment names.
        let file = |name: &str| Attachment {
            name: name.into(),
            path: Some(name.into()),
            size: 10,
            media: "image/png".into(),
            scale: None,
        };
        let mut first_files = message("m4", &dean, Kind::Tell, "2026-11-24T16:06:05Z");
        first_files.text.clear();
        first_files.attachments = vec![file("a.png")];
        let mut second_files = message("m5", &dean, Kind::Tell, "2026-11-24T16:06:06Z");
        second_files.text.clear();
        second_files.delivered = None;
        second_files.attachments = vec![file("b.png")];
        let files_sent = Sent {
            after: Some("m1".into()),
            since: at("2026-11-24T16:06:05Z"),
            to: Pin::from(&Recipient::Session(dean.clone())).unwrap(),
            question: None,
            kind: Kind::Tell,
            text: String::new(),
            files: vec!["b.png".into()],
        };
        assert_eq!(
            matched(&[say.clone(), first_files.clone()], &sessions, &files_sent),
            None
        );
        assert_eq!(
            matched(&[say, first_files, second_files], &sessions, &files_sent)
                .map(|m| m.id.as_str()),
            Some("m5")
        );

        // NewDean matches a pending tell to the dean before sessions lists it.
        let new_dean_sent = Sent {
            after: None,
            since: at("2026-11-24T16:06:00Z"),
            to: Pin::NewDean,
            question: None,
            kind: Kind::Tell,
            text: "Second tell from app".into(),
            files: Vec::new(),
        };
        assert_eq!(
            matched(std::slice::from_ref(&pending), &[], &new_dean_sent).map(|m| m.id.as_str()),
            Some("m3")
        );
    }

    #[test]
    fn stay_after_ignores_a_pending_send_filtered_at_the_view_boundary() {
        let dean = session("t5", Role::Dean, "2026-11-24T16:00:00Z");
        let mut pending = message("m1", &dean, Kind::Tell, "2026-11-24T16:01:00Z");
        pending.text = "Plan my week".into();
        pending.delivered = None;
        let sent = Sent {
            after: None,
            since: at("2026-11-24T16:00:59Z"),
            to: Pin::from(&Recipient::Session(dean.clone())).unwrap(),
            question: None,
            kind: Kind::Tell,
            text: "Plan my week".into(),
            files: Vec::new(),
        };
        let raw = [pending];
        let shown = without_in_flight(&raw, &[], Some(&sent));
        let pin = Pin::Run {
            id: dean.id.clone(),
            run: dean.run,
            role: Role::Dean,
        };
        // With the raw log, stay_after would treat the pending line as spoken words.
        assert!(
            stay_after(
                None,
                &Look {
                    reading: Some(&pin),
                    at_end: true,
                    went: false,
                    away: None,
                    now: now(),
                    sessions: &[],
                    messages: &raw,
                },
            )
            .is_some()
        );
        // Through the shared view boundary, the closed silent session starts no stay.
        assert_eq!(
            stay_after(
                None,
                &Look {
                    reading: Some(&pin),
                    at_end: true,
                    went: false,
                    away: None,
                    now: now(),
                    sessions: &[],
                    messages: &shown,
                },
            ),
            None
        );
    }

    #[test]
    fn what_was_typed_during_a_send_stays_in_the_box() {
        assert_eq!(after_send("my answer", "my answer").as_deref(), Some(""));
        assert_eq!(
            after_send("  my answer\n", "my answer").as_deref(),
            Some("")
        );
        assert_eq!(
            after_send("my answer\nand more", "my answer").as_deref(),
            Some("and more"),
            "words added after it stay"
        );
        assert_eq!(
            after_send("my changed answer", "my answer"),
            None,
            "an edited text stays whole"
        );
        assert_eq!(after_send("my answers", "my answer"), None);
    }
}
