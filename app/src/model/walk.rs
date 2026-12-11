//! A walk over every short sequence of what the learner and the sessions do to the thread's
//! box, from a few starting worlds. Each word and file the learner puts in the box is
//! tagged with the conversation the box named then, and after every step each one is in
//! exactly one place, the box, a draft put aside, the send on its way or delivered, and
//! sits under the conversation it was written for. A word written for whichever dean
//! opens is the open dean's once one is open, and stays that dean's. A press that takes a
//! closed session's draft along moves only what the box held at that press. A file dropped
//! on the box or pasted into it lands in the box the learner sees, or nowhere.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use crate::drafts::{Attached, Draft};
use crate::views::{Kind, Limits, Message, Role, Session};

use super::aside::{Boxed, conversation, same};
use super::chapters::chapter_key;
use super::conversations;
use super::fixtures::{message, now, session, tutor, views};
use super::home::unsaid;
use super::place::{Event, FilesGo, Landed, Place, StartedRun, World, appeal_to, step};
use super::recipient::{Pin, appeal_text, is_open, owns, pin_after_change, still_appealing};

/// opsi's limits on files, low so that joining two drafts can pass them.
const LIMITS: Limits = Limits {
    max_files: 1,
    max_mb: 10,
};

/// What the learner or a session does next.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    Type,
    Attach,
    /// A file dropped on the thread's box, or a picture pasted into it.
    Drop,
    Paste,
    Send,
    Lands,
    Fails,
    /// A send to whichever dean opens started a dean, then did not arrive.
    FailsAfterStart,
    Start {
        takes: bool,
    },
    StartsLesson,
    StartsExam,
    StartFails,
    GoTo {
        id: String,
        takes: bool,
    },
    Home,
    AskDean {
        takes: bool,
    },
    Appeal,
    /// An exam ends and its examiner stays open after its results.
    ExamEnds(String),
    Closes(String),
    Asks(String),
    /// Opens an ended conversation from Home, by its chapter's key.
    OpensEnded(String),
    /// A dean opens with nobody asking for it.
    DeanOpens,
    /// A session drops out of the list of sessions read, and comes back.
    Drops(String),
    Returns(String),
    /// A tutor opens and has said nothing yet.
    QuietOpens,
}

/// One word or file the learner put in the box, and whose it is.
#[derive(Debug, Clone)]
struct Tagged {
    token: String,
    /// The conversation it belongs to: the one the box named when it went in, then the
    /// open dean for one written for whichever dean opens, or where a taking press took
    /// it.
    for_: Pin,
}

#[derive(Clone)]
struct State {
    place: Place,
    boxed: Boxed,
    sessions: Vec<Session>,
    messages: Vec<Message>,
    tagged: Vec<Tagged>,
    /// Tokens delivered, with the conversation each went to.
    delivered: Vec<(String, Pin)>,
    /// Tokens the box held at the press of a Start that takes them along, for the session
    /// it starts.
    pending: Vec<String>,
    /// Tokens the last act must have left in the box: a send that did not arrive, to the
    /// conversation the learner stays on or was reading, while the box held nothing.
    back_in_box: Vec<String>,
    /// Tokens the last act must have left in the box: a file dropped or pasted, which goes
    /// in the box the learner sees or nowhere.
    in_sight: Vec<String>,
    /// Sessions dropped out of the list for now.
    away: Vec<Session>,
    home: bool,
    count: usize,
}

impl State {
    fn new(sessions: Vec<Session>, messages: Vec<Message>) -> State {
        State {
            place: Place::default(),
            boxed: Boxed::default(),
            sessions,
            messages,
            tagged: vec![],
            delivered: vec![],
            pending: vec![],
            away: vec![],
            back_in_box: vec![],
            in_sight: vec![],
            home: false,
            count: 0,
        }
    }

