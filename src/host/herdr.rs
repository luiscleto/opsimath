//! The herdr-core host: sessions are `hc` terminals, shown in herdr-app tabs.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::{Host, Live, NewSession, Opened, Place, Registered, Sent, Showed, Started};
use crate::config::Config;
use crate::session;
use crate::vault;

pub const PROGRAM: &str = "hc";
pub const NAME: &str = "herdr-core";
const APP: &str = "herdr-app";
/// herdr-app shows a terminal in a tab only when it carries both of these labels.
const SPACE_LABEL: &str = "herdr.space";
const TAB_LABEL: &str = "herdr.tab";
/// Where herdr-app shows a terminal, like `learning / 2`.
const PLACE_LABEL: &str = "where";
/// How long hc or herdr-app may take to answer before opsi gives up on it.
const ANSWER_LIMIT: Duration = Duration::from_secs(3);
/// How long `hc run` may take to say which terminal it opened.
const RUN_LIMIT: Duration = Duration::from_secs(5);
/// How long opsi waits for the rest of a program's output once it has exited, for one that
/// exited well before its deadline.
const AFTER_EXIT: Duration = Duration::from_millis(500);
/// How long opsi waits for a program's output past its deadline.
const AFTER_DEADLINE: Duration = Duration::from_millis(100);
/// The most a call to hc may run past its limit: the last wait for it to exit, killing it,
/// and `AFTER_DEADLINE`.
pub const OVERRUN: Duration = Duration::from_millis(200);
/// The longest a list of terminals takes, or a kill.
pub const LIST: Duration = ANSWER_LIMIT.saturating_add(OVERRUN);
/// The longest closing a session takes: a last look and a kill.
pub const CLOSE: Duration = LIST.saturating_mul(2);
/// The longest starting a session takes: `hc run`.
pub const RUN: Duration = RUN_LIMIT.saturating_add(OVERRUN);
/// How long opsi goes on asking hc which herdr-app space the vault's sessions are in. Past
/// it, the space the learner was last in is as good a guess, and much quicker to find.
const SPACE_SEARCH: Duration = ANSWER_LIMIT;
/// The longest finding where a new session opens takes, from outside any session: asking
/// about the vault's sessions until `SPACE_SEARCH` has passed, plus the last answer, then
/// herdr-app's two. Inside a session, opsi first asks hc which terminal it runs in, and
/// searches as from outside when hc cannot say, so it may take `LIST` longer.
pub const PLACE: Duration = SPACE_SEARCH.saturating_add(LIST.saturating_mul(3));
/// How long opsi tries to name a new tab, and how long it pauses between tries.
const NAMING: Duration = Duration::from_secs(2);
const NAMING_STEP: Duration = Duration::from_millis(100);
/// The longest showing a new session takes: naming its tab, whose last try may begin a
/// step after `NAMING` has passed, then selecting the tab.
pub const PRESENT: Duration = NAMING
    .saturating_add(NAMING_STEP)
    .saturating_add(LIST.saturating_mul(2));
/// The longest opsi holds the sends lock for calls to this host. Closing a session, and a
/// fresh list when the kill fails, is longer than a start's list and `hc run`, and than a
/// send, which ends by its deadline.
pub const LONGEST_HOLD: Duration = CLOSE.saturating_add(LIST);
/// The protocol generation opsi speaks with `hc connect`.
const GENERATION: u64 = 1;
/// Runs a command under `sh`, in a process group of its own, and kills the whole group once
/// the shell's stdin closes, as when opsi dies. hc holds a send for a draft only while the
/// `hc send` that asked lives, so a send called off this way is never typed later. At a
/// deadline opsi kills the group itself, before it says how the send went. The watcher starts
/// before the command, so no moment leaves the command running without it, even if the shell
/// is killed.
const UNTIL_STDIN_CLOSES: &str = "exec 3<&0
{ read -r _ <&3; kill -9 0; } &
watcher=$!
\"$@\" </dev/null 3<&-
status=$?
kill \"$watcher\" 2>/dev/null
exit \"$status\"";

pub struct Herdr;

