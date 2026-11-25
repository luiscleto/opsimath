//! `opsi messages`: what the learner and the sessions said, with each message's files,
//! and opsi's answers to `reply`, `tell` and `start`.

use serde::Deserialize;

use super::{Role, Time};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Say,
    Ask,
    Reply,
    Tell,
    Poke,
    /// A kind this app does not know, from a newer opsi; the thread leaves it out.
    #[serde(other)]
    Other,
}

impl Kind {
    pub fn by_learner(self) -> bool {
        matches!(self, Kind::Reply | Kind::Tell)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskState {
    Open,
    Answered,
    Superseded,
    #[serde(other)]
    Closed,
}

/// One line of `opsi messages --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Message {
    pub id: String,
    pub ts: Time,
    pub session: String,
    pub role: Role,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub node: Option<String>,
    pub kind: Kind,
    pub text: String,
    #[serde(default)]
    pub delivered: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub state: Option<AskState>,
    #[serde(default)]
    pub run: Option<Time>,
    #[serde(default)]
    pub struck: bool,
    /// For a reply, the id of the question it answers.
    #[serde(default)]
    pub answers: Option<String>,
    /// The files the learner sent with it.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

/// A file sent with a message, as opsi kept it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Attachment {
    /// The name the learner's file had.
    pub name: String,
    /// The copy's path from the vault's root; none when the send failed and the copy was
    /// removed.
    #[serde(default)]
    pub path: Option<String>,
    pub size: u64,
    #[serde(rename = "type")]
    pub media: String,
}

impl Message {
    pub fn is_open_question(&self) -> bool {
        self.kind == Kind::Ask && self.state == Some(AskState::Open) && !self.struck
    }
}

/// What `opsi reply --json` and `opsi tell --json` answer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Delivery {
    pub delivered: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// What `opsi start --json` answers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Started {
    #[serde(default)]
    pub id: Option<String>,
    /// Which run of the id it is, by its start. Missing from an opsi too old to give it.
    #[serde(default)]
    pub run: Option<Time>,
    #[serde(default)]
    pub role: Option<Role>,
    pub started: bool,
    pub shown: bool,
    #[serde(default)]
    pub reason: Option<String>,
    /// What went wrong around a start that worked, which leaves the session open. Missing
    /// from an opsi too old to give it.
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{Config, Limits, Session, parse};

    #[test]
    fn a_message_reads_with_its_files_and_config_with_its_limits() {
        let json = r#"[{"id":"m8","ts":"2026-11-24T16:59:23Z","session":"t1","role":"tutor","kind":"tell","text":"see these","delivered":true,
          "attachments":[{"name":"shot.png","path":".opsimath/attachments/m8/shot.png","size":303,"type":"image/png","sha256":"f9"},
                         {"name":"gone.txt","size":6,"type":"text/plain","sha256":"58"}]}]"#;
        let messages: Vec<Message> = parse("messages", json).unwrap();
        let files = &messages[0].attachments;
        assert_eq!(
            files[0].path.as_deref(),
            Some(".opsimath/attachments/m8/shot.png")
        );
        assert_eq!((files[0].size, files[0].media.as_str()), (303, "image/png"));
        assert_eq!(files[1].path, None);

        let config = r#"{"vault":".","roles":[],"agents":[],"channel":true,"host":{"present":true},
          "attachments":{"max_files":8,"max_mb":20}}"#;
        let config: Config = parse("config", config).unwrap();
        assert_eq!(
            config.attachments,
            Some(Limits {
                max_files: 8,
                max_mb: 20
            })
        );
        let older =
            r#"{"vault":".","roles":[],"agents":[],"channel":true,"host":{"present":true}}"#;
        assert_eq!(parse::<Config>("config", older).unwrap().attachments, None);
    }

    #[test]
    fn messages_read_with_their_state_and_outcome() {
        let json = r#"[
          {"id":"m1","ts":"2026-11-24T12:14:17Z","session":"t5","role":"dean","kind":"say","text":"Your plan.","run":"2026-11-24T12:12:17Z"},
          {"id":"m2","ts":"2026-11-24T12:33:17Z","session":"t1","role":"tutor","topic":"rust","node":"r9.2","kind":"ask","text":"What?","state":"open","run":"2026-11-24T12:27:17Z"},
          {"id":"m3","ts":"2026-11-24T12:34:17Z","session":"t1","role":"tutor","kind":"reply","text":"A Result.","answers":"m2","delivered":false,"reason":"the tutor is still working"},
          {"id":"m4","ts":"2026-11-24T12:35:17Z","session":"b1","role":"builder","kind":"say","text":"Lab ready.","struck":true}
        ]"#;
        let messages: Vec<Message> = parse("messages", json).unwrap();
        assert_eq!(messages.len(), 4);
        assert!(messages[1].is_open_question());
        assert_eq!(messages[2].delivered, Some(false));
        assert_eq!(
            messages[2].reason.as_deref(),
            Some("the tutor is still working")
        );
        assert_eq!(messages[2].run, None);
        assert_eq!(messages[3].role, Role::Other);
        assert!(messages[3].struck);
        assert!(!messages[0].struck);
    }

    #[test]
    fn send_and_start_answers_read() {
        let refused: Delivery = parse(
            "tell",
            r#"{"delivered": false, "reason": "the tutor is still working"}"#,
        )
        .unwrap();
        assert!(!refused.delivered);
        let started: Started = parse(
            "start",
            r#"{"id":"t13z","name":"opsi-dean","role":"dean","title":"Dean","started":true,"shown":false,"closed":[],"reason":null}"#,
        )
        .unwrap();
        assert_eq!(started.id.as_deref(), Some("t13z"));
        assert!(started.warnings.is_empty(), "an older opsi gives none");
        let warned: Started = parse(
            "start",
            r#"{"id":"t14","role":"tutor","started":true,"shown":false,"closed":[],"reason":null,
                "warnings":["could not close opsi-tutor, which stays open: no such tab"]}"#,
        )
        .unwrap();
        assert!(warned.started);
        assert_eq!(
            warned.warnings,
            ["could not close opsi-tutor, which stays open: no such tab"]
        );
        assert!(parse::<Delivery>("tell", "not json").is_err());
    }

    #[test]
    fn an_older_opsi_without_runs_or_with_new_kinds_still_reads() {
        let sessions: Vec<Session> = parse(
            "sessions",
            r#"[{"id":"t5","role":"dean","started":"2026-11-24T16:00:00Z"}]"#,
        )
        .unwrap();
        assert_eq!(sessions[0].run, sessions[0].started);
        let messages: Vec<Message> = parse(
            "messages",
            r#"[{"id":"m1","ts":"2026-11-24T16:00:00Z","session":"t5","role":"dean","kind":"react","text":"+1"}]"#,
        )
        .unwrap();
        assert_eq!(messages[0].kind, Kind::Other);
        assert!(!messages[0].kind.by_learner());
    }
}