    fn world(&self, takes: bool) -> World<'_> {
        World {
            views: views(&self.messages, &self.sessions, None),
            takes,
            limits: Some(LIMITS),
            now: now(),
        }
    }

    /// Runs `event` and the look the window takes after it.
    fn step(&mut self, event: Event, takes: bool) {
        let mut place = std::mem::take(&mut self.place);
        let mut boxed = std::mem::take(&mut self.boxed);
        let world = self.world(takes);
        step(&mut place, event, &world, &mut boxed);
        let look = Event::Look {
            at_end: !self.home,
            away: None,
        };
        step(&mut place, look, &world, &mut boxed);
        place.aside.dropped.clear();
        self.place = place;
        self.boxed = boxed;
    }

    fn open(&self) -> impl Iterator<Item = &Session> {
        self.sessions.iter().filter(|s| s.role.speaks())
    }

    fn examining(&self) -> Option<&Session> {
        self.sessions.iter().find(|s| s.examining == Some(true))
    }

    fn next(&mut self, prefix: &str) -> String {
        self.count += 1;
        format!("{prefix}{}", self.count)
    }

    /// A session that starts now, its run a minute after the last one.
    fn starting(&mut self, role: Role) -> Session {
        let id = self.next("s");
        let at = format!("2026-11-24T17:{:02}:00Z", 30 + self.count);
        let mut started = match role {
            Role::Tutor => tutor(&id, &at),
            _ => session(&id, role, &at),
        };
        if role == Role::Examiner {
            started.examining = Some(true);
        }
        let said = message(&self.next("m"), &started, Kind::Say, &at);
        self.messages.push(said);
        started
    }

    /// The learner puts a word or a file in the box, as the window does: the box holds to
    /// whom it names, and takes nothing while a start is on its way.
    fn put(&mut self, file: bool) {
        self.put_in(file.then_some(false));
    }

    /// As `put`, with `file` a file when given, and whether it is the app's own copy of a
    /// pasted picture. Returns the token put in.
    fn put_in(&mut self, file: Option<bool>) -> Option<String> {
        let views = views(&self.messages, &self.sessions, None);
        let now = self.place.recipient(views);
        let pin = pin_after_change(self.place.pin.take(), true, &now, self.place.stay.as_ref());
        let Some(for_) = pin.clone() else {
            self.place.pin = pin;
            return None;
        };
        self.place.pin = pin;
        let token = self.next(if file.is_some() { "f" } else { "w" });
        if let Some(temporary) = file {
            let path = PathBuf::from(format!("/tmp/opsimath-walk/{token}"));
            // A file past opsi's limits does not go in, as the window refuses it.
            if !self
                .boxed
                .draft
                .add(Attached::new(path, 1, temporary), Some(LIMITS))
            {
                return None;
            }
        } else {
            self.boxed.text.push(' ');
            self.boxed.text.push_str(&token);
        }
        let for_ = conversation(&for_, &self.sessions);
        self.tagged.push(Tagged {
            token: token.clone(),
            for_,
        });
        self.step(
            Event::Look {
                at_end: !self.home,
                away: None,
            },
            false,
        );
        Some(token)
    }

    /// A file dropped on the thread's box or pasted into it, as the window takes it: for
    /// the conversation the box shows now, where `Place::files_go` puts it.
    fn comes_in(&mut self, pasted: bool) {
        let views = views(&self.messages, &self.sessions, None);
        let to = self.place.files_for(views);
        match self.place.files_go(to.as_ref(), views) {
            FilesGo::Nowhere => {}
            FilesGo::Box => {
                let token = self.put_in(Some(pasted));
                self.in_sight.extend(token);
            }
            FilesGo::Aside(to) => {
                let token = self.next("f");
                let path = PathBuf::from(format!("/tmp/opsimath-walk/{token}"));
                let mut draft = Draft::default();
                if !draft.add(Attached::new(path, 1, pasted), Some(LIMITS)) {
                    return;
                }
                let mut place = std::mem::take(&mut self.place);
                place.attach_aside(to.clone(), draft, &self.world(false));
                place.aside.dropped.clear();
                self.place = place;
                let for_ = conversation(&to, &self.sessions);
                self.tagged.push(Tagged {
                    token: token.clone(),
                    for_,
                });
                self.in_sight.push(token);
            }
        }
    }

    /// What the learner and the sessions can do now.
    fn acts(&self) -> Vec<Act> {
        let mut acts = vec![Act::Drop, Act::Paste];
        let starting = self.place.starting;
        if !starting {
            acts.extend([Act::Type, Act::Attach, Act::Send]);
            acts.extend([Act::Start { takes: true }, Act::Start { takes: false }]);
        } else {
            acts.extend([Act::StartsLesson, Act::StartFails]);
            // opsi examines one exam at a time.
            if self.examining().is_none() {
                acts.push(Act::StartsExam);
            }
        }
        if let Some(way) = &self.place.on_the_way {
            acts.extend([Act::Lands, Act::Fails]);
            if way.to == Pin::NewDean {
                acts.push(Act::FailsAfterStart);
            }
        }
        if let Some(examining) = self.examining() {
            acts.push(Act::ExamEnds(examining.id.clone()));
        }
        for session in self.open() {
            acts.push(Act::GoTo {
                id: session.id.clone(),
                takes: false,
            });
            if self.place.stay.is_some() {
                acts.push(Act::GoTo {
                    id: session.id.clone(),
                    takes: true,
                });
            }
            acts.push(Act::Closes(session.id.clone()));
            if session.question.is_none() && session.examining != Some(true) {
                acts.push(Act::Asks(session.id.clone()));
            }
        }
        for pin in self.place.aside.pins() {
            if let Pin::Run { id, run, .. } = pin
                && !is_open(pin, &self.sessions)
            {
                acts.push(Act::OpensEnded(chapter_key(id, *run, false)));
            }
        }
        if !self.sessions.iter().any(|s| s.role == Role::Dean) && self.away.is_empty() {
            acts.push(Act::DeanOpens);
        }
        for session in self.open().filter(|_| self.away.is_empty()) {
            acts.push(Act::Drops(session.id.clone()));
        }
        for session in &self.away {
            acts.push(Act::Returns(session.id.clone()));
        }
        acts.extend([
            Act::Home,
            Act::AskDean { takes: true },
            Act::AskDean { takes: false },
            Act::Appeal,
        ]);
        acts
    }

    fn act(&mut self, act: &Act) {
        let takes = matches!(
            act,
            Act::Start { takes: true }
                | Act::AskDean { takes: true }
                | Act::GoTo { takes: true, .. }
        );
        let held = self.place.pin.clone();
        let closed = held
            .as_ref()
            .is_some_and(|pin| !is_open(pin, &self.sessions));
        let carried = if takes && closed {
            self.tokens_in_box()
        } else {
            vec![]
        };
        self.back_in_box = match (act, &self.place.on_the_way) {
            (Act::Fails | Act::FailsAfterStart, Some(way))
                if self.boxed.is_empty() && !self.place.starting && self.reading(&way.to) =>
            {
                tokens(&way.sent)
            }
            _ => vec![],
        };
        self.in_sight.clear();
        self.act_on(act);
        match act {
            Act::Start { .. } => self.pending = carried,
            Act::StartsLesson => {
                let pending = std::mem::take(&mut self.pending);
                self.take_along(&pending);
            }
            Act::StartsExam | Act::StartFails => self.pending.clear(),
            _ => self.take_along(&carried),
        }
        // A word for whichever dean opens is the open dean's once one is open.
        if let Some(dean) = self.sessions.iter().find(|s| s.role == Role::Dean) {
            let dean = conversation(&Pin::NewDean, std::slice::from_ref(dean));
            for tagged in &mut self.tagged {
                if tagged.for_ == Pin::NewDean {
                    tagged.for_ = dean.clone();
                }
            }
        }
    }

    /// Whether the learner stays on the conversation of `pin`, which closed under them, or
    /// was reading it at the thread's end.
    fn reading(&self, pin: &Pin) -> bool {
        let stay = self.place.stay.as_ref().map(|stay| Pin::Run {
            id: stay.id.clone(),
            run: stay.run,
            role: stay.role,
        });
        let on = |at: Option<&Pin>| at.is_some_and(|at| same(at, pin, &self.sessions));
        !self.home && (on(stay.as_ref()) || on(self.place.reading.as_ref()))
    }

    /// The conversation whose draft the box holds: the one it is held to, else whom it
    /// writes to.
    fn box_owner(&self) -> Option<Pin> {
        let views = views(&self.messages, &self.sessions, None);
        self.place.shown(views)
    }

    /// Tokens a taking press took along, still in the box, now belong where the box is.
    fn take_along(&mut self, taken: &[String]) {
        let in_box = self.tokens_in_box();
        let Some(owner) = self.box_owner() else {
            return;
        };
        let owner = conversation(&owner, &self.sessions);
        for tagged in &mut self.tagged {
            if taken.contains(&tagged.token) && in_box.contains(&tagged.token) {
                tagged.for_ = owner.clone();
            }
        }
    }

    fn act_on(&mut self, act: &Act) {
        match act {
            Act::Type => self.put(false),
            Act::Attach => self.put(true),
            Act::Drop => self.comes_in(false),
            Act::Paste => self.comes_in(true),
            Act::Send => {
                self.home = false;
                self.step(Event::Send, false);
            }
            Act::Lands | Act::Fails | Act::FailsAfterStart => {
                let Some(way) = self.place.on_the_way.clone() else {
                    return;
                };
                let delivered = *act == Act::Lands;
                let new_dean = way.to == Pin::NewDean && *act != Act::Fails;
                // opsi starts a dean for it, or gives the one open now.
                let open = self.sessions.iter().find(|s| s.role == Role::Dean).cloned();
                let started = new_dean.then(|| {
                    let dean = open.unwrap_or_else(|| {
                        let dean = self.starting(Role::Dean);
                        self.sessions.push(dean.clone());
                        dean
                    });
                    (dean.id, dean.run)
                });
                if delivered {
                    let to = conversation(&way.to, &self.sessions);
                    for token in tokens(&way.sent) {
                        self.delivered.push((token, to.clone()));
                    }
                }
                self.step(Event::Landed(Landed { delivered, started }), false);
            }
            Act::Start { takes } => {
                self.home = false;
                self.step(Event::Start, *takes);
            }
            Act::StartsLesson | Act::StartsExam => {
                let role = if *act == Act::StartsLesson {
                    Role::Tutor
                } else {
                    Role::Examiner
                };
                let started = self.starting(role);
                self.sessions.push(started.clone());
                let run = StartedRun {
                    id: started.id,
                    run: Some(started.run),
                    role,
                };
                self.step(Event::Started(Some(run)), false);
            }
            Act::StartFails => self.step(Event::Started(None), false),
            Act::GoTo { id, takes } => {
                self.home = false;
                let session = self.open().find(|s| s.id == *id).cloned();
                if let Some(session) = session {
                    self.step(Event::GoTo(session), *takes);
                }
            }
            Act::Home => {
                self.home = true;
                self.step(Event::Home, false);
            }
            Act::AskDean { takes } => {
                self.home = false;
                self.step(Event::AskDean, *takes);
            }
            Act::Appeal => self.appeal(),
            Act::ExamEnds(id) => {
                for session in &mut self.sessions {
                    if session.id == *id {
                        session.examining = Some(false);
                    }
                }
                self.look();
            }
            Act::OpensEnded(key) => {
                self.home = false;
                self.step(Event::Chapter(key.clone()), false);
            }
            Act::DeanOpens => {
                let dean = self.starting(Role::Dean);
                self.sessions.push(dean);
                self.look();
            }
            Act::QuietOpens => {
                let id = self.next("q");
                let at = format!("2026-11-24T17:{:02}:00Z", 30 + self.count);
                self.sessions.push(tutor(&id, &at));
                self.look();
            }
            Act::Drops(id) => {
                let Some(index) = self.sessions.iter().position(|s| s.id == *id) else {
                    return;
                };
                let session = self.sessions.remove(index);
                self.away.push(session);
                self.look();
            }
            Act::Returns(id) => {
                let Some(index) = self.away.iter().position(|s| s.id == *id) else {
                    return;
                };
                let session = self.away.remove(index);
                self.sessions.push(session);
                self.look();
            }
            Act::Closes(id) => {
                self.sessions.retain(|s| s.id != *id);
                self.step(
                    Event::Look {
                        at_end: !self.home,
                        away: None,
                    },
                    false,
                );
            }
            Act::Asks(id) => {
                let Some(index) = self.sessions.iter().position(|s| s.id == *id) else {
                    return;
                };
                let asked = message(
                    &self.next("m"),
                    &self.sessions[index],
                    Kind::Ask,
                    "2026-11-24T17:59:00Z",
                );
                self.sessions[index].question = Some(asked.id.clone());
                self.messages.push(asked);
                self.step(
                    Event::Look {
                        at_end: !self.home,
                        away: None,
                    },
                    false,
                );
            }
        }
    }

    /// "Appeal this result", as the window does it with `ReplyBox::appeal`: refused while
    /// the box holds a draft for anyone else, else the appeal's words after those in the
    /// box. A first appeal is for whom it goes to; one joined to the box goes where the
    /// box goes, and the appeals in the box, with the words after them and, when no words
    /// come before them, the box's files, are for whom the box is for once it went.
    fn appeal(&mut self) {
        // Like typing, an appeal waits for a start on its way.
        if self.place.starting {
            return;
        }
        let views = views(&self.messages, &self.sessions, None);
        let to = appeal_to(views);
        let own = self.place.pin.as_ref().is_some_and(|pin| owns(&to, pin));
        let already = still_appealing(&self.boxed.text, &self.boxed.appealing) || own;
        let files = !self.boxed.draft.is_empty();
        let token = self.next("a");
        let Some(text) = appeal_text(&self.boxed.text, files, &token, already) else {
            return;
        };
        self.home = false;
        self.boxed.text = text;
        if already {
            self.boxed.appealing.push(token.clone());
        } else {
            self.boxed.appealing = vec![token.clone()];
        }
        let for_ = conversation(&to, &self.sessions);
        self.tagged.push(Tagged { token, for_ });
        // The appeals run from the first one's first words to the end of the box's words,
        // the learner's case for them included, and take the files when no words come
        // before them.
        let words: Vec<String> = self
            .boxed
            .text
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let first = words.iter().position(|w| self.boxed.appealing.contains(w));
        let mut appeals = first.map_or(vec![], |first| words[first..].to_vec());
        // With no words before the appeals, the box's files are theirs too.
        if first == Some(0) {
            let files = self.boxed.draft.files.iter().map(|file| file.name.clone());
            appeals.extend(files);
        }
        self.step(Event::Appeal { first: !already }, false);
        let Some(owner) = self.box_owner() else {
            return;
        };
        let owner = conversation(&owner, &self.sessions);
        for tagged in &mut self.tagged {
            if appeals.contains(&tagged.token) {
                tagged.for_ = owner.clone();
            }
        }
    }

    fn look(&mut self) {
        let look = Event::Look {
            at_end: !self.home,
            away: None,
        };
        self.step(look, false);
    }

    fn tokens_in_box(&self) -> Vec<String> {
        tokens(&self.boxed)
    }

    /// Where each token is now, the box, aside, on its way or delivered, and the
    /// conversation it sits under there.
    fn places(&self) -> HashMap<String, Vec<(&'static str, Option<Pin>)>> {
        let mut found: HashMap<String, Vec<(&'static str, Option<Pin>)>> = HashMap::new();
        let under = |pin: Option<&Pin>| pin.map(|pin| conversation(pin, &self.sessions));
        let owner = self.box_owner();
        for token in tokens(&self.boxed) {
            let at = ("the box", under(owner.as_ref()));
            found.entry(token).or_default().push(at);
        }
        for (pin, kept) in self.place.aside.kept() {
            for token in tokens(kept) {
                found
                    .entry(token)
                    .or_default()
                    .push(("aside", under(Some(pin))));
            }
        }
        if let Some(way) = &self.place.on_the_way {
            for token in tokens(&way.sent) {
                let at = ("on its way", under(Some(&way.to)));
                found.entry(token).or_default().push(at);
            }
        }
        if let Some(carried) = &self.place.carrying {
            for token in tokens(&carried.draft) {
                let at = ("carried", under(Some(&carried.from)));
                found.entry(token).or_default().push(at);
            }
        }
        for (token, to) in &self.delivered {
            let at = ("delivered", Some(to.clone()));
            found.entry(token.clone()).or_default().push(at);
        }
        found
    }

    /// What the rules promise, after every step.
    fn check(&self) -> Result<(), String> {
        let places = self.places();
        for tagged in &self.tagged {
            let at = places.get(&tagged.token).cloned().unwrap_or_default();
            let [(place, under)] = at.as_slice() else {
                let at: Vec<_> = at.iter().map(|(place, _)| *place).collect();
                return Err(format!("a word is in {at:?}"));
            };
            if under.as_ref() != Some(&tagged.for_) {
                return Err(format!(
                    "a word for {:?} is {place} under {under:?}",
                    tagged.for_
                ));
            }
        }
        let in_box = self.tokens_in_box();
        if self.back_in_box.iter().any(|token| !in_box.contains(token)) {
            return Err(
                "a send that did not arrive is not back in the box the learner reads".into(),
            );
        }
        if self.in_sight.iter().any(|token| !in_box.contains(token)) {
            return Err("a file dropped or pasted is not in the box the learner sees".into());
        }
        // Each draft put aside for a conversation that ended is one Home lists, to open.
        let ended: Vec<&Pin> = self
            .place
            .aside
            .pins()
            .filter(|pin| matches!(pin, Pin::Run { .. }) && !is_open(pin, &self.sessions))
            .collect();
        if !ended.is_empty() {
            let seen = views(&self.messages, &self.sessions, None);
            let drafts = self.place.draft_keys(seen, !self.boxed.is_empty());
            let drafted = self.place.drafted(!self.boxed.is_empty());
            let listed = conversations(seen, now(), usize::MAX)
                .with_drafts(&drafts)
                .with_unsaid(unsaid(seen, &drafted, now()));
            let keys: Vec<&str> = listed.ended.iter().map(|c| c.key.as_str()).collect();
            for pin in ended {
                if let Pin::Run { id, run, .. } = pin
                    && !keys.contains(&chapter_key(id, *run, false).as_str())
                {
                    return Err(format!(
                        "a draft for {pin:?}, which ended, is nowhere to open"
                    ));
                }
            }
        }
        let kept: Vec<&Pin> = self.place.aside.pins().collect();
        for (index, pin) in kept.iter().enumerate() {
            if kept[index + 1..]
                .iter()
                .any(|other| same(pin, other, &self.sessions))
            {
                return Err(format!("two drafts aside for {pin:?}"));
            }
        }
        if let Some(pin) = &self.place.pin
            && !self.boxed.is_empty()
            && kept.iter().any(|other| same(pin, other, &self.sessions))
        {
            return Err(format!("{pin:?} has a draft in the box and one aside"));
        }
        let drafts = self.place.aside.drafts().chain([&self.boxed.draft]);
        for draft in drafts {
            if (0..draft.files.len()).any(|index| draft.sending(index)) {
                return Err("a file stays locked with nothing on its way".into());
            }
        }
        let examining = self.examining().map(|s| s.id.clone());
        let to = self
            .place
            .recipient(views(&self.messages, &self.sessions, None));
        if to
            .session()
            .is_some_and(|s| Some(&s.id) == examining.as_ref())
        {
            return Err("the box writes to the examiner that examines".into());
        }
        Ok(())
    }

    /// A 128-bit canonical hash of the state, normalizing spawned session ids/timestamps and
    /// token names so equivalent states reached in different orders collapse to one entry
    /// without allocating strings.
    fn shape_key(&self) -> (u64, u64) {
        let mut enc = ShapeEncoder::new(self);
        enc.encode();
        enc.h.finish()
    }
}

