//! The exam room: the open examiner's question, the learner's answer, and what was said
//! about it, while the examiner still examines.

use crate::views::{Kind, Message, Role, Session, Step, StepStatus, Time, Today};

use super::Views;
use super::chapters::chapter_key;
use super::recipient::own;

/// Whether an examiner's run is still examining: what opsi says, which is true until the
/// run posts its results. An opsi that does not say leaves it to the plan; with no plan
/// read yet, none.
pub(super) fn examining(today: Option<&Today>, examiner: &Session) -> Option<bool> {
    examiner
        .examining
        .or_else(|| today.map(|today| examined_work_open(today, examiner)))
}

/// The examiner still has examined work open: a step of its subject with a lesson this
/// run has not graded yet. What lies beyond today's time counts only for a run that has
/// graded nothing, which was started on it.
fn examined_work_open(today: &Today, examiner: &Session) -> bool {
    let graded: Vec<&str> = today
        .results
        .iter()
        .filter(|r| r.session == examiner.id && r.at >= examiner.run)
        .map(|r| r.node.as_str())
        .collect();
    let ours = |step: &Step| match examiner.topic.as_deref() {
        Some(topic) => step
            .nodes
            .iter()
            .any(|n| n.split('/').next() == Some(topic)),
        None => true,
    };
    today.agenda.iter().any(|step| {
        step.kind.examined()
            && step.status != StepStatus::Done
            && !step.daily_limit
            && ours(step)
            && step.nodes.iter().any(|n| !graded.contains(&n.as_str()))
            && (step.status != StepStatus::Beyond || graded.is_empty())
    })
}

/// The chapter the thread lands at when the room the learner was in, `was`'s, has just
/// closed because the exam ended: that run's, so its results card shows. The one time the
/// app moves the learner by itself.
pub fn closed_room(was: Option<&Session>, room: Option<&Room>) -> Option<String> {
    let was = was?;
    let open = room.is_some_and(|room| room.examiner.id == was.id && room.examiner.run == was.run);
    (!open).then(|| chapter_key(&was.id, was.run, false))
}

/// The exam the learner went to: by starting it from the app, by the hand-off's button,
/// or by opening the examiner's conversation. The run is known once the room shows, or
/// from the start.
#[derive(Debug, Clone, PartialEq)]
pub struct Went {
    pub id: String,
    pub run: Option<Time>,
    /// In its room, rather than stepped out to the thread.
    pub inside: bool,
}

impl Went {
    pub fn to(examiner: &Session) -> Went {
        Went {
            id: examiner.id.clone(),
            run: Some(examiner.run),
            inside: true,
        }
    }

    pub fn started(id: &str, run: Option<Time>) -> Went {
        Went {
            id: id.to_string(),
            run,
            inside: true,
        }
    }

    pub fn is(&self, examiner: &Session) -> bool {
        self.id == examiner.id && self.run.is_none_or(|run| run == examiner.run)
    }
}

/// The room the learner is in: an open room takes the window only for the exam they went
/// to and have not stepped out of. Any other is an open step with a question waiting.
pub fn entered(room: Option<Room>, went: Option<&Went>) -> Option<Room> {
    room.filter(|room| went.is_some_and(|went| went.inside && went.is(&room.examiner)))
}

/// The learner stepped out of the open room's exam to the thread.
pub fn stepped_out(room: Option<&Room>, went: Option<&Went>) -> bool {
    room.is_some_and(|room| went.is_some_and(|went| !went.inside && went.is(&room.examiner)))
}

/// What kind of examiner sitting is open in the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomKind {
    Exam,
    Walkthrough,
    ConfirmPart,
    QuickCheck,
}

impl RoomKind {
    pub fn of(today: Option<&Today>) -> RoomKind {
        let Some(today) = today else {
            return RoomKind::Exam;
        };
        let open: Vec<&Step> = today
            .agenda
            .iter()
            .filter(|s| s.kind.examined() && s.status != StepStatus::Done)
            .collect();
        let has_walkthrough = open
            .iter()
            .any(|s| s.kind == crate::views::StepKind::Gate && s.capstone);
        let has_confirm_part = open
            .iter()
            .any(|s| s.kind == crate::views::StepKind::Reviews && s.capstone);
        let has_other_exam = open.iter().any(|s| {
            (s.kind == crate::views::StepKind::Gate && !s.capstone)
                || s.kind == crate::views::StepKind::Teach
        });
        let has_quick_check = open
            .iter()
            .any(|s| s.kind == crate::views::StepKind::Reviews && s.optional);
        if has_walkthrough && !has_other_exam {
            RoomKind::Walkthrough
        } else if has_confirm_part && !has_other_exam && !has_walkthrough {
            RoomKind::ConfirmPart
        } else if has_quick_check && !has_other_exam && !has_walkthrough && !has_confirm_part {
            RoomKind::QuickCheck
        } else {
            RoomKind::Exam
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            RoomKind::Exam => "Exam",
            RoomKind::Walkthrough => "Part project walkthrough",
            RoomKind::ConfirmPart => "Finishing the part",
            RoomKind::QuickCheck => "Quick check",
        }
    }

