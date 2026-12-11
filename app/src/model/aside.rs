//! The drafts of the thread's box, one to a conversation: the one the box shows, those
//! put aside while it writes elsewhere, and the send on its way.

use crate::drafts::{Attached, Draft};
use crate::views::{Kind, Limits, Message, Role, Session};

use super::recipient::Pin;

/// What the thread's box holds for one conversation: its words, its files and the appeals
/// in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Boxed {
    pub text: String,
    pub draft: Draft,
    /// The first words of each appeal in it.
    pub appealing: Vec<String>,
}

impl Boxed {
    /// Words with the given text and nothing else.
    #[cfg(test)]
    pub fn words(text: &str) -> Boxed {
        Boxed {
            text: text.to_string(),
            ..Boxed::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.draft.is_empty()
    }

    /// Takes the appeals out: the words from the first appeal's first words on, with the
    /// first words of each, and the files when no words come before them. Words before them
    /// stay, and the files with them.
    pub fn take_appeals(&mut self) -> Boxed {
        let start = self
            .appealing
            .iter()
            .map(|draft| draft.trim())
            .filter(|draft| !draft.is_empty())
            .filter_map(|draft| self.text.find(draft))
            .min();
        let Some(start) = start else {
            return Boxed::default();
        };
        let text = self.text.split_off(start);
        self.text.truncate(self.text.trim_end().len());
        let draft = match self.text.is_empty() {
            true => std::mem::take(&mut self.draft),
            false => Draft::default(),
        };
        Boxed {
            text,
            draft,
            appealing: std::mem::take(&mut self.appealing),
        }
    }

    /// Puts `later` after this draft: its words after a blank line, its appeals, and those
    /// of its files that are not here already. A file past opsi's `limits` stays, and the
    /// box says why opsi would refuse it, so the learner takes off what they choose. Hands
    /// back the app's own copies of pictures that were here already, to remove.
    pub(super) fn join(&mut self, later: Boxed, limits: Option<Limits>) -> Vec<Attached> {
        let words: Vec<&str> = [self.text.trim_end(), later.text.trim()]
            .into_iter()
            .filter(|words| !words.trim().is_empty())
            .collect();
        self.text = words.join("\n\n");
        self.appealing.extend(later.appealing);
        let mut dropped = Vec::new();
        for file in later.draft.files {
            let here =
                self.draft.files.iter().any(|f| {
                    f.path == file.path || (f.content.is_some() && f.content == file.content)
                });
            if here {
                if file.temporary && !self.draft.files.iter().any(|f| f.path == file.path) {
                    dropped.push(file);
                }
            } else if !self.draft.add(file.clone(), limits) {
                self.draft.files.push(file);
            }
        }
        dropped
    }

    /// The app's own copies of pictures among its files.
    pub(super) fn temporary(&self) -> Vec<Attached> {
        let files = self.draft.files.iter().filter(|file| file.temporary);
        files.cloned().collect()
    }
}

/// The conversation a draft held to `pin` belongs to: its run's, and for whichever dean
/// opens, the dean open now, if one is.
pub fn conversation(pin: &Pin, sessions: &[Session]) -> Pin {
    let dean = sessions.iter().find(|s| s.role == Role::Dean);
    match (pin, dean) {
        (Pin::NewDean, Some(dean)) => Pin::Run {
            id: dean.id.clone(),
            run: dean.run,
            role: Role::Dean,
        },
        _ => pin.clone(),
    }
}

/// Whether drafts held to `a` and to `b` are one conversation's.
pub fn same(a: &Pin, b: &Pin, sessions: &[Session]) -> bool {
    conversation(a, sessions) == conversation(b, sessions)
}

/// Identifies a send currently in flight, before opsi's answer comes back: the
/// conversation it went to, the last message id read before it began, and the question it
/// answers, if any.
#[derive(Debug, Clone, PartialEq)]
pub struct InFlight {
    pub to: Pin,
    pub after: Option<String>,
    pub question: Option<String>,
}

impl InFlight {
    /// The message in `messages` that this send became once opsi logged it: the first
    /// matching reply or tell to its conversation logged after `self.after`.
    pub fn logged<'a>(&self, messages: &'a [Message], sessions: &[Session]) -> Option<&'a Message> {
        let start = match &self.after {
            Some(id) => messages.iter().position(|m| m.id == *id)? + 1,
            None => 0,
        };
        let to = conversation(&self.to, sessions);
        messages[start..].iter().find(|m| {
            if m.struck {
                return false;
            }
            let same_kind = match &self.question {
                Some(ask) => m.kind == Kind::Reply && m.answers.as_deref() == Some(ask.as_str()),
                None => m.kind == Kind::Tell,
            };
            if !same_kind {
                return false;
            }
            match &to {
                Pin::Run { id, run, .. } => {
                    m.session == *id
                        && match &self.question {
                            Some(_) => m.run.is_none_or(|r| r == *run),
                            None => m.run == Some(*run),
                        }
                }
                Pin::NewDean => m.role == Role::Dean,
            }
        })
    }

    /// The id of the pending log entry for this send while opsi has written its first line
    /// and not yet its outcome.
    pub fn pending_id<'a>(&self, messages: &'a [Message], sessions: &[Session]) -> Option<&'a str> {
        self.logged(messages, sessions)
            .filter(|m| m.delivered.is_none())
            .map(|m| m.id.as_str())
    }
}

