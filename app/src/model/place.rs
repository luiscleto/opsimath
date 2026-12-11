//! Where the learner is and whom the thread's box writes to, as one value: the exam they
//! went to, the stay, and the box's pick and hold. One function changes it for every
//! event, so no button leaves part of it behind.

use std::time::Duration;

use chrono::{DateTime, Local};

use crate::views::{Limits, Role, Session, Time};

use super::Views;
use super::aside::{Aside, Boxed, Carried, OnTheWay, conversation, same};
use super::chapters::chapter_key;
use super::recipient::{
    Drafts, Held, Leave, Look, Pick, Pin, Recipient, Stay, answers, lapsed, leave_stay,
    pin_after_step, recipient, stay_after, stay_after_exam, while_staying,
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
    /// The drafts put aside while the box writes elsewhere, one to a conversation.
    pub aside: Aside,
    /// The send from the thread's box on its way.
    pub on_the_way: Option<OnTheWay>,
    /// The draft for a session that closed which the learner's press of Start took along,
    /// for the session it starts.
    pub carrying: Option<Carried>,
}

/// Where files for the thread's box go once they are read.
#[derive(Debug, Clone, PartialEq)]
pub enum FilesGo {
    /// Into the box, which shows the conversation they were picked for.
    Box,
    /// Into the draft of the conversation they were picked for, which the box does not show.
    Aside(Pin),
    /// Nowhere: a start is on its way and they were picked for no conversation.
    Nowhere,
}

/// How a send from the thread's box came back.
#[derive(Debug, Clone, PartialEq)]
pub struct Landed {
    pub delivered: bool,
    /// The dean the send started first, when it went to whichever dean opens.
    pub started: Option<(String, Time)>,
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
    /// A closed chapter, by its key: a done exam's, from the plan, or an ended
    /// conversation, from Home.
    Chapter(String),
    /// The home page's box reached the dean.
    SentHome,
    /// The learner sent the thread's box.
    Send,
    /// The send on its way came back.
    Landed(Landed),
}

/// What the event is judged against.
pub struct World<'a> {
    pub views: Views<'a>,
    /// The learner pressed a control of the thread that takes the box's draft along: the
    /// hand-off's button, "Ask the dean" or a Start in the thread, with nothing over the
    /// box.
    pub takes: bool,
    /// opsi's limits on the files of one message, when known.
    pub limits: Option<Limits>,
    pub now: DateTime<Local>,
}

