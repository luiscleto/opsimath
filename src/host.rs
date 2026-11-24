//! The terminal multiplexer that runs agent sessions, behind one small interface.

pub mod herdr;

use std::path::Path;
use std::time::Instant;

use anyhow::Result;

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
    /// The vault's live sessions, newest first. Started from outside any session, as from a
    /// surface, the new session goes where these are.
    pub beside: &'a [String],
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
    /// Running unseen, with nobody to open it.
    Background,
}

/// How a send ended, when nothing went wrong.
#[derive(Debug, PartialEq)]
pub enum Sent {
    Delivered,
    /// The host still held it at the deadline, as hc does while the session's terminal has
    /// unsent text. It was called off, and nothing was typed.
    Held,
}

pub struct Started {
    pub id: String,
    pub opened: Opened,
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
}

pub trait Host {
    /// A short stable name, recorded with each session so entries of another host are
    /// left alone.
    fn name(&self) -> &'static str;
    /// The command `start` would run, for dry runs.
    fn command(&self, session: &NewSession) -> Vec<String>;
    fn start(&self, session: &NewSession) -> Result<Started>;
    /// Every live session. An answer the host cannot vouch for is an error, never an
    /// empty list.
    fn live(&self) -> Result<Vec<Live>>;
    fn close(&self, id: &str) -> Result<()>;
    /// Brings the session to the front, with the keyboard in it, even when it shares the
    /// learner's tab. False when the host has no place to show it.
    fn show(&self, id: &str) -> Result<bool>;
    /// The command that puts a terminal on the session, for a terminal emulator to run where
    /// the host has no window to show it in.
    fn attach(&self, id: &str) -> Vec<String>;
    /// Types the text into the session as one message and submits it, by the deadline or not
    /// at all, even if this process dies first. `seen` is the status the caller saw; where
    /// the host can, it types nothing if the session has left it since. An error means
    /// nothing was typed.
    fn send(&self, id: &str, text: &str, seen: &str, deadline: Instant) -> Result<Sent>;
    /// The session this process runs in. An error when the host's word for it is plainly
    /// wrong, so no command acts as another session.
    fn current(&self) -> Result<Option<String>>;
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

    use super::{Host, Live, NewSession, Opened, Sent, Started};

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
            }
        }
    }

    impl Host for FakeHost {
        fn name(&self) -> &'static str {
            "fake"
        }

        fn command(&self, session: &NewSession) -> Vec<String> {
            let mut command = vec!["fake".to_string(), session.name.to_string()];
            command.extend(session.argv.iter().cloned());
            command
        }

        fn start(&self, session: &NewSession) -> Result<Started> {
            let id = format!("f{}", self.live.borrow().len() + 1);
            self.live.borrow_mut().push(Live {
                id: id.clone(),
                name: Some(session.name.to_string()),
                status: None,
                place: None,
            });
            Ok(Started {
                id,
                opened: Opened::Background,
            })
        }

        fn live(&self) -> Result<Vec<Live>> {
            if self.down {
                bail!("the fake host is down");
            }
            Ok(self.live.borrow().clone())
        }

        fn close(&self, id: &str) -> Result<()> {
            self.live.borrow_mut().retain(|live| live.id != id);
            Ok(())
        }

        fn show(&self, _id: &str) -> Result<bool> {
            Ok(self.shows)
        }

        fn attach(&self, id: &str) -> Vec<String> {
            vec!["fake".to_string(), "attach".to_string(), id.to_string()]
        }

        fn send(&self, id: &str, text: &str, seen: &str, deadline: Instant) -> Result<Sent> {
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
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                return Ok(Sent::Held);
            }
            self.sent
                .borrow_mut()
                .push((id.to_string(), text.to_string()));
            Ok(Sent::Delivered)
        }

        fn current(&self) -> Result<Option<String>> {
            Ok(self.current.clone())
        }
    }
}