/// A send on its way: the conversation it goes to, and the words and files that went,
/// which left that conversation's draft when the learner sent them.
#[derive(Debug, Clone, PartialEq)]
pub struct OnTheWay {
    pub to: Pin,
    pub sent: Boxed,
    /// It went to whichever dean opens: opsi starts one for it, and that dean is its.
    pub new_dean: bool,
    /// The last message id read before this send began.
    pub after: Option<String>,
    /// The question this send answers, when it is a reply rather than a tell.
    pub question: Option<String>,
}

impl OnTheWay {
    pub fn in_flight(&self) -> InFlight {
        InFlight {
            to: self.to.clone(),
            after: self.after.clone(),
            question: self.question.clone(),
        }
    }
}

/// The draft for a session that closed which the learner's press of Start took along, held
/// apart from the box until the start lands: the run it was written for, and its words and
/// files.
#[derive(Debug, Clone, PartialEq)]
pub struct Carried {
    pub from: Pin,
    pub draft: Boxed,
}

/// The drafts put aside while the box writes elsewhere, at most one to a conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Aside {
    kept: Vec<(Pin, Boxed)>,
    /// The app's own copies of pictures that a join left out or a send took, for the
    /// window to remove.
    pub dropped: Vec<Attached>,
}

impl Aside {
    /// The conversations with a draft put aside.
    pub fn pins(&self) -> impl Iterator<Item = &Pin> {
        self.kept.iter().map(|(pin, _)| pin)
    }

    /// Every draft put aside, with whom it is held to.
    #[cfg(test)]
    pub fn kept(&self) -> impl Iterator<Item = &(Pin, Boxed)> {
        self.kept.iter()
    }

    /// The files of every draft put aside.
    pub fn drafts(&self) -> impl Iterator<Item = &Draft> {
        self.kept.iter().map(|(_, kept)| &kept.draft)
    }

    /// The draft put aside for `pin`.
    #[cfg(test)]
    pub fn get(&self, pin: &Pin) -> Option<&Boxed> {
        self.kept
            .iter()
            .find(|(p, _)| p == pin)
            .map(|(_, kept)| kept)
    }

    fn find(&self, pin: &Pin, sessions: &[Session]) -> Option<usize> {
        self.kept
            .iter()
            .position(|(kept, _)| same(kept, pin, sessions))
    }

    /// Puts the box's draft, `boxed`, aside for `pin`'s conversation, after any draft
    /// already kept for it, and leaves the box empty.
    pub fn put(
        &mut self,
        pin: Pin,
        boxed: &mut Boxed,
        limits: Option<Limits>,
        sessions: &[Session],
    ) {
        let draft = std::mem::take(boxed);
        self.keep(pin, draft, false, limits, sessions);
    }

    /// Puts `draft` aside for `pin`'s conversation, before any draft already kept for it.
    pub fn put_first(
        &mut self,
        pin: Pin,
        draft: Boxed,
        limits: Option<Limits>,
        sessions: &[Session],
    ) {
        self.keep(pin, draft, true, limits, sessions);
    }

    fn keep(
        &mut self,
        pin: Pin,
        mut draft: Boxed,
        first: bool,
        limits: Option<Limits>,
        sessions: &[Session],
    ) {
        if draft.is_empty() {
            return;
        }
        let pin = conversation(&pin, sessions);
        match self.find(&pin, sessions) {
            Some(index) => {
                let (_, kept) = self.kept.remove(index);
                let dropped = if first {
                    draft.join(kept, limits)
                } else {
                    let mut kept = kept;
                    let dropped = kept.join(draft, limits);
                    draft = kept;
                    dropped
                };
                self.dropped.extend(dropped);
                self.kept.push((pin, draft));
            }
            None => self.kept.push((pin, draft)),
        }
    }

    /// Makes a draft put aside for whichever dean opens the draft of the dean open now, `to`,
    /// after any draft that dean had.
    pub fn settle_dean(&mut self, to: &Pin, limits: Option<Limits>, sessions: &[Session]) {
        while let Some(index) = self.kept.iter().position(|(pin, _)| *pin == Pin::NewDean) {
            let (_, draft) = self.kept.remove(index);
            self.keep(to.clone(), draft, false, limits, sessions);
        }
    }