impl Host for Herdr {
    fn name(&self) -> &'static str {
        NAME
    }

    fn command(&self, session: &NewSession, place: &Place) -> Vec<String> {
        run_command(session, new_tab(place).as_ref())
    }

    fn place(&self, cwd: &Path, learner_facing: bool, beside: &[String]) -> Place {
        if !learner_facing {
            return Place(None);
        }
        Place(learner_space(cwd, beside))
    }

    fn start(&self, session: &NewSession, place: &Place) -> Result<Started> {
        let tab = new_tab(place);
        let command = run_command(session, tab.as_ref());
        let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
        let output = answer(PROGRAM, &args, RUN_LIMIT)?;
        let Some(started) = parse_get(&output) else {
            bail!("hc run printed no terminal address: {}", output.trim());
        };
        if let Some(tab) = &tab {
            remember_space(session.cwd, &tab.space);
        }
        Ok(Started {
            instance: started.instance(),
            id: started.address,
            place: tab.map(|tab| tab.id),
        })
    }

    fn present(&self, session: &NewSession, started: &Started) -> Opened {
        let Some(tab) = &started.place else {
            return match (session.learner_facing, session.to_front) {
                (true, true) => Opened::Attach(format!("hc attach {}", session.name)),
                (true, false) => Opened::Channel,
                (false, _) => Opened::Background,
            };
        };
        let app = session::on_path(APP);
        if app {
            name_tab(tab, session.title);
        }
        if !session.to_front {
            Opened::TabBehind
        } else if app && herdr_app_run(&["tab.select", "--id", tab]).is_ok() {
            Opened::Tab
        } else {
            Opened::TabUnshown
        }
    }

    fn live(&self) -> Result<Vec<Live>> {
        listed(Instant::now() + ANSWER_LIMIT)
    }

    fn close(&self, session: Registered) -> Result<bool> {
        if !last_look(session, Instant::now() + ANSWER_LIMIT)? {
            return Ok(false);
        }
        answer(PROGRAM, &["kill", session.id], ANSWER_LIMIT)?;
        Ok(true)
    }

    fn show(&self, session: Registered) -> Result<Showed> {
        if !last_look(session, Instant::now() + ANSWER_LIMIT)? {
            return Ok(Showed::Gone);
        }
        let id = session.id;
        let in_app = hc_get(id).is_ok_and(|terminal| terminal.label(SPACE_LABEL).is_some());
        if !in_app || !session::on_path(APP) {
            return Ok(Showed::Nowhere);
        }
        // Focusing the pane also shows its space and tab, and puts the keyboard there even
        // when the session shares the tab the learner is in.
        match herdr_app_run(&["pane.focus", "--terminal", id]) {
            Ok(_) => Ok(Showed::Front),
            // The terminal lives on after the learner closes its tab.
            Err(reason) if reason.contains("no such pane") => Ok(Showed::Nowhere),
            Err(reason) => bail!("herdr-app could not focus it: {reason}"),
        }
    }

    fn attach(&self, id: &str) -> Vec<String> {
        vec![PROGRAM.to_string(), "attach".to_string(), id.to_string()]
    }

    fn send(&self, to: Registered, text: &str, seen: &str, deadline: Instant) -> Result<Sent> {
        if !last_look(to, deadline.min(Instant::now() + ANSWER_LIMIT))? {
            return Ok(Sent::Replaced);
        }
        let id = to.id;
        let mut args = vec!["send", "--json"];
        // `hc send --if` guards only `idle`; for `done` the caller's check has to do.
        if seen == "idle" {
            args.extend(["--if", "idle"]);
        }
        args.extend(["--", id, text]);
        let mut command = until_stdin_closes(PROGRAM, &args);
        // From inside an hc terminal, hc wraps the text in a tag naming the sender. Without
        // the caller's terminal id it arrives as typed, which is what a reply should be.
        command.env_remove("HC_TERMINAL_ID");
        let asked = Instant::now();
        let ran = output_by(command, None, deadline, Ends::Group)?;
        let status = ran.status;
        let printed: Option<serde_json::Value> = serde_json::from_slice(&ran.stdout).ok();
        // A send that went in just as the deadline passed has printed its turn.
        let typed = printed
            .as_ref()
            .is_some_and(|value| value.get("turn").is_some());
        let Some(status) = status else {
            let held = deadline.saturating_duration_since(asked);
            return Ok(if typed {
                Sent::Delivered
            } else {
                Sent::Held(held)
            });
        };
        if status.success() {
            return Ok(Sent::Delivered);
        }
        match printed.and_then(|value| value["error"]["message"].as_str().map(str::to_string)) {
            Some(message) => bail!("{message}"),
            None => bail!("hc send failed ({status}){}", said(&ran.stderr)),
        }
    }

    fn current(&self) -> Result<Option<Live>> {
        let Some(id) = terminal_id() else {
            return Ok(None);
        };
        let terminal = hc_get(&id).with_context(|| {
            format!("HC_TERMINAL_ID is {id}, but hc cannot say what that terminal is")
        })?;
        if let Some(pid) = terminal.pid
            && runs_under(pid) == Some(false)
        {
            bail!(
                "HC_TERMINAL_ID is {id}, but this process does not run in that terminal: \
                 a background process that the agent CLI shares between its sessions \
                 likely passed it on"
            );
        }
        Ok(Some(Live {
            id,
            ..terminal.live()
        }))
    }
}

/// `program` with `args`, run by `UNTIL_STDIN_CLOSES`.
fn until_stdin_closes(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", UNTIL_STDIN_CLOSES, "sh", program])
        .args(args)
        .stdin(Stdio::piped())
        // The script kills its group, which must not be opsi's.
        .process_group(0);
    command
}

/// Whether the terminal under the session's id is live and still the one registered, by a
/// fresh listing that filters as `live` does: hc's kill and send take no word on which
/// terminal they are for, so this look is the last opsi can take.
fn last_look(session: Registered, deadline: Instant) -> Result<bool> {
    Ok(session.in_list(&listed(deadline)?).is_some())
}

/// The live sessions of a fresh list, by the deadline.
fn listed(deadline: Instant) -> Result<Vec<Live>> {
    sessions_in(list(deadline)?, terminal_id().as_deref(), &login_shells())
}

/// The terminals that hold sessions: all but those back at their shell prompt. A list that
/// leaves out `current`, the terminal this process runs in, cannot be trusted.
fn sessions_in(
    terminals: Vec<Terminal>,
    current: Option<&str>,
    shells: &[String],
) -> Result<Vec<Live>> {
    if let Some(current) = current
        && !terminals.iter().any(|terminal| terminal.address == current)
    {
        bail!("hc does not list this session ({current}), so its list cannot be trusted");
    }
    Ok(terminals
        .into_iter()
        // An agent that reports a status is plainly there.
        .filter(|terminal| terminal.status.is_some() || !terminal.at_prompt(shells))
        .map(Terminal::live)
        .collect())
}

/// Every live terminal, with what `hc ls` leaves out: when each was made, and its
/// processes. One `hc connect` asks the core for the list, by the deadline. An answer opsi
/// cannot read is an error, never an empty list.
fn list(deadline: Instant) -> Result<Vec<Terminal>> {
    let mut command = Command::new(PROGRAM);
    command.arg("connect").stdin(Stdio::piped());
    let requests = format!(
        "{}\n{}\n",
        serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "hello", "params": {"generation": GENERATION}}),
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "terminal.list", "params": {}}),
    );
    let ran = output_by(command, Some(&requests), deadline, Ends::Program)?;
    let Some(status) = ran.status else {
        bail!("hc did not list its terminals in time{}", said(&ran.stderr));
    };
    if !status.success() {
        bail!("hc connect failed ({status}){}", said(&ran.stderr));
    }
    parse_list(&String::from_utf8_lossy(&ran.stdout))
        .map_err(|err| anyhow::anyhow!("{err:#}{}", said(&ran.stderr)))
}

/// Reads hc's answers to `list`'s requests: `hello` answered with the generation asked for,
/// then the list as the answer to request 1.
fn parse_list(printed: &str) -> Result<Vec<Terminal>> {
    let mut greeted = false;
    for line in printed.lines().filter(|line| !line.trim().is_empty()) {
        let answer: serde_json::Value =
            serde_json::from_str(line).context("hc answered with something other than JSON")?;
        if let Some(error) = answer.get("error").filter(|error| !error.is_null()) {
            let message = error["message"].as_str().map(str::to_string);
            bail!(
                "hc refused: {}",
                message.unwrap_or_else(|| error.to_string())
            );
        }
        match answer.get("id").and_then(|id| id.as_u64()) {
            Some(0) => {
                let generation = answer["result"]["generation"].as_u64();
                if generation != Some(GENERATION) {
                    bail!(
                        "hc answered for protocol generation {}, not {GENERATION}",
                        generation.map_or("none".to_string(), |generation| generation.to_string())
                    );
                }
                greeted = true;
            }
            Some(1) if greeted => return terminals_in(&answer["result"]),
            Some(1) => bail!("hc listed its terminals before it said which protocol it speaks"),
            _ => {}
        }
    }
    bail!("hc gave no list of terminals")
}

