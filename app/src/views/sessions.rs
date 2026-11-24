//! `opsi sessions`: the sessions open now, the runs before them, and what `sessions
//! focus` did.

use serde::Deserialize;

use super::{GradedResult, Role, Time};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Working,
    Idle,
    Blocked,
    Done,
    #[serde(other)]
    Unknown,
}

/// One live session of `opsi sessions --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "SessionView")]
pub struct Session {
    pub id: String,
    pub role: Role,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub node: Option<String>,
    pub started: Time,
    #[serde(default)]
    pub status: Option<Status>,
    /// The id of the question it waits on the learner for.
    #[serde(default)]
    pub question: Option<String>,
    pub run: Time,
    /// The earlier session this one continues.
    #[serde(default)]
    pub follows: Option<Follows>,
    /// An examiner's run: true until it posts its results, which end its exam. None from
    /// an opsi that does not say.
    #[serde(default)]
    pub examining: Option<bool>,
    /// The command that attaches a terminal to the session, as its words; none from an
    /// opsi or a host that cannot say.
    #[serde(default)]
    pub attach: Option<Vec<String>>,
}

/// A session as opsi prints it. An opsi older than runs gives none; the start stands in.
#[derive(Deserialize)]
struct SessionView {
    id: String,
    role: Role,
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    node: Option<String>,
    started: Time,
    #[serde(default)]
    status: Option<Status>,
    #[serde(default)]
    question: Option<String>,
    #[serde(default)]
    run: Option<Time>,
    #[serde(default)]
    follows: Option<Follows>,
    #[serde(default)]
    examining: Option<bool>,
    #[serde(default)]
    attach: Option<Vec<String>>,
}

impl From<SessionView> for Session {
    fn from(view: SessionView) -> Session {
        Session {
            run: view.run.unwrap_or(view.started),
            id: view.id,
            role: view.role,
            topic: view.topic,
            node: view.node,
            started: view.started,
            status: view.status,
            question: view.question,
            follows: view.follows,
            examining: view.examining,
            attach: view.attach,
        }
    }
}

/// An earlier session's run that a later one continues.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Follows {
    pub id: String,
    pub run: Time,
}

impl Session {
    pub fn working(&self) -> bool {
        self.status == Some(Status::Working)
    }

    /// It waits on a prompt in its own terminal, such as a permission question or a login.
    pub fn blocked(&self) -> bool {
        self.status == Some(Status::Blocked)
    }

    /// The `topic/node` of a tutor's lesson.
    pub fn lesson_key(&self) -> Option<String> {
        match self {
            Session {
                role: Role::Tutor,
                topic: Some(topic),
                node: Some(node),
                ..
            } => Some(format!("{topic}/{node}")),
            _ => None,
        }
    }
}

/// One run of `opsi sessions --past --json`, closed or open.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PastRun {
    pub id: String,
    pub role: Role,
    pub run: Time,
    #[serde(default)]
    pub closed: Option<Time>,
    /// The reviews, exams and teach-backs it graded that still count; none from an opsi
    /// too old to say.
    #[serde(default)]
    pub results: Option<Vec<GradedResult>>,
    /// The earlier session this run continues.
    #[serde(default)]
    pub follows: Option<Follows>,
}

/// What `opsi sessions focus --json` answers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Focused {
    /// The host brought the session's window forward.
    pub shown: bool,
    /// Why it could not, in opsi's words.
    #[serde(default)]
    pub reason: Option<String>,
    /// The command that attaches a terminal to the session, as its words.
    #[serde(default)]
    pub attach: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::parse;

    #[test]
    fn sessions_read_with_status_and_question() {
        let json = r#"[
          {"id":"t5","name":"opsi-dean","role":"dean","topic":null,"node":null,"started":"2026-11-24T12:12:17Z","status":"idle","where":null,"question":null,"run":"2026-11-24T12:12:17Z"},
          {"id":"t1","name":"opsi-tutor-rust","role":"tutor","topic":"rust","node":"r9.2","started":"2026-11-24T12:27:17Z","status":"working","question":"m7","run":"2026-11-24T12:27:17Z"},
          {"id":"t2","name":"opsi-scout","role":"scout","started":"2026-11-24T12:27:17Z","status":"something new","run":"2026-11-24T12:27:17Z"}
        ]"#;
        let sessions: Vec<Session> = parse("sessions", json).unwrap();
        assert_eq!(sessions[0].role, Role::Dean);
        assert_eq!(sessions[0].question, None);
        assert!(sessions[1].working());
        assert_eq!(sessions[1].question.as_deref(), Some("m7"));
        assert_eq!(sessions[2].status, Some(Status::Unknown));
        assert!(!sessions[2].role.speaks());
    }

    #[test]
    fn a_session_may_say_which_earlier_one_it_continues() {
        let sessions: Vec<Session> = parse(
            "sessions",
            r#"[{"id":"t8","role":"dean","started":"2026-11-24T16:00:00Z","run":"2026-11-24T16:00:00Z",
                 "follows":{"id":"t5","run":"2026-11-24T09:50:00Z"}},
                {"id":"t5","role":"dean","started":"2026-11-24T09:50:00Z","run":"2026-11-24T09:50:00Z"}]"#,
        )
        .unwrap();
        let follows = sessions[0].follows.as_ref().unwrap();
        assert_eq!(follows.id, "t5");
        assert_eq!(sessions[1].follows, None);
        let past: Vec<PastRun> = parse(
            "sessions",
            r#"[{"id":"t8","role":"dean","run":"2026-11-24T16:00:00Z",
                 "follows":{"id":"t5","run":"2026-11-24T09:50:00Z"}}]"#,
        )
        .unwrap();
        assert!(past[0].follows.is_some());
    }
}