    /// Brings the draft of the conversation `to` into the box, before what the box holds.
    /// Gives whom that draft was held to.
    pub fn bring(
        &mut self,
        to: &Pin,
        boxed: &mut Boxed,
        limits: Option<Limits>,
        sessions: &[Session],
    ) -> Option<Pin> {
        let index = self.find(to, sessions)?;
        let (pin, mut kept) = self.kept.remove(index);
        let dropped = kept.join(std::mem::take(boxed), limits);
        self.dropped.extend(dropped);
        *boxed = kept;
        Some(pin)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Aside, Boxed, InFlight};
    use crate::drafts::{Attached, Draft};
    use crate::model::fixtures::{message, session, tutor};
    use crate::model::recipient::{Pin, Recipient};
    use crate::views::{Kind, Limits, Role};

    fn picture(name: &str) -> Attached {
        Attached::new(
            PathBuf::from(format!("/tmp/opsimath-test/{name}.png")),
            10,
            true,
        )
    }

    fn with_files(text: &str, files: &[Attached]) -> Boxed {
        let mut draft = Draft::default();
        for file in files {
            draft.add(file.clone(), None);
        }
        Boxed {
            text: text.into(),
            draft,
            appealing: vec![],
        }
    }

    #[test]
    fn the_appeals_take_the_files_only_with_no_words_before_them() {
        let appeal = "I want to appeal the result of the exam on Ownership: ";
        let proof = || Attached::new(PathBuf::from("/tmp/proof.png"), 1, false);
        let mut alone = Boxed {
            text: format!("{appeal}I said Copy."),
            appealing: vec![appeal.into()],
            ..Boxed::default()
        };
        alone.draft.add(proof(), None);
        let taken = alone.take_appeals();
        assert_eq!(taken.text, format!("{appeal}I said Copy."));
        assert_eq!(taken.draft.files.len(), 1, "the files were the appeal's");
        assert!(alone.is_empty());

        let mut after_words = Boxed {
            text: format!("Can we drop Friday?\n\n{appeal}"),
            appealing: vec![appeal.into()],
            ..Boxed::default()
        };
        after_words.draft.add(proof(), None);
        let taken = after_words.take_appeals();
        assert!(taken.draft.is_empty(), "the files stay with the words");
        assert_eq!(after_words.text, "Can we drop Friday?");
        assert_eq!(after_words.draft.files.len(), 1);
    }

    #[test]
    fn one_conversation_has_one_draft_aside_however_often_it_is_put_there() {
        let lesson = Pin::from(&Recipient::Session(tutor("t1", "2026-11-24T16:00:00Z")));
        let lesson = lesson.unwrap();
        let mut aside = Aside::default();
        let mut boxed = Boxed::words("first");
        aside.put(lesson.clone(), &mut boxed, None, &[]);
        assert!(boxed.is_empty(), "the box is empty once its draft is aside");
        let mut boxed = Boxed::words("second");
        aside.put(lesson.clone(), &mut boxed, None, &[]);
        assert_eq!(aside.pins().count(), 1);
        assert_eq!(aside.get(&lesson).unwrap().text, "first\n\nsecond");
        let mut boxed = Boxed::words("typed now");
        assert_eq!(
            aside.bring(&lesson, &mut boxed, None, &[]),
            Some(lesson.clone())
        );
        assert_eq!(boxed.text, "first\n\nsecond\n\ntyped now");
        assert_eq!(aside.pins().count(), 0);
    }

    #[test]
    fn a_join_repeats_no_file_and_loses_none_past_opsis_limits() {
        let dean = Pin::from(&Recipient::Session(session(
            "t5",
            Role::Dean,
            "2026-11-24T08:00:00Z",
        )));
        let dean = dean.unwrap();
        let (a, b, c) = (picture("a"), picture("b"), picture("c"));
        let limits = Limits {
            max_files: 2,
            max_mb: 10,
        };
        let mut aside = Aside::default();
        let mut kept = with_files("for the dean", &[a.clone(), b.clone()]);
        aside.put(dean.clone(), &mut kept, Some(limits), &[]);
        let mut boxed = with_files("more", &[b.clone(), c.clone()]);
        aside.bring(&dean, &mut boxed, Some(limits), &[]);
        let paths: Vec<_> = boxed.draft.files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(
            paths,
            [a.path, b.path, c.path],
            "b once, and c kept past the limit of two"
        );
        assert!(
            boxed.draft.refused.is_some(),
            "the box says opsi would refuse c"
        );
        assert!(aside.dropped.is_empty(), "no file is removed");
    }