/// The terminal hc says this process runs in, unchecked.
fn terminal_id() -> Option<String> {
    let id = std::env::var("HC_TERMINAL_ID").ok()?;
    if id.trim().is_empty() {
        return None;
    }
    Some(id)
}

/// Whether this process is `pid` or runs under it, from /proc. None when that cannot be told:
/// no /proc, or `pid` is not a process in this one's pid namespace, as inside a sandbox that
/// has a pid namespace of its own.
fn runs_under(pid: u32) -> Option<bool> {
    let own = std::fs::read_link("/proc/self/ns/pid").ok()?;
    let theirs = std::fs::read_link(format!("/proc/{pid}/ns/pid")).ok()?;
    if own != theirs {
        return None;
    }
    let mut process = std::process::id();
    loop {
        if process == pid {
            return Some(true);
        }
        if process == 0 {
            return Some(false);
        }
        process = parent_of(process)?;
    }
}

/// The parent process id from `/proc/<pid>/stat`.
fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parent_in_stat(&stat)
}

/// The command name in parentheses may hold spaces and parentheses, so the fields after it
/// are counted from its last `)`: state, then the parent's id.
fn parent_in_stat(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// A herdr-app tab to open the session in.
struct Tab {
    space: String,
    id: String,
}

/// A new tab in the space `place` names, if it names one.
fn new_tab(place: &Place) -> Option<Tab> {
    Some(Tab {
        space: place.0.clone()?,
        id: new_tab_id(),
    })
}

/// The herdr-app space for a session the learner works in: the caller's space, or with no
/// caller, the space of the vault's sessions `beside`, else the space they were last in,
/// else the space the window shows.
fn learner_space(cwd: &Path, beside: &[String]) -> Option<String> {
    match Herdr.current().ok().flatten() {
        Some(caller) => Some(hc_get(&caller.id).ok()?.label(SPACE_LABEL)?.to_string()),
        None => vault_space(beside)
            .or_else(|| remembered_space(cwd))
            .or_else(shown_space),
    }
}

/// The herdr-app space of the first of these sessions that has one, asked about until
/// `SPACE_SEARCH` has passed.
fn vault_space(ids: &[String]) -> Option<String> {
    let until = Instant::now() + SPACE_SEARCH;
    for id in ids {
        if Instant::now() >= until {
            break;
        }
        if let Some(space) = hc_get(id)
            .ok()
            .and_then(|terminal| terminal.label(SPACE_LABEL).map(str::to_string))
        {
            return Some(space);
        }
    }
    None
}

/// What this host keeps in a vault, in a file of its own: `.opsimath/herdr-core.json`.
#[derive(Serialize, Deserialize)]
struct Bookkeeping {
    /// The herdr-app space the vault's learner-facing sessions last started in.
    learner_space: Option<String>,
}

fn bookkeeping_path(root: &Path) -> PathBuf {
    root.join(".opsimath").join(format!("{NAME}.json"))
}

/// The space the vault's learner-facing sessions were last in, if herdr-app still has it.
fn remembered_space(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(bookkeeping_path(root)).ok()?;
    let space = learner_space_in(&text)?;
    app_spaces()?.contains(&space).then_some(space)
}

fn learner_space_in(text: &str) -> Option<String> {
    let kept: Bookkeeping = serde_json::from_str(text).ok()?;
    let space = kept.learner_space?.trim().to_string();
    if space.is_empty() {
        return None;
    }
    Some(space)
}

/// Remembers the space a learner-facing session of the vault is in. The session runs either
/// way, so a file that cannot be written costs only a warning.
fn remember_space(root: &Path, space: &str) {
    let kept = Bookkeeping {
        learner_space: Some(space.to_string()),
    };
    let written = serde_json::to_string_pretty(&kept)
        .context("encoding the herdr-core bookkeeping")
        .and_then(|text| vault::write_atomic(&bookkeeping_path(root), &format!("{text}\n")));
    if let Err(err) = written {
        eprintln!("warning: could not remember the learner's herdr-app space: {err:#}");
    }
}

/// Remembers the space of terminal `id`, when it has one, as for a dean claimed there.
pub fn remember_space_of(root: &Path, id: &str) {
    if let Ok(terminal) = hc_get(id)
        && let Some(space) = terminal.label(SPACE_LABEL)
    {
        remember_space(root, space);
    }
}

/// The ids of the spaces in the open herdr-app window, from `herdr-app ls`.
fn app_spaces() -> Option<Vec<String>> {
    if !session::on_path(APP) {
        return None;
    }
    space_ids(&answer(APP, &["ls"], ANSWER_LIMIT).ok()?)
}

fn space_ids(json: &str) -> Option<Vec<String>> {
    let listed: serde_json::Value = serde_json::from_str(json).ok()?;
    let spaces = listed.get("spaces")?.as_array()?;
    Some(
        spaces
            .iter()
            .filter_map(|space| space.get("id")?.as_str().map(str::to_string))
            .collect(),
    )
}

/// The space the herdr-app window shows, when it is open.
fn shown_space() -> Option<String> {
    if !session::on_path(APP) {
        return None;
    }
    let status: serde_json::Value =
        serde_json::from_str(&answer(APP, &["status"], ANSWER_LIMIT).ok()?).ok()?;
    let space = status.get("space")?.as_str()?.trim();
    if space.is_empty() {
        return None;
    }
    Some(space.to_string())
}

/// herdr-app opens a tab id it does not know as a new tab in that space.
fn new_tab_id() -> String {
    let high = RandomState::new().build_hasher().finish();
    let low = RandomState::new().build_hasher().finish();
    format!("tb{high:016x}{low:016x}")
}

/// The `hc run` command. It runs the agent program directly, so hc reports the real program.
fn run_command(session: &NewSession, tab: Option<&Tab>) -> Vec<String> {
    let mut command = vec![
        PROGRAM.to_string(),
        "run".to_string(),
        "--bg".to_string(),
        "--json".to_string(),
        "--outlive-parent".to_string(),
        "--name".to_string(),
        session.name.to_string(),
        "--cwd".to_string(),
        session.cwd.display().to_string(),
    ];
    if let Some(tab) = tab {
        command.push("--label".to_string());
        command.push(format!("{SPACE_LABEL}={}", tab.space));
        command.push("--label".to_string());
        command.push(format!("{TAB_LABEL}={}", tab.id));
    }
    command.push("--".to_string());
    command.extend(session.argv.iter().cloned());
    command
}

/// A terminal as `hc get --json`, `hc run --json` and hc's list describe it.
#[derive(Debug, Clone, PartialEq)]
struct Terminal {
    address: String,
    name: Option<String>,
    /// Empty when the terminal came from a list that does not give labels.
    labels: BTreeMap<String, String>,
    status: Option<String>,
    place: Option<String>,
    /// The process hc started in the terminal, when it says.
    pid: Option<u32>,
    /// The program that process runs.
    program: Option<String>,
    /// The process in the terminal's foreground.
    foreground: Option<u32>,
    /// When hc made the terminal, in milliseconds.
    created: Option<u64>,
    /// The folder hc opened the terminal in, as `hc run --cwd` gave it.
    cwd: Option<String>,
}

impl Terminal {
    /// A later terminal under the same address was made later.
    fn instance(&self) -> Option<String> {
        self.created.map(|created| created.to_string())
    }

    fn live(self) -> Live {
        Live {
            instance: self.instance(),
            id: self.address,
            name: self.name,
            status: self.status,
            place: self.place,
            cwd: self.cwd.map(PathBuf::from),
            made: self
                .created
                .and_then(|created| i64::try_from(created).ok())
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|made| made.fixed_offset()),
        }
    }

    /// A label's value, or None when it is missing or blank.
    fn label(&self, key: &str) -> Option<&str> {
        let text = self.labels.get(key)?.trim();
        if text.is_empty() {
            return None;
        }
        Some(text)
    }

    /// Whether the terminal sits at the prompt of the shell it was opened with. The agent a
    /// learner started there by hand has exited, or the terminal was restored without it, so
    /// it holds no session. An agent hc started itself is not a shell, and stays.
    fn at_prompt(&self, shells: &[String]) -> bool {
        let (Some(pid), Some(foreground), Some(program)) =
            (self.pid, self.foreground, self.program.as_deref())
        else {
            return false;
        };
        pid == foreground && shells.iter().any(|shell| shell == file_name(program))
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The names of this machine's login shells. Empty when the list cannot be read, so that no
/// terminal is taken for a bare shell on a guess.
fn login_shells() -> Vec<String> {
    std::fs::read_to_string("/etc/shells")
        .map(|text| shell_names(&text))
        .unwrap_or_default()
}

fn shell_names(shells: &str) -> Vec<String> {
    shells
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .map(|line| file_name(line).to_string())
        .collect()
}

fn terminal_from(value: &serde_json::Value) -> Option<Terminal> {
    let address = value.get("address")?.as_str()?.to_string();
    let name = value
        .get("name")
        .and_then(|name| name.as_str())
        .map(str::to_string);
    let mut labels = BTreeMap::new();
    if let Some(map) = value.get("labels").and_then(|labels| labels.as_object()) {
        for (key, value) in map {
            if let Some(text) = value.as_str() {
                labels.insert(key.clone(), text.to_string());
            }
        }
    }
    // `hc ls` prints status as a string and `where` as a field; `hc get` prints
    // status as an object and `where` as a label.
    let status = match value.get("status") {
        Some(serde_json::Value::String(state)) => Some(state.clone()),
        Some(status) => status
            .get("state")
            .and_then(|state| state.as_str())
            .map(str::to_string),
        None => None,
    };
    let place = match labels.get(PLACE_LABEL) {
        Some(place) => Some(place.clone()),
        None => value
            .get(PLACE_LABEL)
            .and_then(|place| place.as_str())
            .map(str::to_string),
    };
    let process = |value: &serde_json::Value| {
        value
            .get("pid")
            .and_then(|pid| pid.as_u64())
            .and_then(|pid| u32::try_from(pid).ok())
    };
    let program = value
        .get("argv")
        .and_then(|argv| argv.get(0))
        .and_then(|program| program.as_str())
        .map(str::to_string);
    Some(Terminal {
        address,
        name,
        labels,
        status,
        place,
        pid: process(value),
        program,
        foreground: value.get("foreground").and_then(process),
        created: value.get("created_ms").and_then(|created| created.as_u64()),
        cwd: value
            .get("cwd")
            .and_then(|cwd| cwd.as_str())
            .map(str::to_string),
    })
}

/// Reads what `hc get --json` or `hc run --json` prints. An error object gives None.
fn parse_get(json: &str) -> Option<Terminal> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    terminal_from(&value)
}

/// The terminals of hc's list. Anything but a list of terminals with addresses is an
/// error, so a garbled answer never reads as "nothing is live".
fn terminals_in(result: &serde_json::Value) -> Result<Vec<Terminal>> {
    let Some(list) = result.get("terminals").and_then(|list| list.as_array()) else {
        bail!("hc gave no list of terminals");
    };
    let mut terminals = Vec::new();
    for item in list {
        let Some(terminal) = terminal_from(item) else {
            bail!("hc listed a terminal without an address: {item}");
        };
        terminals.push(terminal);
    }
    Ok(terminals)
}

/// How a program `output_by` ran ended: its exit status, None when it ran out of time, and
/// what it printed.
struct Ran {
    status: Option<ExitStatus>,
    stdout: Vec<u8>,
    stderr: String,
}

/// What a program printed on stderr, for the end of an error.
fn said(stderr: &str) -> String {
    match stderr.trim() {
        "" => String::new(),
        text => format!(": {text}"),
    }
}

/// What `output_by` kills when a program runs out of time.
#[derive(Clone, Copy, PartialEq)]
enum Ends {
    Program,
    /// The program's process group, which `output_by` gives it, with whatever the program
    /// started.
    Group,
}

/// Runs the command until it exits, or until the deadline, when its stdin is closed and it
/// is killed, as `ends` says, before this returns. With `input`, writes it and closes stdin at
/// once. Once the deadline has passed, it is not started.
fn output_by(
    mut command: Command,
    input: Option<&str>,
    deadline: Instant,
    ends: Ends,
) -> Result<Ran> {
    if Instant::now() >= deadline {
        return Ok(Ran {
            status: None,
            stdout: Vec::new(),
            stderr: String::new(),
        });
    }
    let program = command.get_program().to_string_lossy().to_string();
    if ends == Ends::Group {
        command.process_group(0);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {program}"))?;
    let mut stdin = child.stdin.take();
    if let Some(input) = input
        && let Some(mut pipe) = stdin.take()
    {
        // A program that exits without reading answers by its exit status.
        let _ = pipe.write_all(input.as_bytes());
    }
    let (sender, received) = mpsc::channel();
    let stdout = child.stdout.take().context("reading its output")?;
    forward(File::from(OwnedFd::from(stdout)), Pipe::Out, sender.clone());
    let stderr = child.stderr.take().context("reading its errors")?;
    forward(File::from(OwnedFd::from(stderr)), Pipe::Err, sender);
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .with_context(|| format!("waiting for {program}"))?
        {
            break Some(status);
        }
        if Instant::now() >= deadline {
            drop(stdin);
            if ends == Ends::Group {
                kill_group(child.id());
            }
            let _ = child.kill();
            child
                .wait()
                .with_context(|| format!("waiting for {program}"))?;
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    // A process the program left behind may hold its output open, so opsi waits only a moment
    // for the rest of it.
    let now = Instant::now();
    let until = match status {
        Some(_) => (now + AFTER_EXIT).min(deadline.max(now) + AFTER_DEADLINE),
        None => now + AFTER_DEADLINE,
    };
    let mut ran = Ran {
        status,
        stdout: Vec::new(),
        stderr: String::new(),
    };
    let mut stderr = Vec::new();
    let mut open = 2;
    while open > 0 {
        match received.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok((Pipe::Out, Some(chunk))) => ran.stdout.extend(chunk),
            Ok((Pipe::Err, Some(chunk))) => stderr.extend(chunk),
            Ok((_, None)) => open -= 1,
            Err(_) => break,
        }
    }
    ran.stderr = String::from_utf8_lossy(&stderr).to_string();
    Ok(ran)
}

/// Kills every process in the group `leader` leads. The leader is not yet waited for, so
/// its id still names this group and no other.
fn kill_group(leader: u32) {
    let _ = Command::new("sh")
        .args(["-c", "kill -s KILL -- \"-$1\"", "sh", &leader.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[derive(Clone, Copy)]
enum Pipe {
    Out,
    Err,
}

/// Sends what comes out of `pipe` as it comes, then None at its end.
fn forward(mut pipe: File, which: Pipe, to: mpsc::Sender<(Pipe, Option<Vec<u8>>)>) {
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    if to.send((which, Some(buffer[..read].to_vec()))).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = to.send((which, None));
    });
}

/// What `program` prints with these arguments within `limit`. An error says what it
/// printed on stderr.
fn answer(program: &str, args: &[&str], limit: Duration) -> Result<String> {
    let what = format!("{program} {}", args.first().copied().unwrap_or_default());
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    let ran = output_by(command, None, Instant::now() + limit, Ends::Program)?;
    let Some(status) = ran.status else {
        bail!(
            "{what} did not answer within {} s{}",
            limit.as_secs(),
            said(&ran.stderr)
        );
    };
    if !status.success() {
        bail!("{what} failed ({status}){}", said(&ran.stderr));
    }
    String::from_utf8(ran.stdout).with_context(|| format!("reading what {what} printed"))
}

/// One terminal with its labels.
fn hc_get(terminal: &str) -> Result<Terminal> {
    let printed = answer(PROGRAM, &["get", terminal, "--json"], ANSWER_LIMIT)?;
    parse_get(&printed).with_context(|| format!("hc get printed no terminal: {}", printed.trim()))
}

/// Runs `herdr-app do <command> <args>`, or gives what herdr-app said went wrong.
fn herdr_app_run(args: &[&str]) -> Result<(), String> {
    let mut command = Command::new(APP);
    command.arg("do").args(args).stdin(Stdio::null());
    let ran = output_by(command, None, Instant::now() + ANSWER_LIMIT, Ends::Program)
        .map_err(|err| format!("{err:#}"))?;
    let Some(status) = ran.status else {
        return Err(format!(
            "it did not answer within {} s",
            ANSWER_LIMIT.as_secs()
        ));
    };
    if status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&ran.stdout);
    let reason = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|answer| answer.get("error")?.as_str().map(str::to_string))
        .unwrap_or_else(|| text.trim().to_string());
    Err(reason)
}

/// Names a new tab. herdr-app learns of the tab only once it sees the new terminal, so the
/// rename is retried for a short while.
fn name_tab(tab: &str, title: &str) {
    let deadline = Instant::now() + NAMING;
    while herdr_app_run(&["tab.rename", "--id", tab, "--name", title]).is_err() {
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(NAMING_STEP);
    }
}

pub fn templates_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(Path::new(&home)
        .join(".config")
        .join("herdr-core")
        .join("templates"))
}

