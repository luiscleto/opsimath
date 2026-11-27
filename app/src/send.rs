//! What a send does, without a window: answer the open question or tell a session
//! through opsi, starting a dean first when the box writes to one that is not open, and
//! what the boxes show when a send did not simply arrive or a press of Start did not
//! simply work.

use std::path::PathBuf;

use chrono::Local;

use crate::drafts::Which;
use crate::model::{self, Recipient};
use crate::opsi::{Opsi, TOO_OLD, To};
use crate::views::{Delivery, Kind, Role, Started, Time};

/// What a box says when a send did not simply arrive, or a press of Start did not simply
/// work.
pub enum Notice {
    Refused {
        role: Role,
        reason: String,
    },
    Unconfirmed(Role),
    /// The box holds a message to this session, which an appeal would mix with.
    Occupied(Role),
    /// opsi started or showed a session of this role, which is open, and says what went
    /// wrong around it.
    Warned {
        role: Role,
        warnings: Vec<String>,
    },
    /// A press of Start did not work, for this reason.
    NotStarted(String),
}

/// The notice of a start that worked, when opsi gave warnings with it.
pub fn warned(role: Role, warnings: Vec<String>) -> Option<Notice> {
    (!warnings.is_empty()).then_some(Notice::Warned { role, warnings })
}

/// Whether a start worked: opsi named the session and gave no reason it did not start.
pub fn start_worked(result: &anyhow::Result<Started>) -> bool {
    matches!(result, Ok(started) if started.id.is_some() && model::start_outcome(started).is_ok())
}

/// The notice a press of Start leaves: why it did not work, or what opsi warned of when
/// it did.
pub fn after_start(result: &anyhow::Result<Started>) -> Option<Notice> {
    match result {
        Ok(started) => match model::start_outcome(started) {
            Ok(role) => warned(role.unwrap_or(Role::Other), started.warnings.clone()),
            Err(reason) => Some(Notice::NotStarted(reason)),
        },
        Err(error) => Some(Notice::NotStarted(format!("{error:#}"))),
    }
}

/// What a notice says. `shown`: the thread already shows a refusal's reason. `drafted`:
/// the notice is the thread's box's, whose words went back to their draft; another box
/// keeps them.
pub fn notice_words(notice: &Notice, shown: bool, drafted: bool) -> String {
    let kept = if drafted {
        "It is back in your draft."
    } else {
        "Your message is still in the box."
    };
    match notice {
        Notice::Refused { role, .. } if shown => {
            format!("Not delivered to the {}. {kept}", role.name())
        }
        Notice::Refused { role, reason } => {
            format!("Not delivered to the {}: {reason}. {kept}", role.name())
        }
        Notice::Unconfirmed(role) => format!(
            "Could not confirm that the {} got this. Check before you send it again.",
            role.name()
        ),
        Notice::Occupied(role) => format!(
            "Your message to the {} is still in the box. Send it or clear it, then appeal.",
            role.name()
        ),
        Notice::Warned { role, warnings } => format!(
            "The {} is open, but opsi says: {}.",
            role.name(),
            warnings.join("; ")
        ),
        Notice::NotStarted(reason) => format!("Could not start it: {reason}."),
    }
}

/// Whether a notice shows under its box. `closed_above`: the role the line above the box
/// says has closed, so a refusal that says only that that role closed adds no second line.
/// While the line says anything else, as when the learner moved the box before the refusal
/// came, the refusal shows.
pub fn shown(notice: &Notice, closed_above: Option<Role>) -> bool {
    match notice {
        Notice::Refused { role, reason } => {
            !(closed_above == Some(*role) && model::says_closed(reason, *role))
        }
        Notice::Unconfirmed(_)
        | Notice::Occupied(_)
        | Notice::Warned { .. }
        | Notice::NotStarted(_) => true,
    }
}

/// The notice under its box in words, if it shows. `thread`: in the thread, whom its box
/// writes to, and the reason the thread shows under the learner's last message, which a
/// refusal then leaves out. `drafted`: the notice is the thread's box's, as `notice_words`
/// says.
pub fn notice_under(
    notice: &Notice,
    thread: Option<(&Recipient, Option<&str>)>,
    drafted: bool,
) -> Option<String> {
    let closed_above = match thread {
        Some((Recipient::Closed(role), _)) => Some(*role),
        _ => None,
    };
    if !shown(notice, closed_above) {
        return None;
    }
    let thread_shows = match (notice, thread) {
        (Notice::Refused { reason, .. }, Some((_, last))) => last == Some(reason.as_str()),
        _ => false,
    };
    Some(notice_words(notice, thread_shows, drafted))
}