    pub fn starting(self) -> &'static str {
        match self {
            RoomKind::Exam => "The exam is starting",
            RoomKind::Walkthrough => "The walkthrough is starting",
            RoomKind::ConfirmPart => "The confirming check is starting",
            RoomKind::QuickCheck => "The quick check is starting",
        }
    }

    pub fn in_progress(self) -> &'static str {
        match self {
            RoomKind::Exam => "Exam in progress",
            RoomKind::Walkthrough => "Part project walkthrough in progress",
            RoomKind::ConfirmPart => "Confirming the part in progress",
            RoomKind::QuickCheck => "Quick check in progress",
        }
    }

    pub fn enter_label(self, stepped_out: bool) -> &'static str {
        match (self, stepped_out) {
            (RoomKind::Exam, false) => "Go to the exam",
            (RoomKind::Exam, true) => "Back to the exam",
            (RoomKind::Walkthrough, false) => "Go to the walkthrough",
            (RoomKind::Walkthrough, true) => "Back to the walkthrough",
            (RoomKind::ConfirmPart, false) => "Go to the check",
            (RoomKind::ConfirmPart, true) => "Back to the check",
            (RoomKind::QuickCheck, false) => "Go to the quick check",
            (RoomKind::QuickCheck, true) => "Back to the quick check",
        }
    }
}

/// The exam room: the open examiner's current question, the learner's answer to it, and
/// what was said about it since.
#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub examiner: Session,
    pub kind: RoomKind,
    /// The question's number in this run; 0 before the first.
    pub number: usize,
    pub question: Option<Message>,
    pub answer: Option<Message>,
    /// opsi confirmed the answer arrived.
    pub confirmed: bool,
    /// The examiner's words and the learner's since the question, or before the first one.
    pub aside: Vec<Message>,
}

impl Room {
    /// The current question is still waiting for the learner's answer.
    pub fn open_question(&self) -> bool {
        self.question
            .as_ref()
            .is_some_and(Message::is_open_question)
    }

    /// Whether the Answer box stays open, including while an answer send is still landing.
    pub fn answer_open(&self, answer_sending: bool) -> bool {
        self.open_question() || answer_sending
    }

    /// Whether the Ask box stays open, including while an Answer or Ask send is landing.
    pub fn ask_open(&self, answer_sending: bool, ask_sending: bool) -> bool {
        self.open_question() || answer_sending || ask_sending
    }

    /// What shows beside the writing dots while the examiner is actively working.
    pub fn working_line(&self) -> Option<&'static str> {
        self.examiner
            .working()
            .then_some(match (self.open_question(), self.question.is_some()) {
                (true, _) => "The examiner is writing",
                (false, true) => "The examiner is writing the next question",
                (false, false) => "The examiner is preparing",
            })
    }

    /// Quiet line under a closed question until the examiner starts working or asks the next
    /// question. Omitted while the examiner is blocked or an answer's delivery could not be
    /// confirmed.
    pub fn waiting_line(&self) -> Option<&'static str> {
        let unconfirmed = self.answer.is_some() && !self.confirmed;
        (self.question.is_some()
            && !self.open_question()
            && !unconfirmed
            && !self.examiner.working()
            && !self.examiner.blocked())
        .then_some("Waiting for the examiner…")
    }

    /// Same as `waiting_line`, also omitted while the Answer box's send is still landing.
    pub fn waiting_line_while(&self, answer_sending: bool) -> Option<&'static str> {
        (!answer_sending).then(|| self.waiting_line()).flatten()
    }

    /// The heading above the past clarifying exchange under a closed question, if any.
    pub fn aside_heading(&self) -> Option<&'static str> {
        (!self.open_question() && self.question.is_some() && !self.aside.is_empty())
            .then_some("Questions about this question")
    }

    /// Whether the answer box takes the accent focus border; while blocked, the terminal
    /// notice owns the accent.
    pub fn answer_takes_accent(&self) -> bool {
        self.open_question() && !self.examiner.blocked()
    }

    /// Whether entering the room focuses "Show its terminal" instead of the answer box.
    pub fn focus_terminal_on_entry(&self) -> bool {
        self.examiner.blocked()
    }

    pub fn send_answer_label(&self, sending_this: bool) -> &'static str {
        if sending_this {
            "Sending…"
        } else {
            "Send answer"
        }
    }

    pub fn ask_label(&self, sending_this: bool) -> &'static str {
        if sending_this { "Sending…" } else { "Ask" }
    }

    /// Decides where keyboard focus should move in the exam room on a render frame.
    /// Focus never rests outside the room (for example, on a top-bar button after
    /// stepping out and returning), and moves to "Show its terminal" once per blocked
    /// run without interrupting an active draft.
    pub fn focus_target(&self, state: RoomFocusState) -> RoomFocus {
        let default = if self.open_question() {
            RoomFocus::Answer
        } else {
            RoomFocus::Room
        };
        let can_focus_terminal = self.focus_terminal_on_entry()
            && !state.terminal_asking
            && !state.terminal_already_focused;
        if !self.examiner.blocked() && state.terminal_was_focused {
            return default;
        }
        if state.new_question {
            return if can_focus_terminal {
                RoomFocus::Terminal
            } else {
                RoomFocus::Answer
            };
        }
        if !state.in_room {
            return if can_focus_terminal {
                RoomFocus::Terminal
            } else {
                default
            };
        }
        if self.open_question() && state.room_shell_focused {
            return RoomFocus::Answer;
        }
        if can_focus_terminal && !state.has_draft {
            return RoomFocus::Terminal;
        }
        RoomFocus::Stay
    }
}