/// A template whose front matter values are JSON strings, which YAML reads as
/// double-quoted scalars, so a `: ` or a `{message}` in them stays text.
pub fn template_text(role: &str, config: &Config) -> Result<String> {
    let quote = |text: &str| serde_json::to_string(text);
    Ok(format!(
        "---\nname: {}\ndescription: {}\ncommand: {}\n---\nRun `opsi role show {role}` and follow it exactly before doing anything else.\n",
        quote(&format!("opsi-{role}"))?,
        quote(&session::role_description(role)?)?,
        quote(config.command_for(role)?)?
    ))
}

#[derive(Debug, PartialEq)]
pub enum Install {
    Created,
    Replaced,
    Unchanged,
    /// The file differs and `--overwrite` was not given.
    Kept,
}

/// Writes one template per role except `dean` into `dir`; the dean is started with
/// `opsi start dean` or claimed by an agent opened in the vault.
pub fn install(
    dir: &Path,
    config: &Config,
    dry_run: bool,
    overwrite: bool,
) -> Result<Vec<(PathBuf, Install)>> {
    let mut results = Vec::new();
    for role in session::role_names() {
        if role == session::DEAN {
            continue;
        }
        let path = dir.join(format!("opsi-{role}.md"));
        let text = template_text(role, config)?;
        let action = if path.exists() {
            let current = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            if current == text {
                Install::Unchanged
            } else if overwrite {
                Install::Replaced
            } else {
                Install::Kept
            }
        } else {
            Install::Created
        };
        let writes = matches!(action, Install::Created | Install::Replaced);
        if writes && !dry_run {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            std::fs::write(&path, &text).with_context(|| format!("writing {}", path.display()))?;
        }
        results.push((path, action));
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Change;

    fn configured(command: &str) -> Config {
        let mut config = Config::default();
        config.apply(&[Change::Agent {
            command: command.to_string(),
            unattended: command.to_string(),
        }]);
        config
    }

    #[test]
    fn install_writes_four_templates_and_keeps_edits() {
        let dir = tempfile::tempdir().unwrap();
        let config = configured("claude --model opus");
        let dry = install(dir.path(), &config, true, false).unwrap();
        assert_eq!(dry.len(), 4);
        assert!(!dir.path().join("opsi-tutor.md").exists());

        let first = install(dir.path(), &config, false, false).unwrap();
        assert!(first.iter().all(|(_, action)| *action == Install::Created));
        let text = std::fs::read_to_string(dir.path().join("opsi-tutor.md")).unwrap();
        assert!(text.starts_with("---\nname: \"opsi-tutor\"\ndescription: \""));
        assert!(!dir.path().join("opsi-dean.md").exists());

        std::fs::write(dir.path().join("opsi-scout.md"), "edited").unwrap();
        let second = install(dir.path(), &config, false, false).unwrap();
        assert!(second.contains(&(dir.path().join("opsi-scout.md"), Install::Kept)));
        assert!(second.contains(&(dir.path().join("opsi-tutor.md"), Install::Unchanged)));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("opsi-scout.md")).unwrap(),
            "edited"
        );
        let third = install(dir.path(), &config, false, true).unwrap();
        assert!(third.contains(&(dir.path().join("opsi-scout.md"), Install::Replaced)));
    }

    /// The value of `key` in a template's front matter, read back as the JSON string it
    /// is written as, which is also a YAML double-quoted scalar.
    fn front_matter(text: &str, key: &str) -> String {
        let (head, _) = text[4..].split_once("\n---\n").unwrap();
        let line = head
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key}: ")))
            .unwrap();
        serde_json::from_str(line).unwrap()
    }

    #[test]
    fn template_values_are_quoted_and_read_back_whole() {
        let command = r#"opencode --prompt {message} --title "a: b" 'c'"#;
        for role in ["tutor", "examiner", "builder", "scout"] {
            let text = template_text(role, &configured(command)).unwrap();
            let description = session::role_description(role).unwrap();
            assert!(description.contains(": "), "{description}");
            assert_eq!(front_matter(&text, "name"), format!("opsi-{role}"));
            assert_eq!(front_matter(&text, "description"), description);
            assert_eq!(front_matter(&text, "command"), command);
        }
    }

    fn new_session<'a>(argv: &'a [String], learner_facing: bool) -> NewSession<'a> {
        NewSession {
            name: "opsi-examiner-rust",
            cwd: Path::new("/v"),
            argv,
            learner_facing,
            to_front: true,
            title: "Examiner",
        }
    }

    #[test]
    fn the_run_command_places_learner_sessions_in_a_tab() {
        let argv = vec!["claude".to_string(), "hi there".to_string()];
        let session = new_session(&argv, true);
        assert_eq!(
            session::shell_line(&run_command(&session, None)),
            "hc run --bg --json --outlive-parent --name opsi-examiner-rust --cwd /v -- claude 'hi there'"
        );
        let tab = Tab {
            space: "sp7".to_string(),
            id: "tb0123456789abcdef0123456789abcdef".to_string(),
        };
        assert_eq!(
            session::shell_line(&run_command(&session, Some(&tab))),
            "hc run --bg --json --outlive-parent --name opsi-examiner-rust --cwd /v --label herdr.space=sp7 --label herdr.tab=tb0123456789abcdef0123456789abcdef -- claude 'hi there'"
        );
        assert!(
            Herdr
                .place(Path::new("/v"), false, &["t1".to_string()])
                .0
                .is_none()
        );
    }

    #[test]
    fn the_learner_space_is_kept_in_a_file_of_the_hosts_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = bookkeeping_path(dir.path());
        assert!(path.ends_with(".opsimath/herdr-core.json"));
        assert_eq!(remembered_space(dir.path()), None, "no file yet");

        remember_space(dir.path(), "sp7");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(learner_space_in(&text).as_deref(), Some("sp7"));
        remember_space(dir.path(), "sp9");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(learner_space_in(&text).as_deref(), Some("sp9"));

        for unreadable in ["", "not json", "[]", "{}", r#"{"learner_space":" "}"#] {
            assert_eq!(learner_space_in(unreadable), None, "{unreadable}");
        }
        assert_eq!(
            learner_space_in(r#"{"learner_space":"sp7","later":1}"#).as_deref(),
            Some("sp7")
        );
    }

    #[test]
    fn herdr_app_ls_gives_the_ids_of_its_spaces() {
        let listed = r#"{"spaces":[{"id":"sp7","name":"Learning","tabs":[{"id":"tb1"}]},{"id":"spW","name":"Work"},{"name":"no id"}]}"#;
        assert_eq!(space_ids(listed).unwrap(), ["sp7", "spW"]);
        assert_eq!(space_ids(r#"{"spaces":[]}"#).unwrap(), Vec::<String>::new());
        assert_eq!(space_ids("herdr-app: window not open"), None);
        assert_eq!(space_ids("{}"), None);
    }

    #[test]
    fn new_tab_ids_are_tb_and_32_hex() {
        let id = new_tab_id();
        assert_eq!(id.len(), 34);
        assert!(id.starts_with("tb"));
        assert!(
            id[2..]
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        );
        assert_ne!(id, new_tab_id());
    }

    #[test]
    fn the_parent_comes_after_the_last_parenthesis_of_the_command_name() {
        assert_eq!(parent_in_stat("812 (claude) S 640 812 640 0"), Some(640));
        assert_eq!(parent_in_stat("9 (a) b (c)) R 7 9 9"), Some(7));
        assert_eq!(parent_in_stat("garbled"), None);
    }

    #[test]
    fn a_process_runs_under_its_ancestors_only() {
        assert_eq!(runs_under(std::process::id()), Some(true));
        let parent = parent_of(std::process::id()).unwrap();
        assert_eq!(runs_under(parent), Some(true));
        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        assert_eq!(
            runs_under(child.id()),
            Some(false),
            "a child is not an ancestor"
        );
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(runs_under(u32::MAX), None, "no such process");
    }

    /// A terminal as `hc get --json` prints it, and as each item of hc's list gives it: one
    /// that hc started with `argv`, whose foreground process is `foreground`.
    fn described(address: &str, name: &str, argv: &str, foreground: &str, status: &str) -> String {
        format!(
            r#"{{"address":"{address}","argv":{argv},"cols":155,"created_ms":1763146931123,"cwd":"/v","die_with_parent":false,"exit_code":null,"finished_ms":null,"foreground":{foreground},"identity":"ghostty","keep":true,"labels":{{"herdr.seen":"3","herdr.space":"sp7","herdr.tab":"tb1","where":"learning / 2","n":3}},"name":{name},"notify":true,"parent":null,"pid":7,"reason":null,"reported":true,"rm":false,"rows":44,"screen":"exact","signal":null,"state":"live","status":{status},"status_ms":1763146932000,"template":null,"title":"Examiner","turn":12}}"#
        )
    }

    const AGENT: &str = r#"["claude"]"#;
    const AGENT_RUNS: &str = r#"{"argv":["claude"],"cwd":"/v","name":"claude","pid":7}"#;
    const WORKING: &str = r#"{"app":"claude-code","state":"working"}"#;

    #[test]
    fn hc_get_gives_a_terminal_with_labels() {
        let shown = described(
            "t133",
            r#""opsi-examiner-rust""#,
            AGENT,
            AGENT_RUNS,
            WORKING,
        );
        let terminal = parse_get(&shown).unwrap();
        assert_eq!(terminal.address, "t133");
        assert_eq!(terminal.name.as_deref(), Some("opsi-examiner-rust"));
        assert_eq!(terminal.label("herdr.space"), Some("sp7"));
        assert_eq!(terminal.label("n"), None);
        assert_eq!(terminal.status.as_deref(), Some("working"));
        assert_eq!(terminal.place.as_deref(), Some("learning / 2"));
        assert_eq!(terminal.pid, Some(7));
        assert_eq!(terminal.foreground, Some(7));
        assert_eq!(terminal.program.as_deref(), Some("claude"));
        assert_eq!(terminal.instance().as_deref(), Some("1763146931123"));

        let unnamed = parse_get(&described("t12x", "null", AGENT, AGENT_RUNS, "null")).unwrap();
        assert_eq!(unnamed.name, None);
        assert_eq!(unnamed.status, None);
        let unlabelled = parse_get(r#"{"address":"t12x","labels":{"herdr.seen":"0"}}"#).unwrap();
        assert_eq!(unlabelled.label("herdr.tab"), None);
        assert_eq!(unlabelled.place, None);
        assert_eq!(unlabelled.instance(), None);
        let blank = parse_get(r#"{"address":"t1","labels":{"herdr.tab":" "}}"#).unwrap();
        assert_eq!(blank.label("herdr.tab"), None);
        let missing = r#"{"error":{"kind":"not_found","message":"no terminal \"x\""}}"#;
        assert_eq!(parse_get(missing), None);
        assert_eq!(parse_get("not json"), None);
    }

    #[test]
    fn a_terminal_back_at_its_shell_prompt_holds_no_session() {
        let shells = shell_names("# Pathnames of valid login shells.\n\n/bin/sh\n/usr/bin/bash\n");
        assert_eq!(shells, ["sh", "bash"]);
        let at_prompt = |shown: &str| parse_get(shown).unwrap().at_prompt(&shells);

        assert!(at_prompt(
            r#"{"address":"t2f","argv":["/usr/bin/bash"],"pid":7,"foreground":{"name":"bash","pid":7},"status":null}"#
        ));
        assert!(at_prompt(
            r#"{"address":"t2f","argv":["bash"],"pid":7,"foreground":{"pid":7}}"#
        ));
        assert!(
            !at_prompt(
                r#"{"address":"t2f","argv":["/usr/bin/bash"],"pid":7,"foreground":{"name":"claude","pid":9}}"#
            ),
            "an agent runs in the shell"
        );
        assert!(
            !at_prompt(r#"{"address":"t13","argv":["claude"],"pid":7,"foreground":{"pid":7}}"#),
            "hc started the agent itself"
        );
        assert!(!at_prompt(r#"{"address":"t13","argv":["bash"],"pid":7}"#));
        assert!(
            !parse_get(r#"{"address":"t2f","argv":["bash"],"pid":7,"foreground":{"pid":7}}"#)
                .unwrap()
                .at_prompt(&[])
        );
    }

    /// hc's answer to `hello`, as it gives it for `generation`.
    fn greeted(generation: u64) -> String {
        format!(
            r#"{{"id":0,"jsonrpc":"2.0","result":{{"core":{{"id":"f2b6","name":"machine"}},"features":["framed","attach","events","status"],"framed":false,"generation":{generation},"methods":["hello","terminal.list"]}}}}"#
        )
    }

    /// What `list` reads when hc answers its requests with `result` for the list.
    fn listed(result: &str) -> Result<Vec<Terminal>> {
        parse_list(&format!(
            "{}\n{{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{result}}}\n",
            greeted(GENERATION)
        ))
    }

    /// hc's list of these terminals.
    fn list_of(terminals: &[String]) -> String {
        format!(
            r#"{{"hidden_finished":0,"machines":[],"terminals":[{}]}}"#,
            terminals.join(",")
        )
    }

    #[test]
    fn hcs_list_gives_addresses_names_status_place_and_where_and_when_each_was_made() {
        let idle = r#"{"app":"claude-code","state":"idle"}"#;
        let answer = list_of(&[
            described("t1n", r#""opsi-tutor-rust""#, AGENT, AGENT_RUNS, idle),
            described("t1w", "null", AGENT, AGENT_RUNS, "null"),
        ]);
        let terminals = listed(&answer).unwrap();
        assert_eq!(terminals.len(), 2);
        assert_eq!(terminals[0].name.as_deref(), Some("opsi-tutor-rust"));
        assert_eq!(terminals[0].status.as_deref(), Some("idle"));
        assert_eq!(terminals[0].place.as_deref(), Some("learning / 2"));
        assert_eq!(terminals[0].pid, Some(7));
        let live = terminals[0].clone().live();
        assert_eq!(live.instance.as_deref(), Some("1763146931123"));
        assert_eq!(live.cwd.as_deref(), Some(Path::new("/v")));
        let made = chrono::DateTime::parse_from_rfc3339("2025-11-14T19:02:11.123Z").unwrap();
        assert_eq!(live.made, Some(made));
        assert_eq!(terminals[1].name, None);
        assert_eq!(terminals[1].status, None);
        assert!(listed(r#"{"terminals":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn a_listed_terminal_back_at_its_shell_prompt_holds_no_session() {
        let shells = shell_names("/usr/bin/bash\n");
        let shell = r#"["/usr/bin/bash"]"#;
        let answer = list_of(&[
            // A learner's shell, back at its prompt after the agent in it exited.
            described(
                "t2f",
                r#""opsi-dean""#,
                shell,
                r#"{"argv":["/usr/bin/bash"],"cwd":"/v","name":"bash","pid":7}"#,
                "null",
            ),
            // The agent a learner started in that shell.
            described(
                "t2g",
                r#""opsi-dean""#,
                shell,
                r#"{"argv":["claude"],"cwd":"/v","name":"claude","pid":9}"#,
                "null",
            ),
            // At its prompt, but its agent reports a status.
            described(
                "t2h",
                "null",
                shell,
                r#"{"argv":["/usr/bin/bash"],"cwd":"/v","name":"bash","pid":7}"#,
                WORKING,
            ),
            // An agent hc started itself.
            described("t13", "null", AGENT, AGENT_RUNS, "null"),
        ]);
        let sessions = sessions_in(listed(&answer).unwrap(), None, &shells).unwrap();
        let ids: Vec<&str> = sessions.iter().map(|live| live.id.as_str()).collect();
        assert_eq!(ids, ["t2g", "t2h", "t13"]);

        let error = sessions_in(listed(&answer).unwrap(), Some("t9"), &shells).unwrap_err();
        assert_eq!(
            error.to_string(),
            "hc does not list this session (t9), so its list cannot be trusted"
        );
        assert!(sessions_in(listed(&answer).unwrap(), Some("t2f"), &shells).is_ok());
    }

    #[test]
    fn hcs_answers_may_hold_blank_lines_and_a_null_error() {
        let answer = list_of(&[described("t1n", "null", AGENT, AGENT_RUNS, "null")]);
        let printed = format!(
            "\n{}\n\n{{\"error\":null,\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{answer}}}\n\n",
            greeted(GENERATION)
        );
        assert_eq!(parse_list(&printed).unwrap().len(), 1);
    }

    #[test]
    fn hc_must_answer_hello_with_the_generation_asked_for() {
        let answer = list_of(&[]);
        let list = format!("{{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{answer}}}");
        let other = parse_list(&format!("{}\n{list}\n", greeted(2))).unwrap_err();
        assert_eq!(
            other.to_string(),
            "hc answered for protocol generation 2, not 1"
        );
        let unasked = parse_list(&format!("{list}\n")).unwrap_err();
        assert!(unasked.to_string().contains("before it said"), "{unasked}");
    }

    #[test]
    fn an_answer_without_a_clear_list_is_an_error() {
        let refused = r#"{"error":{"code":-32000,"data":{"hint":"this core speaks generation 1","kind":"unsupported_generation"},"message":"protocol generation 2 not supported"},"id":0,"jsonrpc":"2.0"}"#;
        assert_eq!(
            parse_list(refused).unwrap_err().to_string(),
            "hc refused: protocol generation 2 not supported"
        );
        assert!(parse_list("hc: core not running").is_err());
        assert!(parse_list("").is_err(), "no answer");
        for answer in [
            "\"core not running\"",
            "{}",
            r#"{"terminals":{}}"#,
            r#"{"terminals":[{"address":"t1"},{"state":"live"}]}"#,
        ] {
            assert!(listed(answer).is_err(), "{answer}");
        }
    }

    #[test]
    fn a_program_that_fails_or_hangs_is_named_with_what_it_printed() {
        let failed = answer(
            "sh",
            &["-c", "echo 'core not running' >&2; exit 3"],
            ANSWER_LIMIT,
        )
        .unwrap_err()
        .to_string();
        assert!(failed.starts_with("sh -c failed"), "{failed}");
        assert!(failed.ends_with(": core not running"), "{failed}");
        let begun = Instant::now();
        let hung = answer("sleep", &["10"], Duration::from_secs(1))
            .unwrap_err()
            .to_string();
        assert_eq!(hung, "sleep 10 did not answer within 1 s");
        assert!(begun.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_program_that_has_exited_is_not_waited_on_for_what_it_left_behind() {
        let begun = Instant::now();
        let printed = answer("sh", &["-c", "sleep 5 & echo listed"], ANSWER_LIMIT).unwrap();
        assert_eq!(printed, "listed\n");
        assert!(
            begun.elapsed() < Duration::from_secs(1),
            "{:?}",
            begun.elapsed()
        );
    }

    /// A shell script that leaves a process behind, which touches `typed` a second later
    /// unless it is killed, and then touches `typed.began`. Killing the shell alone does
    /// not stop it.
    fn types_later(typed: &Path) -> String {
        let typed = typed.display();
        format!("{{ sleep 1; touch '{typed}'; }} & touch '{typed}.began'; wait")
    }

    #[test]
    fn a_program_out_of_time_is_ended_with_all_it_started_before_opsi_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let typed = dir.path().join("typed");
        let mut command = Command::new("sh");
        command
            .args(["-c", &types_later(&typed)])
            .stdin(Stdio::piped());
        let deadline = Instant::now() + Duration::from_millis(300);
        let ran = output_by(command, None, deadline, Ends::Group).unwrap();
        assert!(ran.status.is_none());
        assert!(
            dir.path().join("typed.began").exists(),
            "the script never ran"
        );
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!typed.exists(), "a process the program started ran on");
    }

    #[test]
    fn a_send_called_off_at_its_deadline_never_runs_on() {
        let dir = tempfile::tempdir().unwrap();
        let typed = dir.path().join("typed");
        let script = types_later(&typed);
        let command = until_stdin_closes("sh", &["-c", &script]);
        let deadline = Instant::now() + Duration::from_millis(300);
        let ran = output_by(command, None, deadline, Ends::Group).unwrap();
        assert!(ran.status.is_none());
        assert!(
            dir.path().join("typed.began").exists(),
            "the script never ran"
        );
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!typed.exists());

        let command = until_stdin_closes("sh", &["-c", "echo typed; exit 3"]);
        let ran = output_by(command, None, Instant::now() + ANSWER_LIMIT, Ends::Group).unwrap();
        assert_eq!(ran.status.and_then(|status| status.code()), Some(3));
        assert_eq!(ran.stdout, b"typed\n");
    }

    #[test]
    fn a_send_whose_opsi_dies_never_runs_on() {
        let dir = tempfile::tempdir().unwrap();
        let typed = dir.path().join("typed");
        let script = types_later(&typed);
        let mut child = until_stdin_closes("sh", &["-c", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let began = dir.path().join("typed.began");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !began.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(began.exists(), "the script never ran");
        // Its stdin closes as it would when opsi dies, and nobody kills it.
        drop(child.stdin.take());
        child.wait().unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!typed.exists(), "a process the send started ran on");
    }

    #[test]
    fn no_program_is_started_once_its_deadline_has_passed() {
        // A program that is not there shows whether opsi tried to start one.
        let command = Command::new("/nonexistent/opsi-test-program");
        let ran = output_by(command, None, Instant::now(), Ends::Program).unwrap();
        assert!(ran.status.is_none());
        assert!(ran.stdout.is_empty());
    }

    #[test]
    fn the_sends_lock_is_waited_for_longer_than_any_call_to_hc_holds_it() {
        let send = crate::registry::SEND_HOLD + OVERRUN;
        assert!(LIST + RUN <= LONGEST_HOLD, "a start");
        assert!(send <= LONGEST_HOLD, "a send");
        assert!(LONGEST_HOLD < crate::registry::LOCK_WAIT);
    }
}