/// What the boxes have to say. A send's notice and a start's are kept apart, as a start
/// can end while a send is on its way and the other way round.
#[derive(Default)]
pub struct Notices {
    /// What the last send left, and the box it is about.
    pub sent: Option<(Notice, Which)>,
    /// What the last press of Start left, wherever it was pressed.
    pub started: Option<Notice>,
}

impl Notices {
    /// Start is pressed: what the last one said no longer holds.
    pub fn start_pressed(&mut self) {
        self.started = None;
    }

    pub fn start_ended(&mut self, result: &anyhow::Result<Started>) {
        self.started = after_start(result);
    }

    /// The learner typed or sent: what the last send and the last start said both go.
    pub fn wrote(&mut self) {
        self.sent = None;
        self.started = None;
    }

    /// The notices under the box on screen, in words, the send's first. `boxes`: the boxes
    /// on screen. A send's notice shows under the box it is about; a start's under any box,
    /// as the learner may have left the place Start was pressed, or the start opened the
    /// exam room. `thread`: as `notice_under` takes it.
    pub fn under(
        &self,
        boxes: &[Which],
        thread: Option<(&Recipient, Option<&str>)>,
    ) -> Vec<String> {
        let sent = self
            .sent
            .iter()
            .filter(|(_, which)| boxes.contains(which))
            .map(|(notice, which)| (notice, *which == Which::Thread));
        let started = self.started.iter().filter(|_| !boxes.is_empty());
        let started = started.map(|notice| (notice, false));
        sent.chain(started)
            .filter_map(|(notice, drafted)| notice_under(notice, thread, drafted))
            .collect()
    }
}

/// Why nothing was sent to a dean an `opsi` too old to give its run has just opened.
fn opened_too_old() -> String {
    format!("a dean was opened, but {TOO_OLD}")
}

/// What `hand_over` did: how the send went, None when opsi did not say, and the run of the
/// dean it started first, if it started one, with opsi's warnings about that start.
pub struct Handed {
    pub delivery: Option<Delivery>,
    pub started: Option<(String, Time)>,
    pub warnings: Vec<String>,
}

/// What an empty box asks for.
/// What the thread's empty box says while a start is on its way, when it takes no words.
pub const STARTING: &str = "Starting… you can write once it has started";

pub fn placeholder(recipient: &Recipient, working: bool, question: bool) -> &'static str {
    match (recipient.role(), working, question) {
        (_, _, true) => "Write your answer",
        (Role::Tutor, true, _) => "Write a message. The tutor gets it when it stops working.",
        (Role::Examiner, true, _) => "Write a message. The examiner gets it when it stops working.",
        (Role::Dean, true, _) => "Write a message. The dean gets it when it stops working.",
        (Role::Dean, false, _) => {
            "Write to the dean: change the plan, add a subject, or ask anything"
        }
        (Role::Tutor, false, _) => "Write to the tutor",
        (Role::Examiner, false, _) => "Write to the examiner",
        (Role::Other, _, _) => "Write a message",
    }
}

/// What is sent of what the learner typed: from the line where the words begin to the
/// line where they end, each as typed, without the blank lines around them. Empty when it
/// holds no words.
pub fn as_sent(typed: &str) -> &str {
    let words = |c: char| !c.is_whitespace();
    let (Some(first), Some(last)) = (typed.find(words), typed.rfind(words)) else {
        return "";
    };
    let start = typed[..first].rfind(['\n', '\r']).map_or(0, |at| at + 1);
    let after = last + typed[last..].chars().next().map_or(0, char::len_utf8);
    let end = typed[after..]
        .find(['\n', '\r'])
        .map_or(typed.len(), |at| after + at);
    &typed[start..end]
}

