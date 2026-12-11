//! The `--json` views of `opsi` the app reads, as types. Fields the app does not show are
//! left out; serde skips them. Each module below holds the types of one or a few views;
//! this file names them all, with what every view shares.

mod config;
mod lab;
mod map;
mod messages;
mod sessions;
mod today;

pub use self::config::{Config, Host, Init, KnownAgent, Limits, RoleCommand};
pub use self::lab::{CheckRun, Lab, LastCheck, Unrecorded};
pub use self::map::{
    Evidence, Freshness, LogEntry, MapModule, MapNode, MapTopic, Reading, Source, find_node,
};
pub use self::messages::{Attachment, Delivery, Kind, Message, Started, TextBlock};
pub use self::sessions::{Focused, PastRun, Session};
pub use self::today::{
    ComingNext, Focus, Graded, GradedResult, NextExam, Resume, Step, StepKind, StepStatus, Takes,
    Today, Upcoming, UpcomingKind,
};
// The app names these only in tests, which build views by hand.
#[cfg(test)]
pub use self::{
    messages::AskState,
    sessions::{Follows, Status},
    today::Held,
};

use std::time::Instant;

use anyhow::{Context as _, Result};
use chrono::{DateTime, FixedOffset};
use serde::Deserialize;

pub type Time = DateTime<FixedOffset>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Dean,
    Tutor,
    Examiner,
    #[serde(other)]
    Other,
}

impl Role {
    /// The sessions the learner talks to. Builders and scouts work without them.
    pub fn speaks(self) -> bool {
        self != Role::Other
    }

    pub fn name(self) -> &'static str {
        match self {
            Role::Dean => "dean",
            Role::Tutor => "tutor",
            Role::Examiner => "examiner",
            Role::Other => "conversation",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Dean => "Dean",
            Role::Tutor => "Tutor",
            Role::Examiner => "Examiner",
            Role::Other => "Conversation",
        }
    }
}

pub fn parse<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Result<T> {
    serde_json::from_str(json).with_context(|| format!("could not read the {what} data"))
}

/// The last good value of a view, and why the latest read failed, if it did.
pub struct Loaded<T> {
    pub value: Option<T>,
    pub error: Option<String>,
    /// When the read that gave them began.
    pub read: Option<Instant>,
}

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Loaded {
            value: None,
            error: None,
            read: None,
        }
    }
}