struct ShapeEncoder<'a> {
    state: &'a State,
    h: PairHasher,
    ids: Vec<(&'a str, Option<crate::views::Time>)>,
}

impl<'a> ShapeEncoder<'a> {
    fn new(state: &'a State) -> Self {
        Self {
            state,
            h: PairHasher::new(),
            ids: Vec::new(),
        }
    }

    fn intern(&mut self, id: &'a str, run: Option<crate::views::Time>) -> u16 {
        if let Some(pos) = self.ids.iter().position(|(i, r)| *i == id && *r == run) {
            pos as u16
        } else {
            let pos = self.ids.len() as u16;
            self.ids.push((id, run));
            pos
        }
    }

    fn pin(&mut self, pin: &'a Pin) {
        match pin {
            Pin::NewDean => self.h.u8(0),
            Pin::Run { id, run, role } => {
                self.h.u8(1);
                let slot = self.intern(id, Some(*run));
                self.h.u16(slot);
                self.h.u8(role_tag(*role));
            }
        }
    }

    fn boxed(&mut self, boxed: &'a Boxed) {
        let mut words = 0u16;
        for word in boxed.text.split_whitespace() {
            words += 1;
            if let Some(t) = self.state.tagged.iter().find(|t| t.token == word) {
                self.h.u8(1);
                self.pin(&t.for_);
                self.h.bool(self.state.pending.contains(&t.token));
            } else {
                self.h.u8(2);
                self.h.str(word);
            }
        }
        self.h.u16(words);
        self.h.u16(boxed.draft.files.len() as u16);
        for (idx, file) in boxed.draft.files.iter().enumerate() {
            if let Some(t) = self.state.tagged.iter().find(|t| t.token == file.name) {
                self.h.u8(1);
                self.pin(&t.for_);
                self.h.bool(self.state.pending.contains(&t.token));
            } else {
                self.h.u8(2);
                self.h.str(&file.name);
            }
            self.h.bool(file.temporary);
            self.h.bool(boxed.draft.sending(idx));
        }
        self.h.u16(boxed.appealing.len() as u16);
        for a in &boxed.appealing {
            if let Some(t) = self.state.tagged.iter().find(|t| t.token == *a) {
                self.h.u8(1);
                self.pin(&t.for_);
            } else {
                self.h.u8(2);
                self.h.str(a);
            }
        }
    }