/// Answers `question`, or tells the recipient's session, starting a dean first when the
/// box writes to one that is not open.
pub fn hand_over(
    opsi: &Opsi,
    recipient: &Recipient,
    question: Option<String>,
    text: &str,
    files: &[PathBuf],
    mark: Option<&str>,
) -> Handed {
    let refused = |reason: String| Handed {
        delivery: Some(Delivery {
            delivered: false,
            reason: Some(reason),
        }),
        started: None,
        warnings: Vec::new(),
    };
    let mut warnings = Vec::new();
    let (session, run, started) = match recipient {
        Recipient::Session(session) => (session.id.clone(), session.run, None),
        Recipient::Closed(role) => return refused(format!("the {} has closed", role.name())),
        Recipient::NewDean => match opsi.start(&["dean".to_string()]) {
            // opsi gives a reason with a dean it found open that closed before it was shown.
            Ok(Started {
                reason: Some(reason),
                ..
            }) => return refused(reason),
            Ok(started) => match (started.id, started.run) {
                (Some(id), Some(run)) => {
                    warnings = started.warnings;
                    (id.clone(), run, Some((id, run)))
                }
                (Some(_), None) => return refused(opened_too_old()),
                (None, _) => {
                    return refused(
                        started
                            .reason
                            .unwrap_or_else(|| "the dean could not be started".into()),
                    );
                }
            },
            Err(error) => return refused(format!("the dean could not be started: {error:#}")),
        },
    };
    Handed {
        delivery: send(opsi, &session, run, question, text, files, mark),
        started,
        warnings,
    }
}

