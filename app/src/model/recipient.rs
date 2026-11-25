//! Who the reply box writes to, and what becomes of its text: the learner's pick and
//! the pin that hold it, the line above the box, and what stays after a send or an appeal.

use crate::views::{Delivery, Kind, Message, Role, Session, Started, Time, Today};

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

/// The run the box wrote to, which closed while the learner was with it. Its chapter stays
/// open where it was, and until the learner goes on, the box writes to nobody: it never
/// turns to someone else by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Ended {
    pub id: String,
    pub run: Time,
    pub role: Role,
    /// The learner chose whom to write to since.
    pub gone_on: bool,
}

/// What became of the run the learner was with, `reading`, the run the box wrote to at the
/// read before. An ended run holds until the learner's choice, a `pick` of a live session
/// or of the dean, goes on from it. A run closes under the learner only when they had not
/// chosen anyone else meanwhile and are not starting a step, which replaces it.
pub fn ended_after(
    before: Option<Ended>,
    reading: Option<&Pin>,
    pick: Option<&Pick>,
    starting: bool,
    sessions: &[Session],
) -> Option<Ended> {
    let speaks = |id: &str, run: Option<Time>| {
        sessions
            .iter()
            .any(|s| s.role.speaks() && s.id == id && run.is_none_or(|run| s.run == run))
    };
    let chose = pick.is_some_and(|pick| match &pick.session {
        _ if pick.role == Role::Dean => true,
        Some(id) => speaks(id, None),
        None => sessions
            .iter()
            .any(|s| s.role == pick.role && s.role.speaks()),
    });
    if let Some(mut ended) = before {
        ended.gone_on |= chose;
        return Some(ended);
    }
    let Some(Pin::Run { id, run, role }) = reading else {
        return None;
    };
    (!speaks(id, Some(*run)) && !chose && !starting).then(|| Ended {
        id: id.clone(),
        run: *run,
        role: *role,
        gone_on: false,
    })
}

/// Whom the box writes to while a run has ended under the learner: nobody, until they go
/// on.
pub fn while_ended(recipient: Recipient, ended: Option<&Ended>) -> Recipient {
    match ended {
        Some(ended) if !ended.gone_on => Recipient::Closed(ended.role),
        _ => recipient,
    }
}

/// The box's hold after the learner goes on from `ended` to `to`: a draft written for the
/// run that closed goes with them, as their own choice; any other hold stays.
pub fn pin_after_go(pin: Option<Pin>, ended: &Ended, to: &Session) -> Option<Pin> {
    match pin {
        Some(Pin::Run { id, run, .. }) if id == ended.id && run == ended.run => {
            Pin::from(&Recipient::Session(to.clone()))
        }
        pin => pin,
    }
}

/// What the box's area says once the run the learner was with has closed, and the one way
/// on it offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Handoff {
    pub words: String,
    pub go: Go,
}

/// Where the hand-off's button goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Go {
    /// To the session open next, at its newest words.
    To(Session),
    /// To the next step, by starting it: its title and `opsi start`'s arguments.
    Start { title: String, args: Vec<String> },
    /// To the dean, who starts when the learner writes.
    Dean,
}

impl Go {
    pub fn label(&self) -> String {
        match self {
            Go::To(session) => format!("Go to the {}", session.role.name()),
            Go::Start { title, .. } => format!("Start: {title}"),
            Go::Dean => "Write to the dean".to_string(),
        }
    }
}