    fn session(&mut self, s: &'a Session, away: bool) {
        let slot = self.intern(&s.id, Some(s.run));
        self.h.u16(slot);
        self.h.u8(role_tag(s.role));
        self.h.bool(s.question.is_some());
        self.h.u8(match s.examining {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        });
        self.h.bool(away);
        self.h.bool(
            self.state
                .messages
                .iter()
                .any(|m| m.session == s.id && m.run == Some(s.run)),
        );
    }

    fn encode(&mut self) {
        self.h.u16(self.state.sessions.len() as u16);
        for s in &self.state.sessions {
            self.session(s, false);
        }
        self.h.u16(self.state.away.len() as u16);
        for s in &self.state.away {
            self.session(s, true);
        }

        match &self.state.place.exam {
            None => self.h.u8(0),
            Some(went) => {
                self.h.u8(1);
                let slot = self.intern(&went.id, went.run);
                self.h.u16(slot);
                self.h.bool(went.run.is_some());
                self.h.bool(went.inside);
            }
        }
        match &self.state.place.in_room {
            None => self.h.u8(0),
            Some(s) => {
                self.h.u8(1);
                let slot = self.intern(&s.id, Some(s.run));
                self.h.u16(slot);
            }
        }
        match &self.state.place.stay {
            None => self.h.u8(0),
            Some(stay) => {
                self.h.u8(1);
                let slot = self.intern(&stay.id, Some(stay.run));
                self.h.u16(slot);
                self.h.u8(role_tag(stay.role));
            }
        }
        match &self.state.place.reading {
            None => self.h.u8(0),
            Some(pin) => {
                self.h.u8(1);
                self.pin(pin);
            }
        }
        match &self.state.place.pick {
            None => self.h.u8(0),
            Some(pick) => {
                self.h.u8(1);
                self.h.u8(role_tag(pick.role));
                match &pick.session {
                    None => self.h.u8(0),
                    Some(id) => {
                        self.h.u8(1);
                        let run = self
                            .state
                            .sessions
                            .iter()
                            .chain(&self.state.away)
                            .find(|s| s.id == *id)
                            .map(|s| s.run);
                        let slot = self.intern(id, run);
                        self.h.u16(slot);
                    }
                }
                self.h.bool(self.state.messages.len() > pick.after);
            }
        }
        match &self.state.place.pin {
            None => self.h.u8(0),
            Some(pin) => {
                self.h.u8(1);
                self.pin(pin);
            }
        }
        self.h.bool(self.state.place.starting);
        let kept: Vec<_> = self.state.place.aside.kept().collect();
        self.h.u16(kept.len() as u16);
        for (pin, draft) in kept {
            self.pin(pin);
            if let Pin::Run { id, run, .. } = pin {
                self.h.bool(
                    self.state
                        .messages
                        .iter()
                        .any(|m| m.session == *id && m.run == Some(*run)),
                );
            }
            self.boxed(draft);
        }
        match &self.state.place.on_the_way {
            None => self.h.u8(0),
            Some(way) => {
                self.h.u8(1);
                self.pin(&way.to);
                self.h.bool(way.new_dean);
                self.boxed(&way.sent);
            }
        }
        match &self.state.place.carrying {
            None => self.h.u8(0),
            Some(carried) => {
                self.h.u8(1);
                self.pin(&carried.from);
                self.boxed(&carried.draft);
            }
        }

        self.boxed(&self.state.boxed);
        self.h.bool(self.state.home);
        self.h.u16(self.state.delivered.len() as u16);
        for (_, to) in &self.state.delivered {
            self.pin(to);
        }
    }
}

