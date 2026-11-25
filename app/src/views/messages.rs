//! `opsi messages`: what the learner and the sessions said, with each message's files,
//! and opsi's answers to `reply`, `tell` and `start`.

use std::path::Path;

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
    /// The files sent with it, by the learner or the session.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Its text and files as opsi splits them, in order. An opsi too old to split them
    /// gives none.
    #[serde(default)]
    pub blocks: Option<Vec<TextBlock>>,
}

/// One block of a message or a worked example, as opsi splits it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "RawBlock")]
pub enum TextBlock {
    Prose {
        text: String,
    },
    Code {
        info: String,
        text: String,
    },
    /// One of the message's files, by its place among them.
    File {
        file: usize,
        caption: String,
    },
    /// A kind this app does not know, from a newer opsi, or a block without what its kind
    /// needs: its part of the text as written, which the app shows as prose.
    Other {
        source: String,
    },
}

/// A block as opsi writes it, before the app knows its kind.
#[derive(Deserialize)]
struct RawBlock {
    kind: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    info: Option<String>,
    #[serde(default)]
    file: Option<usize>,
    #[serde(default)]
    caption: Option<String>,
}

impl From<RawBlock> for TextBlock {
    fn from(raw: RawBlock) -> TextBlock {
        match (raw.kind.as_str(), raw.text, raw.file) {
            ("prose", Some(text), _) => TextBlock::Prose { text },
            ("code", Some(text), _) => TextBlock::Code {
                info: raw.info.unwrap_or_default(),
                text,
            },
            ("file", _, Some(file)) => TextBlock::File {
                file,
                caption: raw.caption.unwrap_or_default(),
            },
            _ => TextBlock::Other { source: raw.source },
        }
    }
}

/// The types of a session's file the system's opener may have, with the extensions a file
/// of each may have: opsi's table for a session's files, without the pictures, which open
/// only in the app.
const OPENED: [(&str, &[&str]); 10] = [
    ("application/pdf", &["pdf"]),
    ("audio/mpeg", &["mp3"]),
    ("audio/wav", &["wav"]),
    ("audio/mp4", &["m4a"]),
    ("audio/ogg", &["ogg", "oga", "opus"]),
    ("audio/flac", &["flac"]),
    ("video/mp4", &["mp4", "m4v"]),
    ("video/quicktime", &["mov"]),
    ("video/webm", &["webm"]),
    ("video/x-matroska", &["mkv"]),
];

/// A file sent with a message, as opsi kept it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Attachment {
    /// The name the file had when it was attached.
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

impl Attachment {
    /// A session's file that the system's opener may have, at `copy`: logged as audio,
    /// video or a PDF, with an extension of that type, by the table opsi checks a session's
    /// files against. A session's words are not the learner's, and the system's opener
    /// runs a file by its name, so anything else opens, if at all, only in the app.
    pub fn system_opens(&self, copy: &Path) -> bool {
        let extension = copy
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase);
        let opened = OPENED.iter().find(|(media, _)| *media == self.media);
        match (opened, extension) {
            (Some((_, extensions)), Some(extension)) => extensions.contains(&extension.as_str()),
            _ => false,
        }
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
        assert!(
            messages[0].attachments.is_empty(),
            "an opsi too old to send files"
        );
        assert_eq!(messages[0].blocks, None, "or to split a message");
    }

    #[test]
    fn a_message_reads_with_the_blocks_opsi_split_it_into() {
        let json = r#"[{"id":"m3","ts":"2026-11-24T17:07:00Z","session":"t2","role":"examiner","kind":"ask","text":"…",
          "blocks":[{"kind":"file","file":0,"caption":"The plot","source":"![The plot](plot.png)"},
                    {"kind":"prose","text":"When?"},
                    {"kind":"code","info":"rust","text":"fn f() {}"},
                    {"kind":"table","rows":[],"source":"| a | b |"},
                    {"kind":"code","source":"```"}]}]"#;
        let messages: Vec<Message> = parse("messages", json).unwrap();
        assert_eq!(
            messages[0].blocks.as_deref().unwrap(),
            [
                TextBlock::File {
                    file: 0,
                    caption: "The plot".into()
                },
                TextBlock::Prose {
                    text: "When?".into()
                },
                TextBlock::Code {
                    info: "rust".into(),
                    text: "fn f() {}".into()
                },
                TextBlock::Other {
                    source: "| a | b |".into()
                },
                TextBlock::Other {
                    source: "```".into()
                },
            ],
            "a kind the app does not know, or a block without what its kind needs, is its source"
        );
    }

    #[test]
    fn a_sessions_file_opens_outside_the_app_only_as_audio_video_or_pdf_named_so() {
        let file = |media: &str| Attachment {
            name: "f".into(),
            path: None,
            size: 1,
            media: media.into(),
        };
        for (media, copy) in [
            ("audio/ogg", "tone.opus"),
            ("audio/mpeg", "tone.MP3"),
            ("video/mp4", "clip.m4v"),
            ("application/pdf", "notes.pdf"),
        ] {
            assert!(file(media).system_opens(Path::new(copy)), "{media} {copy}");
        }
        for (media, copy) in [
            ("application/pdf", "run.desktop"),
            ("audio/ogg", "tone.sh"),
            ("video/mp4", "clip.mkv"),
            ("video/mp4", "clip"),
            ("image/png", "plot.png"),
            ("text/html", "page.html"),
            ("application/x-executable", "a.pdf"),
        ] {
            assert!(!file(media).system_opens(Path::new(copy)), "{media} {copy}");
        }
    }
}
