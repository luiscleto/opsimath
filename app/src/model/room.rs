//! The exam room: the open examiner's question, the learner's answer, and what was said
//! about it, while the examiner still examines.

use crate::views::{Kind, Message, Role, Session, Step, StepStatus, Today};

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

/// The exam room: the open examiner's current question, the learner's answer to it, and
/// what was said about it since.
#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub examiner: Session,
    /// The question's number in this run; 0 before the first.
    pub number: usize,
    pub question: Option<Message>,
    pub answer: Option<Message>,
    /// opsi confirmed the answer arrived.
    pub confirmed: bool,
    /// The examiner's words and the learner's since the question, or before the first one.
    pub aside: Vec<Message>,
}

/// The room, while an examiner is open and today's plan still holds examined work. Its
/// last words, the feedback and the next step, then belong to the thread.
pub fn room(views: Views) -> Option<Room> {
    let examiner = views.sessions.iter().find(|s| s.role == Role::Examiner)?;
    if examining(views.today, examiner) != Some(true) {
        return None;
    }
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
    use crate::model::fixtures::{exam_run, graded, message, session, step, today, views};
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
}