/// Brings `place` up to date with `event`, keeping its rules: the room has the window only
/// for an exam the learner went to and has not stepped out of; an exam that ends with the
/// learner in its room lands on its results; an examiner that examines is never the
/// thread box's to write to; any going elsewhere ends a stay, and a stay that ends does
/// not begin again. The box's draft, `boxed`, belongs to the conversation it was written
/// in, as `leave_stay` says, and the box shows the draft of whom it writes to. Gives the
/// chapter whose results to land on, when an exam just ended.
pub fn step(place: &mut Place, event: Event, world: &World, boxed: &mut Boxed) -> Option<String> {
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
    settle_dean(place, world);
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
        Event::EnterRoom => enter(place, examining.as_ref(), world, boxed),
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
            enter(place, examining.as_ref(), world, boxed);
        }
        Event::GoTo(session) => go(place, Leave::To(session), world, false, boxed),
        Event::AskDean => go(place, Leave::Dean(dean(sessions)), world, false, boxed),
        Event::Appeal { first } => {
            let held = place.pin.as_ref().is_some_and(|pin| open_to(pin, sessions));
            if !first && held {
                go(place, Leave::Home, world, false, boxed);
            } else {
                // Only the appeals go where an appeal goes; the other words and the files
                // stay with the conversation they were written for.
                if let Some(from) = place.pin.clone() {
                    let appeals = boxed.take_appeals();
                    if !boxed.is_empty() {
                        place.aside.put(from, boxed, world.limits, sessions);
                    }
                    *boxed = appeals;
                }
                go(place, appealed(views), world, true, boxed);
            }
        }
        Event::Start if !place.starting => {
            go(place, Leave::Start, world, false, boxed);
            // Only what the box holds now goes to the session that starts.
            if let Some(from) = place.pin.take() {
                let draft = std::mem::take(boxed);
                place.carrying = Some(Carried { from, draft });
            }
            place.starting = true;
        }
        Event::Start => {}
        Event::Started(started) => {
            place.starting = false;
            let mut carried = place.carrying.take();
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
                    if let Some(pin) = pin {
                        let drafts = Drafts {
                            boxed,
                            aside: &mut place.aside,
                            limits: world.limits,
                            sessions,
                        };
                        let carried = carried.take().map(|carried| carried.draft);
                        place.pin = pin_after_step(place.pin.take(), pin, carried, drafts);
                    }
                    place.pick = Some(Pick {
                        role: started.role,
                        session: Some(started.id.clone()),
                        after: messages.len(),
                    });
                }
            }
            // A start that did not happen, or an exam, leaves the carried draft as it was,
            // in the box while the box holds nothing else, else with its own conversation.
            if let Some(carried) = carried {
                if boxed.is_empty() && place.pin.is_none() {
                    *boxed = carried.draft;
                    place.pin = Some(carried.from);
                } else {
                    place
                        .aside
                        .put_first(carried.from, carried.draft, world.limits, sessions);
                }
            }
        }
        Event::Home | Event::Subjects => {
            go(place, Leave::Home, world, false, boxed);
        }
        Event::Settings => {}
        Event::Send => {
            let recipient = place.recipient(views);
            let to = Pin::from(&recipient);
            let free = place.on_the_way.is_none() && !place.starting && !boxed.is_empty();
            if let Some(to) = to.filter(|_| free) {
                let question = answers(
                    &recipient,
                    examining.as_ref().map(|e| e.id.as_str()),
                    !boxed.appealing.is_empty(),
                );
                let after = messages.last().map(|m| m.id.clone());
                let sent = std::mem::take(boxed);
                let new_dean = to == Pin::NewDean;
                place.on_the_way = Some(OnTheWay {
                    to,
                    sent,
                    new_dean,
                    after,
                    question,
                });
                place.pin = None;
            }
        }
        Event::Landed(landed) => {
            let way = place.on_the_way.take();
            if landed.delivered {
                if let Some(way) = way {
                    place.aside.dropped.extend(way.sent.temporary());
                }
                // A send that arrives takes the learner on from a stay.
                go(place, Leave::Home, world, false, boxed);
            } else if let Some(way) = way {
                let to = match (way.new_dean, landed.started) {
                    (true, Some((id, run))) => Pin::Run {
                        id,
                        run,
                        role: Role::Dean,
                    },
                    _ => way.to,
                };
                back(place, to, way.sent, world, boxed);
            }
        }
        Event::Chapter(key) => {
            go(place, Leave::Home, world, false, boxed);
            let own = place
                .aside
                .pins()
                .find(|pin| key_of(pin) == Some(key.clone()))
                .cloned();
            if let Some(own) = own.filter(|_| !place.starting) {
                if let Some(pin) = place.pin.take().filter(|_| !boxed.is_empty()) {
                    place.aside.put(pin, boxed, world.limits, sessions);
                }
                place.pin = place.aside.bring(&own, boxed, world.limits, sessions);
            }
        }
        Event::SentHome => {
            go(place, Leave::Dean(dean(sessions)), world, false, boxed);
            place.pick = Some(Pick {
                role: Role::Dean,
                session: None,
                after: messages.len(),
            });
        }
    }
    settle_dean(place, world);
    // The box shows the draft of the conversation it writes to: one put aside comes back,
    // joining what the box holds for it. A start on its way shows none.
    let unheld = !boxed.is_empty() && place.pin.is_none();
    if !unheld && !place.starting {
        let to = match &place.pin {
            Some(pin) => Some(pin.clone()),
            None => Pin::from(&place.recipient(views)),
        };
        if let Some(own) = to.and_then(|to| place.aside.bring(&to, boxed, world.limits, sessions)) {
            place.pin.get_or_insert(own);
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

    /// The conversation whose draft the box shows: the one it is held to, else whom it
    /// writes to.
    pub fn shown(&self, views: Views) -> Option<Pin> {
        self.pin
            .clone()
            .or_else(|| Pin::from(&self.recipient(views)))
    }

    /// The conversation files coming into the thread's box now are for: the one it shows,
    /// and none while a start is on its way, when the box takes no file.
    pub fn files_for(&self, views: Views) -> Option<Pin> {
        if self.starting {
            return None;
        }
        self.shown(views)
    }

    /// Where files picked for the conversation the box showed then, `to`, go now: into the
    /// box while it shows that conversation, else into that conversation's draft. While a
    /// start is on its way the box takes none, so they wait in that draft.
    pub fn files_go(&self, to: Option<&Pin>, views: Views) -> FilesGo {
        let shown = self.shown(views);
        match to {
            None if self.starting => FilesGo::Nowhere,
            None => FilesGo::Box,
            Some(to) => {
                let here = shown.is_some_and(|shown| same(&shown, to, views.sessions));
                if here && !self.starting {
                    FilesGo::Box
                } else {
                    FilesGo::Aside(to.clone())
                }
            }
        }
    }

    /// Puts files that came in after the box turned elsewhere, `files`, in the draft of the
    /// conversation they were picked for, `to`, as their own draft would take them.
    pub fn attach_aside(&mut self, to: Pin, draft: crate::drafts::Draft, world: &World) {
        let mut boxed = Boxed {
            draft,
            ..Boxed::default()
        };
        let sessions = world.views.sessions;
        self.aside.put(to, &mut boxed, world.limits, sessions);
    }

    /// The keys of the chapters with a draft waiting: those put aside, and the box's own
    /// when it holds one, `draft`. One for whichever dean opens is the open dean's.
    pub fn draft_keys(&self, views: Views, draft: bool) -> Vec<String> {
        let open_dean = dean(views.sessions).map(|d| chapter_key(&d.id, d.run, false));
        self.drafted(draft)
            .iter()
            .filter_map(|pin| key_of(pin).or_else(|| open_dean.clone()))
            .collect()
    }

    /// Whom the drafts waiting are held to: those put aside, and the box's own when it
    /// holds one, `draft`.
    pub fn drafted(&self, draft: bool) -> Vec<Pin> {
        let boxed = self.pin.iter().filter(|_| draft);
        self.aside.pins().chain(boxed).cloned().collect()
    }
}

/// Into the open room: any stay ends, and the thread's box stays as it was.
fn enter(place: &mut Place, examiner: Option<&Session>, world: &World, boxed: &mut Boxed) {
    place.exam = examiner.map(Went::to);
    go(place, Leave::Home, world, false, boxed);
}

/// Ends any stay and aims the box as `leave_stay` says, so the stay does not begin again
/// on the run the box was reading. `carry`: the box holds an appeal just put there for
/// where the learner goes.
fn go(place: &mut Place, to: Leave, world: &World, carry: bool, boxed: &mut Boxed) {
    let held = Held {
        pick: place.pick.take(),
        pin: place.pin.take(),
        sessions: world.views.sessions,
        takes: world.takes,
        carry,
        moves: !place.starting,
        after: world.views.messages.len(),
    };
    let drafts = Drafts {
        boxed,
        aside: &mut place.aside,
        limits: world.limits,
        sessions: world.views.sessions,
    };
    let left = leave_stay(&mut place.stay, held, &to, drafts);
    place.pick = left.pick;
    place.pin = left.pin;
    place.reading = None;
}

/// Makes a draft held for whichever dean opens the draft of the dean open now, wherever it
/// is held: in the box, aside, or on its way. It stays that dean's when the dean closes.
fn settle_dean(place: &mut Place, world: &World) {
    let sessions = world.views.sessions;
    let Some(dean) = dean(sessions) else {
        return;
    };
    let to = Pin::Run {
        id: dean.id,
        run: dean.run,
        role: Role::Dean,
    };
    if place.pin == Some(Pin::NewDean) {
        place.pin = Some(to.clone());
    }
    if let Some(way) = &mut place.on_the_way
        && way.to == Pin::NewDean
    {
        way.to = to.clone();
    }
    place.aside.settle_dean(&to, world.limits, sessions);
}

/// Puts the words and files of a send that did not arrive, `sent`, back first in the draft
/// of their conversation, `to`: in the box when it shows that conversation, else aside.
fn back(place: &mut Place, to: Pin, mut sent: Boxed, world: &World, boxed: &mut Boxed) {
    let sessions = world.views.sessions;
    sent.draft.sent(false);
    // The box shows it when it writes to that conversation, and when it holds nothing
    // while the learner stays on it, or was reading it, as it closed under them.
    let stay = place.stay.as_ref().map(|stay| Pin::Run {
        id: stay.id.clone(),
        run: stay.run,
        role: stay.role,
    });
    let on = |pin: Option<&Pin>| pin.is_some_and(|pin| same(pin, &to, sessions));
    let shown = !place.starting
        && match &place.pin {
            Some(pin) => same(pin, &to, sessions),
            None => {
                boxed.is_empty()
                    && (on(Pin::from(&place.recipient(world.views)).as_ref())
                        || on(stay.as_ref())
                        || on(place.reading.as_ref()))
            }
        };
    if shown {
        let dropped = sent.join(std::mem::take(boxed), world.limits);
        place.aside.dropped.extend(dropped);
        *boxed = sent;
        place.pin = Some(conversation(&to, sessions));
    } else {
        place.aside.put_first(to, sent, world.limits, sessions);
    }
}

/// Where an appeal goes: to the examiner open that is not examining, else to the dean.
fn appealed(views: Views) -> Leave {
    let examining = room(views).map(|room| room.examiner);
    let examiner = views
        .sessions
        .iter()
        .find(|s| s.role == Role::Examiner && Some(*s) != examining.as_ref());
    match examiner {
        Some(examiner) => Leave::To(examiner.clone()),
        None => Leave::Dean(dean(views.sessions)),
    }
}

/// The conversation an appeal from the thread's box goes to.
pub fn appeal_to(views: Views) -> Pin {
    match appealed(views) {
        Leave::To(session) | Leave::Dean(Some(session)) => Pin::Run {
            id: session.id,
            run: session.run,
            role: session.role,
        },
        _ => Pin::NewDean,
    }
}

/// The key of the chapter a draft held to `pin` was written in.
fn key_of(pin: &Pin) -> Option<String> {
    match pin {
        Pin::Run { id, run, .. } => Some(chapter_key(id, *run, false)),
        Pin::NewDean => None,
    }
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
    use crate::drafts::Attached;
    use crate::model::chapters::chapter_key;
    use crate::model::fixtures::{message, now, session, tutor, views};
    use crate::views::{Kind, Message};
    use std::path::PathBuf;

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

    /// Runs `event` and then the look the window takes after every event, with the
    /// thread's box on screen.
    fn after(
        place: &mut Place,
        event: Event,
        sessions: &[Session],
        messages: &[Message],
        draft: bool,
    ) -> Option<String> {
        after_taking(place, event, sessions, messages, draft, true)
    }

    /// As `after`, with the learner pressing a control of the thread that takes the box's
    /// draft along or not, `takes`. The box holds a few words when `draft`, an appeal's for
    /// an appeal, and what the event leaves in it for the look.
    fn after_taking(
        place: &mut Place,
        event: Event,
        sessions: &[Session],
        messages: &[Message],
        draft: bool,
        takes: bool,
    ) -> Option<String> {
        let world = World {
            views: views(messages, sessions, None),
            takes,
            limits: None,
            now: now(),
        };
        let mut boxed = if draft {
            Boxed::words("words")
        } else {
            Boxed::default()
        };
        if matches!(event, Event::Appeal { .. }) {
            boxed.appealing = vec![boxed.text.clone()];
        }
        // Home, Settings and Subjects take the learner off the thread, and a closed
        // chapter lands them in it, above the end.
        let at_end = match event {
            Event::Look { at_end, .. } => at_end,
            Event::Home | Event::Settings | Event::Subjects | Event::Chapter(_) => false,
            _ => true,
        };
        let landed = step(place, event, &world, &mut boxed);
        let at_end = at_end && place.room(world.views).is_none();
        let looked = step(
            place,
            Event::Look { at_end, away: None },
            &world,
            &mut boxed,
        );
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
            false,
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
    fn an_appeal_takes_only_the_appeals_from_a_closed_deans_draft() {
        let first = "I want to appeal the result of the exam on Ownership: ";
        let second = "I want to appeal the result of the review on Borrowing: ";
        let mut place = Place {
            pin: pin(&dean()),
            ..Place::default()
        };
        let mut boxed = Boxed {
            text: format!("Can we drop Friday?\n\n{first}I said Copy.\n\n{second}"),
            appealing: vec![first.into(), second.into()],
            ..Boxed::default()
        };
        boxed.draft.add(
            Attached::new(PathBuf::from("/tmp/plan.png"), 1, false),
            None,
        );
        // The dean closed, and an examiner stays open after its results.
        let sessions = [examiner(false)];
        let messages = said();
        let world = World {
            views: views(&messages, &sessions, None),
            takes: false,
            limits: None,
            now: now(),
        };
        step(
            &mut place,
            Event::Appeal { first: false },
            &world,
            &mut boxed,
        );
        assert_eq!(place.pin, pin(&examiner(false)));
        assert_eq!(boxed.text, format!("{first}I said Copy.\n\n{second}"));
        assert!(boxed.draft.is_empty());
        let kept: Vec<_> = place.aside.kept().collect();
        let [(to, kept)] = kept.as_slice() else {
            panic!("one draft aside: {kept:?}");
        };
        assert_eq!(Some(to), pin(&dean()).as_ref());
        assert_eq!(kept.text, "Can we drop Friday?");
        assert_eq!(kept.draft.files.len(), 1);
        assert!(kept.appealing.is_empty());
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

    /// A send from the thread's box arrived.
    fn arrived() -> Event {
        Event::Landed(Landed {
            delivered: true,
            started: None,
        })
    }

    /// Drafts of a few words put aside for each of `pins`.
    fn aside_of(pins: &[Pin]) -> Aside {
        let mut aside = Aside::default();
        for pin in pins {
            aside.put(pin.clone(), &mut Boxed::words("kept"), None, &[]);
        }
        aside
    }

    fn other_tutor() -> Session {
        tutor("t3", "2026-11-24T16:30:00Z")
    }

    /// Where the box's draft is: in the box, held to `pin`, or put aside.
    fn draft_of(place: &Place, pin: &Option<Pin>) -> &'static str {
        match pin {
            Some(pin) if place.pin.as_ref() == Some(pin) => "in the box",
            Some(pin) if place.aside.pins().any(|p| p == pin) => "aside",
            _ => "gone",
        }
    }

    #[test]
    fn each_open_session_keeps_its_own_draft_whichever_way_the_learner_goes() {
        let sessions = vec![dean(), lesson(), other_tutor()];
        let messages = said();
        let seen = views(&messages, &sessions, None);
        let started = |session: &Session| {
            Event::Started(Some(StartedRun {
                id: session.id.clone(),
                run: Some(session.run),
                role: session.role,
            }))
        };
        // Each way of leaving, and the session it lands in.
        let ways: Vec<(&str, Vec<Event>, Session)> = vec![
            ("Home's list", vec![Event::GoTo(dean())], dean()),
            (
                "the other tutor",
                vec![Event::GoTo(other_tutor())],
                other_tutor(),
            ),
            ("ask the dean", vec![Event::AskDean], dean()),
            (
                "start",
                vec![Event::Start, started(&other_tutor())],
                other_tutor(),
            ),
            ("the home box", vec![Event::SentHome], dean()),
        ];
        for (way, events, lands) in ways {
            for takes in [true, false] {
                let written = pin(&lesson());
                let mut place = Place {
                    pin: written.clone(),
                    ..Place::default()
                };
                let mut draft = true;
                for event in events.clone() {
                    after_taking(&mut place, event, &sessions, &messages, draft, takes);
                    draft = place.pin.is_some();
                }
                let case = format!("{way}, takes {takes}: {place:?}");
                assert_eq!(
                    place.recipient(seen),
                    Recipient::Session(lands.clone()),
                    "lands where the learner chose: {case}"
                );
                assert_eq!(place.pin, None, "the box is empty there: {case}");
                assert_eq!(draft_of(&place, &written), "aside", "{case}");
                // Back to the tutor: its draft comes back, untouched.
                after(
                    &mut place,
                    Event::GoTo(lesson()),
                    &sessions,
                    &messages,
                    false,
                );
                assert_eq!(draft_of(&place, &written), "in the box", "{case}");
                assert_eq!(place.aside.pins().count(), 0, "{case}");
            }
        }
    }

    #[test]
    fn what_did_not_arrive_goes_back_first_in_its_conversations_draft() {
        let world = |sessions| World {
            views: views(&[], sessions, None),
            takes: false,
            limits: None,
            now: now(),
        };
        let failed = |started| {
            Event::Landed(Landed {
                delivered: false,
                started,
            })
        };
        // To an open tutor, while the learner went to the dean and wrote more for the tutor.
        let open = [dean(), lesson()];
        let mut place = Place {
            pick: Some(Pick {
                role: Role::Tutor,
                session: Some("t1".into()),
                after: 0,
            }),
            ..Place::default()
        };
        let mut boxed = Boxed::words("sent");
        step(&mut place, Event::Send, &world(&open), &mut boxed);
        assert!(boxed.is_empty() && place.on_the_way.is_some());
        place.pin = pin(&lesson());
        let mut more = Boxed::words("more");
        step(&mut place, Event::GoTo(dean()), &world(&open), &mut more);
        step(&mut place, failed(None), &world(&open), &mut more);
        assert_eq!(place.on_the_way, None);
        assert_eq!(
            place.aside.get(&pin(&lesson()).unwrap()).unwrap().text,
            "sent\n\nmore"
        );
        // To whichever dean opens: the dean started, then the message did not arrive.
        let mut place = Place::default();
        let mut boxed = Boxed::words("hello");
        step(&mut place, Event::Send, &world(&[]), &mut boxed);
        assert_eq!(
            place.on_the_way.as_ref().map(|w| &w.to),
            Some(&Pin::NewDean)
        );
        let new = session("t6", Role::Dean, "2026-11-24T17:50:00Z");
        let started = Some((new.id.clone(), new.run));
        let now_open = [new.clone()];
        step(&mut place, failed(started), &world(&now_open), &mut boxed);
        assert_eq!(
            boxed.text, "hello",
            "back in the box, which shows that dean"
        );
        assert_eq!(place.pin, pin(&new));
    }

    #[test]
    fn a_send_for_whichever_dean_opens_keeps_to_the_dean_opsi_started_for_it() {
        let world = |sessions| World {
            views: views(&[], sessions, None),
            takes: false,
            limits: None,
            now: now(),
        };
        let mut place = Place::default();
        let mut boxed = Boxed::words("hello");
        step(&mut place, Event::Send, &world(&[]), &mut boxed);
        // Another dean opens while the send is on its way, and opsi starts one for it.
        let other = session("t6", Role::Dean, "2026-11-24T17:40:00Z");
        let look = Event::Look {
            at_end: false,
            away: None,
        };
        let only = [other.clone()];
        step(&mut place, look, &world(&only), &mut boxed);
        let started = session("t7", Role::Dean, "2026-11-24T17:50:00Z");
        let failed = Event::Landed(Landed {
            delivered: false,
            started: Some((started.id.clone(), started.run)),
        });
        let both = [other, started.clone()];
        step(&mut place, failed, &world(&both), &mut boxed);
        let words = |pin: &Option<Pin>| {
            let aside = pin.as_ref().and_then(|pin| place.aside.get(pin));
            aside
                .map(|kept| kept.text.clone())
                .or_else(|| (place.pin == *pin).then(|| boxed.text.clone()))
        };
        assert_eq!(words(&pin(&started)).as_deref(), Some("hello"), "{place:?}");
    }

    #[test]
    fn files_go_to_the_conversation_they_were_picked_for() {
        let sessions = [dean(), lesson()];
        let messages = said();
        let seen = views(&messages, &sessions, None);
        let for_tutor = pin(&lesson());
        let mut place = Place {
            pin: for_tutor.clone(),
            ..Place::default()
        };
        assert_eq!(place.files_go(for_tutor.as_ref(), seen), FilesGo::Box);
        let for_dean = pin(&dean());
        assert_eq!(
            place.files_go(for_dean.as_ref(), seen),
            FilesGo::Aside(for_dean.clone().unwrap()),
            "the box turned to another conversation meanwhile"
        );
        place.starting = true;
        assert_eq!(
            place.files_go(for_tutor.as_ref(), seen),
            FilesGo::Aside(for_tutor.unwrap()),
            "picked before a Start and confirmed during it"
        );
        assert_eq!(place.files_go(None, seen), FilesGo::Nowhere);
    }

    #[test]
    fn files_dropped_or_pasted_while_a_start_is_on_its_way_go_nowhere() {
        let sessions = [dean(), lesson()];
        let messages = said();
        let seen = views(&messages, &sessions, None);
        let mut place = Place::default();
        assert_eq!(place.files_for(seen), place.shown(seen));
        assert!(place.files_for(seen).is_some());
        place.starting = true;
        assert!(place.shown(seen).is_some(), "the box still names someone");
        let to = place.files_for(seen);
        assert_eq!(place.files_go(to.as_ref(), seen), FilesGo::Nowhere);
    }

    #[test]
    fn a_start_on_its_way_takes_no_draft_the_learner_moves_to() {
        let sessions = vec![dean(), lesson()];
        let messages = said();
        let for_dean = pin(&dean());
        let mut place = Place {
            aside: aside_of(&[for_dean.clone().unwrap()]),
            ..Place::default()
        };
        after(&mut place, Event::Start, &sessions, &messages, false);
        assert!(place.starting);
        after(&mut place, Event::AskDean, &sessions, &messages, false);
        assert_eq!(
            draft_of(&place, &for_dean),
            "aside",
            "going anywhere while it starts moves no draft"
        );
        let mut boxed = Boxed::words("kept");
        let world = World {
            views: views(&messages, &sessions, None),
            takes: false,
            limits: None,
            now: now(),
        };
        step(&mut place, Event::Send, &world, &mut boxed);
        assert_eq!(place.on_the_way, None, "nothing is sent while it starts");
        let started = Event::Started(Some(StartedRun {
            id: "t3".into(),
            run: Some(other_tutor().run),
            role: Role::Tutor,
        }));
        let now_open = [dean(), lesson(), other_tutor()];
        after(&mut place, started, &now_open, &messages, true);
        assert_eq!(
            draft_of(&place, &for_dean),
            "aside",
            "the dean's, still: {place:?}"
        );
        assert_eq!(
            place.recipient(views(&messages, &now_open, None)),
            Recipient::Session(other_tutor())
        );
        assert_eq!(place.pin, None);
    }

    #[test]
    fn the_box_shows_the_draft_of_whom_it_writes_to() {
        let sessions = vec![dean(), lesson()];
        let messages = said();
        let seen = views(&messages, &sessions, None);
        let for_tutor = pin(&lesson());
        let for_dean = pin(&dean());
        let mut place = Place {
            pin: for_tutor.clone(),
            ..Place::default()
        };
        after(&mut place, Event::GoTo(dean()), &sessions, &messages, true);
        place.pin = for_dean.clone();
        after(
            &mut place,
            Event::GoTo(lesson()),
            &sessions,
            &messages,
            true,
        );
        assert_eq!(
            (draft_of(&place, &for_tutor), draft_of(&place, &for_dean)),
            ("in the box", "aside")
        );
        after(&mut place, Event::AskDean, &sessions, &messages, true);
        assert_eq!(
            (draft_of(&place, &for_tutor), draft_of(&place, &for_dean)),
            ("aside", "in the box")
        );
        assert_eq!(place.recipient(seen), Recipient::Session(dean()));
        let mut empty = Place {
            aside: aside_of(&[for_tutor.clone().unwrap()]),
            ..Place::default()
        };
        let mut asking = said();
        asking.push(message("m4", &lesson(), Kind::Ask, "2026-11-24T17:40:00Z"));
        let mut waiting = lesson();
        waiting.question = Some("m4".into());
        let look = Event::Look {
            at_end: true,
            away: None,
        };
        after(&mut empty, look, &[dean(), waiting], &asking, false);
        assert_eq!(
            draft_of(&empty, &for_tutor),
            "in the box",
            "an empty box that turns to a session shows its draft"
        );
    }

    #[test]
    fn words_typed_for_a_session_join_the_draft_put_aside_for_it() {
        let sessions = vec![dean(), lesson()];
        let messages = said();
        let mut place = Place {
            pin: pin(&lesson()),
            aside: aside_of(&[pin(&lesson()).unwrap()]),
            ..Place::default()
        };
        let look = Event::Look {
            at_end: true,
            away: None,
        };
        after(&mut place, look, &sessions, &messages, true);
        assert_eq!((place.pin, place.aside), (pin(&lesson()), Aside::default()));
    }

    #[test]
    fn a_draft_for_a_closed_session_moves_only_with_a_control_that_takes_it() {
        let sessions = vec![dean()];
        let messages = said();
        let closed = pin(&lesson());
        for takes in [true, false] {
            let mut place = Place {
                pin: closed.clone(),
                ..Place::default()
            };
            after_taking(
                &mut place,
                Event::GoTo(dean()),
                &sessions,
                &messages,
                true,
                takes,
            );
            let (where_it_is, held) = if takes {
                ("gone", pin(&dean()))
            } else {
                ("aside", None)
            };
            assert_eq!(draft_of(&place, &closed), where_it_is, "takes {takes}");
            assert_eq!(place.pin, held, "takes {takes}");
        }
        let mut place = Place {
            aside: aside_of(&[closed.clone().unwrap()]),
            ..Place::default()
        };
        let key = chapter_key("t1", lesson().run, false);
        after(&mut place, Event::Chapter(key), &sessions, &messages, false);
        assert_eq!(
            draft_of(&place, &closed),
            "in the box",
            "its ended conversation, opened, shows it"
        );
        assert_eq!(
            place.recipient(views(&messages, &sessions, None)),
            Recipient::Closed(Role::Tutor)
        );
    }

    #[test]
    fn the_chapters_with_a_draft_are_those_put_aside_and_the_boxs() {
        let sessions = [dean(), lesson()];
        let seen = views(&[], &sessions, None);
        let place = Place {
            pin: pin(&lesson()),
            aside: aside_of(&[Pin::NewDean, pin(&other_tutor()).unwrap()]),
            ..Place::default()
        };
        let key = |session: &Session| chapter_key(&session.id, session.run, false);
        assert_eq!(
            place.draft_keys(seen, true),
            [key(&dean()), key(&other_tutor()), key(&lesson())]
        );
        assert_eq!(
            place.draft_keys(seen, false),
            [key(&dean()), key(&other_tutor())],
            "an empty box holds none"
        );
        assert_eq!(
            place.draft_keys(views(&[], &[], None), false),
            [key(&other_tutor())],
            "with no dean open, a draft for whichever opens has no row"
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
            (
                "a closed chapter",
                Event::Chapter("t9@0".into()),
                None,
                None,
            ),
            ("a send arrived", arrived(), None, None),
            (
                "a send arrived as the exam ended",
                arrived(),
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
                "stop for now" | "start" | "a lesson started" | "an exam started" | "settings"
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
                    let takes = !matches!(state, "on Home" | "in the room");
                    let landed =
                        after_taking(&mut place, event, &sessions, &messages, *draft, takes);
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
                    let to_dean = matches!(
                        *name,
                        "go to the dean" | "ask the dean" | "the home box reached the dean"
                    );
                    if to_dean && sessions.contains(&dean()) {
                        assert_eq!(
                            to,
                            Recipient::Session(dean()),
                            "going to an open session lands there: {case}"
                        );
                    }
                    if *name == "a lesson started" && place.stay.is_none() {
                        assert_eq!(to, Recipient::Session(lesson()), "{case}");
                    }
                    let appeal = name.starts_with("appeal");
                    if *kind == "a draft for the open dean" && sessions.contains(&dean()) && !appeal
                    {
                        assert!(
                            place.pin == pin(&dean())
                                || place.aside.pins().eq([&pin(&dean()).unwrap()]),
                            "a draft stays with its open session: {case}"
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
                arrived(),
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
            row(
                &(on_a_stay as State),
                Event::Chapter("t9@0".into()),
                None,
                None
            ),
            (false, None, Role::Dean, false),
            "an earlier conversation ends the stay; the box writes to whom it would anyway"
        );
        assert_eq!(
            row(&stepped_out, Event::EnterRoom, None, None),
            (true, None, Role::Dean, false),
            "back in"
        );
    }

    #[test]
    fn a_visit_to_settings_keeps_a_stay() {
        let tut = lesson();
        let messages = vec![message("m1", &tut, Kind::Say, "2026-11-24T17:10:00Z")];
        let mut place = Place::default();
        let look = Event::Look {
            at_end: true,
            away: None,
        };
        after(
            &mut place,
            look.clone(),
            std::slice::from_ref(&tut),
            &messages,
            false,
        );
        after(&mut place, look, &[], &messages, false);
        assert!(place.stay.is_some(), "closing the tutor starts a stay");
        let stay = place.stay.clone();
        after(&mut place, Event::Settings, &[], &messages, false);
        assert_eq!(place.stay, stay, "opening Settings keeps the stay intact");
    }

    #[test]
    fn send_records_cursor_and_question_on_the_way() {
        let mut ex = examiner(false);
        ex.question = Some("m4".into());
        let sessions = vec![ex.clone()];
        let mut messages = vec![message("m4", &ex, Kind::Ask, "2026-11-24T17:10:00Z")];
        let world = World {
            views: views(&messages, &sessions, None),
            takes: false,
            limits: None,
            now: now(),
        };
        let mut place = Place::default();
        let mut boxed = Boxed::words("Stop for today");
        step(&mut place, Event::Send, &world, &mut boxed);
        let way = place.on_the_way.as_ref().unwrap();
        assert_eq!(way.after.as_deref(), Some("m4"));
        assert_eq!(way.question.as_deref(), Some("m4"));

        // An appeal is always a tell, never an answer to the open question.
        let mut appeal_place = Place::default();
        let mut appeal_box = Boxed {
            text: "I want to appeal: ".into(),
            appealing: vec!["I want to appeal: ".into()],
            ..Boxed::default()
        };
        messages.push(message("m5", &ex, Kind::Say, "2026-11-24T17:11:00Z"));
        let world = World {
            views: views(&messages, &sessions, None),
            takes: false,
            limits: None,
            now: now(),
        };
        step(&mut appeal_place, Event::Send, &world, &mut appeal_box);
        let way = appeal_place.on_the_way.as_ref().unwrap();
        assert_eq!(way.after.as_deref(), Some("m5"));
        assert_eq!(way.question, None);
    }
}
