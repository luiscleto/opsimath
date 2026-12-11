//! Runs the `opsi` binary. Every call blocks, so the window runs them on GPUI's
//! background executor.

use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;

use crate::views::{
    CheckRun, Config, Delivery, Focused, Init, Lab, LogEntry, MapTopic, Message, PastRun, Reading,
    Session, Source, Started, Time, Today, parse,
};

/// How long `opsi reply` and `opsi tell` wait for a working session to stop.
const SEND_WAIT_SECONDS: &str = "30";

/// How long a call may take before it is stopped, so a hung session host never leaves a
/// button waiting for good. A send waits for its session first; a start opens one.
const READ_LIMIT: Duration = Duration::from_secs(20);
const SEND_LIMIT: Duration = Duration::from_secs(60);
const START_LIMIT: Duration = Duration::from_secs(90);
/// How long the end of opsi's output is waited for once opsi has ended.
const AFTER_EXIT: Duration = Duration::from_millis(500);
/// A lab's check builds and runs its tests, which can take minutes.
const CHECK_LIMIT: Duration = Duration::from_secs(10 * 60);

/// Why a message was not sent through an opsi that cannot name the run it is for.
pub const TOO_OLD: &str = "the opsimath command (opsi) is too old to send this \
message safely; update it, then send it again";

/// What a send is: an answer to a question, or words for one run of a session.
#[derive(Clone, Copy)]
pub enum To<'a> {
    Question(&'a str),
    /// The session by its id, and the run by its start: opsi gives a later run under the
    /// same id nothing meant for this one.
    Run {
        session: &'a str,
        run: Time,
    },
}

const INSTALL: &str = "The opsimath command (opsi) is not installed. Install it with: cargo install --locked --git https://github.com/luiscleto/opsimath";

/// Ends a running check. The window asks, and the check ends in the background, its
/// checker asked to stop first; a window or an app going away ends it at once.
#[derive(Debug, Default)]
pub struct Stop {
    // One lock over both, so a stop asked for while the check starts either finds its
    // group or is found by the start.
    state: Mutex<Stopping>,
}

#[derive(Debug, Default)]
struct Stopping {
    asked: bool,
    at_once: bool,
    /// The check's process group while it runs; 0 before and after.
    group: u32,
}

impl Stop {
    pub fn ask(&self) {
        self.state().asked = true;
    }

    pub fn asked(&self) -> bool {
        self.state().asked
    }

    /// Ends the check and everything it started now, without waiting for them.
    pub fn end_now(&self) {
        let mut state = self.state();
        state.asked = true;
        state.at_once = true;
        if state.group != 0 {
            signal_group(state.group, "-KILL");
        }
    }

    /// Keeps the group of the check just started, and ends it the way it was asked to
    /// end if a stop came before its group was known.
    fn begin(&self, child: &mut Child) -> Result<()> {
        let (asked, at_once) = {
            let mut state = self.state();
            state.group = child.id();
            (state.asked, state.at_once)
        };
        if !asked {
            return Ok(());
        }
        if at_once {
            signal_group(child.id(), "-KILL");
        }
        end(child, !at_once);
        self.forget();
        bail!(STOPPED);
    }

    fn forget(&self) {
        self.state().group = 0;
    }

    fn state(&self) -> MutexGuard<'_, Stopping> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Clone)]
pub struct Opsi {
    /// None runs opsi outside any vault, as first open does before there is one.
    vault: Option<PathBuf>,
    program: PathBuf,
}

/// What `opsi` printed, and whether it exited 0.
struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Ran {
    /// Nothing, or opsi's reason when it exited with an error.
    fn succeeded(&self) -> Result<()> {
        if !self.ok {
            bail!("{}", first_line(&self.stderr));
        }
        Ok(())
    }

    /// The JSON answer it printed. One that printed none and failed gives opsi's reason.
    fn answer<T: DeserializeOwned>(&self, what: &str) -> Result<T> {
        match parse::<T>(what, &self.stdout) {
            Ok(answer) => Ok(answer),
            Err(_) if !self.ok => bail!("{}", first_line(&self.stderr)),
            Err(error) => Err(error),
        }
    }
}

impl Opsi {
    pub fn new(vault: PathBuf) -> Opsi {
        Opsi {
            vault: Some(vault),
            program: PathBuf::from("opsi"),
        }
    }

    /// opsi outside any vault.
    pub fn outside() -> Opsi {
        Opsi {
            vault: None,
            program: PathBuf::from("opsi"),
        }
    }

    #[cfg(test)]
    pub fn outside_with_program(program: PathBuf) -> Opsi {
        Opsi {
            vault: None,
            program,
        }
    }

    #[cfg(test)]
    pub fn with_program(vault: PathBuf, program: PathBuf) -> Opsi {
        Opsi {
            vault: Some(vault),
            program,
        }
    }

    pub fn vault(&self) -> Option<&Path> {
        self.vault.as_deref()
    }

    fn run<S: AsRef<OsStr>>(&self, args: &[S]) -> Result<Ran> {
        self.run_with(args, None, READ_LIMIT)
    }

    /// The command that runs opsi with `args`: in the vault, or outside any, and never
    /// with the variables of a session the app was started from. A word from data, such
    /// as a lesson or a session's id, goes after `--`, so it is never read as an option.
    // The app is not an agent session. A variable inherited from a terminal it was
    // launched in would make opsi treat that terminal as the caller, and `opsi start`
    // closes its caller.
    fn command<S: AsRef<OsStr>>(&self, args: &[S]) -> Command {
        let mut command = Command::new(&self.program);
        match &self.vault {
            // Joined to its flag, so a folder whose name starts with `-` is still the
            // folder.
            Some(vault) => {
                let mut flag = std::ffi::OsString::from("--vault=");
                flag.push(vault);
                command.arg(flag)
            }
            // Outside a vault, a working directory inside one must not choose it.
            None => command.current_dir(std::env::temp_dir()),
        };
        command
            .args(args)
            .env_remove("HC_TERMINAL_ID")
            .env_remove("OPSI_SESSION")
            .env_remove("OPSI_ROLE")
            .env_remove("OPSI_VAULT");
        command
    }

