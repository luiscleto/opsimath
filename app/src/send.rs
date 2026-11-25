//! What a send does, without a window: answer the open question or tell a session
//! through opsi, starting a dean first when the box writes to one that is not open, and
//! the words a box shows when a send did not simply arrive.

use std::path::PathBuf;

use chrono::Local;

use crate::model::{self, Recipient};
use crate::opsi::{Opsi, TOO_OLD, To};
use crate::views::{Delivery, Kind, Role};

/// What happened to the last message the learner sent, when it did not simply arrive.
pub enum Notice {
    Refused {
        role: Role,
        reason: String,
    },
    Unconfirmed(Role),
    /// The box holds a message to this session, which an appeal would mix with.
    Occupied(Role),
}

/// What a notice says. `shown`: the thread already shows a refusal's reason.
pub fn notice_words(notice: &Notice, shown: bool) -> String {
    match notice {
        Notice::Refused { role, .. } if shown => format!(
            "Not delivered to the {}. Your message is still in the box.",
            role.name()
        ),
        Notice::Refused { role, reason } => format!(
            "Not delivered to the {}: {reason}. Your message is still in the box.",
            role.name()
        ),
        Notice::Unconfirmed(role) => format!(
            "Could not confirm that the {} got this. Check before you send it again.",
            role.name()
        ),
        Notice::Occupied(role) => format!(
            "Your message to the {} is still in the box. Send it or clear it, then appeal.",
            role.name()
        ),
    }
}

/// What an empty box asks for.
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

/// Answers `question`, or tells the recipient's session, starting a dean first when the
/// box writes to one that is not open.
pub fn hand_over(
    opsi: &Opsi,
    recipient: &Recipient,
    question: Option<String>,
    text: &str,
    files: &[PathBuf],
    mark: Option<&str>,
) -> Option<Delivery> {
    // The log records seconds; a second early leaves no doubt the send's line counts.
    let since = (Local::now() - chrono::Duration::seconds(1)).fixed_offset();
    let (session, run) = match recipient {
        Recipient::Session(session) => (session.id.clone(), session.run),
        Recipient::Closed(role) => {
            return Some(Delivery {
                delivered: false,
                reason: Some(format!("the {} has closed", role.name())),
            });
        }
        Recipient::NewDean => match opsi.start(&["dean".to_string()]) {
            Ok(started) => match (started.id, started.run) {
                (Some(id), Some(run)) => (id, run),
                (Some(_), None) => {
                    return Some(Delivery {
                        delivered: false,
                        reason: Some(TOO_OLD.to_string()),
                    });
                }
                (None, _) => {
                    return Some(Delivery {
                        delivered: false,
                        reason: Some(
                            started
                                .reason
                                .unwrap_or_else(|| "the dean could not be started".into()),
                        ),
                    });
                }
            },
            Err(error) => {
                return Some(Delivery {
                    delivered: false,
                    reason: Some(format!("the dean could not be started: {error:#}")),
                });
            }
        },
    };
    let kind = if question.is_some() {
        Kind::Reply
    } else {
        Kind::Tell
    };
    let to = match &question {
        Some(question) => To::Question(question),
        None => To::Run {
            session: &session,
            run,
        },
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
                    session: &session,
                    run: Some(run),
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
    use super::{Notice, hand_over, notice_words};
    use crate::model::Recipient;
    use crate::opsi::tests::scripted;
    use crate::views::Role;
    use crate::views::Session;

    #[test]
    fn a_send_starts_the_dean_it_needs_or_says_why_it_could_not() {
        let (dir, opsi) = scripted("no-dean", "echo 'error: no agent is set' >&2; exit 1");
        let refused = hand_over(&opsi, &Recipient::NewDean, None, "hello", &[], None).unwrap();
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
        assert!(outcome.unwrap().delivered);
        assert!(
            told().contains("--run=2026-11-24T15:00:00+00:00\n"),
            "{}",
            told()
        );

        let started = r#"{"id":"t9","run":"2026-11-24T16:00:00Z","started":true,"shown":false}"#;
        std::fs::write(dir.join("started"), started).unwrap();
        let outcome = hand_over(&opsi, &Recipient::NewDean, None, "hi", &[], None);
        assert!(outcome.unwrap().delivered);
        assert!(
            told().contains("--run=2026-11-24T16:00:00+00:00\n--json\n--\nt9\n"),
            "{}",
            told()
        );

        // An opsi from before `start --json` gave the run.
        let _ = std::fs::remove_file(dir.join("told"));
        let started = r#"{"id":"t9","started":true,"shown":false}"#;
        std::fs::write(dir.join("started"), started).unwrap();
        let outcome = hand_over(&opsi, &Recipient::NewDean, None, "hi", &[], None).unwrap();
        assert_eq!(outcome.reason.as_deref(), Some(crate::opsi::TOO_OLD));
        assert_eq!(told(), "", "no tell without its run");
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
                {{"id":"m2","ts":"{now}","session":"t1","role":"tutor","kind":"tell","text":"hello","delivered":false,"reason":"the tutor is still working"}}]"#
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
        .unwrap();
        assert!(!outcome.delivered);
        assert_eq!(
            outcome.reason.as_deref(),
            Some("the tutor is still working")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_refusal_gives_its_reason_unless_the_thread_in_view_shows_it() {
        let refused = Notice::Refused {
            role: Role::Examiner,
            reason: "the examiner is still working".into(),
        };
        let reason = "Not delivered to the examiner: the examiner is still working. Your message is still in the box.";
        assert_eq!(notice_words(&refused, false), reason);
        assert_eq!(
            notice_words(&refused, true),
            "Not delivered to the examiner. Your message is still in the box."
        );
    }
}
