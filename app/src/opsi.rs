//! Runs the `opsi` binary. Every call blocks, so the window runs them on GPUI's
//! background executor.

use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use serde::de::DeserializeOwned;

use crate::views::{
    Config, Delivery, Init, LogEntry, MapTopic, Message, PastRun, Reading, Session, Source,
    Started, Today, parse,
};

/// How long `opsi reply` and `opsi tell` wait for a working session to stop.
const SEND_WAIT_SECONDS: &str = "30";

/// How long a call may take before it is stopped, so a hung session host never leaves a
/// button waiting for good. A send waits for its session first; a start opens one.
const READ_LIMIT: Duration = Duration::from_secs(20);
const SEND_LIMIT: Duration = Duration::from_secs(50);
const START_LIMIT: Duration = Duration::from_secs(60);

const INSTALL: &str = "opsi is not installed. Install it with: cargo install --git https://github.com/luiscleto/opsimath";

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

    // The app is not an agent session. A variable inherited from a terminal it was
    // launched in would make opsi treat that terminal as the caller, and `opsi start`
    // closes its caller.
    fn run(&self, args: &[&str]) -> Result<Ran> {
        self.run_with(args, None, READ_LIMIT)
    }

    /// Runs opsi, writing `input` to it when given, and stops it after `limit`. A message
    /// goes on its input rather than as an argument, which the system caps in length.
    /// The command that runs opsi with `args`: in the vault, or outside any, and never
    /// with the variables of a session the app was started from.
    fn command(&self, args: &[&str]) -> Command {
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

    fn run_with(&self, args: &[&str], input: Option<&str>, limit: Duration) -> Result<Ran> {
        let mut child = self
            .command(args)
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
                _ => anyhow!("opsi could not be run: {error}"),
            })?;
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
        let out = std::thread::spawn(move || drain(stdout));
        let err = std::thread::spawn(move || drain(stderr));
        let deadline = Instant::now() + limit;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!(
                        "opsi did not answer within {} seconds and was stopped",
                        limit.as_secs()
                    );
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(error) => bail!("opsi could not be run: {error}"),
            }
        };
        Ok(Ran {
            ok: status.success(),
            stdout: out.join().unwrap_or_default(),
            stderr: err.join().unwrap_or_default(),
        })
    }

    fn view<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T> {
        let mut full = args.to_vec();
        full.push("--json");
        let ran = self.run(&full)?;
        if !ran.ok {
            bail!("{}", first_line(&ran.stderr));
        }
        parse(args[0], &ran.stdout)
    }

    pub fn today(&self) -> Result<Today> {
        self.view(&["today"])
    }

    pub fn set_minutes(&self, minutes: u32) -> Result<Today> {
        self.view(&["today", "--minutes", &minutes.to_string()])
    }

    pub fn sessions(&self) -> Result<Vec<Session>> {
        self.view(&["sessions"])
    }

    /// The newest runs, `count` of them, closed ones too, with what each graded.
    pub fn past(&self, count: usize) -> Result<Vec<PastRun>> {
        self.view(&["sessions", "--past", "-n", &count.to_string()])
    }

    /// Keeps a subject out of the learner's days: `until` is `--today`, `--until DAY`, or
    /// nothing, for until it is resumed.
    pub fn hold(&self, topic: &str, until: &[String]) -> Result<()> {
        let mut args = vec!["topic", "hold", topic];
        args.extend(until.iter().map(String::as_str));
        self.change(&args)
    }

    pub fn resume(&self, topic: &str) -> Result<()> {
        self.change(&["topic", "resume", topic])
    }

    fn change(&self, args: &[&str]) -> Result<()> {
        let ran = self.run(args)?;
        if !ran.ok {
            bail!("{}", first_line(&ran.stderr));
        }
        Ok(())
    }

    /// Each role's command, the known agents and the session host; outside a vault, the
    /// agents and the host alone.
    pub fn config(&self) -> Result<Config> {
        self.view(&["config", "show"])
    }

    /// Makes a vault with `opsi init`, given all its arguments.
    pub fn init(&self, args: &[String]) -> Result<Init> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ran = self.run(&args)?;
        if !ran.ok {
            bail!("{}", first_line(&ran.stderr));
        }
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
        self.view(&["messages"])
    }

    pub fn map(&self) -> Result<Vec<MapTopic>> {
        self.view(&["map"])
    }

    /// The newest records, `count` of them, of one subject or all.
    pub fn log(&self, topic: Option<&str>, count: usize) -> Result<Vec<LogEntry>> {
        let count = count.to_string();
        let mut args = vec!["log", "-n", &count];
        args.extend(topic);
        self.view(&args)
    }

    /// The sources listed for the lesson `topic/node`.
    pub fn reading(&self, key: &str) -> Result<Vec<Source>> {
        let Some((topic, node)) = key.split_once('/') else {
            bail!("{key} names no lesson");
        };
        let sections: Vec<Reading> = self.view(&["resources", topic, node])?;
        Ok(sections.into_iter().flat_map(|s| s.items).collect())
    }

    pub fn start(&self, args: &[String]) -> Result<Started> {
        let mut full: Vec<&str> = vec!["start"];
        full.extend(args.iter().map(String::as_str));
        full.push("--json");
        let ran = self.run_with(&full, None, START_LIMIT)?;
        match parse::<Started>("start", &ran.stdout) {
            Ok(started) => Ok(started),
            Err(_) if !ran.ok => bail!("{}", first_line(&ran.stderr)),
            Err(error) => Err(error),
        }
    }

    /// Answers a question, or tells a session something unasked. An error when opsi
    /// could not run; `None` when it ran and gave no answer to read, and the message log
    /// then says what became of the text.
    pub fn send(
        &self,
        question: Option<&str>,
        session: &str,
        text: &str,
        files: &[String],
    ) -> Result<Option<Delivery>> {
        let how = match question {
            Some(question) => ["reply", question],
            None => ["tell", session],
        };
        let mut args = vec![how[0], how[1], "--wait", SEND_WAIT_SECONDS];
        args.extend(files.iter().map(String::as_str));
        args.push("--json");
        let ran = self.run_with(&args, Some(text), SEND_LIMIT)?;
        if let Ok(delivery) = parse::<Delivery>(how[0], &ran.stdout) {
            return Ok(Some(delivery));
        }
        let reason = first_line(&ran.stderr);
        Ok((!ran.ok && !reason.is_empty()).then_some(Delivery {
            delivered: false,
            reason: Some(reason),
        }))
    }
}

