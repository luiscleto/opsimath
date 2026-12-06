//! The thread's reply box beside the words in it: whom it holds to, the appeals in it, its
//! files and the notices under it, and what typing, a file, an appeal and a finished send do
//! to them.

use std::path::PathBuf;

use crate::drafts::{Attached, Draft};
use crate::send::Notices;

use super::recipient::{
    Pin, Recipient, Stay, after_send, appeal_text, owns, pin_after_change, still_appealing,
};

/// Which of the three interactive states a message box is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxMode {
    /// Editable, can send and attach, and shows the send-key hint while focused.
    Free,
    /// Editable with waiting files still removable, but nothing sends or attaches
    /// (blocked, closed, another box's send in flight, starting, or covered).
    EditableHeld,
    /// This box's own send is in flight: text field, waiting chips, and focus style are locked.
    Locked,
}

/// Whether a message box is free, editable-but-held, or locked during its own send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoxGate {
    /// The box's target session is waiting on a prompt in its own terminal.
    pub blocked: bool,
    /// The box's target session has closed.
    pub closed: bool,
    /// This box's own send is currently on its way.
    pub sending_this: bool,
    /// Another box's send is currently on its way.
    pub sending_other: bool,
    /// A step start is currently on its way.
    pub starting: bool,
    /// An overlay or picture viewer covers the box.
    pub covered: bool,
}

impl BoxGate {
    /// Whether the box is free, editable-but-held, or locked for its own send.
    pub fn mode(self) -> BoxMode {
        if self.sending_this {
            BoxMode::Locked
        } else if self.blocked || self.closed || self.sending_other || self.starting || self.covered
        {
            BoxMode::EditableHeld
        } else {
            BoxMode::Free
        }
    }

    /// Whether the text field, waiting-file chips, and focus style are locked during this
    /// box's own send.
    pub fn is_locked(self) -> bool {
        self.mode() == BoxMode::Locked
    }

    /// Whether the box can send (button, Enter, or Ctrl+Enter) given whether it is `empty`.
    pub fn can_send(self, empty: bool) -> bool {
        !empty && self.mode() == BoxMode::Free
    }

    /// Whether files can be added to the box (button, paste, or drop).
    pub fn can_attach(self) -> bool {
        self.mode() == BoxMode::Free
    }

    /// Whether the box shows the send-key hint while `focused`.
    pub fn shows_send_hint(self, focused: bool) -> bool {
        focused && self.mode() == BoxMode::Free
    }
}

/// Which remaining waiting-file chip's `×` button takes focus after removing the chip at
/// `removed`, leaving `remaining` chips; `None` means focus returns to the owning box.
pub fn focus_after_remove(removed: usize, remaining: usize) -> Option<usize> {
    (remaining > 0).then(|| removed.min(remaining - 1))
}

/// Whether starting a send should move focus onto the owning box's text field so disabling
/// the send button never strands focus on nothing (or lets a failed Ask fall back onto the
/// Answer box).
pub fn focus_box_on_send(field_focused: bool) -> bool {
    !field_focused
}

/// What the window keeps for the thread's box, apart from its text field.
pub struct ReplyBox<'a> {
    pub pin: &'a mut Option<Pin>,
    /// The stay, during which the box writes to nobody.
    pub stay: Option<&'a Stay>,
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

