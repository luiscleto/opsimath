//! The terminal multiplexer that runs agent sessions, behind one small interface.

pub mod herdr;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;

use crate::clock::Time;
use crate::session;

/// What the person needs installed for opsi to start and see sessions.
pub const MISSING: &str = "hc is not on PATH";

/// A session to start.
pub struct NewSession<'a> {
    /// Unique among the host's live sessions.
    pub name: &'a str,
    /// The vault's root. A host may keep bookkeeping of its own under `.opsimath/` there.
    pub cwd: &'a Path,
    pub argv: &'a [String],
    /// The learner works with it, so the host puts it where they can reach it.
    pub learner_facing: bool,
    /// Bring it to the front once it starts. False when the learner talks to sessions
    /// through a surface, which a new session must not take them away from.
    pub to_front: bool,
    pub title: &'a str,
}

/// Where a started session went, for the line that says so.
#[derive(Debug, PartialEq)]
pub enum Opened {
    /// In a new tab of the learner's window, brought to the front.
    Tab,
    /// In a new tab of the learner's window, left behind the one they are in.
    TabBehind,
    /// In a new tab of the learner's window, which could not be brought to the front.
    TabUnshown,
    /// Running unseen; this command opens it.
    Attach(String),
    /// Running unseen; the learner reaches it through the channel.
    Channel,
    /// Running unseen, with nobody to open it.
    Background,
}

/// How a send ended, when nothing went wrong.
#[derive(Debug, PartialEq)]
pub enum Sent {
    Delivered,
    /// The host still held it at the deadline, as hc does while the session's terminal has
    /// unsent text, for as long as given, which is nothing when the deadline passed before the
    /// host was asked. It was called off, and nothing was typed.
    Held(std::time::Duration),
    /// The id names another terminal than the one the text was for. Nothing was typed.
    Replaced,
}

/// Where the host will open a session, found before it starts. Only the host reads it.
pub struct Place(pub Option<String>);

/// What `show` did.
#[derive(Debug, PartialEq)]
pub enum Showed {
    Front,
    /// The host has no place to show it.
    Nowhere,
    /// The terminal under its id is gone or is another one. Nothing was shown.
    Gone,
}

pub struct Started {
    pub id: String,
    /// What tells this terminal from a later one given the same id, as `instance` gives it.
    pub instance: Option<String>,
    /// The host's own word for where it put the session, which `present` reads back.
    pub place: Option<String>,
}

/// A live session as the host lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub id: String,
    pub name: Option<String>,
    /// Like `working` or `idle`, when the host knows.
    pub status: Option<String>,
    /// Where the host shows it, like `learning / 2`, when it knows.
    pub place: Option<String>,
    /// What tells this terminal from a later one the host gives the same id, as text opsi
    /// only compares. None when the host cannot tell them apart.
    pub instance: Option<String>,
    /// The folder the host opened the terminal in, when it says.
    pub cwd: Option<PathBuf>,
    /// When the host made the terminal, when it says.
    pub made: Option<Time>,
}

/// A session's terminal as opsi registered it. A host gives a closed terminal's id to later
/// ones, so the id alone does not say that a terminal is this one.
#[derive(Debug, Clone, Copy)]
pub struct Registered<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// What the host said of the terminal when it was registered, if anything.
    pub instance: Option<&'a str>,
}

impl Registered<'_> {
    /// Whether the live `terminal` is this one: under its id, and with its instance where
    /// both sides state one. A terminal the learner renamed is still the session, so the
    /// name is compared only where either side has no instance. A terminal the host lists
    /// without a name goes by its id, as a role claimed in it was registered. Every question
    /// of whether a registered session is live, is the caller, or may be sent to, shown or
    /// closed, comes down to this.
    pub fn holds(&self, terminal: &Live) -> bool {
        if terminal.id != self.id {
            return false;
        }
        match (self.instance, terminal.instance.as_deref()) {
            (Some(registered), Some(live)) => registered == live,
            _ => terminal.name.as_deref().unwrap_or(&terminal.id) == self.name,
        }
    }

    /// The live terminal that is this one, if any.
    pub fn in_list<'l>(&self, live: &'l [Live]) -> Option<&'l Live> {
        live.iter().find(|terminal| self.holds(terminal))
    }
}