    /// Runs opsi, writing `input` to it when given, and stops it after `limit`. A message
    /// goes on its input rather than as an argument, which the system caps in length.
    fn run_with<S: AsRef<OsStr>>(
        &self,
        args: &[S],
        input: Option<&str>,
        limit: Duration,
    ) -> Result<Ran> {
        self.run_until(self.command(args), input, limit, None)
    }

    /// Runs `command` as `run_with` does. With `stop`, opsi and all it started end as
    /// soon as `stop` is set, and at the deadline: a checker leaves processes of its own.
    fn run_until(
        &self,
        mut command: Command,
        input: Option<&str>,
        limit: Duration,
        stop: Option<&Stop>,
    ) -> Result<Ran> {
        if stop.is_some() {
            own_group(&mut command);
        }
        if stop.is_some_and(Stop::asked) {
            bail!(STOPPED);
        }
        let mut child = command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => anyhow!(INSTALL),
                _ => anyhow!("could not run opsimath: {error}"),
            })?;
        if let Some(stop) = stop {
            stop.begin(&mut child)?;
        }
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            let input = input.to_string();
            // opsi may stop before reading it all, such as on a refusal; what it prints
            // says why.
            std::thread::spawn(move || {
                let _ = stdin.write_all(input.as_bytes());
            });
        }
        // Read on threads of their own: a program opsi started may keep the pipes open
        // after opsi is stopped, and waiting for them would wait for it.
        let (out, err) = (
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(Mutex::new(Vec::new())),
        );
        let (ended, all_read) = std::sync::mpsc::channel();
        read_into(stdout, out.clone(), ended.clone());
        read_into(stderr, err.clone(), ended);
        let deadline = Instant::now() + limit;
        // Once the child is reaped its id may name another process, so the Stop forgets
        // it first.
        let forget = || {
            if let Some(stop) = stop {
                stop.forget();
            }
        };
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    forget();
                    break status;
                }
                Ok(None) if stop.is_some_and(Stop::asked) => {
                    end(&mut child, true);
                    forget();
                    bail!(STOPPED);
                }
                Ok(None) if Instant::now() >= deadline => {
                    end(&mut child, stop.is_some());
                    forget();
                    bail!(
                        "opsimath did not answer within {} and was stopped",
                        how_long(limit)
                    );
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(error) => {
                    forget();
                    bail!("could not run opsimath: {error}");
                }
            }
        };
        // opsi has ended, so all it printed is in the pipes: what is still unread is read
        // at once, even at its limit, and a program it started that keeps them open is
        // not waited for.
        let until = Instant::now() + AFTER_EXIT;
        for _ in 0..2 {
            let left = until.saturating_duration_since(Instant::now());
            if all_read.recv_timeout(left).is_err() {
                break;
            }
        }
        let text = |read: &Mutex<Vec<u8>>| {
            let read = read.lock().unwrap_or_else(PoisonError::into_inner);
            String::from_utf8_lossy(&read).into_owned()
        };
        Ok(Ran {
            ok: status.success(),
            stdout: text(&out),
            stderr: text(&err),
        })
    }

    /// A `--json` view: `command` and its options, then `words` from data after `--`.
    fn view<T: DeserializeOwned>(&self, command: &[&str], words: &[&str]) -> Result<T> {
        let ran = self.run(&with_words(&[command, &["--json"]].concat(), words))?;
        ran.succeeded()?;
        parse(command[0], &ran.stdout)
    }

    pub fn today(&self) -> Result<Today> {
        self.view(&["today"], &[])
    }

    pub fn set_minutes(&self, minutes: u32) -> Result<Today> {
        self.view(&["today", "--minutes", &minutes.to_string()], &[])
    }

    pub fn sessions(&self) -> Result<Vec<Session>> {
        self.view(&["sessions"], &[])
    }

    /// The newest runs, `count` of them, closed ones too, with what each graded.
    pub fn past(&self, count: usize) -> Result<Vec<PastRun>> {
        self.view(&["sessions", "--past", "-n", &count.to_string()], &[])
    }

    /// Keeps a subject out of the learner's days: `until` is `--today`, `--until DAY`, or
    /// nothing, for until it is resumed.
    pub fn hold(&self, topic: &str, until: &[String]) -> Result<()> {
        let mut args = vec!["topic", "hold"];
        args.extend(until.iter().map(String::as_str));
        self.change(&with_words(&args, &[topic]))
    }

    pub fn resume(&self, topic: &str) -> Result<()> {
        self.change(&with_words(&["topic", "resume"], &[topic]))
    }

    fn change<S: AsRef<OsStr>>(&self, args: &[S]) -> Result<()> {
        self.run(args)?.succeeded()
    }

    /// Each role's command, the known agents and the session host; outside a vault, the
    /// agents and the host alone.
    pub fn config(&self) -> Result<Config> {
        self.view(&["config", "show"], &[])
    }

    /// Makes a vault with `opsi init`, given all its arguments.
    pub fn init(&self, args: &[String]) -> Result<Init> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ran = self.run(&args)?;
        ran.succeeded()?;
        parse("init", &ran.stdout)
    }

    /// Runs one `opsi config` change, such as `config role examiner --agent codex`.
    pub fn configure(&self, args: &[String]) -> Result<()> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.change(&args)
    }

    pub fn channel_on(&self) -> Result<()> {
        self.change(&["config", "channel", "on", "--json"])
    }

    pub fn messages(&self) -> Result<Vec<Message>> {
        self.view(&["messages"], &[])
    }

    pub fn map(&self) -> Result<Vec<MapTopic>> {
        self.view(&["map"], &[])
    }

    /// The newest records, `count` of them, of one subject or all.
    pub fn log(&self, topic: Option<&str>, count: usize) -> Result<Vec<LogEntry>> {
        let count = count.to_string();
        let topic: Vec<&str> = topic.into_iter().collect();
        self.view(&["log", "-n", &count], &topic)
    }

    /// The sources listed for the lesson `topic/node`.
    pub fn reading(&self, key: &str) -> Result<Vec<Source>> {
        let (topic, node) = lesson(key)?;
        let sections: Vec<Reading> = self.view(&["resources"], &[topic, node])?;
        Ok(sections.into_iter().flat_map(|s| s.items).collect())
    }

    /// Asks the host to bring the session's window forward. opsi answers whether it did,
    /// and the command that attaches a terminal to the session, whichever way it went.
    pub fn focus(&self, session: &str) -> Result<Focused> {
        let ran = self.run(&with_words(&["sessions", "focus", "--json"], &[session]))?;
        ran.answer("sessions focus")
    }

    /// The lab of the lesson `topic/node`.
    pub fn lab(&self, key: &str) -> Result<Lab> {
        let (topic, node) = lesson(key)?;
        self.view(&["lab"], &[topic, node])
    }

    /// Runs the lesson's check with `opsi check --json`, which records it, or leaves it
    /// to the tutor, and keeps it for `opsi lab`. A failed check is no error; what opsi
    /// refused or could not do is, in its words. What comes back is opsi's notes and
    /// warnings about a check that ran. An opsi from before `check --json` is read from its
    /// text, and one that printed no JSON for a refusal from its error line.
    pub fn check(&self, key: &str, stop: Arc<Stop>) -> Result<Vec<String>> {
        let (topic, node) = lesson(key)?;
        let command = self.command(&with_words(&["check", "--json"], &[topic, node]));
        let ran = self.run_until(command, None, CHECK_LIMIT, Some(&stop))?;
        if let Ok(run) = parse::<CheckRun>("check", &ran.stdout) {
            if let Some(error) = run.error {
                bail!("{error}");
            }
            return Ok(run.notes.into_iter().chain(run.warnings).collect());
        }
        if ran.stdout.trim().is_empty() && ran.stderr.contains("unexpected argument '--json'") {
            // An opsi from before `check --json`: the checker has not run yet.
            let command = self.command(&with_words(&["check"], &[topic, node]));
            let ran = self.run_until(command, None, CHECK_LIMIT, Some(&stop))?;
            return checked(&ran.stdout, &ran.stderr).map(|()| Vec::new());
        }
        // A refusal before the checker ran prints no JSON, only opsi's error, last.
        let reason = last_error(&ran.stderr);
        bail!(
            "{}",
            reason.unwrap_or("the check stopped before it finished and gave no reason")
        )
    }

    pub fn start(&self, args: &[String]) -> Result<Started> {
        let owned = start_words(args);
        let full: Vec<&str> = owned.iter().map(String::as_str).collect();
        let ran = self.run_with(&full, None, START_LIMIT)?;
        ran.answer("start")
    }

    /// Answers a question, or tells one run of a session something unasked. An error when
    /// opsi could not run or is too old to name the run; `None` when it ran and gave no
    /// answer to read, and the message log then says what became of the text.
    pub fn send(&self, to: To, text: &str, files: &[PathBuf]) -> Result<Option<Delivery>> {
        let how = match to {
            To::Question(question) => ["reply", question],
            To::Run { session, .. } => ["tell", session],
        };
        let mut args: Vec<OsString> = [how[0], "--wait", SEND_WAIT_SECONDS]
            .into_iter()
            .map(OsString::from)
            .collect();
        // Joined to its flag, and never through text, so any file's name reaches opsi as
        // it is.
        for file in files {
            let mut flag = OsString::from("--attach=");
            flag.push(file);
            args.push(flag);
        }
        if let To::Run { run, .. } = to {
            args.push(OsString::from(format!("--run={}", run.to_rfc3339())));
        }
        args.extend(["--json", "--", how[1]].map(OsString::from));
        let ran = self.run_with(&args, Some(text), SEND_LIMIT)?;
        if let Ok(delivery) = parse::<Delivery>(how[0], &ran.stdout) {
            return Ok(Some(delivery));
        }
        // Without the run, a later session under the id could take the words, so there is
        // no second try without it.
        if ran.stderr.contains("unexpected argument '--run'") {
            bail!(TOO_OLD);
        }
        let reason = first_line(&ran.stderr);
        Ok((!ran.ok && !reason.is_empty()).then_some(Delivery {
            delivered: false,
            reason: Some(reason),
        }))
    }
}

