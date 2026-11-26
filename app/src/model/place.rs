//! Where the learner is and whom the thread's box writes to, as one value: the exam they
//! went to, the stay, and the box's pick and hold. One function changes it for every
//! event, so no button leaves part of it behind.

use std::time::Duration;

use chrono::{DateTime, Local};

use crate::views::{Role, Session, Time};

use super::Views;
use super::recipient::{
    Held, Leave, Look, Pick, Pin, Recipient, Stay, lapsed, leave_stay, pin_after_step, recipient,
    stay_after, stay_after_exam, while_staying,
};
use super::room::{Went, closed_room, entered, room};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    /// The exam the learner went to: its room has the window while they are inside.
    pub exam: Option<Went>,
    /// The examiner whose room had the window after the last event: when its exam ends
    /// there, the thread lands on its results.
    pub in_room: Option<Session>,
    pub stay: Option<Stay>,
    /// The run the box wrote to at the last look.
    pub reading: Option<Pin>,
    pub pick: Option<Pick>,
    pub pin: Option<Pin>,
    /// A step the learner started is on its way.
    pub starting: bool,
}

/// The run `opsi start` started.
#[derive(Debug, Clone, PartialEq)]
pub struct StartedRun {
    pub id: String,
    pub run: Option<Time>,
    pub role: Role,
}

/// What moves the learner or re-aims the box.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The window looks again: opsi's views were read, or the learner came back after
    /// `away`. `at_end`: the learner is on the thread at its end.
    Look {
        at_end: bool,
        away: Option<Duration>,
    },
    /// Into the open room, by any button.
    EnterRoom,
    /// "Stop for now".
    StepOut,
    /// To an open session: the hand-off's button, a conversation on Home.
    GoTo(Session),
    AskDean,
    /// "Appeal this result": the first appeal in the box, or one joining it.
    Appeal {
        first: bool,
    },
    Start,
    /// The start ended: the run it started, if it did.
    Started(Option<StartedRun>),
    Home,
    Settings,
    Subjects,
    /// A closed chapter: a done exam's, from the plan, or an ended conversation, from Home.
    Chapter,
    /// The home page's box reached the dean.
    SentHome,
    /// A send from the thread's box arrived.
    Sent,
}

/// What the event is judged against.
pub struct World<'a> {
    pub views: Views<'a>,
    /// The thread's box holds words or files.
    pub draft: bool,
    pub now: DateTime<Local>,
}

