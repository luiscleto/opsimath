//! What waits for the learner outside the window: a session blocked on a prompt in its own
//! terminal, the notifications of what started to wait, and how that terminal is shown.

use crate::views::{Focused, Message, Role, Session};

/// A session waiting on a prompt in its own terminal, such as a permission question or a
/// login. Nothing the learner writes here reaches it until they answer there.
#[derive(Debug, Clone, PartialEq)]
pub struct Blocked {
    pub id: String,
    pub role: Role,
}

impl Blocked {
    pub fn of(session: &Session) -> Option<Blocked> {
        session.blocked().then(|| Blocked {
            id: session.id.clone(),
            role: session.role,
        })
    }

    pub fn words(&self) -> String {
        format!(
            "The {} is waiting on a prompt in its own terminal, such as a permission \
             question or a login. Answer it there; nothing you write here reaches it until then.",
            self.role.name()
        )
    }

    /// Whether `message` belongs to a live run currently blocked on its own terminal.
    pub fn message_blocked(sessions: &[Session], message: &Message) -> bool {
        sessions
            .iter()
            .any(|s| s.blocked() && s.id == message.session && message.run == Some(s.run))
    }
}

/// What started to wait for the learner between two reads of the sessions, as a
/// notification's summary: a question that opened, or a session blocked on its own
/// terminal. The first read gives none, since what waits then is already on screen.
fn alerts(before: Option<&[Session]>, after: &[Session]) -> Vec<String> {
    let Some(before) = before else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for session in after.iter().filter(|s| s.role.speaks()) {
        // A host gives ids again: the same session is the same id and the same run.
        let was = before
            .iter()
            .find(|s| s.id == session.id && s.run == session.run);
        let who = session.role.name();
        if session.blocked() {
            if !was.is_some_and(Session::blocked) {
                out.push(format!("The {who} needs you in its terminal"));
            }
            // Its question waits behind the prompt: nothing written here reaches it.
            continue;
        }
        let asked = session.question.is_some()
            && was.and_then(|s| s.question.as_ref()) != session.question.as_ref();
        if asked {
            out.push(format!("The {who} is waiting for your answer"));
        }
    }
    out
}

/// The notifications to send after a read of the sessions: none while the learner turned
/// them off or the window is the one in use, where what waits shows.
pub fn to_notify(
    before: Option<&[Session]>,
    after: &[Session],
    on: bool,
    in_use: bool,
) -> Vec<String> {
    match on && !in_use {
        true => alerts(before, after),
        false => Vec::new(),
    }
}

/// What came of asking to show a blocked session's terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum Terminal {
    /// opsi is asked.
    Asking,
    /// The host brought its window forward.
    Shown,
    /// A terminal opened on the session through the system's terminal.
    Opened,
    /// Open a terminal on it with this command, through the system's terminal.
    Open(Vec<String>),
    /// No terminal can be opened from here: the learner runs this in one.
    Command(String),
    /// Why it cannot be reached, in opsi's words.
    Failed(String),
}

/// What follows `opsi sessions focus`: the window it brought forward, else a terminal on
/// the command opsi gives, opened when `can_open` a terminal, else shown to run by hand.
pub fn after_focus(focused: &Focused, can_open: bool) -> Terminal {
    if focused.shown {
        return Terminal::Shown;
    }
    match &focused.attach {
        Some(argv) if !argv.is_empty() && can_open => Terminal::Open(argv.clone()),
        Some(argv) if !argv.is_empty() => Terminal::Command(shell_line(argv)),
        _ => Terminal::Failed(
            focused
                .reason
                .clone()
                .unwrap_or_else(|| "opsi did not say why it could not show it".into()),
        ),
    }
}