/// `args`, then `--` and `words` when there are any: words from data, such as a lesson or
/// a session's id, after the end of opsi's options.
fn with_words<'a>(args: &[&'a str], words: &[&'a str]) -> Vec<&'a str> {
    let mut full = args.to_vec();
    if !words.is_empty() {
        full.push("--");
        full.extend(words);
    }
    full
}

/// Builds `opsi start --json` arguments, placing `--about=<node>` options before `--` so
/// positional role/topic/node arguments stay protected from flag parsing.
fn start_words(args: &[String]) -> Vec<String> {
    let mut full = vec!["start".to_string(), "--json".to_string()];
    let (positional, about) = match args.iter().position(|arg| arg == "--about") {
        Some(index) => (&args[..index], &args[index + 1..]),
        None => (args, &[][..]),
    };
    for node in about {
        full.push(format!("--about={node}"));
    }
    if !positional.is_empty() {
        full.push("--".to_string());
        full.extend(positional.iter().cloned());
    }
    full
}

/// The `topic` and `node` of a lesson's `topic/node` key.
fn lesson(key: &str) -> Result<(&str, &str)> {
    key.split_once('/')
        .ok_or_else(|| anyhow!("{key} names no lesson"))
}

/// What `Opsi::check` says when the learner stopped the check.
pub const STOPPED: &str = "The check was stopped before it finished. Nothing was recorded.";

/// opsi's last `error:` line, after whatever the checker printed on the same stream.
fn last_error(stderr: &str) -> Option<&str> {
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("error: "))
        .next_back()
        .map(str::trim)
}