/// All a pipe gives until it closes.
fn drain(pipe: Option<impl std::io::Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("").trim();
    line.strip_prefix("error: ").unwrap_or(line).to_string()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Held while a test writes a stand-in and runs it. A test that starts a program
    /// while another has a script open for writing hands that file to its child for a
    /// moment, and running the script then fails as "Text file busy".
    pub type Turn = std::sync::MutexGuard<'static, ()>;

    /// A folder of its own under the system's temporary one, with a stand-in opsi that
    /// keeps its arguments and its input and prints `answer`.
    fn stand_in(name: &str, answer: &str) -> (PathBuf, Opsi, Turn) {
        let turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = std::env::temp_dir().join(format!("opsimath-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("opsi");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\ncat > '{0}/input'\nprintf '%s' '{answer}'\n",
                dir.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let opsi = Opsi::with_program(dir.clone(), script);
        (dir, opsi, turn)
    }

    #[test]
    fn a_message_goes_to_opsi_on_its_input_whatever_its_length() {
        let (dir, opsi, _turn) = stand_in("send", r#"{"delivered": true}"#);
        let text = format!("--not-a-flag {}", "x".repeat(200 * 1024));
        let outcome = opsi.send(Some("q1"), "t1", &text, &[]).unwrap().unwrap();
        assert!(outcome.delivered);
        assert_eq!(std::fs::read_to_string(dir.join("input")).unwrap(), text);
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.starts_with(&format!("--vault={}\n", dir.display())));
        assert!(args.contains("reply\nq1\n--wait\n30\n--json\n"));
        assert!(!args.contains("not-a-flag"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_go_to_opsi_as_attach_arguments_and_may_come_alone() {
        let (dir, opsi, _turn) = stand_in("attach", r#"{"delivered": true}"#);
        let files = ["--attach".to_string(), "/tmp/a b.png".to_string()];
        assert!(
            opsi.send(None, "t1", "", &files)
                .unwrap()
                .unwrap()
                .delivered
        );
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(
            args.contains("tell\nt1\n--wait\n30\n--attach\n/tmp/a b.png\n--json\n"),
            "{args}"
        );
        assert_eq!(std::fs::read_to_string(dir.join("input")).unwrap(), "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn outside_a_vault_opsi_gets_no_vault_and_a_working_folder_of_its_own() {
        let (dir, _, _turn) = scripted(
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
        std::fs::remove_dir_all(dir).unwrap();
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
        let (dir, opsi, _turn) = scripted(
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
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_opsi_that_hangs_is_stopped_and_says_so() {
        let (dir, opsi, _turn) = stand_in("hang", "");
        std::fs::write(dir.join("opsi"), "#!/bin/sh\nexec sleep 30\n").unwrap();
        let started = std::time::Instant::now();
        let error = opsi
            .run_with(&["today"], None, Duration::from_millis(300))
            .err()
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(format!("{error:#}").contains("did not answer"), "{error:#}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_opsi_that_cannot_run_says_so_instead_of_an_unconfirmed_send() {
        let missing = Opsi::with_program(PathBuf::from("."), PathBuf::from("/nonexistent/opsi"));
        let error = missing.send(None, "t1", "hello", &[]).unwrap_err();
        assert!(format!("{error:#}").contains("not installed"), "{error:#}");

        let (dir, silent, _turn) = stand_in("silent", "");
        assert_eq!(
            silent.send(None, "t1", "hello", &[]).unwrap(),
            None,
            "it ran and said nothing: the log decides"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn errors_read_as_their_first_line_without_the_prefix() {
        assert_eq!(
            first_line("error: no vault here\n  hint: run opsi init\n"),
            "no vault here"
        );
        assert_eq!(first_line(""), "");
    }

    /// A stand-in opsi that runs `body` as its script.
    pub fn scripted(name: &str, body: &str) -> (PathBuf, Opsi, Turn) {
        let (dir, opsi, turn) = stand_in(name, "");
        std::fs::write(dir.join("opsi"), format!("#!/bin/sh\n{body}\n")).unwrap();
        (dir, opsi, turn)
    }

    #[test]
    fn a_refusal_reads_from_opsis_answer_or_else_its_error() {
        let (dir, opsi, turn) = scripted(
            "refused",
            r#"cat >/dev/null; echo '{"delivered": false, "reason": "the tutor is still working"}'; exit 3"#,
        );
        let refused = opsi.send(None, "t1", "hello", &[]).unwrap().unwrap();
        assert!(!refused.delivered);
        assert_eq!(
            refused.reason.as_deref(),
            Some("the tutor is still working")
        );
        std::fs::remove_dir_all(dir).unwrap();

        drop(turn);
        let (dir, opsi, _turn) = scripted(
            "failed",
            "cat >/dev/null; echo 'error: no question m9\n  hint: opsi messages' >&2; exit 2",
        );
        let failed = opsi.send(Some("m9"), "t1", "hello", &[]).unwrap().unwrap();
        assert!(!failed.delivered);
        assert_eq!(failed.reason.as_deref(), Some("no question m9"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_start_reads_what_opsi_answered_or_why_it_could_not() {
        let (dir, opsi, turn) = scripted(
            "start",
            r#"echo '{"id": "t5", "role": "dean", "started": true, "shown": false}'"#,
        );
        let started = opsi.start(&["dean".to_string()]).unwrap();
        assert!(started.started);
        std::fs::remove_dir_all(dir).unwrap();

        drop(turn);
        let (dir, opsi, _turn) = scripted("unstarted", "echo 'error: no agent is set' >&2; exit 1");
        let error = opsi.start(&["dean".to_string()]).unwrap_err();
        assert_eq!(format!("{error:#}"), "no agent is set");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