/// A send from the home page's box or the exam room's that has come back.
pub struct Back<'a> {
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
        *self.pin = pin_after_change(self.pin.take(), draft, now, self.stay);
    }

    /// Puts an appeal's first words, `draft`, after what the box holds. An appeal joins
    /// those in the box and goes where they go, as it joins a draft for whom it goes to,
    /// `to`; a first one is the box's new start.
    pub fn appeal(&mut self, typed: &str, draft: &str, to: &Pin) -> Appealed {
        let own = self.pin.as_ref().is_some_and(|pin| owns(to, pin));
        let already = still_appealing(typed, self.appealing) || own;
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

    /// A send from the home page's box or the exam room's begins: the files it takes,
    /// which stay until it is done. The thread's box hands its draft to the model instead.
    pub fn sending(&mut self) -> Vec<PathBuf> {
        self.draft.begin_send()
    }

    /// A send from the home page's box or the exam room's came back, with the box's words
    /// now `current`: once delivered, the words that went and the files it took leave the
    /// box, and what was typed meanwhile stays; refused, all of it stays.
    pub fn sent_back(&mut self, back: &Back, current: &str) -> Settled {
        let discard = self.draft.sent(back.delivered);
        if !back.delivered {
            return Settled {
                text: None,
                discard,
            };
        }
        Settled {
            text: after_send(current, back.text),
            discard,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        Appealed, Back, BoxGate, BoxMode, ReplyBox, Settled, focus_after_remove, focus_box_on_send,
    };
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
                stay: None,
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
    fn a_send_from_another_box_clears_what_went_and_keeps_what_came_meanwhile() {
        let mut kept = Kept::default();
        kept.draft.add(picture("graph"), None);
        assert_eq!(kept.reply_box().sending().len(), 1);
        let back = |delivered| Back {
            text: "Plan my week",
            delivered,
        };
        let refused = kept.reply_box().sent_back(&back(false), "Plan my week");
        assert_eq!(
            refused,
            Settled {
                text: None,
                discard: vec![]
            }
        );
        assert!(!kept.draft.sending(0), "its files can be taken off again");
        kept.reply_box().sending();
        let arrived = kept
            .reply_box()
            .sent_back(&back(true), "Plan my week and next");
        assert_eq!(arrived.text.as_deref(), Some("and next"));
        assert_eq!(arrived.discard, [picture("graph")]);
        assert!(kept.draft.is_empty());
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
        let to_dean = Pin::from(&Recipient::Session(dean.clone())).unwrap();
        let to_examiner = Pin::from(&Recipient::Session(examiner.clone())).unwrap();
        let Appealed::First(text) = kept.reply_box().appeal("", first, &to_dean) else {
            panic!("the first appeal starts the box");
        };
        assert!(kept.notices.sent.is_none());
        kept.pin = Pin::from(&Recipient::Session(dean.clone()));
        let typed = format!("{text}I said Copy.");
        // An examiner opens before the second appeal; it joins the first, for the dean.
        let Appealed::Joined(text) = kept.reply_box().appeal(&typed, second, &to_examiner) else {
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
        let mut kept = Kept {
            pin: Pin::from(&Recipient::Session(tutor("t1", "2026-11-24T09:00:00Z"))),
            ..Kept::default()
        };
        let to = Pin::from(&Recipient::Session(session(
            "t5",
            Role::Dean,
            "2026-11-24T08:00:00Z",
        )));
        let to = to.unwrap();
        let draft = "I want to appeal the result of the exam on Ownership: ";
        assert_eq!(
            kept.reply_box().appeal("What is a borrow?", draft, &to),
            Appealed::Occupied
        );
        assert!(kept.appealing.is_empty());
        kept.draft.add(picture("graph"), None);
        assert_eq!(kept.reply_box().appeal("", draft, &to), Appealed::Occupied);
    }

    #[test]
    fn an_appeal_joins_the_draft_of_whom_it_goes_to() {
        let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
        let to = Pin::from(&Recipient::Session(dean)).unwrap();
        let draft = "I want to appeal the result of the exam on Ownership: ";
        for held in [to.clone(), Pin::NewDean] {
            let mut kept = Kept {
                pin: Some(held.clone()),
                ..Kept::default()
            };
            assert_eq!(
                kept.reply_box().appeal("Can we move the exam?", draft, &to),
                Appealed::Joined(format!("Can we move the exam?\n\n{draft}")),
                "{held:?}"
            );
            assert_eq!(kept.appealing, [draft]);
            assert_eq!(kept.pin, Some(held));
        }
    }

    #[test]
    fn a_box_distinguishes_free_editable_held_and_locked_modes() {
        let free = BoxGate::default();
        assert_eq!(free.mode(), BoxMode::Free);
        assert!(!free.is_locked());
        assert!(free.can_send(false));
        assert!(!free.can_send(true));
        assert!(free.can_attach());
        assert!(free.shows_send_hint(true));
        assert!(!free.shows_send_hint(false));

        let locked = BoxGate {
            sending_this: true,
            ..free
        };
        assert_eq!(locked.mode(), BoxMode::Locked);
        assert!(locked.is_locked());
        assert!(!locked.can_send(false));
        assert!(!locked.can_attach());
        assert!(!locked.shows_send_hint(true));

        let locked_even_when_blocked = BoxGate {
            sending_this: true,
            blocked: true,
            ..free
        };
        assert_eq!(locked_even_when_blocked.mode(), BoxMode::Locked);

        for gate in [
            BoxGate {
                blocked: true,
                ..free
            },
            BoxGate {
                closed: true,
                ..free
            },
            BoxGate {
                sending_other: true,
                ..free
            },
            BoxGate {
                starting: true,
                ..free
            },
            BoxGate {
                covered: true,
                ..free
            },
        ] {
            assert_eq!(gate.mode(), BoxMode::EditableHeld, "{gate:?}");
            assert!(!gate.is_locked(), "{gate:?}");
            assert!(!gate.can_send(false), "{gate:?}");
            assert!(!gate.can_attach(), "{gate:?}");
            assert!(!gate.shows_send_hint(true), "{gate:?}");
        }
    }

    #[test]
    fn removing_a_chip_focuses_the_next_chip_or_the_box_when_none_remain() {
        assert_eq!(focus_after_remove(0, 2), Some(0));
        assert_eq!(focus_after_remove(1, 2), Some(1));
        assert_eq!(focus_after_remove(2, 2), Some(1));
        assert_eq!(focus_after_remove(0, 0), None);
    }

    #[test]
    fn sending_from_a_button_moves_focus_to_the_owning_box() {
        assert!(focus_box_on_send(false));
        assert!(!focus_box_on_send(true));
    }
}