/// Whether an `opsi check` without `--json` did all it set out to. The checker's output
/// comes on both of opsi's streams, so its own `error:` lines, such as a compiler's, say
/// nothing. opsi prints its verdict, "check passed" or "check failed (exit N)", once the
/// checker has ended, then the record's outcome. Without a verdict the checker did not
/// run to its end; without an outcome the record was refused. Either way opsi's reason is
/// the last `error:` line it printed.
fn checked(stdout: &str, stderr: &str) -> Result<()> {
    let lines: Vec<&str> = stdout.lines().map(str::trim).collect();
    let verdict = lines
        .iter()
        .rposition(|line| *line == "check passed" || is_failed(line));
    let recorded = verdict.is_some_and(|at| lines[at + 1..].iter().any(|line| !line.is_empty()));
    if recorded {
        return Ok(());
    }
    match (last_error(stderr), verdict) {
        (Some(reason), _) => bail!("{reason}"),
        (None, Some(_)) => bail!("the check ran but did not say whether it was recorded"),
        (None, None) => bail!("the check stopped before it finished and gave no reason"),
    }
}

/// opsi's line for a checker that failed: "check failed (exit 1)".
fn is_failed(line: &str) -> bool {
    line.strip_prefix("check failed (exit ")
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|code| code.parse::<i32>().is_ok())
}

/// A limit in words, such as "20 seconds" or "10 minutes".
fn how_long(limit: Duration) -> String {
    match limit.as_secs() {
        seconds if seconds >= 60 && seconds % 60 == 0 => format!("{} minutes", seconds / 60),
        seconds => format!("{seconds} seconds"),
    }
}

/// Starts the command as the head of a process group of its own, so everything it starts
/// can be ended with it.
#[cfg(unix)]
fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
}

#[cfg(not(unix))]
fn own_group(_: &mut Command) {}