pub trait Host {
    /// A short stable name, recorded with each session so entries of another host are
    /// left alone.
    fn name(&self) -> &'static str;
    /// The command `start` would run at `place`, for dry runs.
    fn command(&self, session: &NewSession, place: &Place) -> Vec<String>;
    /// Where `start` will open a session in the vault at `cwd`. One the learner works with
    /// goes where they can reach it: started from outside any session, as from a surface,
    /// where `beside`, the vault's live sessions in the order to ask about them, are.
    /// Finding it may take a while, so it is done before the sends lock is taken.
    fn place(&self, cwd: &Path, learner_facing: bool, beside: &[String]) -> Place;
    /// Opens the session's terminal at `place`, and nothing that only concerns how it is
    /// shown, so that it can be registered at once. Within a time limit.
    fn start(&self, session: &NewSession, place: &Place) -> Result<Started>;
    /// Shows a session `start` opened, once it is registered: names its tab and brings it to
    /// the front, as the session asks. This may wait for the learner's window.
    fn present(&self, session: &NewSession, started: &Started) -> Opened;
    /// Every live session, within a time limit. An answer the host cannot vouch for is an
    /// error, never an empty list.
    fn live(&self) -> Result<Vec<Live>>;
    /// Ends the session's terminal, if a last look finds the terminal under its id live and
    /// still the one registered, within a time limit. False when it is not, or is gone:
    /// nothing was closed.
    fn close(&self, session: Registered) -> Result<bool>;
    /// Brings the session to the front, with the keyboard in it, even when it shares the
    /// learner's tab, if a last look finds it live and still the one registered.
    fn show(&self, session: Registered) -> Result<Showed>;
    /// The command that puts a terminal on the session, for a terminal emulator to run where
    /// the host has no window to show it in.
    fn attach(&self, id: &str) -> Vec<String>;
    /// Types the text into the session as one message and submits it, by the deadline or not
    /// at all, even if this process dies first, and returns by the deadline. `seen` is the
    /// status the caller saw; where the host can, it types nothing if the session has left
    /// it since. It types nothing into a terminal that a last look does not find live and
    /// still the one registered. An error means nothing was typed.
    fn send(&self, to: Registered, text: &str, seen: &str, deadline: Instant) -> Result<Sent>;
    /// The terminal this process runs in. An error when the host cannot describe it, or its
    /// word for it is plainly wrong, so no command acts as another session or as none.
    fn current(&self) -> Result<Option<Live>>;
}

/// The host on this machine, if there is one.
pub fn find() -> Option<Box<dyn Host>> {
    if session::on_path(herdr::PROGRAM) {
        return Some(Box::new(herdr::Herdr));
    }
    None
}

