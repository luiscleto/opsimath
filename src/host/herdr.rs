//! The herdr-core host: sessions are `hc` terminals, shown in herdr-app tabs.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::{Host, Live, NewSession, Opened, Registered, Sent, Started};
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
/// How long hc may take to list its terminals before opsi gives up on it.
const LIST_LIMIT: Duration = Duration::from_secs(3);
/// Runs a command under `sh` and kills it once the shell's stdin closes: when opsi lets go
/// at a deadline, or when opsi dies. hc holds a send for a draft only while the `hc send`
/// that asked lives, so a send called off this way is never typed later.
const UNTIL_STDIN_CLOSES: &str = "exec 3<&0
\"$@\" </dev/null &
child=$!
{ read -r _ <&3; kill -9 \"$child\" 2>/dev/null; } &
watcher=$!
wait \"$child\"
status=$?
kill \"$watcher\" 2>/dev/null
exit \"$status\"";

pub struct Herdr;

impl Host for Herdr {
    fn name(&self) -> &'static str {
        NAME
    }

    fn command(&self, session: &NewSession) -> Vec<String> {
        run_command(session, learner_tab(session).as_ref())
    }

    fn start(&self, session: &NewSession) -> Result<Started> {
        let tab = learner_tab(session);
        let command = run_command(session, tab.as_ref());
        let (code, output) = session::run_quiet(&command)?;
        if code != 0 {
            bail!("hc run failed (exit {code}): {}", output.trim());
        }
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
            if session.learner_facing {
                return Opened::Attach(format!("hc attach {}", session.name));
            }
            return Opened::Background;
        };
        let app = session::on_path(APP);
        if app {
            name_tab(tab, session.title);
        }
        if !session.to_front {
            Opened::TabBehind
        } else if app && herdr_app_do(&["tab.select", "--id", tab]) {
            Opened::Tab
        } else {
            Opened::TabUnshown
        }
    }

    fn live(&self) -> Result<Vec<Live>> {
        let terminals = list()?;
        if let Some(current) = terminal_id()
            && !terminals.iter().any(|terminal| terminal.address == current)
        {
            bail!("hc does not list this session ({current}), so its list cannot be trusted");
        }
        let shells = login_shells();
        Ok(terminals
            .into_iter()
            // An agent that reports a status is plainly there.
            .filter(|terminal| terminal.status.is_some() || !terminal.at_prompt(&shells))
            .map(Terminal::live)
            .collect())
    }

    fn close(&self, session: Registered) -> Result<bool> {
        if !last_look(session)? {
            return Ok(false);
        }
        if hc_output(&["kill", session.id]).is_none() {
            bail!("hc kill failed");
        }
        Ok(true)
    }

    fn show(&self, id: &str) -> Result<bool> {
        let in_app = hc_get(id).is_some_and(|terminal| terminal.label(SPACE_LABEL).is_some());
        if !in_app || !session::on_path(APP) {
            return Ok(false);
        }
        // Focusing the pane also shows its space and tab, and puts the keyboard there even
        // when the session shares the tab the learner is in.
        match herdr_app_run(&["pane.focus", "--terminal", id]) {
            Ok(_) => Ok(true),
            // The terminal lives on after the learner closes its tab.
            Err(reason) if reason.contains("no such pane") => Ok(false),
            Err(reason) => bail!("herdr-app could not focus it: {reason}"),
        }
    }

    fn attach(&self, id: &str) -> Vec<String> {
        vec![PROGRAM.to_string(), "attach".to_string(), id.to_string()]
    }

    fn send(&self, to: Registered, text: &str, seen: &str, deadline: Instant) -> Result<Sent> {
        if !last_look(to)? {
            return Ok(Sent::Replaced);
        }
        let id = to.id;
        let mut args = vec!["send", "--json"];
        // `hc send --if` guards only `idle`; for `done` the caller's check has to do.
        if seen == "idle" {
            args.extend(["--if", "idle"]);
        }
        args.extend(["--", id, text]);
        let mut command = Command::new("sh");
        command
            .args(["-c", UNTIL_STDIN_CLOSES, "sh", PROGRAM])
            .args(&args)
            // From inside an hc terminal, hc wraps the text in a tag naming the sender.
            // Without the caller's terminal id it arrives as typed, which is what a reply
            // should be.
            .env_remove("HC_TERMINAL_ID")
            .stdin(Stdio::piped());
        let (status, printed) = output_by(command, None, deadline)?;
        let printed: Option<serde_json::Value> = serde_json::from_slice(&printed).ok();
        // A send that went in just as the deadline passed has printed its turn.
        let typed = printed
            .as_ref()
            .is_some_and(|value| value.get("turn").is_some());
        let Some(status) = status else {
            return Ok(if typed { Sent::Delivered } else { Sent::Held });
        };
        if status.success() {
            return Ok(Sent::Delivered);
        }
        match printed.and_then(|value| value["error"]["message"].as_str().map(str::to_string)) {
            Some(message) => bail!("{message}"),
            None => bail!("hc send failed ({status})"),
        }
    }

    fn current(&self) -> Result<Option<Live>> {
        let Some(id) = terminal_id() else {
            return Ok(None);
        };
        let Some(terminal) = hc_get(&id) else {
            return Ok(Some(Live {
                id,
                name: None,
                status: None,
                place: None,
                instance: None,
            }));
        };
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

/// Whether the terminal under the session's id is still the one registered, by a fresh
/// list: hc's kill and send take no word on which terminal they are for, so this look is
/// the last opsi can take.
fn last_look(session: Registered) -> Result<bool> {
    let listed = list()?
        .into_iter()
        .find(|terminal| terminal.address == session.id);
    Ok(listed.is_some_and(|terminal| session.holds(&terminal.live())))
}

/// Every live terminal, with what `hc ls` leaves out: when each was made, and its
/// processes. One `hc connect` asks the core for the list. An answer opsi cannot read is an
/// error, never an empty list.
fn list() -> Result<Vec<Terminal>> {
    let mut command = Command::new(PROGRAM);
    command.arg("connect").stdin(Stdio::piped());
    let requests = concat!(
        r#"{"jsonrpc":"2.0","id":0,"method":"hello","params":{"generation":1}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"terminal.list","params":{}}"#,
        "\n"
    );
    let (status, printed) = output_by(command, Some(requests), Instant::now() + LIST_LIMIT)?;
    let Some(status) = status else {
        bail!(
            "hc did not list its terminals within {} s",
            LIST_LIMIT.as_secs()
        );
    };
    if !status.success() {
        bail!("hc connect failed");
    }
    parse_list(&String::from_utf8_lossy(&printed))
}

/// Reads hc's answers to `list`'s requests: the list is the answer to request 1.
fn parse_list(printed: &str) -> Result<Vec<Terminal>> {
    for line in printed.lines() {
        let answer: serde_json::Value =
            serde_json::from_str(line).context("hc answered with something other than JSON")?;
        if let Some(error) = answer.get("error") {
            bail!("hc refused: {error}");
        }
        if answer.get("id").and_then(|id| id.as_u64()) == Some(1) {
            return terminals_in(&answer["result"]);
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

/// A new herdr-app tab for a session the learner works in: in the caller's space, or with
/// no caller, in the space of the vault's sessions, else the space they were last in, else
/// the space the window shows.
fn learner_tab(session: &NewSession) -> Option<Tab> {
    if !session.learner_facing {
        return None;
    }
    let space = match Herdr.current().ok().flatten() {
        Some(caller) => hc_get(&caller.id)?.label(SPACE_LABEL)?.to_string(),
        None => vault_space(session.beside)
            .or_else(|| remembered_space(session.cwd))
            .or_else(shown_space)?,
    };
    Some(Tab {
        space,
        id: new_tab_id(),
    })
}

/// The herdr-app space of the first of these sessions that has one.
fn vault_space(ids: &[String]) -> Option<String> {
    for id in ids {
        if let Some(space) =
            hc_get(id).and_then(|terminal| terminal.label(SPACE_LABEL).map(str::to_string))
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
    if let Some(terminal) = hc_get(id)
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
    let output = Command::new(APP)
        .arg("ls")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    space_ids(&String::from_utf8_lossy(&output.stdout))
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
    let output = Command::new(APP)
        .arg("status")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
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

/// Runs the command until it exits, or until the deadline, when its stdin is closed and it
/// is killed. With `input`, writes it and closes stdin at once. Gives its exit status, None
/// when it ran out of time, and its stdout.
fn output_by(
    mut command: Command,
    input: Option<&str>,
    deadline: Instant,
) -> Result<(Option<ExitStatus>, Vec<u8>)> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("running hc")?;
    let mut stdin = child.stdin.take();
    if let Some(input) = input
        && let Some(mut pipe) = stdin.take()
    {
        // A program that exits without reading answers by its exit status.
        let _ = pipe.write_all(input.as_bytes());
    }
    let mut stdout = child.stdout.take().context("reading hc's output")?;
    let reader = thread::spawn(move || {
        let mut printed = Vec::new();
        let _ = stdout.read_to_end(&mut printed);
        printed
    });
    let status = loop {
        if let Some(status) = child.try_wait().context("waiting for hc")? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            drop(stdin);
            let _ = child.kill();
            child.wait().context("waiting for hc")?;
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    Ok((status, reader.join().unwrap_or_default()))
}

/// What `hc` prints with these arguments, or None if it fails.
fn hc_output(args: &[&str]) -> Option<String> {
    let output = Command::new(PROGRAM)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// One terminal with its labels. Any failure gives None.
fn hc_get(terminal: &str) -> Option<Terminal> {
    parse_get(&hc_output(&["get", terminal, "--json"])?)
}

/// Runs `herdr-app do <command> <args>`. Returns whether it succeeded.
fn herdr_app_do(args: &[&str]) -> bool {
    herdr_app_run(args).is_ok()
}

/// Runs `herdr-app do <command> <args>`, or gives what herdr-app said went wrong.
fn herdr_app_run(args: &[&str]) -> Result<(), String> {
    let output = Command::new(APP)
        .arg("do")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let reason = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|answer| answer.get("error")?.as_str().map(str::to_string))
        .unwrap_or_else(|| text.trim().to_string());
    Err(reason)
}

/// Names a new tab. herdr-app learns of the tab only once it sees the new terminal, so the
/// rename is retried for a short while.
fn name_tab(tab: &str, title: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !herdr_app_do(&["tab.rename", "--id", tab, "--name", title]) {
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(100));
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
            beside: &[],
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
        assert!(learner_tab(&new_session(&argv, false)).is_none());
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

    #[test]
    fn hc_get_gives_a_terminal_with_labels() {
        let shown = r#"{"address":"t133","argv":["claude"],"labels":{"herdr.space":"sp7","herdr.tab":"tb1","where":"learning / 2","n":3},"name":"opsi-examiner-rust","state":"live","status":{"app":"claude-code","state":"working"}}"#;
        let terminal = parse_get(shown).unwrap();
        assert_eq!(terminal.address, "t133");
        assert_eq!(terminal.name.as_deref(), Some("opsi-examiner-rust"));
        assert_eq!(terminal.label("herdr.space"), Some("sp7"));
        assert_eq!(terminal.label("n"), None);
        assert_eq!(terminal.status.as_deref(), Some("working"));
        assert_eq!(terminal.place.as_deref(), Some("learning / 2"));
        assert_eq!(terminal.pid, None);
        assert_eq!(terminal.instance(), None);
        let started =
            parse_get(r#"{"address":"t15w","pid":3472300,"created_ms":1763146931123}"#).unwrap();
        assert_eq!(started.pid, Some(3472300));
        assert_eq!(started.instance().as_deref(), Some("1763146931123"));

        let unlabelled = parse_get(r#"{"address":"t12x","labels":{"herdr.seen":"0"}}"#).unwrap();
        assert_eq!(unlabelled.name, None);
        assert_eq!(unlabelled.label("herdr.tab"), None);
        assert_eq!(unlabelled.status, None);
        assert_eq!(unlabelled.place, None);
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

    /// What `list` reads when hc answers its requests with `result` for the list.
    fn listed(result: &str) -> Result<Vec<Terminal>> {
        parse_list(&format!(
            "{{\"id\":0,\"jsonrpc\":\"2.0\",\"result\":{{}}}}\n{{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{result}}}\n"
        ))
    }

    #[test]
    fn hcs_list_gives_addresses_names_status_place_and_when_each_was_made() {
        let answer = r#"{"hidden_finished":0,"machines":[],"terminals":[{"address":"t1n","name":"opsi-tutor-rust","state":"live","status":{"app":"claude-code","state":"idle"},"labels":{"where":"learning / 1"},"created_ms":1763146931123,"pid":7},{"address":"t1w","state":"live","status":null}]}"#;
        let terminals = listed(answer).unwrap();
        assert_eq!(terminals.len(), 2);
        assert_eq!(terminals[0].name.as_deref(), Some("opsi-tutor-rust"));
        assert_eq!(terminals[0].status.as_deref(), Some("idle"));
        assert_eq!(terminals[0].place.as_deref(), Some("learning / 1"));
        assert_eq!(terminals[0].pid, Some(7));
        let live = terminals[0].clone().live();
        assert_eq!(live.instance.as_deref(), Some("1763146931123"));
        assert_eq!(terminals[1].name, None);
        assert_eq!(terminals[1].status, None);
        assert!(listed(r#"{"terminals":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn an_answer_without_a_clear_list_is_an_error() {
        let refused = r#"{"id":0,"jsonrpc":"2.0","error":{"code":-32000,"message":"unsupported_generation"}}"#;
        assert!(parse_list(refused).is_err());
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
}