fn role_tag(role: Role) -> u8 {
    match role {
        Role::Dean => 1,
        Role::Tutor => 2,
        Role::Examiner => 3,
        Role::Other => 4,
    }
}

/// Two independent 64-bit hashes (SipHash via `DefaultHasher` and 64-bit FNV-1a) written
/// directly without allocating intermediate strings.
struct PairHasher {
    sip: DefaultHasher,
    fnv: u64,
}

impl PairHasher {
    fn new() -> PairHasher {
        PairHasher {
            sip: DefaultHasher::new(),
            fnv: 0xcbf2_9ce4_8422_2325,
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.sip.write(bytes);
        for &b in bytes {
            self.fnv ^= u64::from(b);
            self.fnv = self.fnv.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }

    fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }

    fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }

    fn str(&mut self, s: &str) {
        s.len().hash(&mut self.sip);
        self.u16(s.len() as u16);
        self.bytes(s.as_bytes());
    }

    fn finish(self) -> (u64, u64) {
        (self.sip.finish(), self.fnv)
    }
}

/// The words and files of a draft, by token.
fn tokens(boxed: &Boxed) -> Vec<String> {
    let words = boxed.text.split_whitespace().map(str::to_string);
    let files = boxed.draft.files.iter().map(|file| file.name.clone());
    words.chain(files).collect()
}