#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;
    use std::time::Instant;

    use anyhow::{Result, bail};

    use super::{Host, Live, NewSession, Opened, Place, Registered, Sent, Showed, Started};

    /// A host that keeps its sessions in memory.
    pub struct FakeHost {
        pub live: RefCell<Vec<Live>>,
        pub current: Option<String>,
        /// `live` fails, as when the multiplexer is not running.
        pub down: bool,
        /// What `show` answers.
        pub shows: bool,
        /// What `send` delivered, as (id, text).
        pub sent: RefCell<Vec<(String, String)>>,
        /// `send` holds every text until the deadline, as for a draft.
        pub holds: bool,
        /// `send` fails, after moving this file to `<file>.aside` and putting a folder in
        /// its place, so that the next write to it fails too.
        pub breaks: Option<std::path::PathBuf>,
        /// `send` and `close` first give their terminal this instance, as when the host
        /// replaces the terminal between the caller's last look and the act.
        pub replaces: Option<String>,
        /// How long the last look before `send`, `close` and `show` takes.
        pub looks_for: std::time::Duration,
        /// `close` fails, as when the kill does.
        pub close_fails: bool,
        /// The calls made of `start`, `live`, `close`, `show` and `send`, in order.
        pub calls: RefCell<Vec<&'static str>>,
    }

    /// The longest these calls, as `FakeHost` records them, may take with herdr-core.
    pub fn on_herdr(calls: &[&str]) -> std::time::Duration {
        use super::herdr::{CLOSE, LIST, RUN};
        calls
            .iter()
            .map(|call| match *call {
                "start" => RUN,
                "close" => CLOSE,
                "live" => LIST,
                other => panic!("{other} is not a call made under the sends lock"),
            })
            .sum()
    }

    impl FakeHost {
        pub fn new(ids: &[&str], current: Option<&str>) -> FakeHost {
            let mut live = Vec::new();
            for id in ids {
                live.push(Live {
                    id: id.to_string(),
                    name: Some(format!("name-{id}")),
                    status: None,
                    place: None,
                    instance: None,
                    cwd: None,
                    made: None,
                });
            }
            FakeHost {
                live: RefCell::new(live),
                current: current.map(str::to_string),
                down: false,
                shows: true,
                sent: RefCell::new(Vec::new()),
                holds: false,
                breaks: None,
                replaces: None,
                looks_for: std::time::Duration::ZERO,
                close_fails: false,
                calls: RefCell::new(Vec::new()),
            }
        }

        /// Gives terminal `id` this instance.
        pub fn set_instance(&self, id: &str, instance: &str) {
            for live in self.live.borrow_mut().iter_mut() {
                if live.id == id {
                    live.instance = Some(instance.to_string());
                }
            }
        }

        /// The terminal under `to`'s id, after any replacement, if it is `to`'s.
        fn last_look(&self, to: Registered) -> bool {
            std::thread::sleep(self.looks_for);
            if let Some(replacement) = &self.replaces {
                self.set_instance(to.id, replacement);
            }
            to.in_list(&self.live.borrow()).is_some()
        }
    }

    impl Host for FakeHost {
        fn name(&self) -> &'static str {
            "fake"
        }

        fn command(&self, session: &NewSession, _place: &Place) -> Vec<String> {
            let mut command = vec!["fake".to_string(), session.name.to_string()];
            command.extend(session.argv.iter().cloned());
            command
        }

        fn place(&self, _cwd: &std::path::Path, _learner: bool, _beside: &[String]) -> Place {
            Place(None)
        }

        fn start(&self, session: &NewSession, _place: &Place) -> Result<Started> {
            self.calls.borrow_mut().push("start");
            let id = format!("f{}", self.live.borrow().len() + 1);
            self.live.borrow_mut().push(Live {
                id: id.clone(),
                name: Some(session.name.to_string()),
                status: None,
                place: None,
                instance: None,
                cwd: Some(session.cwd.to_path_buf()),
                made: None,
            });
            Ok(Started {
                id,
                instance: None,
                place: None,
            })
        }

        fn present(&self, _session: &NewSession, _started: &Started) -> Opened {
            Opened::Background
        }

        fn live(&self) -> Result<Vec<Live>> {
            self.calls.borrow_mut().push("live");
            if self.down {
                bail!("the fake host is down");
            }
            Ok(self.live.borrow().clone())
        }

        fn close(&self, session: Registered) -> Result<bool> {
            self.calls.borrow_mut().push("close");
            if !self.last_look(session) {
                return Ok(false);
            }
            if self.close_fails {
                bail!("the fake host could not close {}", session.id);
            }
            self.live.borrow_mut().retain(|live| live.id != session.id);
            Ok(true)
        }

        fn show(&self, session: Registered) -> Result<Showed> {
            self.calls.borrow_mut().push("show");
            if !self.last_look(session) {
                return Ok(Showed::Gone);
            }
            Ok(if self.shows {
                Showed::Front
            } else {
                Showed::Nowhere
            })
        }

        fn attach(&self, id: &str) -> Vec<String> {
            vec!["fake".to_string(), "attach".to_string(), id.to_string()]
        }

        fn send(&self, to: Registered, text: &str, seen: &str, deadline: Instant) -> Result<Sent> {
            self.calls.borrow_mut().push("send");
            if !self.last_look(to) {
                return Ok(Sent::Replaced);
            }
            let id = to.id;
            let live = self.live.borrow();
            let Some(session) = live.iter().find(|live| live.id == id) else {
                bail!("no session {id}");
            };
            if session.status.as_deref() != Some(seen) {
                bail!("{id} is no longer {seen}");
            }
            if let Some(file) = &self.breaks {
                let mut aside = file.clone().into_os_string();
                aside.push(".aside");
                std::fs::rename(file, aside)?;
                std::fs::create_dir(file)?;
                bail!("the fake host broke {}", file.display());
            }
            if self.holds {
                let held = deadline.saturating_duration_since(Instant::now());
                std::thread::sleep(held);
                return Ok(Sent::Held(held));
            }
            self.sent
                .borrow_mut()
                .push((id.to_string(), text.to_string()));
            Ok(Sent::Delivered)
        }

        fn current(&self) -> Result<Option<Live>> {
            let Some(id) = &self.current else {
                return Ok(None);
            };
            let listed = self
                .live
                .borrow()
                .iter()
                .find(|live| live.id == *id)
                .cloned();
            Ok(Some(listed.unwrap_or(Live {
                id: id.clone(),
                name: None,
                status: None,
                place: None,
                instance: None,
                cwd: None,
                made: None,
            })))
        }
    }
}