impl<T> Loaded<T> {
    /// Keeps what a read that began at `began` gave, unless a read that began later has
    /// already been kept: reads finish in any order.
    pub fn set_read(&mut self, began: Instant, result: anyhow::Result<T>) {
        if self.read.is_some_and(|read| read > began) {
            return;
        }
        self.read = Some(began);
        match result {
            Ok(value) => {
                self.value = Some(value);
                self.error = None;
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::time::Duration;

    #[test]
    fn the_engines_newer_fields_read_and_their_absence_does_not_fail() {
        let json = r#"{"budget_minutes": 45, "focus": [], "upcoming": [], "titles": {}, "topic_titles": {}, "channel": true,
          "new_today": 2, "held": [{"topic": "go", "until": "2026-11-25"}, {"topic": "c"}],
          "resumes": [{"topic": "rust", "title": "Rust", "lines": [], "role": "tutor", "written": "2026-11-23T14:13:44Z"},
                      {"topic": "go", "title": "Go", "lines": []}],
          "agenda": [{"kind": "reviews", "status": "today", "minutes": 4, "nodes": ["rust/r4.1"], "start": ["examiner"],
                      "takes": {"reviews": 1, "gates": 1, "teach_checks": 0}}],
          "results": [
            {"node": "rust/r9.1", "kind": "gate", "passed": false, "at": "2026-11-24T14:07:17Z", "session": "t2", "appealable": true,
             "note": "Missed From.", "level_before": 3, "level_after": 2, "next": {"after": "level", "kind": "gate", "level": 3}},
            {"node": "rust/r4.1", "kind": "review", "passed": true, "at": "2026-11-24T13:54:17Z", "session": "t2", "appealable": false,
             "next": {"after": "someday", "kind": "quiz"}},
            {"node": "rust/r4.2", "kind": "review", "passed": true, "at": "2026-11-24T13:54:17Z", "session": "t2", "appealable": false}
          ]}"#;
        let today: Today = parse("today", json).unwrap();
        assert_eq!(today.new_today, 2);
        assert_eq!(today.held[0].until, NaiveDate::from_ymd_opt(2026, 11, 25));
        assert_eq!(today.held[1].until, None);
        assert_eq!(today.resumes[0].role, Some(Role::Tutor));
        assert!(today.resumes[1].written.is_none());
        let takes = today.agenda[0].takes.unwrap();
        assert_eq!((takes.reviews, takes.gates, takes.teach_checks), (1, 1, 0));
        let failed = &today.results[0];
        assert_eq!(failed.note.as_deref(), Some("Missed From."));
        assert_eq!(
            (failed.level_before, failed.level_after),
            (Some(3), Some(2))
        );
        assert_eq!(failed.next.as_ref().unwrap().level, Some(3));
        assert_eq!(today.results[1].next.as_ref().unwrap().after, "someday");
        assert_eq!(today.results[2].next, None);

        let past: Vec<PastRun> = parse(
            "sessions",
            r#"[{"id":"t2","name":"opsi-examiner","role":"examiner","topic":null,"node":null,"run":"2026-11-24T13:48:16Z",
                 "closed":"2026-11-24T14:20:00Z","open":false,"records":{"rust":2},"struck":{},"messages":9,
                 "results":[{"node":"rust/r4.1","kind":"review","passed":true,"at":"2026-11-24T13:54:17Z","session":"t2","appealable":false}]},
                {"id":"t5","role":"dean","run":"2026-11-24T13:38:16Z"}]"#,
        )
        .unwrap();
        assert_eq!(past[0].results.as_ref().unwrap().len(), 1);
        assert!(past[0].closed.is_some());
        assert_eq!(past[1].results, None, "an opsi too old to list them");

        let map: Vec<MapTopic> = parse(
            "map",
            r#"[{"name": "rust", "title": "Rust", "target_level": 4, "modules": [{"id": "r9", "title": "Errors", "nodes": [
              {"id": "r9.2", "title": "Result and ?", "level": 0, "provisional": false, "review_due": false, "stale": false,
               "gate_ready": false, "unlocked": false, "focus": false, "appeal_open": false,
               "requires": ["rust/r9.1"], "waits_for": ["rust/r9.1"]},
              {"id": "r9.1", "title": "Result", "level": 2, "provisional": false, "review_due": false, "stale": false,
               "gate_ready": false, "unlocked": true, "focus": false, "appeal_open": false}]}]}]"#,
        )
        .unwrap();
        assert_eq!(map[0].target_level, Some(4));
        let node = find_node(&map, "rust/r9.2").unwrap();
        assert_eq!(node.waits_for, ["rust/r9.1"]);
        assert!(find_node(&map, "rust/r9.1").unwrap().requires.is_empty());
    }

    #[test]
    fn readings_unconfirmed_sends_and_ruled_records_read() {
        let readings: Vec<Reading> = parse(
            "resources",
            r#"[{"node":"rust/r9.2","items":[{"text":"Book 9.2","url":"https://doc.rust-lang.org/book/ch09-02.html"},{"text":"Ask the tutor"}]}]"#,
        )
        .unwrap();
        assert_eq!(readings[0].items.len(), 2);
        assert!(readings[0].items[0].url.is_some());
        assert_eq!(readings[0].items[1].url, None);

        let messages: Vec<Message> = parse(
            "messages",
            r#"[{"id":"m1","ts":"2026-11-24T16:00:00Z","session":"t2","role":"examiner","kind":"reply","text":"B","delivered":null,"answers":"m0"}]"#,
        )
        .unwrap();
        assert_eq!(messages[0].delivered, None, "a send opsi could not confirm");
        assert_eq!(messages[0].answers.as_deref(), Some("m0"));

        let log: Vec<LogEntry> = parse(
            "log",
            r#"[{"ts":"2026-11-24T16:00:00Z","node":"rust/r9.1","kind":"gate","grade":"again","assisted":false,"by":"examiner","session":"t2","appeal":"regraded","struck":true,"void":true},
                {"ts":"2026-11-24T17:00:00Z","node":"rust/r9.1","kind":"ruling","assisted":false,"by":"dean","session":"t5","ruling":"regraded"}]"#,
        )
        .unwrap();
        assert_eq!(log[0].appeal.as_deref(), Some("regraded"));
        assert!(log[0].struck && log[0].void);
        assert_eq!(log[1].ruling.as_deref(), Some("regraded"));
    }

    #[test]
    fn a_read_that_began_earlier_never_replaces_a_newer_one() {
        let first = Instant::now();
        let second = first + Duration::from_millis(5);
        let mut sessions: Loaded<u32> = Loaded::default();
        sessions.set_read(second, Ok(2));
        sessions.set_read(first, Ok(1));
        assert_eq!(sessions.value, Some(2), "the older read finished last");
        sessions.set_read(
            second + Duration::from_millis(5),
            Err(anyhow::anyhow!("gone")),
        );
        assert_eq!(sessions.value, Some(2));
        assert_eq!(sessions.error.as_deref(), Some("gone"));
    }
}