/// What a walk saw: the states it went through, by canonical hash and depth left, and the
/// shortest sequence that broke each rule, by what broke.
#[derive(Default)]
struct Walked {
    seen: HashMap<(u64, u64), u8>,
    broken: HashMap<String, Vec<Act>>,
}

/// Walks every sequence of `depth` acts from `state`, once per shape and depth left.
fn walk(state: &State, depth: usize, path: &mut Vec<Act>, walked: &mut Walked) {
    if depth == 0 {
        return;
    }
    let key = state.shape_key();
    let d = depth as u8;
    if walked.seen.get(&key).is_some_and(|left| *left >= d) {
        return;
    }
    walked.seen.insert(key, d);
    for act in state.acts() {
        let mut next = state.clone();
        next.act(&act);
        path.push(act);
        match next.check() {
            Err(broken) => {
                let shortest = walked.broken.entry(broken).or_insert_with(|| path.clone());
                if path.len() < shortest.len() {
                    *shortest = path.clone();
                }
            }
            Ok(()) => walk(&next, depth - 1, path, walked),
        }
        path.pop();
    }
}

/// The dean and a tutor open.
fn open() -> State {
    let dean = session("t5", Role::Dean, "2026-11-24T08:00:00Z");
    let lesson = tutor("t1", "2026-11-24T16:00:00Z");
    let said = vec![
        message("m1", &dean, Kind::Say, "2026-11-24T08:05:00Z"),
        message("m2", &lesson, Kind::Say, "2026-11-24T16:50:00Z"),
    ];
    State::new(vec![dean, lesson], said)
}

