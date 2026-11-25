//! The thread's reply box beside the words in it: whom it holds to, the appeals in it, its
//! files and the notices under it, and what typing, a file, an appeal and a finished send do
//! to them.

use std::path::PathBuf;

use crate::drafts::{Attached, Draft, Which};
use crate::send::Notices;
use crate::views::Time;

use super::recipient::{
    Pin, Recipient, after_send, appeal_text, held_to, pin_after_change, pin_after_send,
    pin_after_start, still_appealing,
};

/// What the window keeps for the thread's box, apart from its text field.
pub struct ReplyBox<'a> {
    pub pin: &'a mut Option<Pin>,
    /// The first words of each appeal the box was given, while it holds any of them.
    pub appealing: &'a mut Vec<String>,
    pub notices: &'a mut Notices,
    pub draft: &'a mut Draft,
}

/// What an appeal did to the box.
#[derive(Debug, PartialEq)]
pub enum Appealed {
    /// The box holds a draft to someone else, which stays as it is.
    Occupied,
    /// The box's new words, with the first appeal in it, for whom the learner is shown to
    /// appeal to.
    First(String),
    /// The box's new words, the appeal joined to those already in it, which keep their
    /// recipient.
    Joined(String),
}

/// A send that has come back, as its box sees it.
pub struct Back<'a> {
    pub which: Which,
    /// The run the box named when it sent.
    pub run: Option<(String, Time)>,
    /// The run of the dean the send started first, if it started one.
    pub started: Option<(String, Time)>,
    /// The words that went.
    pub text: &'a str,
    pub delivered: bool,
}

/// What a finished send leaves in its box.
#[derive(Debug, PartialEq)]
pub struct Settled {
    /// The box's words, when they change: what the learner added while the send was on
    /// its way.
    pub text: Option<String>,
    /// The app's own copies of pictures the send took, to remove.
    pub discard: Vec<Attached>,
    /// The send went to the run the box still holds to.
    pub held: bool,
}