/// What the box's area says after the run `ended` closed: who closed, and who is open or
/// opening next, `next`, the session the box would write to now, with whether it has
/// written since. With nobody open, the way on is the next step when there is one, else
/// the dean.
pub fn handoff(
    ended: &Ended,
    next: &Recipient,
    messages: &[Message],
    step: Option<(String, Vec<String>)>,
) -> Handoff {
    let closed = format!("The {} has closed.", ended.role.name());
    let last = messages
        .iter()
        .filter(|m| m.session == ended.id && m.run == Some(ended.run))
        .map(|m| m.ts)
        .max();
    match next.session() {
        Some(session) => {
            let said: Vec<&Message> = messages
                .iter()
                .filter(|m| own(m, session) && matches!(m.kind, Kind::Say | Kind::Ask))
                .collect();
            let state = if said.iter().any(|m| last.is_none_or(|last| m.ts > last)) {
                "is open and has written"
            } else if said.is_empty() || session.working() {
                "is opening"
            } else {
                "is open"
            };
            Handoff {
                words: format!("{closed} The {} {state}.", session.role.name()),
                go: Go::To(session.clone()),
            }
        }
        None => Handoff {
            words: closed,
            go: match step {
                Some((title, args)) => Go::Start { title, args },
                None => Go::Dean,
            },
        },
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
/// learner began typing, or none if that one has closed. The learner's pick holds while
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
            return match speakers.iter().find(|s| s.id == *id && s.run == *run) {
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
            Some("closed. Your message stays here: clear the box, or ask the dean.")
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
        None => Err("opsi did not say why".into()),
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

/// The reply or tell of `text` the log holds for a send opsi gave no answer to, with its
/// outcome. Only what came after `after`, the newest message read before sending, counts.
pub fn logged(messages: &[Message], sent: &Sent) -> Option<Delivery> {
    let start = match sent.after {
        Some(id) => messages.iter().position(|m| m.id == id)? + 1,
        None => 0,
    };
    let found = messages[start..].iter().rev().find(|m| {
        m.kind == sent.kind
            && m.session == sent.session
            && m.ts >= sent.since
            && m.run == Some(sent.run)
            && m.answers.as_deref() == sent.question
            && m.text.trim() == sent.text.trim()
    })?;
    Some(Delivery {
        delivered: found.delivered?,
        reason: found.reason.clone(),
    })
}

/// A message on its way, for finding it in the log when opsi did not answer.
#[derive(Debug, Clone)]
pub struct Sent<'a> {
    /// The last message the window had read before sending.
    pub after: Option<&'a str>,
    /// When the send began, to the second, as the log records it.
    pub since: Time,
    pub session: &'a str,
    /// The run it went to; a message without a run is no run's, so never this send's.
    pub run: Time,
    /// The question it answers, for a reply.
    pub question: Option<&'a str>,
    pub kind: Kind,
    pub text: &'a str,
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

/// Whom the box holds to once a send that started a dean has given that dean's run: the
/// run, where it held to whichever dean opens.
pub fn pin_after_start(pin: Option<Pin>, started: Option<&(String, Time)>) -> Option<Pin> {
    match (pin, started) {
        (Some(Pin::NewDean), Some((id, run))) => Some(Pin::Run {
            id: id.clone(),
            run: *run,
            role: Role::Dean,
        }),
        (pin, _) => pin,
    }
}

/// Whether a refusal says the run it was for has closed, as opsi words it: "the tutor has
/// closed", or for an answer, "the tutor that asked has closed".
pub fn says_closed(reason: &str, role: Role) -> bool {
    let who = format!("the {}", role.name());
    reason == format!("{who} has closed") || reason == format!("{who} that asked has closed")
}

/// Whom the box holds to once its draft changed, by typing or by a file. An empty box
/// follows again, and an unheld one with a draft holds to `now`, whom it writes to unheld.
/// A held one stays held: only the learner's own choice moves a draft.
pub fn pin_after_change(pin: Option<Pin>, draft: bool, now: &Recipient) -> Option<Pin> {
    match (draft, pin) {
        (false, _) => None,
        (true, Some(pin)) => Some(pin),
        (true, None) => Pin::from(now),
    }
}

/// Whether the box is still held to the run a send went to, `to`, as when its text was sent:
/// only then can its text be what was sent. A box held to whichever dean opens is held to
/// no run yet.
pub fn held_to(pin: Option<&Pin>, to: Option<&(String, Time)>) -> bool {
    match (pin, to) {
        (Some(Pin::Run { id, run, .. }), Some((to_id, to_run))) => id == to_id && run == to_run,
        _ => false,
    }
}

/// Whom the box stays pinned to once a send arrived: no one when it is empty, else the
/// session the rest was typed or the files attached for.
pub fn pin_after_send(rest: &str, files: bool, pin: Option<Pin>) -> Option<Pin> {
    if rest.trim().is_empty() && !files {
        None
    } else {
        pin
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chapters::chapter_key;
    use crate::model::conversation_session;
    use crate::model::fixtures::{at, message, session, today, tutor};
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

    #[test]
    fn a_run_the_learner_reads_that_closes_holds_the_box_until_they_go_on() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-23T09:00:00Z");
        let reading = Pin::from(&Recipient::Session(examiner.clone()));
        let both = [examiner.clone(), dean.clone()];
        let only_dean = [dean.clone()];
        assert_eq!(
            ended_after(None, reading.as_ref(), None, false, &both),
            None,
            "still open"
        );
        let ended = ended_after(None, reading.as_ref(), None, false, &only_dean);
        assert_eq!(
            ended,
            Some(Ended {
                id: "t2".into(),
                run: examiner.run,
                role: Role::Examiner,
                gone_on: false
            })
        );
        let fallback = Recipient::Session(dean.clone());
        assert_eq!(
            while_ended(fallback.clone(), ended.as_ref()),
            Recipient::Closed(Role::Examiner),
            "the box does not turn to the dean by itself"
        );
        let to_closed = Pick {
            role: Role::Examiner,
            session: Some("t2".into()),
            after: 0,
        };
        assert!(
            ended_after(None, reading.as_ref(), Some(&to_closed), false, &only_dean).is_some(),
            "a choice of the run that closed is no choice of where to go"
        );
        let to_dean = Pick {
            role: Role::Dean,
            session: None,
            after: 0,
        };
        assert_eq!(
            ended_after(None, reading.as_ref(), Some(&to_dean), false, &only_dean),
            None,
            "the learner chose someone else before it closed"
        );
        assert_eq!(
            ended_after(None, reading.as_ref(), None, true, &only_dean),
            None,
            "a start the learner pressed replaces it"
        );
        let gone = ended_after(ended.clone(), None, Some(&to_dean), false, &only_dean);
        assert!(gone.as_ref().is_some_and(|ended| ended.gone_on), "{gone:?}");
        assert_eq!(while_ended(fallback.clone(), gone.as_ref()), fallback);
        assert_eq!(
            ended_after(gone.clone(), None, None, false, &only_dean),
            gone,
            "once gone on, it stays gone on"
        );
    }

    #[test]
    fn a_draft_for_the_run_that_closed_goes_on_with_the_learner() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-23T09:00:00Z");
        let tutor = tutor("t1", "2026-11-24T08:00:00Z");
        let ended = Ended {
            id: "t2".into(),
            run: examiner.run,
            role: Role::Examiner,
            gone_on: false,
        };
        let for_examiner = Pin::from(&Recipient::Session(examiner));
        assert_eq!(
            pin_after_go(for_examiner, &ended, &dean),
            Pin::from(&Recipient::Session(dean.clone()))
        );
        let for_tutor = Pin::from(&Recipient::Session(tutor));
        assert_eq!(pin_after_go(for_tutor.clone(), &ended, &dean), for_tutor);
        assert_eq!(pin_after_go(None, &ended, &dean), None);
    }

    #[test]
    fn the_box_area_says_who_closed_and_who_is_next() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-23T09:00:00Z");
        let mut tutor_next = tutor("t1", "2026-11-24T17:30:00Z");
        let ended = Ended {
            id: "t2".into(),
            run: examiner.run,
            role: Role::Examiner,
            gone_on: false,
        };
        let messages = vec![
            message("m1", &dean, Kind::Say, "2026-11-23T09:05:00Z"),
            message("m2", &examiner, Kind::Say, "2026-11-24T17:20:00Z"),
            message("m3", &dean, Kind::Say, "2026-11-24T17:25:00Z"),
        ];
        let next = Recipient::Session(dean.clone());
        let shown = handoff(&ended, &next, &messages, None);
        assert_eq!(
            shown.words,
            "The examiner has closed. The dean is open and has written."
        );
        assert_eq!(shown.go.label(), "Go to the dean");
        let quiet = handoff(&ended, &next, &messages[..2], None);
        assert_eq!(quiet.words, "The examiner has closed. The dean is open.");
        tutor_next.status = Some(crate::views::Status::Working);
        let opening = handoff(&ended, &Recipient::Session(tutor_next), &messages, None);
        assert_eq!(
            opening.words,
            "The examiner has closed. The tutor is opening."
        );
        assert_eq!(opening.go.label(), "Go to the tutor");
        let none = handoff(&ended, &Recipient::NewDean, &messages, None);
        assert_eq!(none.words, "The examiner has closed.");
        assert_eq!(none.go, Go::Dean);
        assert_eq!(none.go.label(), "Write to the dean");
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
    fn text_typed_while_a_dean_starts_is_held_to_the_dean_it_started() {
        let run = at("2026-11-24T09:00:00Z");
        let started = ("t9".to_string(), run);
        let held = pin_after_start(Some(Pin::NewDean), Some(&started));
        assert_eq!(
            held,
            Some(Pin::Run {
                id: "t9".into(),
                run,
                role: Role::Dean,
            })
        );
        let later = session("t7", Role::Dean, "2026-11-24T10:00:00Z");
        assert_eq!(
            recipient(&[later], &[], None, held.as_ref(), None),
            Recipient::Closed(Role::Dean),
            "a later dean does not take it"
        );
        assert_eq!(
            pin_after_start(Some(Pin::NewDean), None),
            Some(Pin::NewDean)
        );
        let tutor = Some(Pin::Run {
            id: "t1".into(),
            run,
            role: Role::Tutor,
        });
        assert_eq!(pin_after_start(tutor.clone(), Some(&started)), tutor);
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
    fn a_send_that_leaves_text_keeps_its_pin() {
        let pin = Some(Pin::Run {
            id: "t1".into(),
            run: at("2026-11-24T09:00:00Z"),
            role: Role::Tutor,
        });
        assert_eq!(pin_after_send("", false, pin.clone()), None);
        assert_eq!(
            pin_after_send("Also about lifetimes", false, pin.clone()),
            pin,
            "what was typed during the send stays with the session it was typed for"
        );
        assert_eq!(
            pin_after_send("", true, pin.clone()),
            pin,
            "so does a file attached during the send"
        );
    }

    #[test]
    fn a_file_moves_no_draft_and_only_holds_an_unheld_one() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let held = Pin::from(&Recipient::Session(tutor));
        let now = Recipient::Session(dean);
        assert_eq!(
            pin_after_change(held.clone(), true, &now),
            held,
            "a held draft stays with whom it was written for, whoever asks meanwhile"
        );
        assert_eq!(pin_after_change(None, true, &now), Pin::from(&now));
        assert_eq!(
            pin_after_change(held, false, &now),
            None,
            "an emptied box follows again"
        );
        assert_eq!(
            pin_after_change(None, true, &Recipient::Closed(Role::Tutor)),
            None
        );
    }

    #[test]
    fn a_finished_send_clears_only_text_still_held_to_the_run_it_went_to() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let to_tutor = (tutor.id.clone(), tutor.run);
        let held = Pin::from(&Recipient::Session(tutor.clone()));
        assert!(held_to(held.as_ref(), Some(&to_tutor)));
        let moved = Pin::from(&Recipient::Session(dean.clone()));
        assert!(
            !held_to(moved.as_ref(), Some(&to_tutor)),
            "moved to the dean while the send was on its way"
        );
        assert!(!held_to(None, Some(&to_tutor)));
        let later = Pin::Run {
            id: tutor.id.clone(),
            run: at("2026-11-24T10:00:00Z"),
            role: Role::Tutor,
        };
        assert!(!held_to(Some(&later), Some(&to_tutor)));
        let to_dean = (dean.id.clone(), dean.run);
        assert!(
            !held_to(Some(&Pin::NewDean), Some(&to_dean)),
            "a box moved to a new dean is not held to the dean the send went to"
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
            Some("closed. Your message stays here: clear the box, or ask the dean."),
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
            Err("opsi did not say why".to_string())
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
            after: Some("m2"),
            since: at("2026-11-24T17:19:59Z"),
            session: "t1",
            run: tutor.run,
            question: None,
            kind: Kind::Tell,
            text: "yes\n",
        };
        let outcome = logged(&log, &sent).unwrap();
        assert!(!outcome.delivered);
        assert_eq!(
            outcome.reason.as_deref(),
            Some("the tutor is still working")
        );
        assert_eq!(
            logged(&log[..2], &sent),
            None,
            "the same words sent before do not count"
        );
        let reply = Sent {
            kind: Kind::Reply,
            ..sent.clone()
        };
        assert_eq!(logged(&log, &reply), None, "an answer is not a tell");
        let other = Sent {
            session: "t9",
            ..sent.clone()
        };
        assert_eq!(logged(&log, &other), None);
        let gone = Sent {
            after: Some("gone"),
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &gone),
            None,
            "a log that no longer holds the mark says nothing"
        );
        let unread = Sent {
            after: None,
            ..sent.clone()
        };
        assert!(
            logged(&log, &unread).is_some(),
            "with nothing read before, the whole log, from when it was sent"
        );
        let older = Sent {
            after: None,
            since: at("2026-11-24T17:30:00Z"),
            ..sent.clone()
        };
        assert_eq!(
            logged(&log, &older),
            None,
            "the same words logged before the send began are another message"
        );
        let other_run = Sent {
            run: at("2026-11-24T18:00:00Z"),
            ..sent.clone()
        };
        assert_eq!(logged(&log, &other_run), None, "a later run of the session");
        let mut unplaced = log.clone();
        for m in &mut unplaced {
            m.run = None;
        }
        assert_eq!(
            logged(&unplaced, &unread),
            None,
            "a message without a run is no run's"
        );

        let mut answer = message("m4", &tutor, Kind::Reply, "2026-11-24T17:21:00Z");
        answer.text = "B".into();
        answer.answers = Some("q7".into());
        let log = vec![answer];
        let to = |question| Sent {
            after: None,
            since: at("2026-11-24T17:20:00Z"),
            session: "t1",
            run: tutor.run,
            question,
            kind: Kind::Reply,
            text: "B",
        };
        assert!(logged(&log, &to(Some("q7"))).is_some());
        assert_eq!(
            logged(&log, &to(Some("q8"))),
            None,
            "the same answer to another question"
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