/// Where keyboard focus should move in the exam room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomFocus {
    Stay,
    Terminal,
    Answer,
    Room,
}

/// The two text boxes in the exam room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomBox {
    Answer,
    Ask,
}

/// Tracks the exam room's scroll intent across question changes, learner focus moves, and
/// Ask notices: a new question always opens at line 1 and suppresses `Textarea`'s entry
/// autoscroll, while a learner focus move or new Ask notice reveals the box, hint, and
/// send button together.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RoomScroll {
    question_id: Option<String>,
    initialized: bool,
    programmatic: Option<RoomBox>,
    has_ask_notice: bool,
}

/// What the room's scroll container should do on this event or frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomScrollEffect {
    pub reset_top: bool,
    pub suppress_autoscroll: bool,
    pub reveal: Option<RoomBox>,
}

impl RoomScroll {
    /// Resets tracking when leaving the exam room so re-entry opens at line 1.
    pub fn leave(&mut self) {
        *self = Self::default();
    }

    /// Notes the current question and whether the app just auto-focused the answer box.
    pub fn sync_question(
        &mut self,
        question_id: Option<&str>,
        auto_focused_answer: bool,
    ) -> RoomScrollEffect {
        let new_question = !self.initialized || self.question_id.as_deref() != question_id;
        if auto_focused_answer {
            self.programmatic = Some(RoomBox::Answer);
        }
        if new_question {
            self.question_id = question_id.map(str::to_string);
            self.initialized = true;
            RoomScrollEffect {
                reset_top: true,
                suppress_autoscroll: auto_focused_answer,
                reveal: None,
            }
        } else if auto_focused_answer {
            // Returning focus to Answer on the same question (e.g. after unblock) reveals
            // the full box, hint, and send button rather than only the caret.
            RoomScrollEffect {
                reset_top: false,
                suppress_autoscroll: false,
                reveal: Some(RoomBox::Answer),
            }
        } else {
            RoomScrollEffect::default()
        }
    }

    /// Records a focus event on `target`: ignores the app's own entry focus, and reveals
    /// the box, hint, and button when the learner moved focus there.
    pub fn on_box_focus(&mut self, target: RoomBox) -> RoomScrollEffect {
        if self.programmatic == Some(target) {
            self.programmatic = None;
            return RoomScrollEffect::default();
        }
        self.programmatic = None;
        RoomScrollEffect {
            reset_top: false,
            suppress_autoscroll: false,
            reveal: Some(target),
        }
    }

    /// Reveals the Ask box when a new Ask notice appears while the question is still open.
    pub fn sync_ask_notice(&mut self, has_notice: bool, open_question: bool) -> Option<RoomBox> {
        let appeared = open_question && has_notice && !self.has_ask_notice;
        self.has_ask_notice = has_notice;
        appeared.then_some(RoomBox::Ask)
    }
}

/// The window's focus and draft state when deciding focus in the exam room.
#[derive(Debug, Clone, Copy, Default)]
pub struct RoomFocusState {
    pub in_room: bool,
    pub room_shell_focused: bool,
    pub new_question: bool,
    pub terminal_asking: bool,
    pub terminal_already_focused: bool,
    pub terminal_was_focused: bool,
    pub has_draft: bool,
}