/// Brings `place` up to date with `event`, keeping its rules: the room has the window only
/// for an exam the learner went to and has not stepped out of; an exam that ends with the
/// learner in its room lands on its results; an examiner that examines is never the
/// thread box's to write to; any going elsewhere ends a stay, and a stay that ends does
/// not begin again. Gives the chapter whose results to land on, when an exam just ended.
pub fn step(place: &mut Place, event: Event, world: &World) -> Option<String> {
    let views = world.views;
    let (sessions, messages) = (views.sessions, views.messages);
    let open = room(views);
    if let (Some(went), Some(open)) = (&mut place.exam, &open)
        && went.run.is_none()
        && went.is(&open.examiner)
    {
        went.run = Some(open.examiner.run);
    }
    let examining = open.as_ref().map(|room| room.examiner.clone());
    let mut results = None;
    let is_look = matches!(event, Event::Look { .. });
    match event {
        Event::Look { at_end, away } => {
            place.stay = stay_after(
                place.stay.take(),
                &Look {
                    reading: place.reading.as_ref(),
                    at_end,
                    went: place.starting,
                    away,
                    now: world.now,
                    sessions,
                    messages,
                },
            );
            if place
                .pick
                .as_ref()
                .is_some_and(|pick| lapsed(pick, messages))
            {
                place.pick = None;
            }
            let was = place.in_room.take();
            results = closed_room(was.as_ref(), open.as_ref());
            if let (Some(_), Some(was)) = (&results, &was) {
                place.stay = stay_after_exam(was, sessions, messages, world.now);
            }
            place.reading = Pin::from(&place.recipient(views));
        }
        Event::EnterRoom => enter(place, examining.as_ref(), world),
        Event::StepOut => {
            if let Some(went) = &mut place.exam {
                went.inside = false;
            }
        }
        Event::GoTo(session)
            if examining
                .as_ref()
                .is_some_and(|e| e.id == session.id && e.run == session.run) =>
        {
            enter(place, examining.as_ref(), world);
        }
        Event::GoTo(session) => go(place, Leave::To(session), world),
        Event::AskDean => go(place, Leave::Dean(dean(sessions)), world),
        Event::Appeal { first } => {
            let held = place.pin.as_ref().is_some_and(|pin| open_to(pin, sessions));
            if !first && held {
                go(place, Leave::Home, world);
            } else {
                let examiner = sessions
                    .iter()
                    .find(|s| s.role == Role::Examiner && Some(*s) != examining.as_ref())
                    .cloned();
                let to = match examiner {
                    Some(examiner) => Leave::To(examiner),
                    None => Leave::Dean(dean(sessions)),
                };
                go(place, to, world);
            }
        }
        Event::Start => {
            go(place, Leave::Start, world);
            place.starting = true;
        }
        Event::Started(started) => {
            place.starting = false;
            if let Some(started) = started {
                // An exam the learner started opens in its room; the thread's box is not
                // its to write to.
                if started.role == Role::Examiner {
                    place.exam = Some(Went::started(&started.id, started.run));
                } else {
                    let run = started.run.or_else(|| {
                        sessions
                            .iter()
                            .filter(|s| s.id == started.id)
                            .map(|s| s.run)
                            .max()
                    });
                    let pin = run.map(|run| Pin::Run {
                        id: started.id.clone(),
                        run,
                        role: started.role,
                    });
                    place.pin = pin_after_step(place.pin.take(), pin, sessions);
                    place.pick = Some(Pick {
                        role: started.role,
                        session: Some(started.id),
                        after: messages.len(),
                    });
                }
            }
        }
        Event::Home | Event::Settings | Event::Subjects | Event::Chapter | Event::Sent => {
            go(place, Leave::Home, world);
        }
        Event::SentHome => {
            go(place, Leave::Home, world);
            place.pick = Some(Pick {
                role: Role::Dean,
                session: None,
                after: messages.len(),
            });
        }
    }
    let in_room = entered(open, place.exam.as_ref()).map(|room| room.examiner);
    // Only a look lands an exam that ended on its results, so only a look forgets that
    // the learner was in its room.
    if is_look || in_room.is_some() {
        place.in_room = in_room;
    }
    results
}

impl Place {
    /// Whom the thread's box writes to. While a stay holds, nobody, unless the box holds
    /// a draft to a session: then that session, open or closed.
    pub fn recipient(&self, views: Views) -> Recipient {
        let examining = room(views).map(|room| room.examiner.id);
        let following = recipient(
            views.sessions,
            views.messages,
            self.pick.as_ref(),
            self.pin.as_ref(),
            examining.as_deref(),
        );
        while_staying(following, self.stay.as_ref(), self.pin.is_some())
    }

    /// The room that has the window.
    pub fn room(&self, views: Views) -> Option<super::Room> {
        entered(room(views), self.exam.as_ref())
    }
}

/// Into the open room: any stay ends, and the thread's box stays as it was.
fn enter(place: &mut Place, examiner: Option<&Session>, world: &World) {
    place.exam = examiner.map(Went::to);
    go(place, Leave::Home, world);
}

/// Ends any stay and aims the box as `leave_stay` says, so the stay does not begin again
/// on the run the box was reading.
fn go(place: &mut Place, to: Leave, world: &World) {
    let held = Held {
        pick: place.pick.take(),
        pin: place.pin.take(),
        draft: world.draft,
        sessions: world.views.sessions,
        after: world.views.messages.len(),
    };
    let left = leave_stay(&mut place.stay, held, &to);
    place.pick = left.pick;
    place.pin = left.pin;
    place.reading = None;
}

fn dean(sessions: &[Session]) -> Option<Session> {
    sessions.iter().find(|s| s.role == Role::Dean).cloned()
}