/// A command's words as a shell reads them back: each word that holds anything but
/// letters, digits and `-_./=:,@+%` is put in single quotes.
pub fn shell_line(argv: &[String]) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./=:,@+%".contains(c);
    argv.iter()
        .map(|word| match !word.is_empty() && word.chars().all(plain) {
            true => word.clone(),
            false => format!("'{}'", word.replace('\'', "'\\''")),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Some session is working, so its status is worth asking for often.
pub fn busy(sessions: &[Session]) -> bool {
    sessions.iter().any(|s| s.role.speaks() && s.working())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{at, lesson_step, message, now, session, today, tutor, views};
    use crate::model::{Recipient, conversations, day, to_line};
    use crate::views::{Kind, Status};

    #[test]
    fn a_blocked_session_shows_on_the_home_page_and_above_the_box() {
        let mut lesson = tutor("t1", "2026-11-24T17:00:00Z");
        lesson.status = Some(Status::Blocked);
        let dean = session("t5", Role::Dean, "2026-11-24T17:30:00Z");
        let messages = vec![message("m1", &lesson, Kind::Say, "2026-11-24T17:05:00Z")];
        let plan = today(vec![lesson_step()]);
        let sessions = [dean, lesson.clone()];
        let list = conversations(views(&messages, &sessions, Some(&plan)), now(), 0);
        assert_eq!(
            list.open[0].blocked.as_ref().map(|b| b.id.as_str()),
            Some("t1"),
            "it comes first, as one waiting for the learner"
        );
        assert_eq!(list.open[1].blocked, None);
        let day = day(&plan, &views(&messages, &sessions, Some(&plan)), now());
        assert_eq!(
            day.steps[0].blocked.as_ref().map(|b| b.role),
            Some(Role::Tutor)
        );

        let (_, note) = to_line(&Recipient::Session(lesson.clone()), false, false, None);
        assert_eq!(note, Some("waiting on a prompt in its own terminal"));
        let blocked = Blocked::of(&lesson).unwrap();
        assert_eq!(
            blocked.words(),
            "The tutor is waiting on a prompt in its own terminal, such as a permission \
             question or a login. Answer it there; nothing you write here reaches it until then."
        );
    }

    #[test]
    fn a_notification_goes_once_when_a_session_starts_to_wait_for_the_learner() {
        let tutor = tutor("t1", "2026-11-24T17:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T16:00:00Z");
        let asking = Session {
            question: Some("m4".into()),
            ..tutor.clone()
        };
        let blocked = Session {
            status: Some(Status::Blocked),
            ..tutor.clone()
        };
        let quiet = [dean.clone(), tutor.clone()];
        assert_eq!(
            alerts(None, &[dean.clone(), asking.clone()]),
            Vec::<String>::new(),
            "what waited before the app read anything is on screen"
        );
        assert_eq!(
            alerts(Some(&quiet), &[dean.clone(), asking.clone()]),
            ["The tutor is waiting for your answer"]
        );
        let again = [dean.clone(), asking.clone()];
        assert_eq!(alerts(Some(&again), &again), Vec::<String>::new(), "once");
        let next = Session {
            question: Some("m6".into()),
            ..tutor.clone()
        };
        assert_eq!(
            alerts(Some(&again), &[dean.clone(), next]),
            ["The tutor is waiting for your answer"],
            "a new question is a new event"
        );
        assert_eq!(
            alerts(Some(&again), &quiet),
            Vec::<String>::new(),
            "the learner answered: their own doing"
        );
        assert_eq!(
            alerts(Some(&quiet), &[dean.clone(), blocked.clone()]),
            ["The tutor needs you in its terminal"]
        );
        let still = [dean.clone(), blocked.clone()];
        assert_eq!(alerts(Some(&still), &still), Vec::<String>::new());
        let opened = Session {
            question: Some("m1".into()),
            ..session("t2", Role::Examiner, "2026-11-24T18:00:00Z")
        };
        assert_eq!(
            alerts(Some(&quiet), &[dean, tutor, opened]),
            ["The examiner is waiting for your answer"],
            "a session that opened asking"
        );
        let reused = Session {
            run: at("2026-11-24T19:00:00Z"),
            ..blocked.clone()
        };
        assert_eq!(
            alerts(Some(&still), &[reused]),
            ["The tutor needs you in its terminal"],
            "a new run in an id the host gave again is a new session"
        );
        let both = Session {
            question: Some("m9".into()),
            ..blocked.clone()
        };
        assert_eq!(
            alerts(Some(&quiet), &[both]),
            ["The tutor needs you in its terminal"],
            "nothing written here reaches it until it is answered there"
        );
        let builder = Session {
            status: Some(Status::Blocked),
            ..session("t9", Role::Other, "2026-11-24T18:00:00Z")
        };
        assert_eq!(
            alerts(Some(&quiet), &[builder]),
            Vec::<String>::new(),
            "a session the learner does not talk to"
        );
    }

    #[test]
    fn a_notification_waits_for_the_window_to_be_elsewhere_and_for_the_setting() {
        let quiet = [tutor("t1", "2026-11-24T17:00:00Z")];
        let asking = [Session {
            question: Some("m4".into()),
            ..quiet[0].clone()
        }];
        let sent = |on, in_use| to_notify(Some(&quiet), &asking, on, in_use).len();
        assert_eq!(sent(true, false), 1);
        assert_eq!(sent(true, true), 0, "the window in use shows it");
        assert_eq!(sent(false, false), 0, "turned off");
        assert!(
            to_notify(None, &asking, true, false).is_empty(),
            "the first read"
        );
    }

    #[test]
    fn showing_a_blocked_sessions_terminal_brings_it_forward_or_opens_one() {
        let attach = vec!["hc".to_string(), "attach".to_string(), "t1".to_string()];
        let focused = |shown, attach: Option<Vec<String>>| Focused {
            shown,
            reason: Some("the tutor is not open in a tab of your window".into()),
            attach,
        };
        assert_eq!(after_focus(&focused(true, None), true), Terminal::Shown);
        assert_eq!(
            after_focus(&focused(false, Some(attach.clone())), true),
            Terminal::Open(attach.clone()),
            "through the system's terminal"
        );
        assert_eq!(
            after_focus(&focused(false, Some(attach.clone())), false),
            Terminal::Command("hc attach t1".into()),
            "no way to open one: the learner runs it"
        );
        assert_eq!(
            after_focus(&focused(false, None), true),
            Terminal::Failed("the tutor is not open in a tab of your window".into())
        );
        assert_eq!(
            after_focus(&focused(false, Some(Vec::new())), true),
            Terminal::Failed("the tutor is not open in a tab of your window".into())
        );
    }

    #[test]
    fn a_command_reads_back_as_the_shell_would_take_it() {
        let words = |w: &[&str]| shell_line(&w.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(words(&["hc", "attach", "t1"]), "hc attach t1");
        assert_eq!(
            words(&["tmux", "attach", "-t", "my studies"]),
            "tmux attach -t 'my studies'"
        );
        assert_eq!(words(&["echo", "it's"]), "echo 'it'\\''s'");
        assert_eq!(words(&["a", ""]), "a ''");
        assert_eq!(
            words(&["/usr/bin/x", "--flag=a,b"]),
            "/usr/bin/x --flag=a,b"
        );
    }

    #[test]
    fn only_a_working_session_that_speaks_is_busy() {
        let mut tutor = session("t1", Role::Tutor, "2026-11-24T17:00:00Z");
        let mut builder = session("t3", Role::Other, "2026-11-24T17:00:00Z");
        builder.status = Some(Status::Working);
        assert!(!busy(&[tutor.clone(), builder]));
        tutor.status = Some(Status::Working);
        assert!(busy(&[tutor]));
    }

    #[test]
    fn a_blocked_session_quiets_its_own_runs_open_question_only() {
        let mut lesson = tutor("t1", "2026-11-24T17:00:00Z");
        lesson.status = Some(Status::Blocked);
        let earlier = tutor("t1", "2026-11-24T14:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T16:00:00Z");
        let q_now = message("m1", &lesson, Kind::Ask, "2026-11-24T17:05:00Z");
        let q_old = message("m2", &earlier, Kind::Ask, "2026-11-24T14:05:00Z");
        let q_dean = message("m3", &dean, Kind::Ask, "2026-11-24T16:05:00Z");
        let sessions = [lesson, dean];
        assert!(Blocked::message_blocked(&sessions, &q_now));
        assert!(!Blocked::message_blocked(&sessions, &q_old));
        assert!(!Blocked::message_blocked(&sessions, &q_dean));
    }
}