/// Answers `question`, or tells the run `run` of `session`, and reads what opsi did not say
/// from the log.
fn send(
    opsi: &Opsi,
    session: &str,
    run: Time,
    question: Option<String>,
    text: &str,
    files: &[PathBuf],
    mark: Option<&str>,
) -> Option<Delivery> {
    // The log records seconds; a second early leaves no doubt the send's line counts.
    let since = (Local::now() - chrono::Duration::seconds(1)).fixed_offset();
    let kind = if question.is_some() {
        Kind::Reply
    } else {
        Kind::Tell
    };
    let to = match &question {
        Some(question) => To::Question(question),
        None => To::Run { session, run },
    };
    match opsi.send(to, text, files) {
        Ok(Some(delivery)) => Some(delivery),
        Ok(None) => {
            let messages = opsi.messages().ok()?;
            model::logged(
                &messages,
                &model::Sent {
                    after: mark,
                    since,
                    session,
                    run,
                    question: question.as_deref(),
                    kind,
                    text,
                },
            )
        }
        Err(error) => Some(Delivery {
            delivered: false,
            reason: Some(format!("{error:#}")),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Notice, Notices, after_start, as_sent, hand_over, notice_under, notice_words, shown,
        start_worked, warned,
    };
    use crate::drafts::Which;
    use crate::model::Recipient;
    use crate::opsi::tests::scripted;
    use crate::views::Role;
    use crate::views::Session;

    #[test]
    fn what_the_learner_typed_is_what_is_sent() {
        for (typed, sent) in [
            (
                "    let x = 1;\n    x + 1   ",
                "    let x = 1;\n    x + 1   ",
            ),
            ("\n  \n\t  indented\nnext  \n \n\n", "\t  indented\nnext  "),
            ("\r\n\r\n  a\r\n  b  \r\n", "  a\r\n  b  "),
            ("word", "word"),
            (" \n\t\n  ", ""),
            ("", ""),
        ] {
            assert_eq!(as_sent(typed), sent, "{typed:?}");
        }
    }

    #[test]
    fn a_send_starts_the_dean_it_needs_or_says_why_it_could_not() {
        let (dir, opsi) = scripted("no-dean", "echo 'error: no agent is set' >&2; exit 1");
        let refused = hand_over(&opsi, &Recipient::NewDean, None, "hello", &[], None)
            .delivery
            .unwrap();
        assert!(!refused.delivered);
        assert_eq!(
            refused.reason.as_deref(),
            Some("the dean could not be started: no agent is set")
        );
        let closed = hand_over(
            &opsi,
            &Recipient::Closed(Role::Tutor),
            None,
            "hello",
            &[],
            None,
        )
        .delivery
        .unwrap();
        assert_eq!(closed.reason.as_deref(), Some("the tutor has closed"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_tell_goes_to_the_run_the_box_holds_or_the_dean_just_started() {
        let (dir, opsi) = scripted(
            "tell-runs",
            "case \"$2\" in \
               start) cat \"$(dirname \"$0\")/started\" ;; \
               tell) printf '%s\\n' \"$@\" >> \"$(dirname \"$0\")/told\"; cat >/dev/null; \
                     echo '{\"delivered\": true}' ;; \
             esac",
        );
        let told = || std::fs::read_to_string(dir.join("told")).unwrap_or_default();
        let outcome = hand_over(&opsi, &Recipient::Session(tutor()), None, "hi", &[], None);
        assert!(outcome.delivery.unwrap().delivered);
        assert_eq!(outcome.started, None);
        assert!(
            told().contains("--run=2026-11-24T15:00:00+00:00\n"),
            "{}",
            told()
        );

        let started = r#"{"id":"t9","run":"2026-11-24T16:00:00Z","started":true,"shown":false}"#;
        std::fs::write(dir.join("started"), started).unwrap();
        let outcome = hand_over(&opsi, &Recipient::NewDean, None, "hi", &[], None);
        assert!(outcome.delivery.unwrap().delivered);
        let run = chrono::DateTime::parse_from_rfc3339("2026-11-24T16:00:00Z").unwrap();
        assert_eq!(outcome.started, Some(("t9".to_string(), run)));
        assert!(outcome.warnings.is_empty());

        // A start that worked, though a session it replaces could not be closed.
        let started = r#"{"id":"t9","run":"2026-11-24T16:00:00Z","started":true,"shown":false,
            "warnings":["could not close t4, which stays open: no such tab"]}"#;
        std::fs::write(dir.join("started"), started).unwrap();
        let outcome = hand_over(&opsi, &Recipient::NewDean, None, "hi", &[], None);
        assert!(outcome.delivery.unwrap().delivered);
        assert_eq!(outcome.started, Some(("t9".to_string(), run)));
        assert_eq!(
            outcome.warnings,
            ["could not close t4, which stays open: no such tab"]
        );
        assert!(
            told().contains("--run=2026-11-24T16:00:00+00:00\n--json\n--\nt9\n"),
            "{}",
            told()
        );

        // An opsi from before `start --json` gave the run.
        let _ = std::fs::remove_file(dir.join("told"));
        let started = r#"{"id":"t9","started":true,"shown":false}"#;
        std::fs::write(dir.join("started"), started).unwrap();
        let outcome = hand_over(&opsi, &Recipient::NewDean, None, "hi", &[], None)
            .delivery
            .unwrap();
        assert_eq!(
            outcome.reason.as_deref(),
            Some(
                "a dean was opened, but this opsi is too old to send a message to one \
                 session's run only; update opsi, then send it again"
            )
        );
        assert_eq!(told(), "", "no tell without its run");

        // A dean found open that closed before it could be shown: opsi exits 0 with a reason.
        let started = r#"{"id":"t9","run":"2026-11-24T16:00:00Z","started":false,"shown":false,"reason":"the dean has just closed; press Start again"}"#;
        std::fs::write(dir.join("started"), started).unwrap();
        let outcome = hand_over(&opsi, &Recipient::NewDean, None, "hi", &[], None);
        assert_eq!(outcome.started, None);
        let refused = outcome.delivery.unwrap();
        assert!(!refused.delivered);
        assert_eq!(
            refused.reason.as_deref(),
            Some("the dean has just closed; press Start again")
        );
        assert_eq!(told(), "", "nothing is sent to a dean that has closed");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn tutor() -> Session {
        let at = chrono::DateTime::parse_from_rfc3339("2026-11-24T15:00:00Z").unwrap();
        Session {
            id: "t1".into(),
            role: Role::Tutor,
            topic: None,
            node: None,
            started: at,
            status: None,
            question: None,
            run: at,
            follows: None,
            examining: None,
            attach: None,
        }
    }

    #[test]
    fn a_send_opsi_did_not_answer_is_read_from_the_log() {
        // Stamped a minute ahead, so it reads as logged after the send began however slow
        // the stand-in is to write: a line older than the send is another message.
        let now = (chrono::Utc::now() + chrono::Duration::minutes(1)).format("%Y-%m-%dT%H:%M:%SZ");
        let log = format!(
            r#"[{{"id":"m1","ts":"2026-11-24T16:00:00Z","session":"t1","role":"tutor","kind":"say","text":"hi"}},
                {{"id":"m2","ts":"{now}","session":"t1","run":"2026-11-24T15:00:00Z","role":"tutor","kind":"tell","text":"hello","delivered":false,"reason":"the tutor is still working"}}]"#
        );
        let (dir, opsi) = scripted(
            "unanswered",
            &format!("case \"$2\" in messages) echo '{log}' ;; *) cat >/dev/null ;; esac"),
        );
        let tutor = Session {
            id: "t1".into(),
            role: Role::Tutor,
            topic: None,
            node: None,
            started: chrono::DateTime::parse_from_rfc3339("2026-11-24T15:00:00Z").unwrap(),
            status: None,
            question: None,
            run: chrono::DateTime::parse_from_rfc3339("2026-11-24T15:00:00Z").unwrap(),
            follows: None,
            examining: None,
            attach: None,
        };
        let outcome = hand_over(
            &opsi,
            &Recipient::Session(tutor),
            None,
            "hello",
            &[],
            Some("m1"),
        )
        .delivery
        .unwrap();
        assert!(!outcome.delivered);
        assert_eq!(
            outcome.reason.as_deref(),
            Some("the tutor is still working")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_refusal_that_the_run_closed_shows_unless_the_line_above_says_that_role_closed() {
        let closed = Notice::Refused {
            role: Role::Tutor,
            reason: "the tutor has closed".into(),
        };
        let words = "Not delivered to the tutor: the tutor has closed. It is back in your draft.";
        let tutor_closed = Recipient::Closed(Role::Tutor);
        assert_eq!(
            notice_under(&closed, Some((&tutor_closed, None)), true),
            None,
            "the line above the box says it"
        );
        let dean_closed = Recipient::Closed(Role::Dean);
        assert_eq!(
            notice_under(&closed, Some((&dean_closed, None)), true).as_deref(),
            Some(words),
            "the line above the box says another role closed"
        );
        assert_eq!(
            notice_under(&closed, Some((&Recipient::NewDean, None)), true).as_deref(),
            Some(words),
            "the box was moved before the refusal came"
        );
        assert_eq!(
            notice_under(&closed, None, true).as_deref(),
            Some(words),
            "a box outside the thread has no line above it"
        );
        let working = Notice::Refused {
            role: Role::Tutor,
            reason: "the tutor is still working".into(),
        };
        assert!(notice_under(&working, Some((&tutor_closed, None)), true).is_some());
    }

    #[test]
    fn a_refusal_gives_its_reason_unless_the_thread_in_view_shows_it() {
        let refused = Notice::Refused {
            role: Role::Examiner,
            reason: "the examiner is still working".into(),
        };
        let reason = "Not delivered to the examiner: the examiner is still working.";
        assert_eq!(
            notice_words(&refused, false, true),
            format!("{reason} It is back in your draft.")
        );
        let shown = Some("the examiner is still working");
        assert_eq!(
            notice_under(&refused, Some((&Recipient::NewDean, shown)), true).as_deref(),
            Some("Not delivered to the examiner. It is back in your draft.")
        );
        assert_eq!(
            notice_under(&refused, None, false),
            Some(format!("{reason} Your message is still in the box.")),
            "another box keeps the words"
        );
    }

    #[test]
    fn a_start_that_did_not_work_says_why_under_the_box_whoever_it_writes_to() {
        let json = r#"{"id":"t9","started":false,"shown":false,"reason":"the dean has just closed; press Start again"}"#;
        let notice = after_start(&Ok(serde_json::from_str(json).unwrap())).unwrap();
        let words = "Could not start it: the dean has just closed; press Start again.";
        let tutor = Recipient::Session(tutor());
        let closed = Recipient::Closed(Role::Dean);
        for thread in [
            Some((&tutor, None)),
            Some((&closed, None)),
            Some((&Recipient::NewDean, None)),
            None,
        ] {
            assert_eq!(notice_under(&notice, thread, true).as_deref(), Some(words));
        }
        let failed = after_start(&Err(anyhow::anyhow!("opsi did not answer"))).unwrap();
        assert_eq!(
            notice_words(&failed, false, true),
            "Could not start it: opsi did not answer."
        );
        let json = r#"{"id":"t9","role":"dean","started":true,"shown":false}"#;
        assert!(after_start(&Ok(serde_json::from_str(json).unwrap())).is_none());
    }

    #[test]
    fn a_start_with_a_reason_did_not_work_though_opsi_named_a_session() {
        let refused = started(
            r#"{"id":"t9","started":false,"shown":false,"reason":"the dean has just closed; press Start again"}"#,
        );
        assert!(!start_worked(&refused));
        assert!(start_worked(&started(
            r#"{"id":"t9","role":"dean","started":true,"shown":false}"#
        )));
        assert!(!start_worked(&Err(anyhow::anyhow!("opsi did not answer"))));
    }

    #[test]
    fn a_start_that_warned_says_so_quietly_and_one_that_did_not_says_nothing() {
        assert!(warned(Role::Tutor, Vec::new()).is_none());
        let notice = warned(
            Role::Tutor,
            vec![
                "could not close t4, which stays open: no such tab".into(),
                "could not close t2: gone".into(),
            ],
        )
        .unwrap();
        assert!(shown(&notice, Some(Role::Tutor)));
        assert_eq!(
            notice_words(&notice, true, true),
            "The tutor is open, but opsi says: could not close t4, which stays open: \
             no such tab; could not close t2: gone."
        );
    }

    fn started(json: &str) -> anyhow::Result<crate::views::Started> {
        Ok(serde_json::from_str(json).unwrap())
    }

    const WARNED: &str = r#"{"id":"t9","role":"dean","started":false,"shown":true,
        "warnings":["the dean did not get your request: the dean was still working after 15 s; press Start again shortly"]}"#;
    const WARNING: &str = "The dean is open, but opsi says: the dean did not get your request: \
        the dean was still working after 15 s; press Start again shortly.";

    #[test]
    fn pressing_start_again_takes_away_what_the_last_start_said() {
        let mut notices = Notices::default();
        notices.start_ended(&started(WARNED));
        assert_eq!(notices.under(&[Which::Thread], None), [WARNING]);
        notices.start_pressed();
        assert!(
            notices.under(&[Which::Thread], None).is_empty(),
            "a warning goes as Start is pressed again"
        );
        notices.start_ended(&started(
            r#"{"id":"t9","role":"dean","started":false,"shown":true}"#,
        ));
        assert!(
            notices.under(&[Which::Thread], None).is_empty(),
            "a retry that worked says nothing"
        );

        notices.start_ended(&Err(anyhow::anyhow!("opsi did not answer")));
        notices.start_pressed();
        assert!(notices.under(&[Which::Thread], None).is_empty());
    }

    #[test]
    fn a_start_and_a_send_keep_their_own_notices_the_sends_first() {
        let unconfirmed =
            "Could not confirm that the tutor got this. Check before you send it again.";
        let not_started = "Could not start it: opsi did not answer.";
        let mut notices = Notices {
            sent: Some((Notice::Unconfirmed(Role::Tutor), Which::Thread)),
            started: None,
        };
        notices.start_pressed();
        notices.start_ended(&Err(anyhow::anyhow!("opsi did not answer")));
        assert_eq!(
            notices.under(&[Which::Thread], None),
            [unconfirmed, not_started],
            "a start that ends late leaves the send's notice"
        );
        notices.sent = Some((
            Notice::Refused {
                role: Role::Tutor,
                reason: "the tutor is still working".into(),
            },
            Which::Thread,
        ));
        assert_eq!(
            notices.under(&[Which::Thread], None),
            [
                "Not delivered to the tutor: the tutor is still working. It is back in your draft.",
                not_started
            ],
            "a send that ends late leaves the start's notice"
        );
        notices.wrote();
        assert!(notices.under(&[Which::Thread], None).is_empty());
    }

    #[test]
    fn a_starts_notice_shows_under_whichever_box_is_on_screen() {
        let mut notices = Notices::default();
        notices.start_ended(&started(WARNED));
        for boxes in [
            &[Which::Thread][..],
            &[Which::Dean],
            &[Which::Answer, Which::Ask],
        ] {
            assert_eq!(notices.under(boxes, None), [WARNING], "{boxes:?}");
        }
        assert!(notices.under(&[], None).is_empty(), "a page with no box");
        notices.sent = Some((Notice::Unconfirmed(Role::Dean), Which::Dean));
        assert_eq!(notices.under(&[Which::Thread], None), [WARNING]);
        assert_eq!(
            notices.under(&[Which::Dean], None),
            [
                "Could not confirm that the dean got this. Check before you send it again.",
                WARNING
            ]
        );
    }
}