/// The room, while an examiner is open and today's plan still holds examined work. Its
/// last words, the feedback and the next step, then belong to the thread.
pub fn room(views: Views) -> Option<Room> {
    let examiner = views
        .sessions
        .iter()
        .find(|s| s.role == Role::Examiner && examining(views.today, s) == Some(true))?;
    let run: Vec<&Message> = views.messages.iter().filter(|m| own(m, examiner)).collect();
    let asked = run.iter().rposition(|m| m.kind == Kind::Ask);
    let number = run.iter().filter(|m| m.kind == Kind::Ask).count();
    let after = asked.map_or(0, |index| index + 1);
    let question = asked.map(|index| run[index].clone());
    let answer = question.as_ref().and_then(|question| {
        run[after..]
            .iter()
            .rfind(|m| {
                m.kind == Kind::Reply
                    && m.delivered != Some(false)
                    && m.answers.as_deref() == Some(question.id.as_str())
            })
            .filter(|_| !question.is_open_question())
            .map(|m| (*m).clone())
    });
    let confirmed = answer.as_ref().is_some_and(|m| m.delivered == Some(true));
    let aside = run[after..]
        .iter()
        .filter(|m| matches!(m.kind, Kind::Say | Kind::Tell))
        .map(|m| (*m).clone())
        .collect();
    Some(Room {
        examiner: examiner.clone(),
        kind: RoomKind::of(views.today),
        number,
        question,
        answer,
        confirmed,
        aside,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{Block, message_blocks};
    use crate::model::fixtures::{at, exam_run, graded, message, session, step, today, views};
    use crate::views::{AskState, Attachment, Graded, StepKind, TextBlock};

    #[test]
    fn the_room_holds_the_open_question_and_what_was_said_about_it() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            Some(&["examiner"]),
        )]);
        let sessions = [examiner.clone()];
        let room = room(views(&messages, &sessions, Some(&plan))).unwrap();
        assert_eq!(room.number, 2);
        assert_eq!(room.question.as_ref().unwrap().id, "m3");
        assert_eq!(room.answer, None, "the question is still open");
        let aside: Vec<&str> = room.aside.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(aside, ["m4", "m5"]);
    }

    #[test]
    fn a_question_shows_its_picture_where_its_text_places_it() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut messages = exam_run(&examiner);
        messages[3].text = "![Current against time](plot.png)\n\nWhen does it peak?".into();
        messages[3].blocks = Some(vec![
            TextBlock::File {
                file: 0,
                caption: "Current against time".into(),
            },
            TextBlock::Prose {
                text: "When does it peak?".into(),
            },
        ]);
        messages[3].attachments = vec![Attachment {
            name: "plot.png".into(),
            path: Some(".opsimath/attachments/m3/plot.png".into()),
            size: 2048,
            media: "image/png".into(),
            scale: None,
        }];
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner];
        let shown = room(views(&messages, &sessions, Some(&plan))).unwrap();
        let question = shown.question.unwrap();
        assert_eq!(
            message_blocks(&question),
            [
                Block::File {
                    index: 0,
                    caption: "Current against time".into()
                },
                Block::Prose("When does it peak?".into()),
            ]
        );
    }

    #[test]
    fn the_room_opens_only_for_an_exam_the_learner_went_to() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner.clone()];
        let open = room(views(&messages, &sessions, Some(&plan)));
        assert!(open.is_some());
        assert_eq!(
            entered(open.clone(), None),
            None,
            "handed over by a tutor or the dean, the learner is where they were"
        );
        let started = Went::started("t2", None);
        assert_eq!(entered(open.clone(), Some(&started)), open, "pressed Start");
        assert_eq!(entered(open.clone(), Some(&Went::to(&examiner))), open);
        let older = Went::started("t2", Some(at("2026-11-23T17:00:00Z")));
        assert_eq!(
            entered(open.clone(), Some(&older)),
            None,
            "another run of the id"
        );
        let out = Went {
            inside: false,
            ..Went::to(&examiner)
        };
        assert_eq!(entered(open.clone(), Some(&out)), None, "stepped out");
        assert!(stepped_out(open.as_ref(), Some(&out)));
        assert!(!stepped_out(open.as_ref(), None));
    }

    #[test]
    fn a_room_that_closes_under_the_learner_lands_the_thread_at_its_results() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner.clone()];
        let open = room(views(&messages, &sessions, Some(&plan)));
        assert_eq!(
            closed_room(Some(&examiner), open.as_ref()),
            None,
            "still open"
        );
        assert_eq!(
            closed_room(Some(&examiner), None),
            Some(super::super::chapters::chapter_key(
                &examiner.id,
                examiner.run,
                false
            )),
        );
        assert_eq!(closed_room(None, None), None, "the learner was not in it");
    }

    #[test]
    fn an_answered_question_shows_its_answer_until_the_next_one() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let mut messages = exam_run(&examiner);
        messages[3].state = Some(AskState::Answered);
        let mut reply = message("m6", &examiner, Kind::Reply, "2026-11-24T17:10:00Z");
        reply.text = "my answer".into();
        reply.answers = Some("m3".into());
        messages.push(reply);
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner];
        let shown = room(views(&messages, &sessions, Some(&plan))).unwrap();
        assert_eq!(shown.answer.unwrap().text, "my answer");
        assert!(shown.confirmed);

        let mut unsure = messages.clone();
        unsure[6].delivered = None;
        let shown = room(views(&unsure, &sessions, Some(&plan))).unwrap();
        assert!(
            !shown.confirmed,
            "a send opsi could not confirm is not 'sent'"
        );

        let mut other = messages.clone();
        other[6].answers = Some("m1".into());
        let shown = room(views(&other, &sessions, Some(&plan))).unwrap();
        assert_eq!(
            shown.answer, None,
            "a reply to an earlier question is not this answer"
        );
    }

    #[test]
    fn the_room_closes_once_the_examiner_has_graded_what_is_left_today() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let sessions = [examiner.clone()];
        let mut teach = today(vec![step(
            StepKind::Teach,
            StepStatus::Today,
            &["rust/r4.1"],
            Some(&["examiner"]),
        )]);
        teach.results = vec![graded(
            "rust/r4.1",
            Graded::Teach,
            false,
            "2026-11-24T17:08:00Z",
            "t2",
        )];
        assert_eq!(
            room(views(&messages, &sessions, Some(&teach))),
            None,
            "a failed teach-back stays on the plan, but this run graded it"
        );

        let mut beyond = today(vec![
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(
                StepKind::Reviews,
                StepStatus::Beyond,
                &["go/g1.1"],
                Some(&["examiner"]),
            ),
        ]);
        beyond.results = vec![graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-24T17:08:00Z",
            "t2",
        )];
        assert_eq!(
            room(views(&messages, &sessions, Some(&beyond))),
            None,
            "what lies beyond today's time is not this run's"
        );
        beyond.results.clear();
        beyond.agenda.remove(0);
        assert!(
            room(views(&messages, &sessions, Some(&beyond))).is_some(),
            "a run started on what lies beyond examines it"
        );

        let rust_only = Session {
            topic: Some("rust".into()),
            ..examiner
        };
        let go = today(vec![step(
            StepKind::Reviews,
            StepStatus::Today,
            &["go/g1.1"],
            Some(&["examiner"]),
        )]);
        let sessions = [rust_only];
        assert_eq!(
            room(views(&messages, &sessions, Some(&go))),
            None,
            "an examiner of one subject does not examine another"
        );
    }

    #[test]
    fn the_room_follows_opsis_mark_of_the_exam_over_the_plan() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let open = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let done = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);

        examiner.examining = Some(false);
        let sessions = [examiner.clone()];
        assert_eq!(
            room(views(&messages, &sessions, Some(&open))),
            None,
            "the examiner posted its results, though the plan still holds the exam"
        );

        examiner.examining = Some(true);
        let sessions = [examiner.clone()];
        assert!(
            room(views(&messages, &sessions, Some(&done))).is_some(),
            "no results posted yet, though the plan counts the exam done"
        );
        assert!(
            room(views(&messages, &sessions, None)).is_some(),
            "the mark needs no plan"
        );

        examiner.examining = None;
        let sessions = [examiner];
        assert!(room(views(&messages, &sessions, Some(&open))).is_some());
        assert_eq!(
            room(views(&messages, &sessions, Some(&done))),
            None,
            "an opsi that does not mark the exam leaves it to the plan"
        );
    }

    #[test]
    fn before_the_first_question_the_room_shows_what_the_examiner_said() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let messages = vec![message("m0", &examiner, Kind::Say, "2026-11-24T17:04:00Z")];
        let plan = today(vec![step(
            StepKind::Reviews,
            StepStatus::Today,
            &["go/g1.1"],
            None,
        )]);
        let sessions = [examiner];
        let room = room(views(&messages, &sessions, Some(&plan))).unwrap();
        assert_eq!((room.number, room.question), (0, None));
        assert_eq!(room.aside[0].id, "m0");
    }

    #[test]
    fn there_is_no_room_once_the_examined_work_is_done_or_without_an_examiner() {
        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let tutor = session("t1", Role::Tutor, "2026-11-24T17:00:00Z");
        let messages = exam_run(&examiner);
        let done = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);
        let open = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner];
        assert_eq!(room(views(&messages, &sessions, Some(&done))), None);
        assert_eq!(room(views(&messages, &[tutor], Some(&open))), None);
        assert_eq!(room(views(&messages, &sessions, None)), None);
    }

    #[test]
    fn the_room_is_the_examiners_that_examines_beside_one_open_after_its_results() {
        let done = Session {
            examining: Some(false),
            ..session("t2", Role::Examiner, "2026-11-24T16:00:00Z")
        };
        let examining = Session {
            examining: Some(true),
            ..session("t3", Role::Examiner, "2026-11-24T17:00:00Z")
        };
        let messages = exam_run(&examining);
        let sessions = [done, examining];
        let room = room(views(&messages, &sessions, None)).unwrap();
        assert_eq!(room.examiner.id, "t3");
    }

    #[test]
    fn room_status_and_aside_heading_follow_the_question_state() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);

        let opening = vec![message("m0", &examiner, Kind::Say, "2026-11-24T17:04:00Z")];
        let before_first = room(views(&opening, &[examiner.clone()], Some(&plan))).unwrap();
        assert!(!before_first.open_question());
        assert_eq!(before_first.working_line(), None);
        assert_eq!(before_first.waiting_line(), None);
        assert_eq!(before_first.aside_heading(), None);

        examiner.status = Some(crate::views::Status::Working);
        let preparing = room(views(&opening, &[examiner.clone()], Some(&plan))).unwrap();
        assert_eq!(preparing.working_line(), Some("The examiner is preparing"));
        assert_eq!(preparing.waiting_line(), None);

        examiner.status = None;
        let mut messages = exam_run(&examiner);
        let open = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();
        assert!(open.open_question());
        assert_eq!(open.working_line(), None);
        assert_eq!(open.waiting_line(), None);
        assert_eq!(open.aside_heading(), None);

        examiner.status = Some(crate::views::Status::Working);
        let open_working = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();
        assert_eq!(open_working.working_line(), Some("The examiner is writing"));
        assert_eq!(open_working.waiting_line(), None);

        examiner.status = None;
        messages[3].state = Some(AskState::Answered);
        let mut reply = message("m6", &examiner, Kind::Reply, "2026-11-24T17:10:00Z");
        reply.text = "my answer".into();
        reply.answers = Some("m3".into());
        messages.push(reply);

        let answered = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();
        assert!(!answered.open_question());
        assert_eq!(answered.working_line(), None);
        assert_eq!(answered.waiting_line(), Some("Waiting for the examiner…"));
        assert_eq!(
            answered.aside_heading(),
            Some("Questions about this question")
        );

        examiner.status = Some(crate::views::Status::Working);
        let answered_working = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();
        assert_eq!(
            answered_working.working_line(),
            Some("The examiner is writing the next question")
        );
        assert_eq!(answered_working.waiting_line(), None);

        examiner.status = None;
        let no_aside: Vec<Message> = messages
            .into_iter()
            .filter(|m| m.id != "m4" && m.id != "m5")
            .collect();
        let answered_quiet = room(views(&no_aside, &[examiner], Some(&plan))).unwrap();
        assert_eq!(answered_quiet.aside_heading(), None);
        assert_eq!(
            answered_quiet.waiting_line(),
            Some("Waiting for the examiner…")
        );
    }

    #[test]
    fn waiting_line_handles_blocked_unconfirmed_closed_without_answer_and_next_question() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let mut messages = exam_run(&examiner);
        messages[3].state = Some(AskState::Answered);
        let mut reply = message("m6", &examiner, Kind::Reply, "2026-11-24T17:10:00Z");
        reply.text = "my answer".into();
        reply.answers = Some("m3".into());
        messages.push(reply);

        // 1. Blocked examiner after an answer does not contradict the blocked notice.
        examiner.status = Some(crate::views::Status::Blocked);
        let blocked = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();
        assert_eq!(blocked.waiting_line(), None);

        // 2. Unconfirmed answer does not claim the examiner is waiting on it.
        examiner.status = None;
        let mut unconfirmed = messages.clone();
        unconfirmed[6].delivered = None;
        let unsure = room(views(&unconfirmed, &[examiner.clone()], Some(&plan))).unwrap();
        assert!(!unsure.confirmed);
        assert_eq!(unsure.waiting_line(), None);

        // 3. Closed question with no matching answer still shows waiting when idle.
        let mut no_reply = messages.clone();
        no_reply.pop();
        let closed_alone = room(views(&no_reply, &[examiner.clone()], Some(&plan))).unwrap();
        assert!(closed_alone.question.is_some());
        assert!(!closed_alone.open_question());
        assert_eq!(closed_alone.answer, None);
        assert_eq!(
            closed_alone.waiting_line(),
            Some("Waiting for the examiner…")
        );

        examiner.status = Some(crate::views::Status::Blocked);
        let closed_blocked = room(views(&no_reply, &[examiner.clone()], Some(&plan))).unwrap();
        assert_eq!(closed_blocked.waiting_line(), None);

        // 4. Transition from answered Question 2 to newly arrived open Question 3.
        examiner.status = None;
        let mut q3 = message("m7", &examiner, Kind::Ask, "2026-11-24T17:12:00Z");
        q3.state = Some(AskState::Open);
        messages.push(q3);
        let next = room(views(&messages, &[examiner], Some(&plan))).unwrap();
        assert_eq!(next.number, 3);
        assert_eq!(next.question.as_ref().unwrap().id, "m7");
        assert_eq!(next.answer, None);
        assert!(next.aside.is_empty());
        assert!(next.open_question());
        assert_eq!(next.waiting_line(), None);
        assert_eq!(next.aside_heading(), None);
    }

    #[test]
    fn sending_and_blocked_controls_follow_room_state() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let messages = exam_run(&examiner);
        let open = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();

        assert!(open.answer_takes_accent());
        assert!(!open.focus_terminal_on_entry());
        assert_eq!(open.send_answer_label(false), "Send answer");
        assert_eq!(open.send_answer_label(true), "Sending…");
        assert_eq!(open.ask_label(false), "Ask");
        assert_eq!(open.ask_label(true), "Sending…");

        examiner.status = Some(crate::views::Status::Blocked);
        let blocked = room(views(&messages, &[examiner], Some(&plan))).unwrap();
        assert!(!blocked.answer_takes_accent());
        assert!(blocked.focus_terminal_on_entry());
    }

    #[test]
    fn room_focus_returns_to_answer_or_terminal_after_stepping_out() {
        let mut examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let messages = exam_run(&examiner);
        let open = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();

        // First entry with a new open question focuses the answer box.
        assert_eq!(
            open.focus_target(RoomFocusState {
                new_question: true,
                ..Default::default()
            }),
            RoomFocus::Answer
        );
        // Stepping out ("Stop for now") and returning ("Back to the exam") to the same
        // question still moves focus into the answer box, never leaving it off screen.
        assert_eq!(
            open.focus_target(RoomFocusState::default()),
            RoomFocus::Answer
        );
        // While already inside the room on the same question, focus stays where the learner put it.
        assert_eq!(
            open.focus_target(RoomFocusState {
                in_room: true,
                ..Default::default()
            }),
            RoomFocus::Stay
        );
        // When the room shell held focus and a question opens, focus moves to the answer box.
        assert_eq!(
            open.focus_target(RoomFocusState {
                in_room: true,
                room_shell_focused: true,
                ..Default::default()
            }),
            RoomFocus::Answer
        );

        // Before the first question arrives, focus lands on the room shell.
        let starting = room(views(&[], &[examiner.clone()], Some(&plan))).unwrap();
        assert_eq!(
            starting.focus_target(RoomFocusState::default()),
            RoomFocus::Room
        );

        // Entering while blocked focuses "Show its terminal", unless it is already asking.
        examiner.status = Some(crate::views::Status::Blocked);
        let blocked = room(views(&messages, &[examiner.clone()], Some(&plan))).unwrap();
        assert_eq!(
            blocked.focus_target(RoomFocusState::default()),
            RoomFocus::Terminal
        );
        assert_eq!(
            blocked.focus_target(RoomFocusState {
                terminal_asking: true,
                ..Default::default()
            }),
            RoomFocus::Answer
        );
        // Becoming blocked while already in the room takes focus only when no draft is active.
        assert_eq!(
            blocked.focus_target(RoomFocusState {
                in_room: true,
                ..Default::default()
            }),
            RoomFocus::Terminal
        );
        assert_eq!(
            blocked.focus_target(RoomFocusState {
                in_room: true,
                has_draft: true,
                ..Default::default()
            }),
            RoomFocus::Stay
        );
        // Once the terminal button was already auto-focused for this run, focus stays.
        assert_eq!(
            blocked.focus_target(RoomFocusState {
                in_room: true,
                terminal_already_focused: true,
                ..Default::default()
            }),
            RoomFocus::Stay
        );
        // When the block clears while the terminal button held focus, focus returns to the answer box.
        assert_eq!(
            open.focus_target(RoomFocusState {
                in_room: true,
                terminal_was_focused: true,
                ..Default::default()
            }),
            RoomFocus::Answer
        );
        assert_eq!(
            starting.focus_target(RoomFocusState {
                in_room: true,
                terminal_was_focused: true,
                ..Default::default()
            }),
            RoomFocus::Room
        );
    }

    #[test]
    fn room_scroll_opens_new_questions_at_top_and_reveals_on_learner_focus() {
        let mut scroll = RoomScroll::default();

        // Entering a new question with programmatic Answer focus resets to top and
        // suppresses Textarea's own autoscroll; the matching InputEvent::Focus does not reveal.
        let entry = scroll.sync_question(Some("q1"), true);
        assert!(entry.reset_top);
        assert!(entry.suppress_autoscroll);
        assert_eq!(entry.reveal, None);
        assert_eq!(
            scroll.on_box_focus(RoomBox::Answer),
            RoomScrollEffect::default()
        );

        // Same question on later frames does not reset scroll.
        assert_eq!(
            scroll.sync_question(Some("q1"), false),
            RoomScrollEffect::default()
        );

        // Learner tabs to Ask, then back to Answer: both reveal box + hint + button.
        assert_eq!(
            scroll.on_box_focus(RoomBox::Ask),
            RoomScrollEffect {
                reset_top: false,
                suppress_autoscroll: false,
                reveal: Some(RoomBox::Ask),
            }
        );
        assert_eq!(
            scroll.on_box_focus(RoomBox::Answer),
            RoomScrollEffect {
                reset_top: false,
                suppress_autoscroll: false,
                reveal: Some(RoomBox::Answer),
            }
        );

        // A new Ask notice reveals Ask once while the question is open, and never when closed.
        assert_eq!(scroll.sync_ask_notice(true, false), None);
        assert_eq!(scroll.sync_ask_notice(false, false), None);
        assert_eq!(scroll.sync_ask_notice(true, true), Some(RoomBox::Ask));
        assert_eq!(scroll.sync_ask_notice(true, true), None);
        assert_eq!(scroll.sync_ask_notice(false, true), None);

        // Next question resets to line 1 again; when blocked (no auto-focus), no suppression.
        let next = scroll.sync_question(Some("q2"), false);
        assert!(next.reset_top);
        assert!(!next.suppress_autoscroll);
        assert_eq!(next.reveal, None);
        // Same-question unblock auto-focusing Answer reveals the whole Answer box + button.
        let unblocked = scroll.sync_question(Some("q2"), true);
        assert!(!unblocked.reset_top);
        assert!(!unblocked.suppress_autoscroll);
        assert_eq!(unblocked.reveal, Some(RoomBox::Answer));
        // The matching programmatic InputEvent::Focus does not emit a duplicate reveal.
        assert_eq!(
            scroll.on_box_focus(RoomBox::Answer),
            RoomScrollEffect::default()
        );
        // Learner manually focusing Answer afterward still reveals it.
        assert_eq!(
            scroll.on_box_focus(RoomBox::Answer).reveal,
            Some(RoomBox::Answer)
        );

        // Leaving and re-entering the same question resets to top again.
        scroll.leave();
        let reenter = scroll.sync_question(Some("q2"), true);
        assert!(reenter.reset_top);
        assert!(reenter.suppress_autoscroll);
    }

    #[test]
    fn an_in_flight_exam_room_send_stays_out_of_the_room_until_it_lands() {
        use crate::model::recipient::{Pin, Recipient, Sent, without_in_flight};

        let examiner = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
        let plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            None,
        )]);
        let sessions = [examiner.clone()];
        let mut messages = exam_run(&examiner);
        messages[4].delivered = None;

        // Ask box: hidden both while pending and once delivered before deliver() clears the box,
        // while the older unconfirmed m4 stays visible.
        let ask_sent = Sent {
            after: Some("m5".into()),
            since: at("2026-11-24T17:09:59Z"),
            to: Pin::from(&Recipient::Session(examiner.clone())).unwrap(),
            question: None,
            kind: Kind::Tell,
            text: "Does zero count?".into(),
            files: Vec::new(),
        };
        let mut ask_msg = message("m6", &examiner, Kind::Tell, "2026-11-24T17:10:00Z");
        ask_msg.text = "Does zero count?".into();
        ask_msg.delivered = None;
        messages.push(ask_msg);

        for outcome in [None, Some(true)] {
            messages.last_mut().unwrap().delivered = outcome;
            let filtered = without_in_flight(&messages, &sessions, Some(&ask_sent));
            let shown = room(views(&filtered, &sessions, Some(&plan))).unwrap();
            let aside: Vec<&str> = shown.aside.iter().map(|m| m.id.as_str()).collect();
            assert_eq!(
                aside,
                ["m4", "m5"],
                "m6 stays out of aside while in flight (delivered={outcome:?})"
            );
        }

        // Once sending clears, m6 appears once in aside.
        let settled = without_in_flight(&messages, &sessions, None);
        let shown = room(views(&settled, &sessions, Some(&plan))).unwrap();
        let aside: Vec<&str> = shown.aside.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(aside, ["m4", "m5", "m6"]);

        // Answer box: when delivered is logged before deliver() clears the locked answer box,
        // filtering keeps the answer out of room.answer until sending clears.
        let answer_sent = Sent {
            after: Some("m5".into()),
            since: at("2026-11-24T17:09:59Z"),
            to: Pin::from(&Recipient::Session(examiner.clone())).unwrap(),
            question: Some("m3".into()),
            kind: Kind::Reply,
            text: "My answer".into(),
            files: Vec::new(),
        };
        let mut answer_msg = message("m7", &examiner, Kind::Reply, "2026-11-24T17:10:00Z");
        answer_msg.answers = Some("m3".into());
        answer_msg.text = "My answer".into();
        answer_msg.delivered = Some(true);
        let mut with_answer = exam_run(&examiner);
        with_answer[3].state = Some(AskState::Answered);
        with_answer.push(answer_msg);
        let filtered = without_in_flight(&with_answer, &sessions, Some(&answer_sent));
        let shown = room(views(&filtered, &sessions, Some(&plan))).unwrap();
        assert_eq!(shown.answer, None);
        assert!(shown.answer_open(true));
        assert!(shown.ask_open(true, false));
        assert_eq!(shown.waiting_line_while(true), None);
        let settled = without_in_flight(&with_answer, &sessions, None);
        let shown = room(views(&settled, &sessions, Some(&plan))).unwrap();
        assert_eq!(shown.answer.as_ref().map(|m| m.id.as_str()), Some("m7"));
        assert!(!shown.answer_open(false));
        assert!(!shown.ask_open(false, false));
        assert_eq!(
            shown.waiting_line_while(false),
            Some("Waiting for the examiner…")
        );
    }

    #[test]
    fn room_kind_distinguishes_walkthrough_quick_check_and_exam() {
        let mut cap = step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r4.3"],
            Some(&["examiner"]),
        );
        cap.capstone = true;
        let walk_plan = today(vec![cap]);
        assert_eq!(RoomKind::of(Some(&walk_plan)), RoomKind::Walkthrough);
        assert_eq!(RoomKind::Walkthrough.title(), "Part project walkthrough");
        assert_eq!(
            RoomKind::Walkthrough.in_progress(),
            "Part project walkthrough in progress"
        );
        assert_eq!(
            RoomKind::Walkthrough.enter_label(false),
            "Go to the walkthrough"
        );
        assert_eq!(
            RoomKind::Walkthrough.enter_label(true),
            "Back to the walkthrough"
        );

        let mut confirm = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.2"],
            Some(&["examiner"]),
        );
        confirm.capstone = true;
        let confirm_plan = today(vec![confirm]);
        assert_eq!(RoomKind::of(Some(&confirm_plan)), RoomKind::ConfirmPart);
        assert_eq!(RoomKind::ConfirmPart.title(), "Finishing the part");
        assert_eq!(
            RoomKind::ConfirmPart.starting(),
            "The confirming check is starting"
        );
        assert_eq!(
            RoomKind::ConfirmPart.in_progress(),
            "Confirming the part in progress"
        );
        assert_eq!(RoomKind::ConfirmPart.enter_label(false), "Go to the check");
        assert_eq!(RoomKind::ConfirmPart.enter_label(true), "Back to the check");

        let mut quick = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.1"],
            Some(&["examiner"]),
        );
        quick.optional = true;
        let quick_plan = today(vec![quick]);
        assert_eq!(RoomKind::of(Some(&quick_plan)), RoomKind::QuickCheck);
        assert_eq!(
            RoomKind::QuickCheck.enter_label(false),
            "Go to the quick check"
        );

        let exam_plan = today(vec![step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.1"],
            Some(&["examiner"]),
        )]);
        assert_eq!(RoomKind::of(Some(&exam_plan)), RoomKind::Exam);
        assert_eq!(RoomKind::Exam.enter_label(false), "Go to the exam");
        assert_eq!(RoomKind::Exam.enter_label(true), "Back to the exam");
    }
}