impl ReplyBox<'_> {
    /// The box holds words or files.
    fn has_draft(&self, text: &str) -> bool {
        !text.trim().is_empty() || !self.draft.is_empty()
    }

    /// The learner changed the draft, by typing or by taking a file off: the notices about
    /// the last send and the last start go, appeals whose words are all gone are no longer one, and the box
    /// holds as `pin_after_change` says.
    pub fn changed(&mut self, text: &str, now: &Recipient) {
        self.notices.wrote();
        if !still_appealing(text, self.appealing) {
            self.appealing.clear();
        }
        self.hold(text, now);
    }

    /// A file came into the box: it holds as `pin_after_change` says.
    pub fn attached(&mut self, text: &str, now: &Recipient) {
        self.hold(text, now);
    }

    fn hold(&mut self, text: &str, now: &Recipient) {
        let draft = self.has_draft(text);
        *self.pin = pin_after_change(self.pin.take(), draft, now);
    }

    /// Puts an appeal's first words, `draft`, after what the box holds. An appeal joins
    /// those in the box and goes where they go; a first one is the box's new start.
    pub fn appeal(&mut self, typed: &str, draft: &str) -> Appealed {
        let already = still_appealing(typed, self.appealing);
        let files = !self.draft.is_empty();
        let Some(text) = appeal_text(typed, files, draft, already) else {
            return Appealed::Occupied;
        };
        self.notices.sent = None;
        if already {
            self.appealing.push(draft.to_string());
            return Appealed::Joined(text);
        }
        *self.appealing = vec![draft.to_string()];
        Appealed::First(text)
    }

    /// A send from the box begins, to `to`: the files it takes, which stay until it is
    /// done. The thread's box holds to the very run it sends to while the send is on its
    /// way, even where it held to whichever dean opens, as its words were written for that
    /// run.
    pub fn sending(&mut self, which: Which, to: &Recipient) -> Vec<PathBuf> {
        if which == Which::Thread {
            *self.pin = Pin::from(to).or(self.pin.take());
        }
        self.draft.begin_send()
    }

    /// A send from the box came back, with the box's words now `current`. Only what the box
    /// still holds for the run the send went to was sent: its words, its files and its
    /// appeals go; a draft moved to anyone else while the send was on its way keeps all
    /// of them.
    pub fn sent_back(&mut self, back: &Back, current: &str) -> Settled {
        let thread = back.which == Which::Thread;
        if thread {
            *self.pin = pin_after_start(self.pin.take(), back.started.as_ref());
        }
        let sent_to = back.run.clone().or_else(|| back.started.clone());
        let held = !thread || held_to(self.pin.as_ref(), sent_to.as_ref());
        let discard = self.draft.sent(back.delivered && held);
        if !(back.delivered && held) {
            return Settled {
                text: None,
                discard,
                held,
            };
        }
        let text = after_send(current, back.text);
        if thread {
            let rest = text.as_deref().unwrap_or(current);
            if rest.trim().is_empty() {
                self.appealing.clear();
            }
            *self.pin = pin_after_send(rest, !self.draft.is_empty(), self.pin.take());
        }
        Settled {
            text,
            discard,
            held,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Appealed, Back, ReplyBox, Settled};
    use crate::drafts::{Attached, Draft, Which};
    use crate::model::fixtures::{session, tutor};
    use crate::model::recipient::{Pin, Recipient};
    use crate::send::{Notice, Notices};
    use crate::views::Role;

    /// The window's state for the thread's box, which `ReplyBox` borrows.
    #[derive(Default)]
    struct Kept {
        pin: Option<Pin>,
        appealing: Vec<String>,
        notices: Notices,
        draft: Draft,
    }

    impl Kept {
        fn reply_box(&mut self) -> ReplyBox<'_> {
            ReplyBox {
                pin: &mut self.pin,
                appealing: &mut self.appealing,
                notices: &mut self.notices,
                draft: &mut self.draft,
            }
        }
    }

    fn picture(name: &str) -> Attached {
        Attached::new(
            PathBuf::from(format!("/tmp/opsimath-test/{name}.png")),
            10,
            true,
        )
    }

    /// The notices under the box: a refusal to the tutor, which has closed, and a start
    /// that did not work.
    fn refused_and_not_started() -> Notices {
        let refused = Notice::Refused {
            role: Role::Tutor,
            reason: "the tutor has closed".into(),
        };
        Notices {
            sent: Some((refused, Which::Thread)),
            started: Some(Notice::NotStarted("opsi did not answer".into())),
        }
    }

    #[test]
    fn a_send_to_an_open_dean_clears_only_text_still_held_to_that_dean() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let to_dean = Recipient::Session(dean.clone());
        let back = Back {
            which: Which::Thread,
            run: Some((dean.id.clone(), dean.run)),
            started: None,
            text: "Plan my week",
            delivered: true,
        };
        let mut kept = Kept {
            pin: Some(Pin::NewDean),
            ..Kept::default()
        };
        // The box held to whichever dean opens writes to the one open.
        kept.reply_box().sending(Which::Thread, &to_dean);
        assert_eq!(kept.pin, Pin::from(&to_dean));
        // That dean closes on the way, and the learner asks the dean, so a new one.
        kept.pin = Some(Pin::NewDean);
        let settled = kept.reply_box().sent_back(&back, "Plan my week");
        assert_eq!(
            settled,
            Settled {
                text: None,
                discard: Vec::new(),
                held: false
            },
            "a new dean is not the run the send went to"
        );
        assert_eq!(kept.pin, Some(Pin::NewDean));

        let mut kept = Kept {
            pin: Some(Pin::NewDean),
            ..Kept::default()
        };
        kept.reply_box().sending(Which::Thread, &to_dean);
        let settled = kept.reply_box().sent_back(&back, "Plan my week");
        assert!(settled.held);
        assert_eq!(settled.text.as_deref(), Some(""));
        assert_eq!(kept.pin, None);
    }

    #[test]
    fn a_draft_moved_while_its_send_was_on_its_way_keeps_its_files() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let mut kept = Kept::default();
        kept.draft.add(picture("graph"), None);
        kept.reply_box()
            .attached("See this", &Recipient::Session(tutor.clone()));
        let files = kept
            .reply_box()
            .sending(Which::Thread, &Recipient::Session(tutor.clone()));
        assert_eq!(files.len(), 1);
        // "Ask the dean" moves the draft while the send is on its way.
        kept.pin = Pin::from(&Recipient::Session(dean));
        let back = Back {
            which: Which::Thread,
            run: Some((tutor.id.clone(), tutor.run)),
            started: None,
            text: "See this",
            delivered: true,
        };
        let settled = kept.reply_box().sent_back(&back, "See this");
        assert!(!settled.held);
        assert_eq!(settled.text, None, "its words stay");
        assert!(settled.discard.is_empty(), "no picture is removed");
        assert_eq!(kept.draft.files.len(), 1, "its files stay");
        assert!(!kept.draft.sending(0), "and can be sent again");

        // Held still, the same send takes the files with it.
        kept.reply_box()
            .sending(Which::Thread, &Recipient::Session(tutor.clone()));
        let settled = kept.reply_box().sent_back(&back, "See this");
        assert!(settled.held);
        assert_eq!(settled.text.as_deref(), Some(""));
        assert_eq!(settled.discard.len(), 1);
        assert!(kept.draft.is_empty());
        assert_eq!(kept.pin, None, "an emptied box follows again");
    }

    #[test]
    fn a_send_that_started_a_dean_holds_what_was_typed_meanwhile_to_that_dean() {
        let mut kept = Kept {
            pin: Some(Pin::NewDean),
            ..Kept::default()
        };
        let started = (
            "t9".to_string(),
            crate::model::fixtures::at("2026-11-24T09:00:00Z"),
        );
        let back = Back {
            which: Which::Thread,
            run: None,
            started: Some(started.clone()),
            text: "Plan my week",
            delivered: true,
        };
        let settled = kept.reply_box().sent_back(&back, "Plan my week and next");
        assert_eq!(settled.text.as_deref(), Some("and next"));
        assert_eq!(
            kept.pin,
            Some(Pin::Run {
                id: started.0,
                run: started.1,
                role: Role::Dean
            })
        );
    }

    #[test]
    fn taking_a_file_off_clears_the_notices_as_typing_does() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let mut kept = Kept {
            pin: Pin::from(&Recipient::Session(tutor)),
            notices: refused_and_not_started(),
            ..Kept::default()
        };
        kept.draft.add(picture("graph"), None);
        let gone = kept.draft.remove(0);
        assert!(gone.is_some());
        kept.reply_box()
            .changed("", &Recipient::Closed(Role::Tutor));
        assert!(
            kept.notices.under(&[Which::Thread], None).is_empty(),
            "no refusal, nor what a start said, stays under an empty box"
        );
        assert_eq!(kept.pin, None, "and the empty box follows again");
    }

    #[test]
    fn a_file_never_moves_a_held_box_and_holds_an_empty_one() {
        let tutor = tutor("t1", "2026-11-24T09:00:00Z");
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let mut kept = Kept {
            pin: Pin::from(&Recipient::Session(tutor.clone())),
            ..Kept::default()
        };
        kept.draft.add(picture("graph"), None);
        kept.reply_box()
            .attached("hello", &Recipient::Session(dean.clone()));
        assert_eq!(kept.pin, Pin::from(&Recipient::Session(tutor)));

        let mut empty = Kept::default();
        empty.draft.add(picture("graph"), None);
        empty
            .reply_box()
            .attached("", &Recipient::Session(dean.clone()));
        assert_eq!(empty.pin, Pin::from(&Recipient::Session(dean)));
    }

    #[test]
    fn appeals_joined_in_one_box_stay_an_appeal_to_whom_the_first_was_for() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let examiner = session("t2", Role::Examiner, "2026-11-24T09:00:00Z");
        let first = "I want to appeal the result of the exam on Ownership: ";
        let second = "I want to appeal the result of the review on Borrowing: ";
        let mut kept = Kept {
            notices: refused_and_not_started(),
            ..Kept::default()
        };
        let Appealed::First(text) = kept.reply_box().appeal("", first) else {
            panic!("the first appeal starts the box");
        };
        assert!(kept.notices.sent.is_none());
        kept.pin = Pin::from(&Recipient::Session(dean.clone()));
        let typed = format!("{text}I said Copy.");
        // An examiner opens before the second appeal; it joins the first, for the dean.
        let Appealed::Joined(text) = kept.reply_box().appeal(&typed, second) else {
            panic!("the second appeal joins the first");
        };
        assert_eq!(text, format!("{typed}\n\n{second}"));
        assert_eq!(kept.appealing, [first, second]);
        assert_eq!(kept.pin, Pin::from(&Recipient::Session(dean.clone())));

        // Taking the second appeal's words out leaves the first, still an appeal.
        let edited = format!("{first}I said Copy.");
        kept.reply_box()
            .changed(&edited, &Recipient::Session(examiner.clone()));
        assert_eq!(kept.appealing.len(), 2);
        assert_eq!(kept.pin, Pin::from(&Recipient::Session(dean)));
        kept.reply_box()
            .changed("I said Copy.", &Recipient::Session(examiner));
        assert!(kept.appealing.is_empty(), "none of their words is left");
    }

    #[test]
    fn an_appeal_leaves_a_draft_to_someone_else_alone() {
        let mut kept = Kept::default();
        let draft = "I want to appeal the result of the exam on Ownership: ";
        assert_eq!(
            kept.reply_box().appeal("What is a borrow?", draft),
            Appealed::Occupied
        );
        assert!(kept.appealing.is_empty());
        kept.draft.add(picture("graph"), None);
        assert_eq!(kept.reply_box().appeal("", draft), Appealed::Occupied);
    }
}