fn open_to(pin: &Pin, sessions: &[Session]) -> bool {
    match pin {
        Pin::Run { id, run, .. } => sessions.iter().any(|s| s.id == *id && s.run == *run),
        Pin::NewDean => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chapters::chapter_key;
    use crate::model::fixtures::{message, now, session, tutor, views};
    use crate::views::{Kind, Message};

    /// The sessions of a day: the dean open since the morning, a tutor, and an examiner.
    fn dean() -> Session {
        session("t5", Role::Dean, "2026-11-24T08:00:00Z")
    }

    fn lesson() -> Session {
        tutor("t1", "2026-11-24T16:00:00Z")
    }

    fn examiner(examining: bool) -> Session {
        Session {
            examining: Some(examining),
            ..session("t2", Role::Examiner, "2026-11-24T17:00:00Z")
        }
    }

    fn said() -> Vec<Message> {
        vec![
            message("m1", &dean(), Kind::Say, "2026-11-24T08:05:00Z"),
            message("m2", &lesson(), Kind::Say, "2026-11-24T16:50:00Z"),
            message("m3", &examiner(true), Kind::Ask, "2026-11-24T17:05:00Z"),
        ]
    }

    fn pin(session: &Session) -> Option<Pin> {
        Pin::from(&Recipient::Session(session.clone()))
    }

    /// Runs `event` and then the look the window takes after every event.
    fn after(
        place: &mut Place,
        event: Event,
        sessions: &[Session],
        messages: &[Message],
        draft: bool,
    ) -> Option<String> {
        let world = World {
            views: views(messages, sessions, None),
            draft,
            now: now(),
        };
        // Home, Settings and Subjects take the learner off the thread, and a closed
        // chapter lands them in it, above the end.
        let at_end = match event {
            Event::Look { at_end, .. } => at_end,
            Event::Home | Event::Settings | Event::Subjects | Event::Chapter => false,
            _ => true,
        };
        let landed = step(place, event, &world);
        let at_end = at_end && place.room(world.views).is_none();
        let looked = step(place, Event::Look { at_end, away: None }, &world);
        landed.or(looked)
    }

    /// A stay on the tutor, which closed into an examining examiner.
    fn on_a_stay(draft: Option<Pin>) -> (Place, Vec<Session>) {
        let sessions = vec![dean(), examiner(true)];
        let mut place = Place {
            reading: pin(&lesson()),
            pin: draft,
            ..Place::default()
        };
        after(
            &mut place,
            Event::Look {
                at_end: true,
                away: None,
            },
            &sessions,
            &said(),
            false,
        );
        assert!(place.stay.is_some(), "{place:?}");
        (place, sessions)
    }

    /// In the room of the examining examiner.
    fn in_the_room(draft: Option<Pin>) -> (Place, Vec<Session>) {
        let sessions = vec![dean(), examiner(true)];
        let mut place = Place {
            pin: draft,
            ..Place::default()
        };
        after(&mut place, Event::EnterRoom, &sessions, &said(), false);
        assert!(place.room(views(&said(), &sessions, None)).is_some());
        (place, sessions)
    }

    #[test]
    fn the_top_bars_way_in_and_stop_for_now_leave_the_room_and_stay_consistent() {
        let (mut place, sessions) = on_a_stay(None);
        let messages = said();
        after(&mut place, Event::EnterRoom, &sessions, &messages, false);
        assert_eq!(place.stay, None, "going into the room ends the stay");
        assert_eq!(
            place.in_room,
            Some(examiner(true)),
            "known at once, not at a later read"
        );
        let mut stepped = place.clone();
        after(&mut stepped, Event::StepOut, &sessions, &messages, false);
        assert_eq!(stepped.in_room, None);
        assert_eq!(
            stepped.stay, None,
            "the tutor's old stay does not come back"
        );
        let mut results = messages.clone();
        results.push(Message {
            results: true,
            ..message("m4", &examiner(true), Kind::Say, "2026-11-24T17:30:00Z")
        });
        let new_dean = session("t6", Role::Dean, "2026-11-24T17:30:10Z");
        let landed = after(
            &mut place,
            Event::Look {
                at_end: false,
                away: None,
            },
            std::slice::from_ref(&new_dean),
            &results,
            false,
        );
        assert_eq!(landed, Some(chapter_key("t2", examiner(true).run, false)));
        assert_eq!(place.stay.as_ref().map(|s| s.role), Some(Role::Examiner));
        let landed = after(
            &mut stepped,
            Event::Look {
                at_end: false,
                away: None,
            },
            &[new_dean],
            &results,
            false,
        );
        assert_eq!(
            landed, None,
            "stepping out is leaving: the end moves nobody"
        );
        assert_eq!(stepped.stay, None);
    }

    #[test]
    fn going_to_an_exam_with_a_draft_never_aims_the_box_at_the_examiner() {
        let written = pin(&lesson());
        let (mut place, sessions) = on_a_stay(written.clone());
        let messages = said();
        after(
            &mut place,
            Event::GoTo(examiner(true)),
            &sessions,
            &messages,
            true,
        );
        assert!(place.room(views(&messages, &sessions, None)).is_some());
        assert_eq!(place.pin, written, "the draft stays where it was written");
        after(&mut place, Event::StepOut, &sessions, &messages, true);
        assert_eq!(
            place.recipient(views(&messages, &sessions, None)),
            Recipient::Closed(Role::Tutor),
            "the box says the tutor closed, and Send refuses with that"
        );
        let mut started = Place {
            pin: written.clone(),
            ..Place::default()
        };
        after(&mut started, Event::Start, &sessions, &messages, true);
        let exam = StartedRun {
            id: "t2".into(),
            run: Some(examiner(true).run),
            role: Role::Examiner,
        };
        after(
            &mut started,
            Event::Started(Some(exam)),
            &sessions,
            &messages,
            true,
        );
        assert_eq!(started.pin, written);
        assert!(started.room(views(&messages, &sessions, None)).is_some());
        let unheld = Place::default();
        let mut gone = unheld.clone();
        after(
            &mut gone,
            Event::GoTo(examiner(true)),
            &sessions,
            &messages,
            true,
        );
        assert_eq!(gone.pin, None);
        after(&mut gone, Event::StepOut, &sessions, &messages, true);
        assert_eq!(
            gone.recipient(views(&messages, &sessions, None)),
            Recipient::Session(dean()),
            "an unheld draft follows the box, which never takes the examiner"
        );
    }

    #[test]
    fn an_exam_that_ends_with_a_draft_for_the_dean_lands_on_its_results_and_says_so() {
        let (mut place, _) = in_the_room(pin(&dean()));
        let mut messages = said();
        messages.push(Message {
            results: true,
            ..message("m4", &examiner(true), Kind::Say, "2026-11-24T17:30:00Z")
        });
        let key = chapter_key("t2", examiner(true).run, false);
        let mut open = place.clone();
        let still = [dean(), examiner(false)];
        let landed = after(
            &mut open,
            Event::Look {
                at_end: false,
                away: None,
            },
            &still,
            &messages,
            true,
        );
        assert_eq!(
            landed,
            Some(key.clone()),
            "the examiner stays open: land on its results"
        );
        assert_eq!(
            open.recipient(views(&messages, &still, None)),
            Recipient::Session(dean()),
            "the draft is the dean's, and the line says so"
        );
        let closed = [dean()];
        let landed = after(
            &mut place,
            Event::Look {
                at_end: false,
                away: None,
            },
            &closed,
            &messages,
            true,
        );
        assert_eq!(landed, Some(key));
        assert!(
            place.stay.is_some(),
            "the examiner closed: the stay holds its results"
        );
        assert_eq!(
            place.recipient(views(&messages, &closed, None)),
            Recipient::Session(dean()),
            "not \"To the examiner · closed\" over a draft for the dean"
        );
    }

    #[test]
    fn a_second_appeal_during_a_stay_ends_it() {
        let examiner_pin = pin(&examiner(false));
        let mut place = Place {
            reading: examiner_pin.clone(),
            pin: examiner_pin,
            ..Place::default()
        };
        let sessions = [dean()];
        let messages = said();
        after(
            &mut place,
            Event::Look {
                at_end: true,
                away: None,
            },
            &sessions,
            &messages,
            true,
        );
        assert!(place.stay.is_some());
        after(
            &mut place,
            Event::Appeal { first: false },
            &sessions,
            &messages,
            true,
        );
        assert_eq!(place.stay, None);
        assert_eq!(
            place.pin,
            pin(&dean()),
            "the first appeal's examiner closed: to the dean"
        );
        assert_eq!(
            place.recipient(views(&messages, &sessions, None)),
            Recipient::Session(dean())
        );
    }

    #[test]
    fn a_start_that_lands_holds_the_box_to_its_run_even_unnamed() {
        let sessions = [dean(), lesson()];
        let messages = said();
        let mut place = Place {
            pin: Some(Pin::Run {
                id: "t9".into(),
                run: examiner(false).run,
                role: Role::Tutor,
            }),
            ..Place::default()
        };
        after(&mut place, Event::Start, &sessions, &messages, true);
        let older_opsi = StartedRun {
            id: "t1".into(),
            run: None,
            role: Role::Tutor,
        };
        after(
            &mut place,
            Event::Started(Some(older_opsi)),
            &sessions,
            &messages,
            true,
        );
        assert_eq!(
            place.recipient(views(&messages, &sessions, None)),
            Recipient::Session(lesson()),
            "with the started run read, no \"closed\" shows"
        );
    }

    /// Every state, every event, every kind of draft: what holds after each.
    #[test]
    fn the_table_of_states_and_events() {
        let new_dean = session("t6", Role::Dean, "2026-11-24T17:40:00Z");
        let mut results = said();
        results.push(Message {
            results: true,
            ..message("m4", &examiner(true), Kind::Say, "2026-11-24T17:30:00Z")
        });
        let mut asked = said();
        asked.push(message(
            "m5",
            &examiner(true),
            Kind::Ask,
            "2026-11-24T17:20:00Z",
        ));
        let mut wrote = said();
        wrote.push(message("m6", &dean(), Kind::Say, "2026-11-24T17:25:00Z"));
        let thread = |draft: Option<Pin>| {
            let sessions = vec![dean(), lesson()];
            let mut place = Place {
                pin: draft,
                ..Place::default()
            };
            after(
                &mut place,
                Event::Look {
                    at_end: true,
                    away: None,
                },
                &sessions,
                &said(),
                false,
            );
            (place, sessions)
        };
        let stepped_out = |draft: Option<Pin>| {
            let (mut place, sessions) = in_the_room(draft);
            after(&mut place, Event::StepOut, &sessions, &said(), false);
            (place, sessions)
        };
        let home = |draft: Option<Pin>| {
            let (mut place, sessions) = thread(draft);
            after(&mut place, Event::Home, &sessions, &said(), false);
            (place, sessions)
        };
        let picked = |draft: Option<Pin>| {
            let held = draft.is_some();
            let (mut place, sessions) = thread(draft);
            after(&mut place, Event::GoTo(dean()), &sessions, &said(), held);
            assert!(place.pick.is_some(), "{place:?}");
            (place, sessions)
        };
        let starting = |draft: Option<Pin>| {
            let held = draft.is_some();
            let (mut place, sessions) = thread(draft);
            after(&mut place, Event::Start, &sessions, &said(), held);
            assert!(place.starting, "{place:?}");
            (place, sessions)
        };
        let nobody_open = |draft: Option<Pin>| {
            let mut place = Place {
                pin: draft,
                ..Place::default()
            };
            let look = Event::Look {
                at_end: true,
                away: None,
            };
            after(&mut place, look, &[], &said(), false);
            (place, vec![])
        };
        type State = fn(Option<Pin>) -> (Place, Vec<Session>);
        type Make<'a> = &'a dyn Fn(Option<Pin>) -> (Place, Vec<Session>);
        type Case = (
            &'static str,
            Event,
            Option<Vec<Session>>,
            Option<Vec<Message>>,
        );
        let states: [(&str, Make); 8] = [
            ("thread", &thread),
            ("the dean picked", &picked),
            ("a start on its way", &starting),
            ("nobody open", &nobody_open),
            ("on a stay", &(on_a_stay as State)),
            ("in the room", &(in_the_room as State)),
            ("stepped out", &stepped_out),
            ("on Home", &home),
        ];
        let started = |role: Role, id: &str, run: Time| {
            Event::Started(Some(StartedRun {
                id: id.into(),
                run: Some(run),
                role,
            }))
        };
        let tutor_run = lesson().run;
        let look = Event::Look {
            at_end: true,
            away: None,
        };
        // Each event, with the sessions and messages it brings; None keeps the state's.
        let events: Vec<Case> = vec![
            ("enter the room", Event::EnterRoom, None, None),
            ("stop for now", Event::StepOut, None, None),
            ("go to the dean", Event::GoTo(dean()), None, None),
            (
                "go to the exam",
                Event::GoTo(examiner(true)),
                Some(vec![dean(), examiner(true)]),
                None,
            ),
            ("ask the dean", Event::AskDean, None, None),
            ("appeal", Event::Appeal { first: true }, None, None),
            ("appeal again", Event::Appeal { first: false }, None, None),
            ("start", Event::Start, None, None),
            (
                "a lesson started",
                started(Role::Tutor, "t1", tutor_run),
                Some(vec![dean(), lesson()]),
                None,
            ),
            (
                "an exam started",
                started(Role::Examiner, "t2", examiner(true).run),
                Some(vec![dean(), examiner(true)]),
                None,
            ),
            ("home", Event::Home, None, None),
            ("settings", Event::Settings, None, None),
            ("subjects", Event::Subjects, None, None),
            ("a closed chapter", Event::Chapter, None, None),
            ("a send arrived", Event::Sent, None, None),
            (
                "a send arrived as the exam ended",
                Event::Sent,
                Some(vec![new_dean.clone()]),
                Some(results.clone()),
            ),
            ("the home box reached the dean", Event::SentHome, None, None),
            (
                "an examiner opens",
                look.clone(),
                Some(vec![dean(), lesson(), examiner(true)]),
                None,
            ),
            (
                "the examiner asks",
                look.clone(),
                Some(vec![dean(), examiner(true)]),
                Some(asked.clone()),
            ),
            (
                "the examiner posts results",
                look.clone(),
                Some(vec![dean(), examiner(false)]),
                Some(results.clone()),
            ),
            (
                "the examiner closes",
                look.clone(),
                Some(vec![dean()]),
                Some(results.clone()),
            ),
            (
                "it closes into a new dean",
                look.clone(),
                Some(vec![new_dean.clone()]),
                Some(results.clone()),
            ),
            (
                "another session writes",
                look.clone(),
                None,
                Some(wrote.clone()),
            ),
            (
                "another session closes",
                look.clone(),
                Some(vec![examiner(true)]),
                None,
            ),
        ];
        let drafts: [(&str, Option<Pin>, bool); 5] = [
            ("no draft", None, false),
            ("a draft for the open dean", pin(&dean()), true),
            ("a draft for the closed tutor", pin(&lesson()), true),
            ("a draft held to nobody", None, true),
            ("a draft for a new dean", Some(Pin::NewDean), true),
        ];
        let goes = |name: &str| {
            !matches!(
                name,
                "stop for now" | "start" | "a lesson started" | "an exam started"
            ) && !name.starts_with("the examiner")
                && !name.starts_with("an examiner")
                && !name.starts_with("another")
                && !name.starts_with("it closes")
        };
        let reads =
            |name: &str| matches!(name, "home" | "settings" | "subjects" | "a closed chapter");
        for (state, make) in states {
            for (name, event, sessions, messages) in &events {
                for (kind, held, draft) in &drafts {
                    let (mut place, before) = make(held.clone());
                    let event = match event {
                        Event::Look { .. } if state == "on Home" => Event::Look {
                            at_end: false,
                            away: None,
                        },
                        event => event.clone(),
                    };
                    let sessions = sessions.clone().unwrap_or(before);
                    let messages = messages.clone().unwrap_or_else(said);
                    let was_in = place.in_room.clone();
                    let aimed = (place.pick.clone(), place.pin.clone(), place.starting);
                    let landed = after(&mut place, event, &sessions, &messages, *draft);
                    let seen = views(&messages, &sessions, None);
                    let case = format!("{state}, {name}, {kind}: {place:?}");
                    let examining = room(seen).map(|room| room.examiner);
                    let to = place.recipient(seen);
                    assert!(
                        examining.is_none() || to.session() != examining.as_ref(),
                        "the box never writes to the examiner examining: {case}"
                    );
                    assert_eq!(
                        place.in_room,
                        place.room(seen).map(|room| room.examiner),
                        "{case}"
                    );
                    if goes(name) {
                        assert!(
                            place.stay.is_none() || landed.is_some(),
                            "any going ends a stay: {case}"
                        );
                    }
                    if let Some(Pin::Run { id, run, .. }) = &place.pin
                        && let Some(open) = sessions.iter().find(|s| s.id == *id && s.run == *run)
                        && examining.as_ref() != Some(open)
                    {
                        assert_eq!(
                            to,
                            Recipient::Session(open.clone()),
                            "the line names the draft's session: {case}"
                        );
                    }
                    if let Some(Pin::Run { id, run, role }) = &place.pin
                        && !sessions.iter().any(|s| s.id == *id && s.run == *run)
                    {
                        assert_eq!(
                            to,
                            Recipient::Closed(*role),
                            "a draft to a closed session is named as its: {case}"
                        );
                    }
                    if matches!(to, Recipient::Closed(_)) {
                        let closed_pin = matches!(&place.pin, Some(Pin::Run { id, run, .. })
                            if !sessions.iter().any(|s| s.id == *id && s.run == *run));
                        assert!(
                            place.stay.is_some() || closed_pin,
                            "the box says why it sends nowhere: {case}"
                        );
                    }
                    if reads(name) {
                        assert_eq!(
                            (place.pick.clone(), place.pin.clone(), place.starting),
                            aimed,
                            "going to read re-aims nothing and leaves a start on its way: {case}"
                        );
                    }
                    if landed.is_some() {
                        assert!(
                            was_in.is_some(),
                            "only a learner in the room is moved: {case}"
                        );
                    }
                }
            }
        }
        // The rows the rules decide most often, in short.
        let row = |make: &dyn Fn(Option<Pin>) -> (Place, Vec<Session>),
                   event: Event,
                   sessions: Option<Vec<Session>>,
                   messages: Option<Vec<Message>>| {
            let (mut place, before) = make(None);
            let sessions = sessions.unwrap_or(before);
            let messages = messages.unwrap_or_else(said);
            let landed = after(&mut place, event, &sessions, &messages, false);
            let seen = views(&messages, &sessions, None);
            (
                place.room(seen).is_some(),
                place.stay.as_ref().map(|s| s.role),
                place.recipient(seen).role(),
                landed.is_some(),
            )
        };
        assert_eq!(
            row(
                &thread,
                Event::Look {
                    at_end: true,
                    away: None
                },
                Some(vec![dean(), examiner(true)]),
                None
            ),
            (false, Some(Role::Tutor), Role::Tutor, false),
            "the tutor closes into an exam: a stay, no room"
        );
        assert_eq!(
            row(
                &home,
                Event::Look {
                    at_end: false,
                    away: None
                },
                Some(vec![dean(), examiner(true)]),
                None
            ),
            (false, None, Role::Dean, false),
            "on Home: nothing moves"
        );
        assert_eq!(
            row(
                &(on_a_stay as State),
                Event::GoTo(examiner(true)),
                None,
                None
            ),
            (true, None, Role::Dean, false),
            "the stay's button: into the room"
        );
        assert_eq!(
            row(
                &(in_the_room as State),
                Event::Look {
                    at_end: false,
                    away: None
                },
                Some(vec![new_dean.clone()]),
                Some(results.clone())
            ),
            (false, Some(Role::Examiner), Role::Examiner, true),
            "the exam ends: its results, a stay"
        );
        assert_eq!(
            row(
                &(in_the_room as State),
                Event::Sent,
                Some(vec![new_dean.clone()]),
                Some(results.clone())
            ),
            (false, Some(Role::Examiner), Role::Examiner, true),
            "the exam ends as a send arrives: its results, a stay"
        );
        assert_eq!(
            row(
                &stepped_out,
                Event::Look {
                    at_end: false,
                    away: None
                },
                Some(vec![new_dean]),
                Some(results)
            ),
            (false, None, Role::Dean, false),
            "stepped out: the end moves nobody"
        );
        assert_eq!(
            row(&(on_a_stay as State), Event::Chapter, None, None),
            (false, None, Role::Dean, false),
            "an earlier conversation ends the stay; the box writes to whom it would anyway"
        );
        assert_eq!(
            row(&stepped_out, Event::EnterRoom, None, None),
            (true, None, Role::Dean, false),
            "back in"
        );
    }
}