/// As `open`, with a draft for each: the dean's put aside, the tutor's in the box.
fn with_drafts() -> State {
    let mut state = open();
    state.act(&Act::GoTo {
        id: "t5".into(),
        takes: false,
    });
    state.put(false);
    state.act(&Act::GoTo {
        id: "t1".into(),
        takes: false,
    });
    state.put(false);
    state
}

/// Walks every sequence of `DEPTH` acts from `start`.
fn walk_from(start: State) {
    start.check().unwrap();
    let mut walked = Walked::default();
    walk(&start, DEPTH, &mut vec![], &mut walked);
    let mut broken: Vec<_> = walked.broken.into_iter().collect();
    broken.sort_by_key(|(_, path)| path.len());
    let broken: Vec<String> = broken
        .iter()
        .map(|(rule, path)| format!("{rule}\n    after {path:?}"))
        .collect();
    assert!(broken.is_empty(), "\n{}", broken.join("\n"));
    assert!(walked.seen.len() > 100, "{} states", walked.seen.len());
}

/// How many acts each walk takes.
const DEPTH: usize = 6;

#[test]
fn the_dean_and_a_tutor_open_with_nothing_written() {
    walk_from(open());
}

#[test]
fn the_dean_and_a_tutor_open_with_a_draft_each() {
    walk_from(with_drafts());
}

#[test]
fn a_tutor_open_that_has_said_nothing() {
    let mut state = open();
    state.sessions.clear();
    state.act(&Act::QuietOpens);
    walk_from(state);
}

#[test]
fn the_dean_open_and_an_exam_under_way() {
    let mut state = open();
    state.sessions.retain(|s| s.role == Role::Dean);
    let mut exam = session("t2", Role::Examiner, "2026-11-24T17:00:00Z");
    exam.examining = Some(true);
    state.sessions.push(exam);
    walk_from(state);
}

#[test]
fn nobody_open() {
    let mut state = open();
    state.sessions.clear();
    walk_from(state);
}

#[test]
fn a_lesson_just_ended_with_a_draft_for_it_in_the_box() {
    let mut state = with_drafts();
    state.act(&Act::Closes("t1".into()));
    assert!(state.place.stay.is_some());
    walk_from(state);
}