/// Ends a child and, with `group`, every process in its group: asked to stop first, and
/// made to a moment later.
fn end(child: &mut Child, group: bool) {
    if group {
        signal_group(child.id(), "-TERM");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        signal_group(child.id(), "-KILL");
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Sends `signal`, such as `-TERM`, to every process in the group `group`.
#[cfg(unix)]
fn signal_group(group: u32, signal: &str) {
    let _ = Command::new("kill")
        .args([signal, "--", &format!("-{group}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Without process groups, only the child itself can be ended.
#[cfg(not(unix))]
fn signal_group(_: u32, _: &str) {}

/// Reads `pipe` to its end on a thread of its own into `read`, a piece at a time, so what
/// was read is there to take whenever the reading is given up, and says on `ended` when
/// it has read it all.
fn read_into(
    pipe: Option<impl std::io::Read + Send + 'static>,
    read: Arc<Mutex<Vec<u8>>>,
    ended: std::sync::mpsc::Sender<()>,
) {
    std::thread::spawn(move || {
        if let Some(mut pipe) = pipe {
            let mut piece = [0u8; 8192];
            loop {
                match pipe.read(&mut piece) {
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Ok(0) | Err(_) => break,
                    Ok(count) => read
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend_from_slice(&piece[..count]),
                }
            }
        }
        let _ = ended.send(());
    });
}

fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("").trim();
    line.strip_prefix("error: ").unwrap_or(line).to_string()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// Writes a program a test runs, through a child process, so this process never holds
    /// it open for writing. A program another test starts meanwhile would inherit that
    /// descriptor until it runs its own, and running this one then fails as "Text file
    /// busy".
    pub fn write_program(path: &Path, text: &str) {
        let status = Command::new("/bin/sh")
            .args([
                "-c",
                "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"",
                "sh",
                text,
            ])
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success(), "{} was not written", path.display());
    }

    /// A folder of its own, removed when the test is done, with a stand-in opsi that keeps
    /// its arguments and its input and prints `answer`.
    fn stand_in(name: &str, answer: &str) -> (Scratch, Opsi) {
        let dir = Scratch::new(&format!("app-{name}"));
        let script = dir.join("opsi");
        write_program(
            &script,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\ncat > '{0}/input'\nprintf '%s' '{answer}'\n",
                dir.display()
            ),
        );
        let opsi = Opsi::with_program(dir.to_path_buf(), script);
        (dir, opsi)
    }

    /// A tell to the run of `session` that began 2026-11-24 15:00.
    fn to(session: &str) -> To<'_> {
        let run = chrono::DateTime::parse_from_rfc3339("2026-11-24T15:00:00Z").unwrap();
        To::Run { session, run }
    }

    #[test]
    fn a_tell_names_its_run_and_an_opsi_without_the_flag_says_it_is_too_old() {
        let (dir, opsi) = stand_in("tell-run", r#"{"delivered": true}"#);
        assert!(opsi.send(to("t1"), "hi", &[]).unwrap().unwrap().delivered);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(
            args.ends_with("tell\n--wait\n30\n--run=2026-11-24T15:00:00+00:00\n--json\n--\nt1\n"),
            "{args}"
        );

        let (dir, old) = scripted(
            "tell-old",
            "echo ran >> \"$(dirname \"$0\")/runs\"; cat >/dev/null; \
             echo \"error: unexpected argument '--run' found\" >&2; exit 2",
        );
        let error = old.send(to("t1"), "hi", &[]).unwrap_err();
        assert_eq!(format!("{error:#}"), TOO_OLD);
        let runs = std::fs::read_to_string(dir.join("runs")).unwrap();
        assert_eq!(runs, "ran\n", "never sent again without naming the run");
    }

    #[test]
    fn a_message_goes_to_opsi_on_its_input_whatever_its_length() {
        let (dir, opsi) = stand_in("send", r#"{"delivered": true}"#);
        let text = format!("--not-a-flag {}", "x".repeat(200 * 1024));
        let outcome = opsi.send(To::Question("q1"), &text, &[]).unwrap().unwrap();
        assert!(outcome.delivered);
        assert_eq!(std::fs::read_to_string(dir.join("input")).unwrap(), text);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.starts_with(&format!("--vault={}\n", dir.display())));
        assert!(
            args.ends_with("reply\n--wait\n30\n--json\n--\nq1\n"),
            "{args}"
        );
        assert!(!args.contains("not-a-flag"));
    }

    #[test]
    #[cfg(unix)]
    fn a_file_whose_name_is_not_utf8_reaches_opsi_as_it_is() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let (dir, opsi) = scripted(
            "attach-bytes",
            "for arg in \"$@\"; do printf '%s\\n' \"$arg\"; done > \"$(dirname \"$0\")/args\"; \
             cat >/dev/null; echo '{\"delivered\": true}'",
        );
        let name = std::ffi::OsString::from_vec(b"/tmp/caf\xe9.png".to_vec());
        opsi.send(to("t1"), "", &[std::path::PathBuf::from(&name)])
            .unwrap();
        let args = std::fs::read(dir.join("args")).unwrap();
        let mut wanted = b"--attach=".to_vec();
        wanted.extend_from_slice(name.as_bytes());
        assert!(
            args.windows(wanted.len()).any(|w| w == wanted.as_slice()),
            "{}",
            String::from_utf8_lossy(&args)
        );
    }

    #[test]
    fn words_from_opsis_data_come_after_the_end_of_its_options() {
        let (dir, opsi) = scripted(
            "positional",
            "printf '%s\\n' \"$@\" >> \"$(dirname \"$0\")/args\"; echo '{}'",
        );
        let _ = opsi.lab("--no-record/-v");
        let _ = opsi.reading("rust/-x");
        let _ = opsi.log(Some("-n"), 5);
        let _ = opsi.hold("-go", &["--until".to_string(), "2026-12-01".to_string()]);
        let _ = opsi.resume("-go");
        let _ = opsi.start(&["tutor".to_string(), "--help".to_string()]);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        let calls = args
            .split(&format!("--vault={}\n", dir.display()))
            .collect::<Vec<_>>();
        let wanted = [
            "lab\n--json\n--\n--no-record\n-v\n",
            "resources\n--json\n--\nrust\n-x\n",
            "log\n-n\n5\n--json\n--\n-n\n",
            "topic\nhold\n--until\n2026-12-01\n--\n-go\n",
            "topic\nresume\n--\n-go\n",
            "start\n--json\n--\ntutor\n--help\n",
        ];
        assert_eq!(&calls[1..], wanted);
    }

    #[test]
    fn files_go_to_opsi_as_attach_arguments_and_may_come_alone() {
        let (dir, opsi) = stand_in("attach", r#"{"delivered": true}"#);
        let files = [std::path::PathBuf::from("/tmp/a b.png")];
        assert!(opsi.send(to("-t1"), "", &files).unwrap().unwrap().delivered);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(
            args.ends_with(
                "tell\n--wait\n30\n--attach=/tmp/a b.png\n--run=2026-11-24T15:00:00+00:00\n--json\n--\n-t1\n"
            ),
            "{args}"
        );
        assert_eq!(std::fs::read_to_string(dir.join("input")).unwrap(), "");
    }

    #[test]
    fn outside_a_vault_opsi_gets_no_vault_and_a_working_folder_of_its_own() {
        let (dir, _) = scripted(
            "outside",
            "printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"; pwd > \"$(dirname \"$0\")/cwd\"; \
             echo '{\"existed\":false,\"settings\":{\"agents\":[],\"host\":{\"present\":true}}}'",
        );
        let outside = Opsi::outside_with_program(dir.join("opsi"));
        let made = outside
            .init(&["init".to_string(), "--".to_string(), "/v".to_string()])
            .unwrap();
        assert!(!made.existed);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert_eq!(args, "init\n--\n/v\n", "no --vault");
        let cwd = std::fs::read_to_string(dir.join("cwd")).unwrap();
        assert_eq!(
            std::fs::canonicalize(cwd.trim()).unwrap(),
            std::fs::canonicalize(std::env::temp_dir()).unwrap(),
            "a vault the app was started in does not choose for it"
        );
    }

    #[test]
    fn opsi_never_takes_the_apps_caller_for_its_own() {
        let inside = Opsi::new(PathBuf::from("-v"));
        let command = inside.command(&["config", "show"]);
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--vault=-v", "config", "show"]);
        let removed: Vec<_> = command
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        for name in ["HC_TERMINAL_ID", "OPSI_SESSION", "OPSI_ROLE", "OPSI_VAULT"] {
            assert!(removed.contains(&name.to_string()), "{name}");
        }
        let outside = Opsi::outside().command(&["config", "show"]);
        assert_eq!(outside.get_args().collect::<Vec<_>>(), ["config", "show"]);
        assert_eq!(
            outside.get_current_dir(),
            Some(std::env::temp_dir().as_path())
        );
    }

    #[test]
    fn config_changes_say_why_in_opsis_words() {
        let (dir, opsi) = scripted(
            "configure",
            "printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"; \
             case \"$2\" in config) echo 'error: no known agent \"x\"' >&2; exit 1 ;; esac",
        );
        let error = opsi
            .configure(&["config".into(), "agent".into(), "--".into(), "x".into()])
            .unwrap_err();
        assert_eq!(format!("{error:#}"), "no known agent \"x\"");
        assert!(opsi.channel_on().is_err());
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.ends_with("config\nchannel\non\n--json\n"), "{args}");
    }

    #[test]
    fn an_opsi_that_hangs_is_stopped_and_says_so() {
        let (_dir, opsi) = scripted("hang", "exec sleep 30");
        let started = std::time::Instant::now();
        let error = opsi
            .run_with(&["today"], None, Duration::from_millis(300))
            .err()
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(format!("{error:#}").contains("did not answer"), "{error:#}");
    }

    #[test]
    fn what_opsi_printed_is_read_though_a_program_it_started_keeps_the_pipe() {
        let (dir, opsi) = scripted(
            "held-pipe",
            "printf '%s' 'printed'; sleep 20 & echo $! > \"$(dirname \"$0\")/held\"; exit 0",
        );
        let started = std::time::Instant::now();
        let ran = opsi.run_with(&["start"], None, START_LIMIT).unwrap();
        let took = started.elapsed();
        let held = std::fs::read_to_string(dir.join("held")).unwrap();
        let _ = Command::new("kill").arg(held.trim()).status();
        assert!(took < Duration::from_secs(5), "took {took:?}");
        assert_eq!(ran.stdout, "printed");
    }

    #[test]
    fn an_opsi_that_exits_about_its_limit_is_read_whole_or_did_not_answer() {
        // More than a pipe holds, so the last of it is still unread when opsi exits. Each
        // limit ends before, about or after its exit, as the machine's load has it; none
        // may read it short.
        let (_dir, opsi) = scripted(
            "at-limit",
            "sleep 0.05; head -c 300000 /dev/zero | tr '\\0' x; exit 0",
        );
        let whole = "x".repeat(300_000);
        for limit in (30..=150).step_by(5) {
            let limit = Duration::from_millis(limit);
            match opsi.run_with(&["start"], None, limit) {
                Ok(ran) => {
                    assert!(ran.ok, "{limit:?}: {}", ran.stderr);
                    assert!(ran.stdout == whole, "{limit:?}: {} read", ran.stdout.len());
                }
                Err(error) => assert!(
                    format!("{error:#}").contains("did not answer"),
                    "{limit:?}: {error:#}"
                ),
            }
        }
    }

    /// A pipe whose reads are interrupted by a signal before each piece.
    struct Interrupted {
        left: Vec<u8>,
        interrupt: bool,
    }

    impl std::io::Read for Interrupted {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            self.interrupt = !self.interrupt;
            if self.interrupt {
                return Err(ErrorKind::Interrupted.into());
            }
            let count = into.len().min(self.left.len()).min(3);
            into[..count].copy_from_slice(&self.left[..count]);
            self.left.drain(..count);
            Ok(count)
        }
    }

    #[test]
    fn a_read_interrupted_by_a_signal_goes_on() {
        let read = Arc::new(Mutex::new(Vec::new()));
        let (ended, all_read) = std::sync::mpsc::channel();
        let pipe = Interrupted {
            left: b"{\"id\": \"t9\"}".to_vec(),
            interrupt: false,
        };
        read_into(Some(pipe), read.clone(), ended);
        all_read.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(*read.lock().unwrap(), b"{\"id\": \"t9\"}");
    }

    #[test]
    fn an_opsi_that_cannot_run_says_so_instead_of_an_unconfirmed_send() {
        let missing = Opsi::with_program(PathBuf::from("."), PathBuf::from("/nonexistent/opsi"));
        let error = missing.send(to("t1"), "hello", &[]).unwrap_err();
        assert!(format!("{error:#}").contains("not installed"), "{error:#}");

        let (_dir, silent) = stand_in("silent", "");
        assert_eq!(
            silent.send(to("t1"), "hello", &[]).unwrap(),
            None,
            "it ran and said nothing: the log decides"
        );
    }

    #[test]
    fn errors_read_as_their_first_line_without_the_prefix() {
        assert_eq!(
            first_line("error: no vault here\n  hint: run opsi init\n"),
            "no vault here"
        );
        assert_eq!(first_line(""), "");
    }

    /// What `opsi check --json` printed for a check a tutor holds: the checker failed with
    /// 101, and its output, compiler errors and all, went to opsi's error stream.
    const HELD: &str = r#"{"node":"go/g3.1","ran":true,"exit":101,"passed":false,"recorded":false,
        "unrecorded":"tutor","tutor":"opsi-tutor-go","assisted":false,"outcome":null,"notes":[],
        "warnings":["could not keep the last check: disk full"],"error":null}"#;

    #[test]
    fn a_check_reads_opsis_json_and_a_failed_check_is_no_error() {
        let (dir, opsi) = scripted(
            "check",
            &format!(
                "printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"; \
                 echo '--- FAIL: TestMissingFile' >&2; echo 'error: could not compile' >&2; \
                 echo '{}'; exit 1",
                HELD.replace('\n', " ")
            ),
        );
        let stop = Arc::new(Stop::default());
        assert_eq!(
            opsi.check("go/g3.1", stop.clone()).unwrap(),
            ["could not keep the last check: disk full"]
        );
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.ends_with("check\n--json\n--\ngo\ng3.1\n"), "{args}");

        let (_dir, opsi) = scripted(
            "check-not-run",
            "echo '{\"node\":\"go/g3.1\",\"ran\":false,\"passed\":false,\"recorded\":false,\
             \"unrecorded\":\"could_not_run\",\"error\":\"the checker could not run\"}'; \
             exit 2",
        );
        let error = opsi.check("go/g3.1", stop.clone()).unwrap_err();
        assert_eq!(format!("{error:#}"), "the checker could not run");

        // An opsi whose `check --json` printed no JSON for a refusal.
        let (_dir, opsi) = scripted(
            "check-refused",
            "echo 'error: subject go has no lesson \"g9\"' >&2; exit 1",
        );
        let error = opsi.check("go/g9", stop).unwrap_err();
        assert_eq!(format!("{error:#}"), "subject go has no lesson \"g9\"");
    }

    #[test]
    fn only_opsis_json_says_how_a_check_went() {
        let stop = || Arc::new(Stop::default());
        let (_dir, opsi) = scripted(
            "check-mimic",
            "echo 'check passed' >&2; echo 'go/g3.1: level 2' >&2; \
             echo '{\"node\":\"go/g3.1\",\"ran\":true,\"exit\":1,\"passed\":false,\
             \"recorded\":true,\"notes\":[],\"warnings\":[],\"error\":null}'; exit 1",
        );
        assert_eq!(
            opsi.check("go/g3.1", stop()).unwrap(),
            Vec::<String>::new(),
            "a checker printing opsi's words changes nothing"
        );

        for (name, json, reason) in [
            (
                "check-signal",
                r#"{"node":"go/g3.1","ran":false,"exit":null,"passed":false,"recorded":false,"unrecorded":"could_not_run","error":"the checker was stopped by a signal"}"#,
                "the checker was stopped by a signal",
            ),
            (
                "check-refused-after",
                r#"{"node":"go/g3.1","ran":true,"exit":0,"passed":true,"recorded":false,"unrecorded":"refused","error":"the learner has not answered"}"#,
                "the learner has not answered",
            ),
        ] {
            let (_dir, opsi) = scripted(name, &format!("echo '{json}'; exit 2"));
            let error = opsi.check("go/g3.1", stop()).unwrap_err();
            assert_eq!(format!("{error:#}"), reason, "{name}");
        }
    }

    #[test]
    fn showing_a_session_reads_opsis_answer_whether_or_not_it_showed() {
        let (dir, opsi) = scripted(
            "focus",
            "printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"; \
             echo '{\"shown\":false,\"id\":\"t1\",\"name\":\"opsi-tutor-rust\",\
             \"reason\":\"the tutor is not open in a tab of your window, so it cannot be shown\",\
             \"attach\":[\"hc\",\"attach\",\"t1\"],\"later\":true}'; exit 1",
        );
        let focused = opsi.focus("t1").unwrap();
        assert!(!focused.shown);
        assert_eq!(focused.attach.unwrap(), ["hc", "attach", "t1"]);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(
            args.ends_with("sessions\nfocus\n--json\n--\nt1\n"),
            "{args}"
        );

        let (_dir, opsi) = scripted("focus-shown", "echo '{\"shown\":true,\"id\":\"t1\"}'");
        assert!(opsi.focus("t1").unwrap().shown);

        let (_dir, opsi) = scripted(
            "focus-old",
            "echo \"error: unrecognized subcommand 'focus'\" >&2; exit 2",
        );
        let error = opsi.focus("t1").unwrap_err();
        assert_eq!(format!("{error:#}"), "unrecognized subcommand 'focus'");
    }

    #[test]
    fn an_opsi_without_check_json_is_read_from_its_text() {
        let (dir, opsi) = scripted(
            "check-text",
            "for arg in \"$@\"; do [ \"$arg\" = --json ] && { \
               echo \"error: unexpected argument '--json' found\" >&2; exit 2; }; done; \
             echo run >> \"$(dirname \"$0\")/runs\"; \
             echo '--- FAIL: TestMissingFile'; echo 'error: could not compile' >&2; \
             echo 'check failed (exit 1)'; echo 'go/g3.1: level 0'; exit 1",
        );
        let checked = opsi.check("go/g3.1", Arc::new(Stop::default()));
        assert_eq!(checked.unwrap(), Vec::<String>::new());
        let runs = std::fs::read_to_string(dir.join("runs")).unwrap();
        assert_eq!(runs, "run\n", "the checker ran once");
    }

    #[test]
    fn opsis_reason_is_its_last_error_after_the_checkers_own() {
        let ok = |out: &str, err: &str| checked(out, err).map_err(|e| format!("{e:#}"));
        assert_eq!(
            ok("ok\ncheck passed\ngo/g3.1: level 2\n", "warning: x\n"),
            Ok(())
        );
        assert_eq!(
            ok("", "error: subject go has no lesson \"g9\"\n"),
            Err("subject go has no lesson \"g9\"".into()),
            "refused before the checker ran"
        );
        assert_eq!(
            ok(
                "",
                "error[E0308]: mismatched\nerror: the checker could not run: exited 127\n"
            ),
            Err("the checker could not run: exited 127".into())
        );
        assert_eq!(
            ok(
                "check failed (exit 101)\n",
                "error: could not compile `lab`\nerror: the learner's question is open\n"
            ),
            Err("the learner's question is open".into()),
            "ran, and the record was refused"
        );
        assert!(ok("check failed (exit 1)\n", "").is_err());
        assert!(ok("check failed (exit x)\ngo/g3.1: level 0\n", "").is_err());
        assert!(ok("", "").is_err());
    }

    /// Whether `pid` still runs. A process that has ended but whose parent has not reaped
    /// it, a zombie, has ended: where nothing reaps orphans it stays one, and `kill -0`
    /// still finds it.
    #[cfg(unix)]
    fn runs(pid: &str) -> bool {
        let out = Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&out.stdout);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }

    /// Whether `pid` ends within a little while: a signal to a group is delivered to each
    /// process in its own time, after the call that sent it returns.
    #[cfg(unix)]
    fn ends(pid: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while runs(pid) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// Runs a check whose stand-in starts `checker` and writes its pid, and has `stop`
    /// called on its Stop once the checker runs. Gives how long the check took to end,
    /// what it gave, and the checker's pid.
    #[cfg(unix)]
    fn stopped(name: &str, checker: &str, stop: fn(&Stop)) -> (Duration, String, String) {
        let (dir, opsi) = scripted(
            name,
            &format!(
                "{checker} & echo $! > \"$(dirname \"$0\")/checker.tmp\"; mv \"$(dirname \"$0\")/checker.tmp\" \"$(dirname \"$0\")/checker\"; wait"
            ),
        );
        let handle = Arc::new(Stop::default());
        let stopper = handle.clone();
        let pid_file = dir.join("checker");
        let waiter = pid_file.clone();
        let stopping = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !waiter.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            stop(&stopper);
        });
        let started = Instant::now();
        let result = opsi.check("go/g3.1", handle);
        let took = started.elapsed();
        stopping.join().unwrap();
        let pid = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .to_string();
        let said = match result {
            Ok(_) => "finished".to_string(),
            Err(error) => format!("{error:#}"),
        };
        (took, said, pid)
    }

    #[test]
    fn a_check_stopped_before_it_starts_never_starts() {
        let (dir, opsi) = scripted(
            "stopped-early",
            "echo ran > \"$(dirname \"$0\")/ran\"; sleep 30",
        );
        let stop = Arc::new(Stop::default());
        stop.ask();
        let error = opsi.check("go/g3.1", stop).unwrap_err();
        assert_eq!(format!("{error:#}"), STOPPED);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!dir.join("ran").exists(), "opsi was started");
    }

    #[test]
    #[cfg(unix)]
    fn a_stopped_check_ends_the_checker_opsi_started_too() {
        let (took, said, checker) = stopped("stopped-check", "sleep 30", Stop::ask);
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert_eq!(said, STOPPED);
        assert!(ends(&checker), "the checker {checker} still runs");
    }

    #[test]
    #[cfg(unix)]
    fn a_checker_that_ignores_the_request_to_stop_is_made_to() {
        let (took, said, checker) = stopped("stubborn-check", "trap '' TERM; sleep 30", Stop::ask);
        assert!(took >= Duration::from_secs(2), "asked first: {took:?}");
        assert!(took < Duration::from_secs(6), "{took:?}");
        assert_eq!(said, STOPPED);
        assert!(ends(&checker), "the checker {checker} still runs");
    }

    #[test]
    #[cfg(unix)]
    fn a_check_ended_at_once_leaves_no_checker_behind() {
        let (took, _, checker) = stopped("ended-check", "trap '' TERM; sleep 30", Stop::end_now);
        assert!(took < Duration::from_secs(2), "not asked first: {took:?}");
        assert!(ends(&checker), "the checker {checker} still runs");
    }

    #[test]
    #[cfg(unix)]
    fn a_check_ended_before_its_group_is_known_is_ended_at_once() {
        use std::io::BufRead as _;
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "trap '' TERM; echo ready; exec sleep 30"])
            .stdout(Stdio::piped());
        own_group(&mut command);
        let mut child = command.spawn().unwrap();
        let mut ready = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        let stop = Stop::default();
        stop.end_now();
        let started = Instant::now();
        let error = stop.begin(&mut child).unwrap_err();
        assert_eq!(format!("{error:#}"), STOPPED);
        let took = started.elapsed();
        assert!(took < Duration::from_secs(1), "not asked first: {took:?}");
        assert!(child.try_wait().unwrap().is_some(), "the check still runs");
    }

    #[test]
    fn a_limit_reads_in_minutes_when_it_is_whole_minutes() {
        assert_eq!(how_long(Duration::from_secs(20)), "20 seconds");
        assert_eq!(how_long(CHECK_LIMIT), "10 minutes");
    }

    /// A stand-in opsi that runs `body` as its script, in a folder of its own removed when
    /// the test is done.
    pub fn scripted(name: &str, body: &str) -> (Scratch, Opsi) {
        let dir = Scratch::new(&format!("app-{name}"));
        let script = dir.join("opsi");
        write_program(&script, &format!("#!/bin/sh\n{body}\n"));
        let opsi = Opsi::with_program(dir.to_path_buf(), script);
        (dir, opsi)
    }

    #[test]
    fn a_refusal_reads_from_opsis_answer_or_else_its_error() {
        let (_dir, opsi) = scripted(
            "refused",
            r#"cat >/dev/null; echo '{"delivered": false, "reason": "the tutor is still working"}'; exit 3"#,
        );
        let refused = opsi.send(to("t1"), "hello", &[]).unwrap().unwrap();
        assert!(!refused.delivered);
        assert_eq!(
            refused.reason.as_deref(),
            Some("the tutor is still working")
        );

        let (_dir, opsi) = scripted(
            "failed",
            "cat >/dev/null; echo 'error: no question m9\n  hint: opsi messages' >&2; exit 2",
        );
        let failed = opsi
            .send(To::Question("m9"), "hello", &[])
            .unwrap()
            .unwrap();
        assert!(!failed.delivered);
        assert_eq!(failed.reason.as_deref(), Some("no question m9"));
    }

    #[test]
    fn a_start_reads_what_opsi_answered_or_why_it_could_not() {
        let (_dir, opsi) = scripted(
            "start",
            r#"echo '{"id": "t5", "role": "dean", "started": true, "shown": false}'"#,
        );
        let started = opsi.start(&["dean".to_string()]).unwrap();
        assert!(started.started);
        assert!(started.warnings.is_empty());

        let (_dir, opsi) = scripted(
            "start-warned",
            r#"echo '{"id": "t5", "role": "dean", "started": true, "shown": false, "warnings": ["could not close t2: gone"]}'"#,
        );
        let started = opsi.start(&["dean".to_string()]).unwrap();
        assert!(started.started);
        assert_eq!(started.warnings, ["could not close t2: gone"]);

        let (_dir, opsi) = scripted("unstarted", "echo 'error: no agent is set' >&2; exit 1");
        let error = opsi.start(&["dean".to_string()]).unwrap_err();
        assert_eq!(format!("{error:#}"), "no agent is set");
    }

    #[test]
    fn start_places_about_flags_before_positional_separator() {
        assert_eq!(
            start_words(&["tutor".into(), "rust".into(), "r4.1".into()]),
            ["start", "--json", "--", "tutor", "rust", "r4.1"]
        );
        assert_eq!(
            start_words(&[
                "tutor".into(),
                "rust".into(),
                "--about".into(),
                "r4.1".into(),
                "r4.2".into(),
            ]),
            [
                "start",
                "--json",
                "--about=r4.1",
                "--about=r4.2",
                "--",
                "tutor",
                "rust",
            ]
        );
        let (dir, opsi) = stand_in(
            "start-about",
            r#"{"id": "t9", "role": "tutor", "started": true, "shown": false}"#,
        );
        let started = opsi
            .start(&[
                "tutor".into(),
                "rust".into(),
                "--about".into(),
                "r4.1".into(),
            ])
            .unwrap();
        assert!(started.started);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(
            args.ends_with("start\n--json\n--about=r4.1\n--\ntutor\nrust\n"),
            "{args}"
        );
    }
}