    #[test]
    fn a_draft_for_whichever_dean_opens_is_the_open_deans() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let open = Pin::from(&Recipient::Session(dean.clone())).unwrap();
        let mut aside = Aside::default();
        aside.put(
            Pin::NewDean,
            &mut Boxed::words("before it opened"),
            None,
            &[],
        );
        let sessions = [dean];
        aside.put(
            open.clone(),
            &mut Boxed::words("once open"),
            None,
            &sessions,
        );
        assert_eq!(
            aside.pins().collect::<Vec<_>>(),
            [&open],
            "one draft, the dean's"
        );
        assert_eq!(
            aside.get(&open).unwrap().text,
            "before it opened\n\nonce open"
        );
        aside.put_first(Pin::NewDean, Boxed::words("came back"), None, &sessions);
        assert_eq!(
            aside.get(&open).unwrap().text,
            "came back\n\nbefore it opened\n\nonce open"
        );
    }

    #[test]
    fn an_in_flight_send_matches_by_cursor_conversation_and_kind_never_text() {
        let tut = tutor("t1", "2026-11-24T16:00:00Z");
        let later_tut = tutor("t1", "2026-11-24T17:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let to_tut = Pin::from(&Recipient::Session(tut.clone())).unwrap();

        let mut old_reply = message("m1", &tut, Kind::Reply, "2026-11-24T16:05:00Z");
        old_reply.answers = Some("m0".into());
        old_reply.text = "yes".into();
        let ask = message("m2", &tut, Kind::Ask, "2026-11-24T16:06:00Z");

        let sending = InFlight {
            to: to_tut.clone(),
            after: Some("m2".into()),
            question: Some("m2".into()),
        };

        // Earlier messages and non-matching messages after the cursor do not match.
        let mut wrong_kind = message("m3", &tut, Kind::Tell, "2026-11-24T16:07:00Z");
        wrong_kind.delivered = None;
        let mut wrong_ask = message("m4", &tut, Kind::Reply, "2026-11-24T16:07:01Z");
        wrong_ask.answers = Some("m0".into());
        wrong_ask.delivered = None;
        let mut wrong_session = message("m5", &dean, Kind::Reply, "2026-11-24T16:07:02Z");
        wrong_session.answers = Some("m2".into());
        wrong_session.delivered = None;
        let mut wrong_run = message("m6", &later_tut, Kind::Reply, "2026-11-24T17:01:00Z");
        wrong_run.answers = Some("m2".into());
        wrong_run.delivered = None;
        let mut struck = message("m7", &tut, Kind::Reply, "2026-11-24T16:07:03Z");
        struck.answers = Some("m2".into());
        struck.struck = true;
        struck.delivered = None;
        let say = message("m8", &tut, Kind::Say, "2026-11-24T16:07:04Z");

        let mut log = vec![
            old_reply,
            ask,
            wrong_kind,
            wrong_ask,
            wrong_session,
            wrong_run,
            struck,
            say,
        ];
        let sessions = [tut.clone()];
        assert_eq!(sending.logged(&log, &sessions), None);
        assert_eq!(sending.pending_id(&log, &sessions), None);

        // The pending reply matches even with different text, and pending_id names it.
        let mut pending = message("m9", &tut, Kind::Reply, "2026-11-24T16:08:00Z");
        pending.answers = Some("m2".into());
        pending.text = "something else".into();
        pending.delivered = None;
        log.push(pending);
        assert_eq!(
            sending.logged(&log, &sessions).map(|m| m.id.as_str()),
            Some("m9")
        );
        assert_eq!(sending.pending_id(&log, &sessions), Some("m9"));

        // Once delivered (or refused), logged still matches, while pending_id clears.
        log.last_mut().unwrap().delivered = Some(true);
        assert_eq!(
            sending.logged(&log, &sessions).map(|m| m.id.as_str()),
            Some("m9")
        );
        assert_eq!(sending.pending_id(&log, &sessions), None);
        log.last_mut().unwrap().delivered = Some(false);
        assert_eq!(
            sending.logged(&log, &sessions).map(|m| m.id.as_str()),
            Some("m9")
        );
        assert_eq!(sending.pending_id(&log, &sessions), None);

        // NewDean matches a tell to the dean that opens, even before sessions lists it.
        let new_dean = InFlight {
            to: Pin::NewDean,
            after: Some("m9".into()),
            question: None,
        };
        let mut dean_tell = message("m10", &dean, Kind::Tell, "2026-11-24T16:09:00Z");
        dean_tell.delivered = None;
        log.push(dean_tell);
        assert_eq!(new_dean.pending_id(&log, &[]), Some("m10"));
        assert_eq!(new_dean.pending_id(&log, &[dean]), Some("m10"));
    }
}
