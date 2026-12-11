//! Drives the `opsi` binary against a temporary vault across several simulated days.

use std::path::Path;
use std::process::{Command, Output};

const GRAPH: &str = r#"
[[module]]
id = "r1"
title = "Ownership"

[[node]]
id = "r1.1"
title = "Moves and copies"
module = "r1"

[[node]]
id = "r1.2"
title = "Borrowing"
module = "r1"
requires = ["r1.1"]
covers = { "r1.1" = 0.5 }

[[node]]
id = "r1.3"
title = "Lifetimes"
module = "r1"
requires = ["r1.2"]

[[node]]
id = "r1.4"
title = "Slices"
module = "r1"
check = "code"
check_cmd = "exit 3"
"#;

/// The `opsi` binary with a PATH that holds `sh` and the few tools the tests' checkers and
/// stand-ins run, and nothing else, so no test reaches a session host, herdr-app or agent
/// CLI installed on this machine. A test that wants one puts its stand-in on PATH before
/// these.
fn opsi_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_opsi"));
    command.env("PATH", tools());
    command
}

/// A folder of links to `sh` and the few tools the tests' checkers and stand-ins run.
fn tools() -> std::path::PathBuf {
    let bin = Path::new(env!("CARGO_TARGET_TMPDIR")).join("test-tools");
    let tools = [
        "sh", "head", "sleep", "tr", "cat", "grep", "flock", "mv", "rm", "sed", "touch", "mkdir",
        "true", "chmod",
    ];
    for tool in tools {
        let link = bin.join(tool);
        if link.exists() {
            continue;
        }
        std::fs::create_dir_all(&bin).unwrap();
        let found = ["/usr/bin", "/bin"]
            .map(|dir| Path::new(dir).join(tool))
            .into_iter()
            .find(|path| path.exists())
            .unwrap();
        // Tests run in parallel; whichever links it first is right.
        let _ = std::os::unix::fs::symlink(found, link);
    }
    bin
}

/// A PATH with the vault's stand-in hc and herdr-app first, then `tools`, and nothing else.
fn stand_in_path(vault: &Path) -> String {
    format!("{}:{}", vault.join("fake-bin").display(), tools().display())
}

fn opsi(vault: &Path, now: &str, session: &str, args: &[&str]) -> Output {
    opsi_command()
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", now)
        .env("OPSI_SESSION", session)
        .env("HOME", vault)
        .env_remove("OPSI_ROLE")
        .env_remove("HC_TERMINAL_ID")
        .output()
        .unwrap()
}

/// Sets the vault's agent command, as `opsi config agent` would.
fn give_agent(vault: &Path, command: &str) {
    let path = vault.join("opsimath.toml");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(&format!("\n[agent]\ncommand = {command:?}\n"));
    std::fs::write(&path, text).unwrap();
}

fn ok(vault: &Path, now: &str, session: &str, args: &[&str]) -> String {
    let output = opsi(vault, now, session, args);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "opsi {args:?} failed:\n{stdout}\n{stderr}"
    );
    stdout
}

fn refused(vault: &Path, now: &str, session: &str, args: &[&str]) -> String {
    let output = opsi(vault, now, session, args);
    assert_eq!(
        output.status.code(),
        Some(1),
        "opsi {args:?} should be refused"
    );
    String::from_utf8(output.stderr).unwrap()
}

/// The node's state and note in `opsi map`, after checking that `--json` agrees on the
/// level words, freshness, annotation and flags.
fn map_line(vault: &Path, now: &str, node: &str) -> String {
    let map = ok(vault, now, "map", &["map", "rust"]);
    let Some(line) = map
        .lines()
        .find(|line| line.trim_start().starts_with(&format!("{node} ")))
    else {
        panic!("no line for {node} in\n{map}");
    };

    let json: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "map", &["map", "rust", "--json"])).unwrap();
    let mut nodes = json[0]["modules"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|module| module["nodes"].as_array().unwrap());
    let view = nodes.find(|view| view["id"] == node).unwrap();
    let title = view["title"].as_str().unwrap();
    let prefix = format!("{node} {title}");
    let after_title = line
        .trim_start()
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("expected {prefix:?} in {line:?}"))
        .trim();
    let words = match view["level"].as_u64().unwrap() {
        0 => "not started",
        1 | 2 => "in progress",
        3 => "worked through",
        4 => "confirmed",
        _ => "can teach it",
    };
    let shown = after_title
        .strip_prefix(words)
        .unwrap_or_else(|| panic!("expected {words:?} in {line:?}"))
        .trim();
    let (freshness, shown_ann) = if let Some(rest) = shown.strip_prefix("fading, ") {
        (Some("fading"), rest)
    } else if let Some(rest) = shown.strip_prefix("faded, ") {
        (Some("faded"), rest)
    } else if matches!(shown, "fading" | "faded") {
        (Some(shown), shown)
    } else {
        (None, shown)
    };
    assert_eq!(
        view.get("freshness").and_then(|v| v.as_str()),
        freshness,
        "{view}"
    );
    match shown_ann {
        "" => assert!(
            matches!(
                view["annotation"].as_str(),
                None | Some("review_due") | Some("locked")
            ),
            "{view}"
        ),
        "<- next" | "build part project, <- next" => {
            assert_eq!(view["annotation"], "focus", "{view}")
        }
        "exam ready" | "talk through part project" => {
            assert_eq!(view["annotation"], "gate_ready", "{view}");
        }
        "fading" | "faded" => assert!(
            matches!(
                view["annotation"].as_str(),
                Some("stale") | Some("review_due")
            ),
            "{view}"
        ),
        "placed, unconfirmed" => assert_eq!(view["annotation"], "provisional", "{view}"),
        "under appeal" => assert_eq!(view["annotation"], "under_appeal", "{view}"),
        text => assert_eq!(view["annotation"], text, "{view}"),
    }
    for flag in [
        "focus",
        "gate_ready",
        "review_due",
        "stale",
        "provisional",
        "unlocked",
    ] {
        assert!(view[flag].is_boolean(), "{flag} in {view}");
    }
    if shown.is_empty() {
        words.to_string()
    } else {
        format!("{words}  {shown}")
    }
}

fn log_lines(vault: &Path) -> usize {
    let text = std::fs::read_to_string(vault.join("rust").join("log.jsonl")).unwrap();
    text.lines().count()
}

#[test]
fn a_learner_across_several_days() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let day1 = "2026-11-02T09:00:00+00:00";

    let created = ok(vault, day1, "setup", &["init", vault.to_str().unwrap()]);
    assert!(created.contains("created"));
    assert!(vault.join("CLAUDE.md").is_file());
    ok(vault, day1, "setup", &["topic", "new", "rust"]);
    let empty = ok(vault, day1, "setup", &["map", "rust"]);
    assert!(empty.contains("not planned yet"));
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    let lint = ok(vault, day1, "setup", &["graph", "lint"]);
    assert!(lint.ends_with("0 errors, 0 warnings\n"), "{lint}");
    assert_eq!(map_line(vault, day1, "r1.1"), "not started  <- next");

    // Day 1: placement, a lesson, and three unassisted passes.
    ok(
        vault,
        day1,
        "tutor-1",
        &["record", "rust", "r1.1", "diagnostic", "--level", "1"],
    );
    assert_eq!(map_line(vault, day1, "r1.1"), "in progress  <- next");
    ok(
        vault,
        "2026-11-02T09:30:00+00:00",
        "tutor-1",
        &["record", "rust", "r1.1", "lesson"],
    );
    ok(
        vault,
        "2026-11-02T10:00:00+00:00",
        "tutor-1",
        &[
            "record",
            "rust",
            "r1.1",
            "practice",
            "pass",
            "--assisted",
            "--question",
            "what is moved?",
        ],
    );
    assert_eq!(
        map_line(vault, "2026-11-02T10:00:00+00:00", "r1.1"),
        "in progress  <- next"
    );
    for minute in ["10:10", "10:20"] {
        let now = format!("2026-11-02T{minute}:00+00:00");
        ok(
            vault,
            &now,
            "tutor-1",
            &[
                "record",
                "rust",
                "r1.1",
                "practice",
                "good",
                "--question",
                &format!("move at {minute}"),
            ],
        );
    }
    let third = ok(
        vault,
        "2026-11-02T10:30:00+00:00",
        "tutor-1",
        &[
            "record",
            "rust",
            "r1.1",
            "practice",
            "good",
            "--question",
            "is a String Copy?",
        ],
    );
    assert_eq!(
        third,
        "rust/r1.1: level 2 to 3 (in progress to worked through), next review \
         2026-11-09\n",
        "the streak confirms the placement, so the level no longer waits on an examiner"
    );
    let afternoon = "2026-11-02T15:00:00+00:00";
    assert_eq!(map_line(vault, afternoon, "r1.1"), "worked through");
    assert_eq!(map_line(vault, afternoon, "r1.2"), "not started  <- next");
    assert_eq!(map_line(vault, afternoon, "r1.3"), "not started");

    // Its gate opens tomorrow, and the next lesson after the current focus is listed under Coming up.
    let today = ok(vault, afternoon, "today", &["today"]);
    assert!(
        today.ends_with(
            "\nComing up\n  Tue 2026-11-03 06:30  exam          rust/r1.1 Moves and copies\n  next lesson           rust/r1.3 Lifetimes\n"
        ),
        "{today}"
    );
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, afternoon, "today", &["today", "--json"])).unwrap();
    assert_eq!(
        plan["upcoming"],
        serde_json::json!([
            {"node": "rust/r1.1", "kind": "gate", "opens": "2026-11-03T06:30:00Z"}
        ])
    );
    assert_eq!(plan["titles"]["rust/r1.1"], "Moves and copies");
    let map: serde_json::Value =
        serde_json::from_str(&ok(vault, afternoon, "map", &["map", "rust", "--json"])).unwrap();
    let nodes = &map[0]["modules"][0]["nodes"];
    assert_eq!(nodes[0]["gate_opens"], "2026-11-03T06:30:00Z");
    assert_eq!(nodes[1]["gate_opens"], serde_json::Value::Null);

    // The same evening: too soon for the gate, and the teaching session may not run it.
    let before = log_lines(vault);
    let evening = "2026-11-02T20:00:00+00:00";
    let soon = refused(
        vault,
        evening,
        "exam-1",
        &["record", "rust", "r1.1", "gate", "pass"],
    );
    assert!(soon.contains("its exam opens 20 hours later"), "{soon}");
    let same = refused(
        vault,
        "2026-11-03T12:00:00+00:00",
        "tutor-1",
        &["record", "rust", "r1.1", "gate", "pass"],
    );
    assert!(same.contains("session tutor-1 taught r1.1"), "{same}");
    assert_eq!(log_lines(vault), before);

    // Day 2: the gate is ready, and passes from a fresh session.
    let day2 = "2026-11-03T12:00:00+00:00";
    assert_eq!(map_line(vault, day2, "r1.1"), "worked through  exam ready");
    let today = ok(vault, day2, "today", &["today"]);
    assert!(
        today.contains("Exams ready\n  rust/r1.1 Moves and copies  10 min\n"),
        "{today}"
    );
    assert!(
        today.contains("Next\n  rust/r1.2 Borrowing  30 min\n"),
        "{today}"
    );
    assert!(!today.contains("Notes from the last session"), "{today}");
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, day2, "today", &["today", "--json"])).unwrap();
    assert_eq!(plan["gates"], serde_json::json!(["rust/r1.1"]));
    assert_eq!(plan["titles"]["rust/r1.1"], "Moves and copies");
    assert_eq!(plan["titles"]["rust/r1.2"], "Borrowing");
    let gate = ok(
        vault,
        day2,
        "exam-1",
        &["record", "rust", "r1.1", "gate", "pass"],
    );
    assert!(
        gate.starts_with("rust/r1.1: level 3 to 4 (worked through to confirmed), next review "),
        "{gate}"
    );
    assert_eq!(map_line(vault, day2, "r1.1"), "confirmed");

    // The review it gives is due from the first minute of the day it names, and reviews
    // are never listed under Coming up.
    let review_day = gate.trim_end().rsplit(' ').next().unwrap().to_string();
    let day = chrono::NaiveDate::parse_from_str(&review_day, "%Y-%m-%d").unwrap();
    let eve = format!("{}T23:59:00+00:00", day.pred_opt().unwrap());
    let today = ok(vault, &eve, "today", &["today"]);
    assert!(!today.contains("review  rust/r1.1"), "{today}");
    assert_eq!(ok(vault, &eve, "due", &["due"]), "Nothing due.\n");
    let morning = format!("{review_day}T00:01:00+00:00");
    let due = ok(vault, &morning, "due", &["due"]);
    assert!(
        due.starts_with(&format!("rust/r1.1 Moves and copies  due {review_day}")),
        "{due}"
    );
    assert_eq!(map_line(vault, &morning, "r1.1"), "confirmed");

    // A check that fails, first without recording, then recorded as a lab.
    std::fs::create_dir_all(vault.join("rust").join("labs").join("r1.4")).unwrap();
    let lines = log_lines(vault);
    let output = opsi(
        vault,
        day2,
        "exam-1",
        &["check", "rust", "r1.4", "--no-record"],
    );
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(log_lines(vault), lines);
    let output = opsi(vault, day2, "lab-1", &["check", "rust", "r1.4"]);
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(log_lines(vault), lines + 1);
    let last = ok(vault, day2, "log", &["log", "-n", "1"]);
    assert!(
        last.contains("rust/r1.4  lab  again  by machine\n    check_cmd"),
        "{last}"
    );
    let last: serde_json::Value =
        serde_json::from_str(&ok(vault, day2, "log", &["log", "-n", "1", "--json"])).unwrap();
    assert_eq!(last[0]["node"], "rust/r1.4");
    assert_eq!(last[0]["grade"], "again");
    assert_eq!(last[0]["by"], "machine");
    assert_eq!(last[0]["note"], "check_cmd: exit 3");

    // A month later the review is due and fails: the demonstrated level stays, marked faded.
    let later = "2026-12-20T09:00:00+00:00";
    assert_eq!(map_line(vault, later, "r1.1"), "confirmed  fading");
    let due = ok(vault, later, "due", &["due"]);
    assert!(due.starts_with("rust/r1.1 Moves and copies  due "), "{due}");
    let failed = ok(
        vault,
        later,
        "exam-2",
        &["record", "rust", "r1.1", "review", "fail"],
    );
    assert!(
        failed.starts_with("rust/r1.1: stays at level 4 (confirmed), next review "),
        "{failed}"
    );
    assert_eq!(map_line(vault, later, "r1.1"), "confirmed  faded");

    let next = "2026-12-21T05:00:00+00:00";
    let state: serde_json::Value =
        serde_json::from_str(&ok(vault, next, "state", &["state", "--json"])).unwrap();
    let node = &state["topics"][0]["modules"][0]["nodes"][0];
    assert_eq!(node["id"], "r1.1");
    assert_eq!(node["level"], 4);
    assert_eq!(node["freshness"], "faded");
    assert_eq!(state["today"]["focus"], serde_json::json!(["rust/r1.2"]));
    assert!(vault.join(".opsimath").join("state.json").is_file());
}

#[test]
fn start_and_roles_install_dry_runs() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-14T19:02:11+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    give_agent(vault, "claude --model opus");
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();

    let command = without_hc(vault, &[], &["start", "tutor", "rust", "r1.2", "--dry-run"]);
    assert!(
        command.starts_with("hc is not on PATH. Start the agent by hand"),
        "{command}"
    );
    assert!(command.contains(
        " && env OPSI_ROLE=tutor OPSI_SESSION=tutor-rust-20261114-190211 claude --model opus 'You are the tutor for the subject `rust`, lesson `r1.2`"
    ));
    refused(
        vault,
        now,
        "s",
        &["start", "tutor", "rust", "r9.9", "--dry-run"],
    );

    let scout = without_hc(vault, &[], &["start", "scout", "rust", "r2", "--dry-run"]);
    assert!(
        scout.contains("You are the scout for the subject `rust`, module `r2`"),
        "{scout}"
    );
    let bad = refused(vault, now, "s", &["start", "scout", "rust", "../r2"]);
    assert!(bad.contains("cannot be a module id"), "{bad}");

    let examiner = without_hc(vault, &[], &["start", "examiner", "--dry-run"]);
    assert!(
        examiner.contains("You are the examiner of this opsimath vault."),
        "{examiner}"
    );
    ok(vault, now, "s", &["topic", "hold", "rust"]);
    let held = refused(vault, now, "s", &["start", "examiner", "rust"]);
    assert!(held.contains("rust is on hold; resume it first"), "{held}");
    let only = refused(vault, now, "s", &["start", "examiner"]);
    assert!(only.contains("rust is on hold; resume it first"), "{only}");
    ok(vault, now, "setup", &["topic", "new", "go"]);
    ok(vault, now, "s", &["topic", "hold", "go"]);
    let all = refused(vault, now, "s", &["start", "examiner"]);
    assert!(all.contains("every subject is on hold"), "{all}");
    ok(vault, now, "s", &["topic", "resume", "go"]);
    without_hc(vault, &[], &["start", "examiner", "--dry-run"]);
    ok(vault, now, "s", &["topic", "resume", "rust"]);

    let install = ok(vault, now, "s", &["roles", "install", "--dry-run"]);
    assert_eq!(install.lines().count(), 4);
    assert!(install.starts_with("would create "));
    assert!(!vault.join(".config").exists());
    let install = ok(vault, now, "s", &["roles", "install"]);
    assert!(install.starts_with("created "), "{install}");

    let elsewhere = tempfile::tempdir().unwrap();
    let output = opsi_command()
        .args(["roles", "install", "--dry-run"])
        .current_dir(elsewhere.path())
        .env("HOME", elsewhere.path())
        .env_remove("OPSI_VAULT")
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr.contains("roles install takes each role's command from a vault"),
        "{stderr}"
    );
}

/// Runs opsi with no `hc` on PATH and only the given variables set.
fn without_hc(vault: &Path, vars: &[(&str, &str)], args: &[&str]) -> String {
    let empty = vault.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let mut command = opsi_command();
    command
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", "2026-11-14T19:02:11+00:00")
        .env("HOME", vault)
        .env("PATH", &empty)
        .env_remove("OPSI_ROLE")
        .env_remove("OPSI_SESSION")
        .env_remove("HC_TERMINAL_ID");
    for (key, value) in vars {
        command.env(key, value);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn without_a_host_records_are_manual_and_start_prints_env() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    give_agent(vault, "claude --model opus");
    without_hc(vault, &[], &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();

    without_hc(
        vault,
        &[("HC_TERMINAL_ID", "t9z")],
        &["record", "rust", "r1.1", "lesson"],
    );
    let log = std::fs::read_to_string(vault.join("rust").join("log.jsonl")).unwrap();
    assert!(log.contains(r#""session":"manual""#), "{log}");
    assert!(!log.contains(r#""role""#), "{log}");

    let by_hand = without_hc(vault, &[], &["start", "examiner", "rust"]);
    assert!(by_hand.starts_with("hc is not on PATH."), "{by_hand}");
    assert!(
        by_hand.contains(" && env OPSI_ROLE=examiner OPSI_SESSION=examiner-rust-20261114-190211 claude --model opus "),
        "{by_hand}"
    );
}

/// Writes a stand-in `hc` that serves the terminal list of `hc connect` from the file `ls`
/// and `hc get` from files in `<vault>/fake-hc`, notes each command it runs in `calls`, and
/// in `locked` each it runs while the sends lock is held, and
/// records `hc run`, `hc kill` and `hc send` there (a send to a
/// terminal with a `hold-<id>` file waits that many seconds first, as hc does for a
/// draft; `hc get` waits as many seconds as the file `get-sleep` says, and notes the
/// terminal it was asked about in `got`), and a
/// stand-in `herdr-app` that records its calls, fails the first renames while
/// `rename-fails` counts down, finds no pane for a terminal with a `no-pane-<id>` file, and
/// answers `status` from the file `status` and `ls` from the file `app-ls`.
///
/// `hc run` gives the new terminal the creation time in the file `created`, if there is one.
/// As it is asked, a file `ls-at-run` takes the place of `ls`; once it answers, after
/// sleeping as long as the file `run-sleep` says, `ls-after-run` does. With a file
/// `run-fails`, it then fails.
/// After `hc connect` lists terminals, a file `ls-later` takes the place of `ls`, as when
/// the host gives an id to another terminal between two looks.
/// As `hc run`, `hc kill` and `herdr-app do tab.rename` run, each notes in `at-run`,
/// `at-kill` and `at-rename` the terminal, whether a send could look at the registry then
/// (`free`) or not (`held`), and whether the registry names the terminal.
fn fake_tools(vault: &Path) {
    let dir = vault.join("fake-hc");
    let bin = vault.join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let note = r#"
note() {
  if flock -n "$dir/../.opsimath/reply.lock" true; then lock=free; else lock=held; fi
  if grep -q "\"$1\"" "$dir/../.opsimath/sessions.json" 2>/dev/null; then named=registered; else named=unregistered; fi
  echo "$1 $lock $named" >> "$dir/$2"
}
"#;
    let hc = format!(
        r#"#!/bin/sh
dir='{}'
{note}
echo "$1" >> "$dir/calls"
if ! flock -n "$dir/../.opsimath/reply.lock" true 2>/dev/null; then echo "$1" >> "$dir/locked"; fi
case "$1" in
connect)
  cat >/dev/null; echo "${{HC_TERMINAL_ID:-untagged}}" >> "$dir/listed"
  if [ -f "$dir/on-connect.sh" ]; then
    mv "$dir/on-connect.sh" "$dir/running.sh"; sh "$dir/running.sh"; rm "$dir/running.sh"
  fi
  [ -f "$dir/ls" ] || exit 1
  echo '{{"id":0,"jsonrpc":"2.0","result":{{"generation":1}}}}'
  printf '{{"id":1,"jsonrpc":"2.0","result":%s}}\n' "$(cat "$dir/ls")"
  if [ -f "$dir/ls-later" ]; then mv "$dir/ls-later" "$dir/ls"; fi ;;
get)
  echo "$2" >> "$dir/got"
  if [ -f "$dir/get-sleep" ]; then sleep "$(cat "$dir/get-sleep")"; fi
  if [ -f "$dir/get-$2" ]; then cat "$dir/get-$2"
  elif listed=$(grep -o "{{\"address\":\"$2\"[^}}]*}}" "$dir/ls" 2>/dev/null); then echo "$listed"
  else echo '{{"error":{{"kind":"not_found"}}}}'; echo "hc: no terminal $2" >&2; exit 3; fi ;;
run)
  printf '%s\n' "$@" > "$dir/run-args"; note t13z at-run
  if [ -f "$dir/ls-at-run" ]; then mv "$dir/ls-at-run" "$dir/ls"; fi
  if [ -f "$dir/run-sleep" ]; then sleep "$(cat "$dir/run-sleep")"; fi
  if [ -f "$dir/ls-after-run" ]; then mv "$dir/ls-after-run" "$dir/ls"; fi
  if [ -f "$dir/run-fails" ]; then echo "hc: the core went away" >&2; exit 1; fi
  created=$(cat "$dir/created" 2>/dev/null || echo null)
  echo '{{"address":"t13z","labels":{{}},"state":"live","created_ms":'"$created"'}}' ;;
kill)
  echo "$2" >> "$dir/killed"; note "$2" at-kill
  if [ -f "$dir/kill-fails" ]; then
    if [ -f "$dir/ls-after-kill" ]; then mv "$dir/ls-after-kill" "$dir/ls"; fi
    echo "hc: $2 has exited" >&2; exit 1
  fi
  echo "$2 killed" ;;
send)
  shift; guard=none
  while [ "$1" != "--" ]; do if [ "$1" = "--if" ]; then guard="$2"; fi; shift; done
  shift
  if [ -f "$dir/refuse-$1" ]; then echo '{{"error":{{"kind":"blocked","message":"'"$1"' is blocked (waiting)"}}}}'; exit 9; fi
  if [ -f "$dir/hold-$1" ]; then echo "$1" >> "$dir/holding"; sleep "$(cat "$dir/hold-$1")"; fi
  printf '%s %s if=%s\n%s\n--\n' "$1" "${{HC_TERMINAL_ID:-untagged}}" "$guard" "$2" >> "$dir/sent"; echo '{{"started":true}}' ;;
esac
"#,
        dir.display()
    );
    let herdr_app = format!(
        r#"#!/bin/sh
dir='{}'
{note}
if [ "$2" = tab.rename ]; then note t13z at-rename; fi
if [ "$2" = tab.rename ] && [ -f "$dir/after-rename.sh" ]; then sh "$dir/after-rename.sh"; rm "$dir/after-rename.sh"; fi
if [ "$1" = status ]; then if [ -f "$dir/status" ]; then cat "$dir/status"; exit 0; fi; exit 1; fi
if [ "$1" = ls ]; then if [ -f "$dir/app-ls" ]; then cat "$dir/app-ls"; exit 0; fi; exit 1; fi
echo "$*" >> "$dir/herdr-app"
if [ "$2" = pane.focus ] && [ -f "$dir/no-pane-$4" ]; then echo '{{"error": "no such pane"}}'; exit 1; fi
if [ "$2" = tab.rename ] && [ -f "$dir/rename-fails" ]; then
  n=$(cat "$dir/rename-fails")
  if [ "$n" -gt 0 ]; then echo $((n - 1)) > "$dir/rename-fails"; echo '{{"error": "no tab"}}'; exit 1; fi
fi
echo '{{"ok": true}}'
"#,
        dir.display()
    );
    for (name, script) in [("hc", hc), ("herdr-app", herdr_app)] {
        write_program(&bin.join(name), &script);
    }
}

/// Writes a stand-in program through a child process, so this process never holds it open
/// for writing. An `opsi` another test starts meanwhile would inherit that descriptor
/// until it runs, and running the stand-in then fails as "Text file busy".
fn write_program(path: &Path, text: &str) {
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

/// How many times terminal `caller` has asked the stand-in host for its live list. A send
/// waiting for a working session asks once each time it looks again.
fn listings(fake: &Path, caller: &str) -> usize {
    let listed = std::fs::read_to_string(fake.join("listed")).unwrap_or_default();
    listed.lines().filter(|line| *line == caller).count()
}

/// Waits for `done`, and fails the test, naming `what`, if it does not come soon.
fn wait_for(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what} never came");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Runs opsi from terminal `caller` with the stand-in tools first on PATH.
fn fake_opsi(vault: &Path, caller: &str, args: &[&str]) -> Output {
    fake_command(vault, caller, args).output().unwrap()
}

/// The command `fake_opsi` runs, to start it in the background.
fn fake_command(vault: &Path, caller: &str, args: &[&str]) -> Command {
    let mut command = opsi_command();
    command
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", "2026-11-14T19:02:11+00:00")
        .env("HOME", vault)
        .env("PATH", stand_in_path(vault))
        .env("HC_TERMINAL_ID", caller)
        .env_remove("OPSI_ROLE")
        .env_remove("OPSI_SESSION");
    command
}

fn with_fake_hc(vault: &Path, caller: &str, args: &[&str]) -> String {
    let output = fake_opsi(vault, caller, args);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn fake_refused(vault: &Path, caller: &str, args: &[&str]) -> String {
    let output = fake_opsi(vault, caller, args);
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Forgets what the stand-ins recorded so far.
fn clear(fake: &Path) {
    for name in [
        "run-args",
        "killed",
        "herdr-app",
        "sent",
        "at-run",
        "at-kill",
        "at-rename",
    ] {
        let _ = std::fs::remove_file(fake.join(name));
    }
}

/// A vault with the topic `rust` and these live terminals:
/// - t1: the vault's tutor for rust, in space sp7
/// - t2: the vault's examiner for rust
/// - t3: a terminal of another vault holding the name `opsi-examiner-rust-2`
/// - t4: a terminal opsi did not start, holding the name `opsi-examiner-rust-3`
/// - t5: the vault's dean, in tab tbD of space sp7
///
/// The registry also holds t9, a tutor that is gone.
fn fake_world(vault: &Path) {
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    give_agent(vault, "claude --model opus");
    without_hc(vault, &[], &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    fake_tools(vault);
    let fake = vault.join("fake-hc");
    let files = [
        (
            "ls",
            r#"{"terminals":[{"address":"t1","name":"opsi-tutor-rust","status":"idle","where":"learning / 1"},{"address":"t2","name":"opsi-examiner-rust"},{"address":"t3","name":"opsi-examiner-rust-2"},{"address":"t4","name":"opsi-examiner-rust-3"},{"address":"t5","name":"opsi-dean","status":"working","where":"learning / 2"}]}"#,
        ),
        (
            "get-t1",
            r#"{"address":"t1","name":"opsi-tutor-rust","labels":{"herdr.space":"sp7","herdr.tab":"tb1"}}"#,
        ),
        (
            "get-t4",
            r#"{"address":"t4","name":"opsi-examiner-rust-3","labels":{}}"#,
        ),
        (
            "get-t5",
            r#"{"address":"t5","name":"opsi-dean","labels":{"herdr.space":"sp7","herdr.tab":"tbD"}}"#,
        ),
    ];
    std::fs::create_dir_all(&fake).unwrap();
    for (name, text) in files {
        std::fs::write(fake.join(name), text).unwrap();
    }
    let registry = r#"[
  {"id": "t1", "name": "opsi-tutor-rust", "role": "tutor", "topic": "rust", "started": "2026-11-14T18:00:00+00:00"},
  {"id": "t2", "name": "opsi-examiner-rust", "role": "examiner", "topic": "rust", "started": "2026-11-14T18:10:00+00:00"},
  {"id": "t5", "name": "opsi-dean", "role": "dean", "started": "2026-11-14T17:00:00+00:00"},
  {"id": "t9", "name": "opsi-tutor-go", "role": "tutor", "topic": "go", "started": "2026-11-13T09:00:00+00:00"}
]
"#;
    std::fs::create_dir_all(vault.join(".opsimath")).unwrap();
    std::fs::write(vault.join(".opsimath").join("sessions.json"), registry).unwrap();
}

/// The registry as `id name role topic node` lines.
fn registered(vault: &Path) -> Vec<String> {
    let text = read(&vault.join(".opsimath").join("sessions.json"));
    let entries: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut lines = Vec::new();
    for entry in entries.as_array().unwrap() {
        let mut words = Vec::new();
        for key in ["id", "name", "role", "topic", "node"] {
            if let Some(value) = entry[key].as_str() {
                words.push(value.to_string());
            }
        }
        lines.push(words.join(" "));
    }
    lines
}

/// The tab id the last `hc run` asked for.
fn new_tab(fake: &Path) -> String {
    let run_args = read(&fake.join("run-args"));
    let tab = run_args
        .lines()
        .find_map(|line| line.strip_prefix("herdr.tab="))
        .unwrap()
        .to_string();
    assert_eq!(tab.len(), 34);
    assert!(
        tab.starts_with("tb") && tab != "tb1" && tab != "tbD",
        "{tab}"
    );
    tab
}

#[test]
fn start_replaces_sessions_and_hands_off_from_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");

    let dry = with_fake_hc(vault, "t1", &["start", "examiner", "rust", "--dry-run"]);
    let lines: Vec<&str> = dry.lines().collect();
    assert_eq!(lines.len(), 3, "{dry}");
    assert!(
        lines[0].starts_with("hc run --bg --json --outlive-parent --name opsi-examiner --cwd "),
        "{dry}"
    );
    assert!(
        lines[0].contains(" --label herdr.space=sp7 --label herdr.tab=tb"),
        "{dry}"
    );
    assert!(!lines[0].contains("opsi_"), "{dry}");
    assert_eq!(
        lines[1..],
        [
            "would close opsi-examiner-rust",
            "would close opsi-tutor-rust"
        ]
    );
    assert!(!fake.join("run-args").exists());
    assert!(!fake.join("killed").exists());
    assert!(!fake.join("herdr-app").exists());
    assert_eq!(registered(vault).len(), 4, "a dry run writes nothing");

    let builder = with_fake_hc(vault, "t1", &["start", "builder", "rust", "r1.4"]);
    assert_eq!(builder, "opsi-builder-rust started\n");
    assert!(!read(&fake.join("run-args")).contains("herdr."));
    assert!(!fake.join("killed").exists());
    assert_eq!(
        registered(vault),
        [
            "t1 opsi-tutor-rust tutor rust",
            "t2 opsi-examiner-rust examiner rust",
            "t5 opsi-dean dean",
            "t13z opsi-builder-rust builder rust r1.4"
        ],
        "a start drops the gone t9"
    );
    clear(&fake);

    let clash = with_fake_hc(vault, "t4", &["start", "tutor", "rust", "r1.1"]);
    assert_eq!(
        clash,
        "Tutor rust/r1.1 started. Open it with: hc attach opsi-tutor-rust-2\nclosed opsi-tutor-rust (replaced)\n"
    );
    assert_eq!(read(&fake.join("killed")), "t1\n");
    assert!(!fake.join("herdr-app").exists());
    clear(&fake);

    // opsi closed t1 above, though the stand-in host still lists it; the tutor that
    // replaced it hands off. The stand-in gives every new session the id t13z, so that
    // tutor moves to t7 first, as a real host would have given it an id of its own.
    let path = vault.join(".opsimath").join("sessions.json");
    std::fs::write(&path, read(&path).replace("\"t13z\"", "\"t7\"")).unwrap();
    let runs = vault.join(".opsimath").join("runs.json");
    std::fs::write(&runs, read(&runs).replace("\"t13z\"", "\"t7\"")).unwrap();
    add_live(&fake, "t7", "opsi-tutor-rust-2", None);
    std::fs::write(fake.join("get-t7"), read(&fake.join("get-t1"))).unwrap();
    std::fs::write(fake.join("rename-fails"), "2").unwrap();
    let handoff = with_fake_hc(vault, "t7", &["start", "examiner", "rust"]);
    assert_eq!(
        handoff,
        "Examiner started in a new tab\nclosed opsi-examiner-rust (replaced)\nthis session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t2\nt7\n");
    let run_args = read(&fake.join("run-args"));
    assert!(run_args.contains("\nherdr.space=sp7\n"), "{run_args}");
    assert_eq!(
        registered(vault).last().unwrap(),
        "t13z opsi-examiner examiner rust",
        "one examiner per vault, named without its subject"
    );
    let tab = new_tab(&fake);
    let rename = format!("do tab.rename --id {tab} --name Examiner\n");
    assert_eq!(
        read(&fake.join("herdr-app")),
        format!("{rename}{rename}{rename}do tab.select --id {tab}\n")
    );
}

#[test]
fn a_start_from_outside_any_session_opens_beside_the_vault_and_shows_open_work() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let json = |args: &[&str]| -> serde_json::Value {
        let mut args = args.to_vec();
        args.push("--json");
        let output = fake_opsi(vault, "", &args);
        serde_json::from_slice(&output.stdout).unwrap()
    };

    let lesson = with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2"]);
    assert_eq!(
        lesson,
        "Tutor rust/r1.2 started in a new tab\nclosed opsi-tutor-rust (replaced)\n"
    );
    assert_eq!(read(&fake.join("killed")), "t1\n", "no caller to close");
    assert!(read(&fake.join("run-args")).contains("\nherdr.space=sp7\n"));
    let tab = new_tab(&fake);
    assert_eq!(
        read(&fake.join("herdr-app")),
        format!("do tab.rename --id {tab} --name Tutor rust/r1.2\ndo tab.select --id {tab}\n")
    );
    // No send looks between the terminal's start and its registration, nor while t1 closes;
    // naming the tab waits for neither.
    assert_eq!(read(&fake.join("at-run")), "t13z held unregistered\n");
    assert_eq!(read(&fake.join("at-rename")), "t13z free registered\n");
    assert_eq!(read(&fake.join("at-kill")), "t1 held registered\n");
    clear(&fake);

    // The tutor just started is live; opsi closed t1, which the stand-in host still lists.
    // The stand-in gives every new session the id t13z, so that tutor moves to t7 first, as
    // a real host would have given it an id of its own.
    let path = vault.join(".opsimath").join("sessions.json");
    std::fs::write(&path, read(&path).replace("\"t13z\"", "\"t7\"")).unwrap();
    let runs = vault.join(".opsimath").join("runs.json");
    std::fs::write(&runs, read(&runs).replace("\"t13z\"", "\"t7\"")).unwrap();
    add_live(&fake, "t7", "opsi-tutor-rust-2", None);
    let started = json(&["start", "tutor", "rust", "r1.3"]);
    assert_eq!(started["id"], "t13z");
    assert_eq!(started["run"], "2026-11-14T19:02:11Z", "for a tell to name");
    assert_eq!(started["role"], "tutor");
    assert_eq!(started["title"], "Tutor rust/r1.3");
    assert_eq!(started["started"], true);
    assert_eq!(started["shown"], true);
    assert_eq!(started["closed"], serde_json::json!(["opsi-tutor-rust-2"]));
    assert!(
        started["name"]
            .as_str()
            .unwrap()
            .starts_with("opsi-tutor-rust-")
    );
    clear(&fake);

    let examiner = with_fake_hc(vault, "", &["start", "examiner", "rust"]);
    assert_eq!(
        examiner,
        "examiner is already open: opsi-examiner-rust\n\
         could not bring opsi-examiner-rust to the front; open it in herdr-app or with `hc attach opsi-examiner-rust`\n"
    );
    let open = json(&["start", "examiner", "rust"]);
    assert_eq!(open["id"], "t2");
    assert_eq!(open["run"], "2026-11-14T18:10:00Z");
    let any = json(&["start", "examiner"]);
    assert_eq!(any["id"], "t2", "the examiner whatever its subject");
    assert_eq!(open["name"], "opsi-examiner-rust");
    assert_eq!(open["title"], "Examiner");
    assert_eq!(open["started"], false);
    assert_eq!(open["shown"], false);
    let dean = json(&["start", "dean"]);
    assert_eq!(dean["id"], "t5");
    assert_eq!(dean["started"], false);
    assert_eq!(dean["shown"], true);
    assert_eq!(
        read(&fake.join("herdr-app")),
        "do pane.focus --terminal t5\n"
    );
    assert!(!fake.join("run-args").exists(), "nothing new was started");
    assert!(!fake.join("killed").exists(), "nothing was closed");
    clear(&fake);

    let output = fake_opsi(vault, "", &["start", "tutor", "rust", "r9", "--json"]);
    assert!(!output.status.success(), "{output:?}");
    let failed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(failed["started"], false);
    assert!(
        failed["reason"]
            .as_str()
            .unwrap()
            .contains("no lesson \"r9\""),
        "{failed}"
    );

    std::fs::remove_file(fake.join("get-t1")).unwrap();
    std::fs::remove_file(fake.join("get-t5")).unwrap();
    std::fs::write(fake.join("status"), r#"{"space":"spS","tab":"tbS"}"#).unwrap();
    with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.4"]);
    assert!(
        read(&fake.join("run-args")).contains("\nherdr.space=spS\n"),
        "with no session of the vault in a space, the space the window shows"
    );
    clear(&fake);
    std::fs::remove_file(fake.join("status")).unwrap();
    let unseen = with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.1"]);
    assert!(unseen.contains("Open it with: hc attach"), "{unseen}");
}

#[test]
fn a_vaults_sessions_open_in_the_space_they_were_last_in() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let kept = vault.join(".opsimath").join("herdr-core.json");
    let opened_in = || {
        read(&fake.join("run-args"))
            .lines()
            .find_map(|line| line.strip_prefix("herdr.space="))
            .map(str::to_string)
    };
    let remembered = || {
        let text = read(&kept);
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        value["learner_space"].as_str().map(str::to_string)
    };
    std::fs::write(fake.join("status"), r#"{"space":"spS","tab":"tbS"}"#).unwrap();
    std::fs::write(
        fake.join("app-ls"),
        r#"{"spaces":[{"id":"sp7"},{"id":"spS"}]}"#,
    )
    .unwrap();

    with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2"]);
    assert_eq!(opened_in().as_deref(), Some("sp7"), "beside the dean");
    assert_eq!(remembered().as_deref(), Some("sp7"));
    clear(&fake);

    std::fs::remove_file(fake.join("get-t1")).unwrap();
    std::fs::remove_file(fake.join("get-t5")).unwrap();
    with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.3"]);
    assert_eq!(
        opened_in().as_deref(),
        Some("sp7"),
        "with no session of the vault in a space, the space they were last in, not the one shown"
    );
    clear(&fake);

    std::fs::write(fake.join("app-ls"), r#"{"spaces":[{"id":"spS"}]}"#).unwrap();
    with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.4"]);
    assert_eq!(opened_in().as_deref(), Some("spS"), "sp7 is gone");
    assert_eq!(remembered().as_deref(), Some("spS"), "and replaced");
    clear(&fake);

    std::fs::write(&kept, "garbled").unwrap();
    with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.1"]);
    assert_eq!(opened_in().as_deref(), Some("spS"));
    assert_eq!(remembered().as_deref(), Some("spS"));
    clear(&fake);
    std::fs::remove_file(&kept).unwrap();
    with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2"]);
    assert_eq!(opened_in().as_deref(), Some("spS"));
    clear(&fake);

    std::fs::write(
        fake.join("get-t4"),
        r#"{"address":"t4","name":"opsi-examiner-rust-3","labels":{"herdr.space":"spC"}}"#,
    )
    .unwrap();
    with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    assert_eq!(remembered().as_deref(), Some("spC"), "the dean's space");
    assert!(
        !fake.join("herdr-app").exists(),
        "{}",
        read(&fake.join("herdr-app"))
    );
}

#[test]
fn the_dean_is_one_per_vault_and_hands_off() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");

    let shown = with_fake_hc(vault, "t4", &["start", "dean"]);
    assert_eq!(shown, "dean is already open: opsi-dean\n");
    assert_eq!(
        read(&fake.join("herdr-app")),
        "do pane.focus --terminal t5\n"
    );
    assert!(!fake.join("run-args").exists());
    assert!(!fake.join("killed").exists());
    clear(&fake);

    let from_tutor = with_fake_hc(vault, "t1", &["start", "dean"]);
    assert_eq!(
        from_tutor,
        "dean is already open: opsi-dean\nthis session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t1\n");
    clear(&fake);

    let dry = with_fake_hc(vault, "t5", &["start", "dean", "--dry-run"]);
    let lines: Vec<&str> = dry.lines().collect();
    assert!(lines[0].contains(" --name opsi-dean-2 "), "{dry}");
    assert!(
        lines[0].contains(" --label herdr.space=sp7 --label herdr.tab=tb"),
        "{dry}"
    );
    assert_eq!(lines[1..], ["would close opsi-dean"]);

    let handoff = with_fake_hc(vault, "t5", &["start", "dean"]);
    assert_eq!(
        handoff,
        "Dean started in a new tab\nthis session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t5\n");
    assert_eq!(registered(vault).last().unwrap(), "t13z opsi-dean-2 dean");
    let tab = new_tab(&fake);
    assert_eq!(
        read(&fake.join("herdr-app")),
        format!("do tab.rename --id {tab} --name Dean\ndo tab.select --id {tab}\n")
    );

    let no_topic = fake_refused(vault, "t4", &["start", "tutor"]);
    assert!(no_topic.contains("tutor needs a subject"), "{no_topic}");
}

/// Starts the part of `rust` that `r1.1` belongs to, so it needs no placement check.
fn part_started(vault: &Path) {
    let line = r#"{"ts":"2026-11-14T09:00:00+00:00","node":"r1.1","kind":"lesson","grader":"tutor","session":"tutor-1"}"#;
    let log = vault.join("rust").join("log.jsonl");
    std::fs::write(&log, read(&log) + line + "\n").unwrap();
}

/// What `opsi start --json` printed from outside any session, which must be one object.
fn start_json(vault: &Path, args: &[&str]) -> serde_json::Value {
    let mut full = vec!["start", "--json"];
    full.extend(args);
    let output = fake_opsi(vault, "", &full);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_placement_checks_start_names_its_lesson_and_the_dean_takes_no_subject_alone() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let today: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["today", "--json"])).unwrap();
    let check = today["agenda"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["kind"] == "diagnostic")
        .unwrap();
    assert_eq!(check["start"], serde_json::json!(["dean", "rust", "r1.1"]));

    let alone = fake_refused(vault, "", &["start", "dean", "rust"]);
    assert!(
        alone.contains(
            "the dean takes a subject only with a lesson whose placement check the learner \
             asks for: `opsi start dean <topic> <node>`, or `opsi start dean`"
        ),
        "{alone}"
    );
    let output = fake_opsi(vault, "", &["start", "dean", "rust", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let refused: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(refused["title"], "Dean");
    let unknown = fake_refused(vault, "", &["start", "dean", "rust", "r9"]);
    assert!(
        unknown.contains("subject rust has no lesson \"r9\""),
        "{unknown}"
    );
    let nowhere = fake_refused(vault, "", &["start", "dean", "go", "g1"]);
    assert!(nowhere.contains("go"), "{nowhere}");
}

#[test]
fn a_dean_started_for_a_placement_check_is_told_which_in_its_first_message() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // No dean is open.
    let path = vault.join(".opsimath").join("sessions.json");
    let registry = read(&path).replace(
        r#"  {"id": "t5", "name": "opsi-dean", "role": "dean", "started": "2026-11-14T17:00:00+00:00"},
"#,
        "",
    );
    std::fs::write(&path, registry).unwrap();
    set_live(&fake, &[("t1", "opsi-tutor-rust", Some("idle"))]);

    let started = start_json(vault, &["dean", "rust", "r1.2"]);
    assert_eq!(started["started"], true);
    assert_eq!(started["title"], "Dean");
    assert_eq!(started["warnings"], serde_json::json!([]));
    let run_args = read(&fake.join("run-args"));
    assert!(
        run_args.contains(
            "You are the dean of this opsimath vault. Run `opsi role show dean` and follow it \
             exactly before doing anything else. Then start with the placement check for the \
             part `r1` (Ownership) of the subject `rust` (rust), which the lesson `r1.2` belongs \
             to."
        ),
        "{run_args}"
    );
    assert!(
        registered(vault).contains(&"t13z opsi-dean dean".to_string()),
        "the dean is the vault's, with no subject: {:?}",
        registered(vault)
    );
    assert!(!fake.join("sent").exists(), "a new dean hears it only once");

    // Once the part has started, the plan lists no placement check for it. The dean just
    // started is not in the stand-in host's list, so it counts as closed.
    clear(&fake);
    part_started(vault);
    let started = start_json(vault, &["dean", "rust", "r1.1"]);
    assert_eq!(started["started"], true);
    let run_args = read(&fake.join("run-args"));
    assert!(run_args.contains("You are the dean of this opsimath vault."));
    assert!(!run_args.contains("placement"), "{run_args}");
}

#[test]
fn a_new_dean_stops_asking_hc_where_the_vaults_sessions_are_once_its_time_is_up() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // No dean, and four sessions in no herdr-app space, each slow to describe.
    let registry = r#"[
  {"id": "t1", "name": "opsi-tutor-rust", "role": "tutor", "topic": "rust", "started": "2026-11-14T18:00:00+00:00"},
  {"id": "t2", "name": "opsi-examiner-rust", "role": "examiner", "started": "2026-11-14T18:10:00+00:00"},
  {"id": "t3", "name": "opsi-builder-rust", "role": "builder", "topic": "rust", "started": "2026-11-14T18:20:00+00:00"},
  {"id": "t4", "name": "opsi-scout-rust", "role": "scout", "topic": "rust", "started": "2026-11-14T18:30:00+00:00"}
]
"#;
    std::fs::write(vault.join(".opsimath").join("sessions.json"), registry).unwrap();
    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("idle")),
            ("t2", "opsi-examiner-rust", None),
            ("t3", "opsi-builder-rust", None),
            ("t4", "opsi-scout-rust", None),
        ],
    );
    for name in ["get-t1", "get-t4", "get-t5"] {
        std::fs::remove_file(fake.join(name)).unwrap();
    }
    std::fs::write(fake.join("get-sleep"), "2").unwrap();

    let started = start_json(vault, &["dean", "rust", "r1.1"]);
    assert_eq!(started["started"], true);
    let gets = read(&fake.join("calls"))
        .lines()
        .filter(|call| *call == "get")
        .count();
    assert!(gets <= 2, "asked hc about {gets} of 4 sessions");
}

#[test]
fn a_new_dean_asks_where_the_sessions_that_talk_to_the_learner_are_before_any_other() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // No dean; a builder and a scout, in no herdr-app space, started after the tutor and
    // the examiner.
    let registry = r#"[
  {"id": "t1", "name": "opsi-tutor-rust", "role": "tutor", "topic": "rust", "started": "2026-11-14T18:00:00+00:00"},
  {"id": "t2", "name": "opsi-examiner-rust", "role": "examiner", "started": "2026-11-14T18:10:00+00:00"},
  {"id": "t3", "name": "opsi-builder-rust", "role": "builder", "topic": "rust", "started": "2026-11-14T18:20:00+00:00"},
  {"id": "t4", "name": "opsi-scout-rust", "role": "scout", "topic": "rust", "started": "2026-11-14T18:30:00+00:00"}
]
"#;
    std::fs::write(vault.join(".opsimath").join("sessions.json"), registry).unwrap();
    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("idle")),
            ("t2", "opsi-examiner-rust", None),
            ("t3", "opsi-builder-rust", None),
            ("t4", "opsi-scout-rust", None),
        ],
    );
    std::fs::remove_file(fake.join("get-t4")).unwrap();

    let started = start_json(vault, &["dean"]);
    assert_eq!(started["started"], true);
    let got = read(&fake.join("got"));
    assert!(got.starts_with("t2\nt1\n"), "{got}");
    assert!(read(&fake.join("run-args")).contains("\nherdr.space=sp7\n"));
}

#[test]
fn a_placement_checks_start_reaches_an_open_dean_through_the_learners_channel() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");

    let shown = start_json(vault, &["dean", "rust", "r1.1"]);
    assert_eq!(shown["id"], "t5");
    assert_eq!(shown["run"], "2026-11-14T17:00:00Z");
    assert_eq!(shown["started"], false);
    assert_eq!(shown["warnings"], serde_json::json!([]));
    assert_eq!(
        read(&fake.join("sent")),
        "t5 untagged if=idle\n[tell] Start the placement check for Ownership in rust.\n--\n"
    );
    assert!(!fake.join("run-args").exists(), "nothing new was started");
    assert!(
        !read(&fake.join("herdr-app")).contains("pane.focus"),
        "it stays behind the learner's tab"
    );
    // Logged as a send is, just before it starts and again with how it went.
    let told = message_lines(vault);
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(told[1]["id"], told[0]["id"]);
    assert_eq!(told[1]["kind"], "tell");
    assert_eq!(told[1]["session"], "t5");
    assert_eq!(told[1]["role"], "dean");
    assert_eq!(told[1]["run"], "2026-11-14T17:00:00Z");
    assert_eq!(
        told[1]["text"],
        "Start the placement check for Ownership in rust."
    );
    assert_eq!(told[1]["delivered"], true);
    clear(&fake);

    // Not delivered: the start still worked, and says why in plain words.
    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("idle")),
            ("t5", "opsi-dean", Some("blocked")),
        ],
    );
    let blocked = start_json(vault, &["dean", "rust", "r1.2"]);
    assert_eq!(blocked["id"], "t5");
    assert_eq!(blocked["reason"], serde_json::Value::Null);
    assert_eq!(
        blocked["warnings"],
        serde_json::json!([
            "the dean did not get your request to start the placement check for Ownership in \
             rust: the dean is waiting on a prompt in its own terminal; answer that there first"
        ])
    );
    assert!(!fake.join("sent").exists());
    let told = message_lines(vault);
    assert_eq!(told.len(), 3, "logged as the learner's, delivered or not");
    assert_eq!(
        told[2]["text"],
        "Start the placement check for Ownership in rust."
    );
    assert_eq!(told[2]["delivered"], false);
    let output = fake_opsi(vault, "", &["start", "dean", "rust", "r1.2"]);
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(
            "warning: the dean did not get your request to start the placement check for \
             Ownership in rust: "
        ),
        "{output:?}"
    );

    // A lesson whose part needs no placement check passes nothing on.
    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("idle")),
            ("t5", "opsi-dean", Some("idle")),
        ],
    );
    part_started(vault);
    let plain = start_json(vault, &["dean", "rust", "r1.1"]);
    assert_eq!(plain["id"], "t5");
    assert_eq!(plain["warnings"], serde_json::json!([]));
    assert!(!fake.join("sent").exists());
    assert_eq!(message_lines(vault).len(), 4);
}

#[test]
fn a_placement_checks_start_from_inside_a_session_puts_no_words_in_the_learners_mouth() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");

    let from_tutor = with_fake_hc(vault, "t1", &["start", "dean", "rust", "r1.1"]);
    assert_eq!(
        from_tutor,
        "dean is already open: opsi-dean\n\
         it stays behind the learner's tab; they reach it through the channel, or with `opsi \
         sessions focus opsi-dean`\n\
         this session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t1\n", "the tutor hands off");
    assert!(!fake.join("sent").exists());
    assert!(message_lines(vault).is_empty());

    let dry = with_fake_hc(vault, "t2", &["start", "dean", "rust", "r1.1", "--dry-run"]);
    assert!(!dry.contains("would tell"), "{dry}");
}

#[test]
fn with_the_channel_off_a_placement_checks_start_brings_the_dean_forward_and_types_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    set_live(&fake, &[("t5", "opsi-dean", Some("idle"))]);

    let shown = start_json(vault, &["dean", "rust", "r1.1"]);
    assert_eq!(shown["id"], "t5");
    assert_eq!(shown["shown"], true);
    assert_eq!(shown["warnings"], serde_json::json!([]));
    assert_eq!(
        read(&fake.join("herdr-app")),
        "do pane.focus --terminal t5\n"
    );
    assert!(!fake.join("sent").exists());
    assert!(message_lines(vault).is_empty());
}

#[test]
fn a_part_with_a_blank_title_goes_by_its_id_in_a_placement_checks_request() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let graph = GRAPH.replace("title = \"Ownership\"", "title = \"  \"");
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();

    start_json(vault, &["dean", "rust", "r1.1"]);
    assert_eq!(
        read(&fake.join("sent")),
        "t5 untagged if=idle\n[tell] Start the placement check for r1 in rust.\n--\n"
    );
}

#[test]
fn sessions_are_listed_and_an_agent_claims_the_dean_role() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);

    let listed = with_fake_hc(vault, "t4", &["sessions"]);
    let rows: Vec<String> = listed
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        rows,
        [
            "dean - opsi-dean working learning / 2",
            "examiner rust opsi-examiner-rust -",
            "tutor rust opsi-tutor-rust idle learning / 1",
        ]
    );
    assert_eq!(registered(vault).len(), 4, "listing writes nothing");
    let json: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["sessions", "--json"])).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 3);
    assert_eq!(json[0]["id"], "t5");
    assert_eq!(json[0]["role"], "dean");
    assert_eq!(json[0]["where"], "learning / 2");
    assert_eq!(json[0]["attach"], serde_json::json!(["hc", "attach", "t5"]));
    assert_eq!(json[1]["attach"], serde_json::json!(["hc", "attach", "t2"]));
    let without = without_hc(vault, &[], &["sessions"]);
    assert_eq!(
        without,
        "hc is not on PATH, so opsi cannot see live sessions\n"
    );

    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    let log = read(&vault.join("rust").join("log.jsonl"));
    assert!(log.contains(r#""session":"t1","role":"tutor""#), "{log}");

    let claimed = with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    assert_eq!(
        claimed,
        "this session is now the dean\nanother dean session is open: opsi-dean\n\
         You take over from an earlier dean session that is still open. The learner channel \
         is off, so opsi kept no messages of it; before you first write to the learner, read \
         each subject's `resume.md` and the latest notes in its `sessions/`.\n"
    );
    assert_eq!(
        registered(vault).last().unwrap(),
        "t4 opsi-examiner-rust-3 dean"
    );
    let entries: serde_json::Value =
        serde_json::from_str(&read(&vault.join(".opsimath").join("sessions.json"))).unwrap();
    let claims: Vec<(&str, bool)> = entries
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let claimed = entry["claimed"].as_bool().unwrap_or(false);
            (entry["id"].as_str().unwrap(), claimed)
        })
        .collect();
    assert!(claims.contains(&("t4", true)), "{claims:?}");
    assert!(claims.contains(&("t5", false)), "{claims:?}");
    let again = with_fake_hc(vault, "t5", &["role", "claim", "dean"]);
    assert_eq!(
        again,
        "this session is the dean already\nanother dean session is open: opsi-examiner-rust-3\n"
    );
    assert_eq!(registered(vault).len(), 4);
    let tutor = fake_refused(vault, "t4", &["role", "claim", "tutor"]);
    assert!(
        tutor.contains("only the dean can be claimed; the other roles are started with `opsi start tutor <topic>`"),
        "{tutor}"
    );
    let by_hand = without_hc(vault, &[], &["role", "claim", "dean"]);
    assert!(
        by_hand.ends_with("\nOPSI_ROLE=dean OPSI_SESSION=dean-20261114-1902\n"),
        "{by_hand}"
    );

    let released = with_fake_hc(vault, "t4", &["role", "release"]);
    assert_eq!(released, "this session is no longer the dean\n");
    assert_eq!(registered(vault).len(), 3);
    assert!(
        !registered(vault)
            .iter()
            .any(|entry| entry.starts_with("t4 ")),
        "{:?}",
        registered(vault)
    );
    let twice = fake_refused(vault, "t4", &["role", "release"]);
    assert!(twice.contains("this session is not the dean"), "{twice}");
    let not_dean = fake_refused(vault, "t1", &["role", "release"]);
    assert!(
        not_dean.contains("this session is not the dean"),
        "{not_dean}"
    );
}

#[test]
fn init_starts_the_dean_or_says_how() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    clear(&fake);

    let fresh = vault.join("fresh");
    let asked = with_fake_hc(vault, "t4", &["init", fresh.to_str().unwrap()]);
    assert!(
        asked.contains("\nNo agent CLI is set. Run `opsi config agent <name>` with one of claude, codex, gemini, pi, opencode, cursor-agent (or a command) before sessions can start.\n"),
        "{asked}"
    );
    assert!(
        asked.ends_with(&format!(
            "\nNext: in {}, run `opsi start dean`, or open any agent there, which claims the dean role.\n",
            fresh.display()
        )),
        "{asked}"
    );
    assert!(!fake.join("run-args").exists());
    let unset = fake_refused(vault, "t4", &["init", fresh.to_str().unwrap(), "--start"]);
    assert!(unset.contains("run `opsi config`"), "{unset}");

    give_agent(&fresh, "claude");
    let started = with_fake_hc(vault, "t4", &["init", fresh.to_str().unwrap(), "--start"]);
    assert!(
        started.ends_with("Dean started. Open it with: hc attach opsi-dean-2\n"),
        "{started}"
    );
    assert_eq!(registered(&fresh), ["t13z opsi-dean-2 dean"]);
}

#[test]
fn skill_prints_the_agent_manual_outside_a_vault() {
    let dir = tempfile::tempdir().unwrap();
    let output = opsi_command()
        .arg("--skill")
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env_remove("OPSI_VAULT")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let manual = String::from_utf8(output.stdout).unwrap();
    assert!(manual.starts_with("---\n"), "{manual}");
    assert!(manual.trim().len() > 3);

    let help = opsi_command().arg("--help").output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(
        help.lines().any(|line| {
            line.split_whitespace().collect::<Vec<_>>().join(" ")
                == "--skill Print the manual for agents"
        }),
        "{help}"
    );
}

#[test]
fn config_show_and_start_with_another_agent() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    without_hc(vault, &[], &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();

    let unset = without_hc(vault, &[], &["config", "show"]);
    assert!(
        unset.starts_with("dean      not set: run `opsi config agent <name>`\n"),
        "{unset}"
    );
    let output = opsi_command()
        .args(["start", "tutor", "rust", "--dry-run"])
        .env("OPSI_VAULT", vault)
        .env("HOME", vault)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let err = String::from_utf8(output.stderr).unwrap();
    assert!(
        err.contains("no agent CLI is set to start the tutor: run `opsi config`"),
        "{err}"
    );

    let path = vault.join("opsimath.toml");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n[agent]\ncommand = \"claude\"\nunattended = \"claude --permission-mode auto\"\n\n[roles.examiner]\ncommand = \"opencode --prompt {message}\"\n");
    std::fs::write(&path, &text).unwrap();

    let shown = without_hc(vault, &[], &["config", "show", "--json"]);
    let view: serde_json::Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(view["channel"], false);
    assert_eq!(
        view["host"],
        serde_json::json!({"present": false, "missing": "hc"})
    );
    let lines = view["roles"].as_array().unwrap();
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0]["agent"], "claude");
    assert_eq!(lines[0]["own"], false);
    assert_eq!(lines[2]["agent"], "opencode");
    assert_eq!(lines[2]["own"], true);
    assert_eq!(lines[0]["role"], "dean");
    assert_eq!(lines[0]["from"], "agent.command");
    assert_eq!(
        lines[0]["argv"],
        serde_json::json!(["claude", "<first message>"])
    );
    assert_eq!(lines[2]["role"], "examiner");
    assert_eq!(lines[2]["from"], "role");
    assert_eq!(
        lines[2]["argv"],
        serde_json::json!(["opencode", "--prompt", "<first message>"])
    );
    assert_eq!(lines[3]["from"], "agent.unattended");
    assert_eq!(lines[3]["on_path"], false);
    let text_view = without_hc(vault, &[], &["config"]);
    assert!(text_view.contains("\nexaminer  opencode --prompt '<first message>'\n          warning: opencode is not on PATH\n"), "{text_view}");

    let with = without_hc(
        vault,
        &[],
        &["start", "examiner", "rust", "--with", "codex", "--dry-run"],
    );
    assert!(
        with.contains(" codex --no-daemon 'You are the examiner"),
        "{with}"
    );
    let raw = without_hc(
        vault,
        &[],
        &[
            "start",
            "builder",
            "rust",
            "--with",
            "my-agent --x 'a b'",
            "--dry-run",
        ],
    );
    assert!(
        raw.contains(" my-agent --x 'a b' 'You are the builder"),
        "{raw}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn config_agent_and_role_write_the_vault_settings() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    let path = vault.join("opsimath.toml");
    let template = std::fs::read_to_string(&path).unwrap();

    let shown = without_hc(vault, &[], &["config", "agent", "claude"]);
    assert!(
        shown.starts_with("dean      claude '<first message>'\n"),
        "{shown}"
    );
    assert!(
        shown.contains("\nbuilder   claude --permission-mode auto '<first message>'\n"),
        "{shown}"
    );
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.starts_with(&template),
        "comments and layout are kept"
    );

    let pinned = without_hc(
        vault,
        &[],
        &["config", "role", "examiner", "codex --no-daemon"],
    );
    assert!(
        pinned.contains("\nexaminer  codex --no-daemon '<first message>'\n"),
        "{pinned}"
    );
    let dropped = without_hc(vault, &[], &["config", "role", "examiner", "--default"]);
    assert!(
        dropped.contains("\nexaminer  claude '<first message>'\n"),
        "{dropped}"
    );

    let raw = without_hc(vault, &[], &["config", "agent", "my-agent --x"]);
    assert!(
        raw.contains("\nscout     my-agent --x '<first message>'\n"),
        "{raw}"
    );
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("unattended = \"my-agent")
    );
}

/// A directory holding stand-ins for these programs, to put on PATH.
fn fake_programs(dir: &Path, programs: &[&str]) -> std::path::PathBuf {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for program in programs {
        write_program(&bin.join(program), "#!/bin/sh\n");
    }
    bin
}

#[test]
fn config_show_outside_a_vault_lists_the_known_agents() {
    let dir = tempfile::tempdir().unwrap();
    let bin = fake_programs(dir.path(), &["codex"]);
    let output = opsi_command()
        .args(["config", "show", "--json"])
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env("PATH", &bin)
        .env_remove("OPSI_VAULT")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let view: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(view["vault"], serde_json::Value::Null);
    assert_eq!(view["roles"], serde_json::Value::Null);
    assert_eq!(view["channel"], serde_json::Value::Null);
    assert_eq!(view["host"]["missing"], "hc");
    let agents = view["agents"].as_array().unwrap();
    let names: Vec<&str> = agents.iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "claude",
            "codex",
            "gemini",
            "pi",
            "opencode",
            "cursor-agent"
        ]
    );
    assert_eq!(
        agents[1],
        serde_json::json!({
            "name": "codex",
            "label": "Codex",
            "program": "codex",
            "installed": true,
            "names_model": true,
            "model_flag": "--model",
        })
    );
    assert_eq!(agents[0]["installed"], false);
    assert_eq!(agents[4]["names_model"], false);

    let text = opsi_command()
        .args(["--vault", "not-yet", "config", "show"])
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .env("PATH", &bin)
        .output()
        .unwrap();
    assert!(text.status.success(), "{text:?}");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains("\n  codex         Codex  installed\n"),
        "{text}"
    );
}

#[test]
fn a_role_takes_an_agent_and_a_model() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    let path = vault.join("opsimath.toml");

    let all = without_hc(
        vault,
        &[],
        &["config", "agent", "claude", "--model", "sonnet"],
    );
    assert!(
        all.starts_with("dean      claude --model sonnet '<first message>'\n"),
        "{all}"
    );
    assert!(
        all.contains(
            "\nscout     claude --permission-mode auto --model sonnet '<first message>'\n"
        ),
        "{all}"
    );
    let examiner = without_hc(
        vault,
        &[],
        &[
            "config", "role", "examiner", "--agent", "codex", "--model", "gpt-5",
        ],
    );
    assert!(
        examiner.contains("\nexaminer  codex --no-daemon --model gpt-5 '<first message>'\n"),
        "{examiner}"
    );
    without_hc(
        vault,
        &[],
        &["config", "role", "builder", "--agent", "claude"],
    );

    let shown = without_hc(vault, &[], &["config", "show", "--json"]);
    let view: serde_json::Value = serde_json::from_str(&shown).unwrap();
    let roles = view["roles"].as_array().unwrap();
    let summary: Vec<String> = roles
        .iter()
        .map(|line| {
            format!(
                "{} {} {} {}",
                line["role"], line["agent"], line["model"], line["own"]
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            "\"dean\" \"claude\" \"sonnet\" false",
            "\"tutor\" \"claude\" \"sonnet\" false",
            "\"examiner\" \"codex\" \"gpt-5\" true",
            "\"builder\" \"claude\" null true",
            "\"scout\" \"claude\" \"sonnet\" false",
        ]
    );
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("[roles.builder]\ncommand = \"claude --permission-mode auto\"\n")
    );

    let before = std::fs::read_to_string(&path).unwrap();
    let refused = refused(
        vault,
        "2026-11-14T19:02:11+00:00",
        "manual",
        &[
            "config", "role", "tutor", "--agent", "opencode", "--model", "x",
        ],
    );
    assert!(
        refused.contains("opsi does not know how OpenCode takes a model"),
        "{refused}"
    );
    let custom = refused_with(vault, &["config", "agent", "my-agent", "--model", "x"]);
    assert!(custom.contains("no known agent \"my-agent\""), "{custom}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}

fn refused_with(vault: &Path, args: &[&str]) -> String {
    refused(vault, "2026-11-14T19:02:11+00:00", "manual", args)
}

#[test]
fn the_channel_turns_on_and_off_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    let path = vault.join("opsimath.toml");
    let template = std::fs::read_to_string(&path).unwrap();

    let now = without_hc(vault, &[], &["config", "channel"]);
    assert_eq!(
        now,
        "The learner channel is off: sessions talk to you in their own terminals.\n"
    );
    let on = without_hc(vault, &[], &["config", "channel", "on"]);
    assert!(on.starts_with("The learner channel is on:"), "{on}");
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, format!("{template}\n[learner]\nchannel = true\n"));
    let json = without_hc(vault, &[], &["config", "channel", "--json"]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&json).unwrap(),
        serde_json::json!({"channel": true})
    );
    without_hc(vault, &[], &["config", "channel", "off"]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, format!("{template}\n[learner]\nchannel = false\n"));
}

#[test]
fn init_with_json_asks_nothing_and_reports_an_existing_vault() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    let made = without_hc(
        dir.path(),
        &[],
        &[
            "init",
            vault.to_str().unwrap(),
            "--agent",
            "claude",
            "--model",
            "opus",
            "--channel",
            "--json",
        ],
    );
    let view: serde_json::Value = serde_json::from_str(&made).unwrap();
    assert_eq!(view["existed"], false);
    assert_eq!(view["created"].as_array().unwrap().len(), 4);
    assert_eq!(view["kept"], serde_json::json!([]));
    assert_eq!(view["picked"], serde_json::Value::Null);
    assert_eq!(view["settings"]["channel"], true);
    assert_eq!(view["settings"]["roles"][0]["agent"], "claude");
    assert_eq!(view["settings"]["roles"][0]["model"], "opus");
    let text = std::fs::read_to_string(vault.join("opsimath.toml")).unwrap();
    assert!(text.contains("\n[learner]\nchannel = true\n"), "{text}");
    assert!(
        text.contains("\n[agent]\ncommand = \"claude --model opus\"\n"),
        "{text}"
    );

    let again = without_hc(
        dir.path(),
        &[],
        &["init", vault.to_str().unwrap(), "--json"],
    );
    let view: serde_json::Value = serde_json::from_str(&again).unwrap();
    assert_eq!(view["existed"], true);
    assert_eq!(view["created"], serde_json::json!([]));
    assert_eq!(view["kept"].as_array().unwrap().len(), 4);
    assert_eq!(view["settings"]["roles"][0]["model"], "opus");
    assert_eq!(
        std::fs::read_to_string(vault.join("opsimath.toml")).unwrap(),
        text
    );

    let said = without_hc(dir.path(), &[], &["init", vault.to_str().unwrap()]);
    assert!(
        said.contains(&format!(
            "\n{} is a vault already; init kept its files.\n",
            vault.display()
        )),
        "{said}"
    );

    let other = dir.path().join("other");
    let output = opsi_command()
        .args([
            "init",
            other.to_str().unwrap(),
            "--agent",
            "opencode",
            "--model",
            "x",
        ])
        .env("HOME", dir.path())
        .env_remove("OPSI_VAULT")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!other.exists(), "a refused model makes no vault");
}

#[test]
fn init_with_an_agent_sets_it() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let shown = without_hc(
        vault,
        &[],
        &["init", vault.to_str().unwrap(), "--agent", "codex"],
    );
    assert!(
        shown.contains("\ndean      codex --no-daemon '<first message>'\n"),
        "{shown}"
    );
    let text = std::fs::read_to_string(vault.join("opsimath.toml")).unwrap();
    assert!(
        text.contains("[agent]\ncommand = \"codex --no-daemon\"\n"),
        "{text}"
    );
}

#[test]
fn init_without_a_terminal_uses_the_only_installed_agent() {
    let dir = tempfile::tempdir().unwrap();
    let bin = fake_programs(dir.path(), &["pi"]);
    let vault = dir.path().join("vault");
    let output = opsi_command()
        .args(["init", vault.to_str().unwrap()])
        .env("HOME", dir.path())
        .env("PATH", &bin)
        .env_remove("OPSI_VAULT")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("\nSessions start with pi (`pi`), the only known agent CLI on PATH."),
        "{stdout}"
    );
    let text = std::fs::read_to_string(vault.join("opsimath.toml")).unwrap();
    assert!(text.ends_with("\n[agent]\ncommand = \"pi\"\n"), "{text}");
}

#[test]
fn resources_lists_the_sources_for_a_node() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-02T09:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    assert_eq!(
        ok(vault, now, "setup", &["resources", "rust"]),
        "No resources listed.\n"
    );

    let file = vault.join("rust").join("resources.md");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(
        "\n## r1.2 Borrowing\n\
         - Book, 4.2 References and Borrowing. https://doc.rust-lang.org/book/ch04-02-references-and-borrowing.html. Free. Checked 2026-11-01.\n\
         \n## r9 Gone\n- Old notes.\n",
    );
    std::fs::write(&file, text).unwrap();
    let json = ok(
        vault,
        now,
        "setup",
        &["resources", "rust", "r1.2", "--json"],
    );
    let sections: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        sections,
        serde_json::json!([{
            "node": "rust/r1.2",
            "title": "Borrowing",
            "items": [{
                "text": "Book, 4.2 References and Borrowing",
                "url": "https://doc.rust-lang.org/book/ch04-02-references-and-borrowing.html",
                "note": "Free. Checked 2026-11-01."
            }]
        }])
    );
    assert_eq!(
        ok(vault, now, "setup", &["resources", "rust", "r1.1"]),
        "rust/r1.1 Moves and copies\n  no resources listed\n"
    );
    let lint = ok(vault, now, "setup", &["graph", "lint", "rust"]);
    assert!(
        lint.contains(
            "rust: warning: resources.md has a section for r9, which is not in the graph"
        ),
        "{lint}"
    );

    std::fs::remove_file(&file).unwrap();
    assert_eq!(
        ok(vault, now, "setup", &["resources", "rust", "--json"]),
        "[]\n"
    );
    let error = refused(vault, now, "setup", &["resources", "rust", "r7"]);
    assert!(
        error.contains("subject rust has no lesson \"r7\""),
        "{error}"
    );
}

/// Runs `opsi note` with `stdin` as its input, from terminal `caller` of the stand-in
/// tools when there is one, else with no `hc` on PATH.
fn note(
    vault: &Path,
    caller: Option<&str>,
    vars: &[(&str, &str)],
    args: &[&str],
    stdin: &str,
) -> Output {
    use std::io::Write;
    let empty = vault.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let mut command = opsi_command();
    command
        .arg("note")
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", "2026-11-16T10:00:00+00:00")
        .env("HOME", vault)
        .env_remove("OPSI_ROLE")
        .env_remove("OPSI_SESSION")
        .env_remove("HC_TERMINAL_ID")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    match caller {
        Some(caller) => command
            .env("PATH", stand_in_path(vault))
            .env("HC_TERMINAL_ID", caller),
        None => command.env("PATH", &empty),
    };
    for (key, value) in vars {
        command.env(key, value);
    }
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn noted(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn not_noted(output: Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn agents_write_notes_through_opsi_note() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let topic = vault.join("rust");

    let resume = "Stopped at r1.2, lab half done.\nNext: finish the lab.\n";
    let wrote = noted(note(vault, Some("t1"), &[], &["resume", "rust"], resume));
    assert_eq!(wrote, "wrote rust/resume.md\n");
    assert_eq!(
        read(&topic.join("resume.md")),
        format!("# Resume\n\n{resume}")
    );
    let today = without_hc(vault, &[], &["today"]);
    assert!(
        today.contains(
            "Notes from the last session (rust)\n  Stopped at r1.2, lab half done.\n  Next: finish the lab.\n\n"
        ),
        "{today}"
    );
    let author = |vault: &Path| {
        let today: serde_json::Value =
            serde_json::from_str(&without_hc(vault, &[], &["today", "--json"])).unwrap();
        let resume = &today["resumes"][0];
        (resume["role"].clone(), resume["written"].clone())
    };
    let by_tutor = (
        serde_json::json!("tutor"),
        serde_json::json!("2026-11-16T10:00:00Z"),
    );
    assert_eq!(author(vault), by_tutor);
    // A line from before opsi kept the role still names it, through the run.
    let written = vault.join(".opsimath").join("written.jsonl");
    std::fs::create_dir_all(vault.join(".opsimath")).unwrap();
    std::fs::write(&written, read(&written).replace(r#""role":"tutor","#, "")).unwrap();
    assert!(!read(&written).contains("\"role\""));
    assert_eq!(author(vault), by_tutor);
    let error = not_noted(note(
        vault,
        Some("t1"),
        &[],
        &["resume", "rust"],
        &"line\n".repeat(9),
    ));
    assert!(
        error.contains("the resume note has 9 lines; keep it to 8 or fewer"),
        "{error}"
    );
    assert_eq!(
        read(&topic.join("resume.md")),
        format!("# Resume\n\n{resume}")
    );
    let vars = [("OPSI_ROLE", "examiner"), ("OPSI_SESSION", "exam-9")];
    noted(note(
        vault,
        None,
        &vars,
        &["resume", "rust"],
        "Exam done.\n",
    ));
    assert_eq!(author(vault).0, "examiner", "a session opsi did not start");
    std::fs::write(topic.join("resume.md"), "# Resume\n\nBy hand.\n").unwrap();
    assert_eq!(author(vault).0, serde_json::Value::Null, "a hand edit");
    noted(note(vault, Some("t1"), &[], &["resume", "rust"], resume));

    // t1 is the registered tutor for rust, started on 2026-11-14 with no node.
    let error = not_noted(note(
        vault,
        Some("t1"),
        &[],
        &["session", "rust"],
        "Asked q1.\n",
    ));
    assert!(error.contains("give --name"), "{error}");
    let args = ["session", "rust", "--name", "r1.2"];
    let wrote = noted(note(vault, Some("t1"), &[], &args, "Asked q1.\n"));
    assert_eq!(
        wrote,
        "wrote rust/sessions/2026-11-14-180000-tutor-r1.2-t1.md\n"
    );
    noted(note(vault, Some("t1"), &[], &args, "Asked q1 and q2.\n"));
    let sessions: Vec<_> = std::fs::read_dir(topic.join("sessions")).unwrap().collect();
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        read(
            &topic
                .join("sessions")
                .join("2026-11-14-180000-tutor-r1.2-t1.md")
        ),
        "Asked q1 and q2.\n"
    );

    // Two sessions on the same node and day keep a note each.
    for session in ["tutor-a", "tutor-b"] {
        let vars = [("OPSI_ROLE", "tutor"), ("OPSI_SESSION", session)];
        let wrote = noted(note(
            vault,
            None,
            &vars,
            &args,
            &format!("{session} asked.\n"),
        ));
        assert_eq!(
            wrote,
            format!("wrote rust/sessions/2026-11-16-tutor-r1.2-{session}.md\n")
        );
    }
    let sessions: Vec<_> = std::fs::read_dir(topic.join("sessions")).unwrap().collect();
    assert_eq!(sessions.len(), 3);

    let args = ["session", "rust", "--name", "r1"];
    let error = not_noted(note(vault, None, &[], &args, "Planned r1.\n"));
    assert!(error.contains("set OPSI_ROLE"), "{error}");
    let wrote = noted(note(
        vault,
        None,
        &[("OPSI_ROLE", "dean")],
        &args,
        "Planned r1.\n",
    ));
    assert_eq!(wrote, "wrote rust/sessions/2026-11-16-dean-r1-manual.md\n");

    let args = [
        "misconception",
        "rust",
        "r1.1",
        "a",
        "move",
        "copies",
        "the",
        "heap",
    ];
    let wrote = noted(note(vault, None, &[], &args, ""));
    assert_eq!(wrote, "added a misconception for rust/r1.1\n");
    assert!(
        read(&topic.join("misconceptions.md"))
            .ends_with("\n- 2026-11-16 r1.1: \"a move copies the heap\"\n")
    );
    let args = ["misconception", "rust", "r7", "words"];
    assert!(
        not_noted(note(vault, None, &[], &args, "")).contains("subject rust has no lesson \"r7\"")
    );
}

/// A vault with the topic `rust` and its graph, made without `hc`.
fn rust_vault(vault: &Path) {
    let now = "2026-11-02T09:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
}

#[test]
fn records_from_many_processes_at_once_all_land_intact() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    // Torn lines are rare in one round, so run several.
    let mut children = Vec::new();
    for n in 0..96 {
        let question = format!("question {n} {}", "x".repeat(4000));
        let child = opsi_command()
            .args([
                "record",
                "rust",
                "r1.1",
                "practice",
                "good",
                "--question",
                &question,
            ])
            .env("OPSI_VAULT", vault)
            .env("OPSI_NOW", "2026-11-02T10:00:00+00:00")
            .env("OPSI_SESSION", format!("tutor-{n}"))
            .env("HOME", vault)
            .env_remove("OPSI_ROLE")
            .env_remove("HC_TERMINAL_ID")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        children.push(child);
    }
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let log = read(&vault.join("rust").join("log.jsonl"));
    assert_eq!(log.lines().count(), 96);
    for line in log.lines() {
        serde_json::from_str::<serde_json::Value>(line).unwrap();
    }
    ok(vault, "2026-11-02T10:00:00+00:00", "setup", &["map"]);
}

#[test]
fn a_record_counts_once_when_the_state_file_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    std::fs::create_dir_all(vault.join(".opsimath").join("state.json")).unwrap();
    let output = opsi(
        vault,
        "2026-11-02T10:00:00+00:00",
        "tutor-1",
        &["record", "rust", "r1.1", "lesson"],
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert_eq!(
        stdout,
        "rust/r1.1: level 0 to 1 (not started to in progress), no review scheduled yet\n"
    );
    assert!(stderr.contains("warning: could not write"), "{stderr}");
    assert!(stderr.contains("state.json"), "{stderr}");
    assert_eq!(log_lines(vault), 1);
}

#[test]
fn a_last_line_cut_inside_a_character_is_ignored_and_replaced_by_the_next_record() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    let log = vault.join("rust").join("log.jsonl");
    let lesson = r#"{"ts":"2026-11-02T09:30:00+00:00","node":"r1.1","kind":"lesson","grader":"tutor","session":"tutor-1"}"#;
    let mut bytes =
        format!("{lesson}\n{{\"ts\":\"2026-11-02T09:40:00Z\",\"note\":\"foo ").into_bytes();
    bytes.extend_from_slice(&[0xE2, 0x80]);
    std::fs::write(&log, bytes).unwrap();

    let now = "2026-11-02T10:00:00+00:00";
    let output = opsi(vault, now, "setup", &["map", "rust"]);
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unfinished last line"), "{stderr}");

    let args = [
        "record",
        "rust",
        "r1.1",
        "practice",
        "good",
        "--question",
        "q",
    ];
    let output = opsi(vault, now, "tutor-1", &args);
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("removed the unfinished last line"),
        "{stderr}"
    );
    assert_eq!(read(&log).lines().count(), 2);
}

#[test]
fn messages_are_read_while_a_graph_does_not_parse() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    let said = r#"{"id":"m1","ts":"2026-11-14T19:00:00Z","session":"t1","role":"dean","kind":"say","text":"hello","run":"2026-11-14T19:00:00Z"}"#;
    std::fs::create_dir_all(vault.join(".opsimath")).unwrap();
    std::fs::write(
        vault.join(".opsimath").join("messages.jsonl"),
        format!("{said}\n"),
    )
    .unwrap();
    let graph = vault.join("rust").join("graph.toml");
    std::fs::write(&graph, read(&graph) + "not valid toml = = =\n").unwrap();
    let now = "2026-11-14T19:01:00Z";
    let listed = ok(vault, now, "setup", &["messages"]);
    assert_eq!(listed, "m1 2026-11-14 19:00 t1 dean - say\n    hello\n");
}

#[test]
fn an_unfinished_last_line_is_ignored_and_replaced_by_the_next_record() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    let log = vault.join("rust").join("log.jsonl");
    let lesson = r#"{"ts":"2026-11-02T09:30:00+00:00","node":"r1.1","kind":"lesson","grader":"tutor","session":"tutor-1"}"#;
    std::fs::write(&log, format!("{lesson}\n{{\"ts\":\"2026-11-02T09:4")).unwrap();

    let now = "2026-11-02T10:00:00+00:00";
    let output = opsi(vault, now, "setup", &["map", "rust"]);
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unfinished last line"), "{stderr}");
    assert_eq!(map_line(vault, now, "r1.1"), "in progress  <- next");

    let output = opsi(
        vault,
        now,
        "tutor-1",
        &[
            "record",
            "rust",
            "r1.1",
            "practice",
            "good",
            "--question",
            "q",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("removed the unfinished last line"),
        "{stderr}"
    );
    let text = read(&log);
    assert!(
        text.starts_with(&format!("{lesson}\n{{\"ts\":\"2026-11-02T10:00:00")),
        "{text}"
    );
    assert!(text.ends_with('\n'));
    assert_eq!(text.lines().count(), 2);

    std::fs::write(&log, format!("{lesson}\n{{oops\n{lesson}\n")).unwrap();
    let error = refused(vault, now, "setup", &["map", "rust"]);
    assert!(error.contains("log.jsonl line 2"), "{error}");
}

#[test]
fn an_answer_hc_cannot_vouch_for_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let before = read(&vault.join(".opsimath").join("sessions.json"));

    std::fs::write(fake.join("ls"), "{}").unwrap();
    let error = fake_refused(vault, "t1", &["sessions"]);
    assert!(error.contains("hc gave no list of terminals"), "{error}");
    fake_refused(vault, "t1", &["start", "tutor", "rust"]);
    fake_refused(vault, "t1", &["role", "claim", "dean"]);
    assert!(!fake.join("run-args").exists());

    std::fs::write(
        fake.join("ls"),
        r#"{"terminals":[{"address":"t5","name":"opsi-dean"}]}"#,
    )
    .unwrap();
    let error = fake_refused(vault, "t1", &["start", "tutor", "rust"]);
    assert!(
        error.contains("hc does not list this session (t1)"),
        "{error}"
    );
    assert!(!fake.join("run-args").exists());
    assert_eq!(read(&vault.join(".opsimath").join("sessions.json")), before);
}

#[test]
fn a_dean_that_cannot_be_shown_leaves_the_caller_open() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    std::fs::remove_file(fake.join("get-t5")).unwrap();
    let shown = with_fake_hc(vault, "t1", &["start", "dean"]);
    assert_eq!(
        shown,
        "dean is already open: opsi-dean\ncould not bring opsi-dean to the front; open it in herdr-app or with `hc attach opsi-dean`\n"
    );
    assert!(!fake.join("killed").exists());
}

#[test]
fn a_session_that_cannot_be_registered_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // The claim drops the gone t9, so the start below has nothing to drop.
    with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    let before = registered(vault);

    // The host lists the terminal as soon as it starts it, under the name it was given.
    let listed = r#"{"address":"t13z","name":"opsi-builder-rust"},"#;
    let ls =
        read(&fake.join("ls")).replace(r#""terminals":["#, &format!(r#""terminals":[{listed}"#));
    std::fs::write(fake.join("ls-after-run"), ls).unwrap();
    let state = vault.join(".opsimath");
    let mode = |bits| std::os::unix::fs::PermissionsExt::from_mode(bits);
    std::fs::set_permissions(&state, mode(0o555)).unwrap();
    let output = fake_opsi(vault, "t4", &["start", "builder", "rust", "r1.2"]);
    std::fs::set_permissions(&state, mode(0o755)).unwrap();
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("registering opsi-builder-rust failed, so it was closed"),
        "{stderr}"
    );
    assert_eq!(read(&fake.join("killed")), "t13z\n");
    assert_eq!(registered(vault), before);

    // A terminal the host no longer lists by the time opsi would close it is left alone,
    // and the error says so.
    std::fs::write(fake.join("ls"), read(&fake.join("ls")).replace(listed, "")).unwrap();
    std::fs::set_permissions(&state, mode(0o555)).unwrap();
    let output = fake_opsi(vault, "t4", &["start", "builder", "rust", "r1.2"]);
    std::fs::set_permissions(&state, mode(0o755)).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(
            "registering opsi-builder-rust failed, and opsi-builder-rust was not there to close"
        ),
        "{stderr}"
    );
    assert_eq!(read(&fake.join("killed")), "t13z\n");
    assert_eq!(registered(vault), before);
}

#[test]
fn a_start_whose_hc_run_timed_out_closes_the_terminal_it_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    let before = registered(vault);

    // hc opens the terminal it was asked for, in the vault's folder once the start began,
    // then does not answer in time.
    let listed = &asked_terminal(&vault.canonicalize().unwrap(), BEGAN_MS + 400);
    let ls =
        read(&fake.join("ls")).replace(r#""terminals":["#, &format!(r#""terminals":[{listed}"#));
    std::fs::write(fake.join("ls-at-run"), ls).unwrap();
    std::fs::write(fake.join("run-sleep"), "6").unwrap();
    let stderr = fake_refused(vault, "t4", &["start", "builder", "rust", "r1.2"]);
    assert!(
        stderr.contains("hc run did not answer within 5 s"),
        "{stderr}"
    );
    assert!(
        stderr.contains(
            "opsi-builder-rust did not start, but its terminal had opened, so it was closed: \
             hc run did not answer within 5 s"
        ),
        "{stderr}"
    );
    assert_eq!(read(&fake.join("killed")), "t13z\n");
    assert_eq!(registered(vault), before);

    // When hc opened nothing, nothing is closed, and the error says so.
    std::fs::write(fake.join("ls"), read(&fake.join("ls")).replace(listed, "")).unwrap();
    std::fs::write(fake.join("run-sleep"), "6").unwrap();
    let stderr = fake_refused(vault, "t4", &["start", "builder", "rust", "r1.2"]);
    assert!(
        stderr.contains("did not start, and left no terminal named opsi-builder-rust open"),
        "{stderr}"
    );
    assert_eq!(read(&fake.join("killed")), "t13z\n");
    assert_eq!(registered(vault), before);
}

/// When `fake_command` runs opsi, in milliseconds, as hc gives a terminal's creation time.
const BEGAN_MS: u64 = 1_794_682_931_000;

/// A terminal hc lists under the name a builder's start asks for, opened in `cwd` at `made`,
/// to go first in its list.
fn asked_terminal(cwd: &Path, made: u64) -> String {
    format!(
        r#"{{"address":"t13z","name":"opsi-builder-rust","cwd":"{}","created_ms":{made}}},"#,
        cwd.display()
    )
}

#[test]
fn a_failed_start_closes_no_terminal_that_may_be_another_vaults() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    let before = registered(vault);
    let others = tempfile::tempdir().unwrap();
    let root = vault.canonicalize().unwrap();
    let ls = read(&fake.join("ls"));
    std::fs::write(fake.join("run-fails"), "").unwrap();
    let cases = [
        (
            "another vault's folder",
            others.path().to_path_buf(),
            BEGAN_MS + 400,
        ),
        ("made before the start", root.clone(), BEGAN_MS - 1),
    ];
    for (what, cwd, made) in cases {
        let listed = asked_terminal(&cwd, made);
        let with = ls.replace(r#""terminals":["#, &format!(r#""terminals":[{listed}"#));
        std::fs::write(fake.join("ls"), &ls).unwrap();
        std::fs::write(fake.join("ls-at-run"), with).unwrap();
        let stderr = fake_refused(vault, "t4", &["start", "builder", "rust", "r1.2"]);
        assert!(
            stderr.contains(
                "opsi-builder-rust did not start, and no terminal is plainly the one it opened; \
                 it left open t13z, which hc also names opsi-builder-rust but which may be \
                 another vault's session: close it by hand if it is this start's"
            ),
            "{what}: {stderr}"
        );
        assert_eq!(read(&fake.join("killed")), "", "{what}");
        assert_eq!(registered(vault), before, "{what}");
    }

    // The same terminal, in this vault's folder and made since, is closed.
    let listed = asked_terminal(&root, BEGAN_MS);
    let with = ls.replace(r#""terminals":["#, &format!(r#""terminals":[{listed}"#));
    std::fs::write(fake.join("ls"), &ls).unwrap();
    std::fs::write(fake.join("ls-at-run"), with).unwrap();
    let stderr = fake_refused(vault, "t4", &["start", "builder", "rust", "r1.2"]);
    assert!(
        stderr.contains("did not start, but its terminal had opened, so it was closed"),
        "{stderr}"
    );
    assert_eq!(read(&fake.join("killed")), "t13z\n");
}

#[test]
fn a_start_holds_the_sends_lock_no_longer_than_herdr_allows() {
    use opsimath::host::herdr::{LIST, LONGEST_HOLD, RUN};
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    let _ = std::fs::remove_file(fake.join("locked"));
    with_fake_hc(vault, "t4", &["start", "builder", "rust", "r1.2"]);
    let locked = read(&fake.join("locked"));
    assert!(locked.contains("run"), "{locked}");
    let hold: std::time::Duration = locked
        .lines()
        .map(|call| match call {
            "run" => RUN,
            "connect" | "kill" | "get" => LIST,
            other => panic!("hc {other} under the sends lock"),
        })
        .sum();
    assert!(hold <= LONGEST_HOLD, "{locked}");
}

#[test]
fn a_start_that_registered_its_session_succeeds_whatever_closing_the_others_does() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // Once the new examiner is registered, the vault's state turns read-only, so neither
    // the examiner it replaces nor the tutor it hands off from can leave the registry.
    let state = vault.join(".opsimath");
    std::fs::write(
        fake.join("after-rename.sh"),
        format!("chmod 555 '{}'\n", state.display()),
    )
    .unwrap();
    let output = fake_opsi(vault, "t1", &["start", "examiner", "rust", "--json"]);
    let mode = |bits| std::os::unix::fs::PermissionsExt::from_mode(bits);
    std::fs::set_permissions(&state, mode(0o755)).unwrap();
    assert!(output.status.success(), "{output:?}");
    let printed: Vec<serde_json::Value> = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(printed.len(), 1, "{printed:?}");
    let view = &printed[0];
    assert_eq!(view["id"], "t13z");
    assert_eq!(view["started"], true);
    assert_eq!(view["reason"], serde_json::Value::Null);
    let warnings = view["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings[0]
            .as_str()
            .unwrap()
            .starts_with("could not close opsi-examiner-rust"),
        "{warnings:?}"
    );
    assert!(
        warnings[1]
            .as_str()
            .unwrap()
            .starts_with("could not close opsi-tutor-rust"),
        "{warnings:?}"
    );
    assert!(
        !read(&fake.join("killed")).contains("t1"),
        "the caller is still registered, so it stays open"
    );
    assert!(
        registered(vault)
            .iter()
            .any(|line| line == "t13z opsi-examiner examiner rust")
    );

    // Shown the dean already open, in text, the caller that cannot leave the registry is a
    // warning too.
    clear(&fake);
    add_live(&fake, "t13z", "opsi-examiner", None);
    std::fs::set_permissions(&state, mode(0o555)).unwrap();
    let output = fake_opsi(vault, "t1", &["start", "dean"]);
    std::fs::set_permissions(&state, mode(0o755)).unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.starts_with("warning: could not close opsi-tutor-rust"),
        "{stderr}"
    );
    assert!(!read(&fake.join("killed")).contains("t1"));
}

const LAB_GRAPH: &str = r#"
[[module]]
id = "r1"
title = "Ownership"

[[node]]
id = "r1.1"
title = "Moves and copies"
module = "r1"
check = "code"
check_cmd = "true"

[[node]]
id = "r1.2"
title = "Borrowing"
module = "r1"
check = "code"
check_cmd = "no-such-checker-anywhere"

[[node]]
id = "r1.3"
title = "Lifetimes"
module = "r1"
check = "code"
check_cmd = "./check.sh"
"#;

/// Runs opsi as session `session` with `OPSI_ROLE` set to `role`, when there is one.
fn as_role(vault: &Path, now: &str, session: &str, role: Option<&str>, args: &[&str]) -> Output {
    let mut command = opsi_command();
    command
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", now)
        .env("OPSI_SESSION", session)
        .env("HOME", vault)
        .env_remove("OPSI_ROLE")
        .env_remove("HC_TERMINAL_ID");
    if let Some(role) = role {
        command.env("OPSI_ROLE", role);
    }
    command.output().unwrap()
}

fn lab_vault(vault: &Path) {
    rust_vault(vault);
    std::fs::write(vault.join("rust").join("graph.toml"), LAB_GRAPH).unwrap();
    for node in ["r1.1", "r1.2", "r1.3"] {
        std::fs::create_dir_all(vault.join("rust").join("labs").join(node)).unwrap();
    }
    std::fs::write(
        vault
            .join("rust")
            .join("labs")
            .join("r1.3")
            .join("check.sh"),
        "exit 0\n",
    )
    .unwrap();
}

#[test]
fn reruns_of_the_same_task_count_once_toward_level_3() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    for _ in 0..3 {
        let output = as_role(
            vault,
            now,
            "tutor-1",
            Some("tutor"),
            &["check", "rust", "r1.1"],
        );
        assert!(output.status.success(), "{output:?}");
    }
    assert_eq!(log_lines(vault), 3);
    assert_eq!(map_line(vault, now, "r1.1"), "in progress  <- next");

    let practice = |question: &str| {
        let args = [
            "record",
            "rust",
            "r1.1",
            "practice",
            "good",
            "--question",
            question,
        ];
        let output = as_role(vault, now, "tutor-1", Some("tutor"), &args);
        assert!(output.status.success(), "{output:?}");
    };
    practice("what moves here?");
    practice("what moves here?");
    assert_eq!(map_line(vault, now, "r1.1"), "in progress  <- next");
    practice("is [i32; 3] Copy?");
    assert_eq!(map_line(vault, now, "r1.1"), "worked through");
}

/// Records one practice answer on rust/r1.1 as the tutor and gives the line opsi prints.
fn practice_answer(vault: &Path, now: &str, grade: &str, question: &str, assisted: bool) -> String {
    let mut args = vec![
        "record",
        "rust",
        "r1.1",
        "practice",
        grade,
        "--question",
        question,
    ];
    if assisted {
        args.push("--assisted");
    }
    let output = as_role(vault, now, "tutor-1", Some("tutor"), &args);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn one_miss_among_three_passes_earns_level_3_where_two_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let answer = |grade: &str, question: &str| practice_answer(vault, now, grade, question, false);
    answer("good", "what moves here?");
    answer("good", "is String Copy?");
    let line = answer("again", "is [i32; 3] Copy?");
    assert!(
        line.ends_with(
            "; one more new task passed without help earns level 3, if none is missed\n"
        ),
        "{line}"
    );
    let line = answer("again", "is [i32; 3] Copy?");
    assert!(line.contains("; three more new tasks passed"), "{line}");
    answer("good", "is [i32; 3] Copy?");
    answer("good", "what does clone cost?");
    answer("good", "when is a move a copy?");
    assert_eq!(map_line(vault, now, "r1.1"), "in progress  <- next");
    answer("good", "why can a &str be copied?");
    assert_eq!(map_line(vault, now, "r1.1"), "worked through");
}

#[test]
fn a_question_written_again_differently_is_still_the_task_answered_before() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let answer = |grade: &str, question: &str| practice_answer(vault, now, grade, question, false);
    answer("good", "what moves here?");
    answer("good", "is String Copy?");
    answer("again", "What is a borrow?");
    for again in [
        "What is a borrow",
        "what is a borrow?",
        "What is  a borrow?",
    ] {
        let line = answer("good", again);
        assert!(
            line.contains("; this task was answered before, so its pass adds nothing toward level 3; one more new task"),
            "{again:?}: {line}"
        );
    }
    let line = answer("good", "what does clone cost?");
    assert!(line.starts_with("rust/r1.1: level 2 to 3 "), "{line}");
}

#[test]
fn a_question_that_differs_only_in_the_case_of_a_flag_is_a_new_task() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let answer = |question: &str| practice_answer(vault, now, "good", question, false);
    let line = answer("What does git branch -d do?");
    assert!(line.contains("; two more new tasks passed"), "{line}");
    let line = answer("What does git branch -D do?");
    assert!(
        line.ends_with(
            "no review scheduled yet; \
             one more new task passed without help earns level 3, if none is missed\n"
        ),
        "{line}"
    );
}

/// `opsi record --json` for one practice answer on rust/r1.1, recorded as the tutor.
fn practice_json(vault: &Path, now: &str, grade: &str, question: &str) -> serde_json::Value {
    let args = [
        "record",
        "rust",
        "r1.1",
        "practice",
        grade,
        "--question",
        question,
        "--json",
    ];
    let output = as_role(vault, now, "tutor-1", Some("tutor"), &args);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn record_json_gives_the_passes_to_level_3_and_a_task_answered_before() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let view = practice_json(vault, now, "good", "what moves here?");
    assert_eq!(view["node"], "rust/r1.1");
    assert_eq!(view["notes"], serde_json::json!([]));
    assert_eq!(view["warnings"], serde_json::json!([]));
    assert_eq!(
        view["outcome"],
        serde_json::json!({
            "level_before": 0,
            "level_after": 2,
            "provisional": false,
            "next_review": null,
            "passes_to_3": 2,
            "answered_before": false,
        })
    );
    let view = practice_json(vault, now, "good", "What moves here");
    assert_eq!(view["outcome"]["passes_to_3"], 2);
    assert_eq!(view["outcome"]["answered_before"], true);
    let line = practice_answer(vault, now, "good", "is String Copy?", false);
    assert!(
        line.ends_with(
            "; one more new task passed without help earns level 3, if none is missed\n"
        ),
        "{line}"
    );
    let view = practice_json(vault, now, "good", "what does clone cost?");
    assert_eq!(view["outcome"]["level_after"], 3);
    let outcome = view["outcome"].as_object().unwrap();
    for field in ["passes_to_3", "answered_before"] {
        assert!(!outcome.contains_key(field), "{field} at level 3: {view}");
    }
}

#[test]
fn check_json_gives_the_passes_to_level_3_and_a_lab_answered_before() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    practice_answer(vault, now, "good", "what moves here?", false);
    let check = || -> serde_json::Value {
        let output = as_role(
            vault,
            now,
            "tutor-1",
            Some("tutor"),
            &["check", "rust", "r1.1", "--json"],
        );
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let view = check();
    assert_eq!(view["outcome"]["passes_to_3"], 1);
    assert_eq!(view["outcome"]["answered_before"], false);
    let view = check();
    assert_eq!(view["outcome"]["passes_to_3"], 1);
    assert_eq!(view["outcome"]["answered_before"], true);
    practice_answer(vault, now, "good", "is String Copy?", false);
    let outcome = check()["outcome"].as_object().unwrap().clone();
    assert_eq!(outcome["level_after"], 3);
    for field in ["passes_to_3", "answered_before"] {
        assert!(!outcome.contains_key(field), "{field} at level 3");
    }
}

#[test]
fn a_question_passed_after_a_miss_on_it_adds_nothing_and_the_tutor_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let answer = |grade: &str, question: &str| practice_answer(vault, now, grade, question, false);
    answer("good", "what moves here?");
    answer("good", "is String Copy?");
    let one_more = "one more new task passed without help earns level 3, if none is missed\n";
    let line = answer("again", "is [i32; 3] Copy?");
    assert_eq!(
        line,
        format!("rust/r1.1: stays at level 2 (in progress), no review scheduled yet; {one_more}")
    );
    let line = answer("good", "is [i32; 3] Copy?");
    assert_eq!(
        line,
        format!(
            "rust/r1.1: stays at level 2 (in progress), no review scheduled yet; \
             this task was answered before, so its pass adds nothing toward level 3; {one_more}"
        )
    );
    let line = answer("good", "what moves here?");
    assert!(
        line.ends_with(&format!("its pass adds nothing toward level 3; {one_more}")),
        "{line}"
    );
    let line = answer("good", "what does clone cost?");
    assert!(line.starts_with("rust/r1.1: level 2 to 3 "), "{line}");
}

#[test]
fn a_question_passed_after_help_on_it_does_not_make_up_for_the_help() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    practice_answer(vault, now, "good", "what moves here?", false);
    practice_answer(vault, now, "good", "is String Copy?", true);
    practice_answer(vault, now, "good", "is String Copy?", false);
    let line = practice_answer(vault, now, "good", "what does clone cost?", false);
    assert_eq!(
        line,
        "rust/r1.1: stays at level 2 (in progress), no review scheduled yet; \
         one more new task passed without help earns level 3, if none is missed\n"
    );
    assert_eq!(map_line(vault, now, "r1.1"), "in progress  <- next");
}

#[test]
fn the_lab_view_shows_the_task_the_example_and_the_last_check() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let checker = r#"if [ -f done ]; then echo "2 tests passed"; echo "warning: slow" >&2; else echo "missing done"; exit 1; fi"#;
    std::fs::write(
        vault.join("rust").join("graph.toml"),
        LAB_GRAPH.replace(r#"check_cmd = "true""#, &format!("check_cmd = '{checker}'")),
    )
    .unwrap();
    let folder = vault.join("rust").join("labs").join("r1.1");
    let now = "2026-11-02T10:00:00+00:00";
    let lab = |args: &[&str]| -> serde_json::Value {
        let mut all = vec!["lab", "rust", "r1.1", "--json"];
        all.extend(args);
        serde_json::from_str(&ok(vault, now, "lab", &all)).unwrap()
    };

    let view = lab(&[]);
    assert_eq!(view["node"], "rust/r1.1");
    assert_eq!(view["title"], "Moves and copies");
    assert_eq!(view["exists"], true);
    assert_eq!(view["check_cmd"], checker);
    assert!(view["folder"].as_str().unwrap().ends_with("rust/labs/r1.1"));
    for field in ["task", "example", "last_check"] {
        assert_eq!(view[field], serde_json::Value::Null, "{field}");
    }

    std::fs::write(folder.join("README.md"), "Make `done` exist.\n").unwrap();
    std::fs::write(
        folder.join("example.md"),
        "touch other\n\n```sh\ntouch other\n```\n",
    )
    .unwrap();
    let output = as_role(
        vault,
        now,
        "tutor-1",
        Some("tutor"),
        &["check", "rust", "r1.1", "--no-record"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let view = lab(&[]);
    assert_eq!(view["task"], "Make `done` exist.\n");
    assert_eq!(view["example"], "touch other\n\n```sh\ntouch other\n```\n");
    assert_eq!(
        view["example_blocks"],
        serde_json::json!([
            {"kind": "prose", "text": "touch other", "source": "touch other\n\n"},
            {
                "kind": "code",
                "info": "sh",
                "text": "touch other",
                "source": "```sh\ntouch other\n```\n",
            },
        ])
    );
    assert_eq!(
        view["last_check"],
        serde_json::json!({
            "at": "2026-11-02T10:00:00Z", "passed": false, "exit": 1,
            "output": "missing done\n", "recorded": false, "assisted": false,
            "unrecorded": "no_record"
        })
    );
    let text = ok(vault, now, "lab", &["lab", "rust", "r1.1"]);
    assert!(
        text.contains(
            "  last    failed (exit 1) Mon 2026-11-02 10:00, not recorded: --no-record\n"
        ),
        "{text}"
    );
    assert!(text.contains("\nTask\n\nMake `done` exist.\n"), "{text}");
    assert!(text.contains("\nWorked example\n\ntouch other\n"), "{text}");
    assert!(
        text.contains("\nLast check output\n\nmissing done\n"),
        "{text}"
    );

    std::fs::write(folder.join("done"), "").unwrap();
    let output = as_role(
        vault,
        now,
        "tutor-1",
        Some("tutor"),
        &["check", "rust", "r1.1"],
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.starts_with("2 tests passed\ncheck passed\n"),
        "still printed as it runs: {stdout}"
    );
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("warning: slow\n")
    );
    let check = &lab(&[])["last_check"];
    assert_eq!(
        (check["passed"].clone(), check["recorded"].clone()),
        (true.into(), true.into())
    );
    let kept = check["output"].as_str().unwrap();
    assert!(
        kept.contains("2 tests passed\n") && kept.contains("warning: slow\n"),
        "{kept}"
    );
    assert_eq!(log_lines(vault), 1, "only the recorded check is evidence");

    std::fs::remove_dir_all(vault.join("rust").join("labs").join("r1.2")).unwrap();
    let text = ok(vault, now, "lab", &["lab", "rust", "r1.2"]);
    assert!(
        text.contains("No lab yet: the builder creates its folder."),
        "{text}"
    );
}

#[test]
fn only_opsi_check_records_a_machine_grade() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let output = as_role(
        vault,
        now,
        "tutor-1",
        Some("tutor"),
        &["record", "rust", "r1.1", "lab", "good"],
    );
    assert!(output.status.success(), "{output:?}");
    let log = read(&vault.join("rust").join("log.jsonl"));
    assert!(log.contains(r#""grader":"tutor""#), "{log}");
    let args = [
        "record", "rust", "r1.1", "lab", "good", "--grader", "machine",
    ];
    let output = as_role(vault, now, "tutor-1", Some("tutor"), &args);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("only `opsi check` records a machine grade"),
        "{stderr}"
    );
    assert_eq!(log_lines(vault), 1);
}

#[test]
fn a_checker_that_cannot_run_records_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    for node in ["r1.2", "r1.3"] {
        let output = as_role(
            vault,
            now,
            "tutor-1",
            Some("tutor"),
            &["check", "rust", node],
        );
        assert!(!output.status.success(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("the checker could not run"), "{stderr}");
        assert!(stderr.contains("nothing was recorded"), "{stderr}");
    }
    assert_eq!(log_lines(vault), 0);
}

#[test]
fn each_role_records_only_its_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let refusals = [
        ("dean", vec!["record", "rust", "r1.1", "lesson"]),
        (
            "examiner",
            vec![
                "record",
                "rust",
                "r1.1",
                "practice",
                "good",
                "--question",
                "q",
            ],
        ),
        ("builder", vec!["record", "rust", "r1.1", "lab", "good"]),
        (
            "scout",
            vec!["record", "rust", "r1.1", "diagnostic", "--level", "2"],
        ),
        (
            "tutor",
            vec!["record", "rust", "r1.1", "diagnostic", "--level", "2"],
        ),
        (
            "tutor",
            vec!["override", "rust", "r1.1", "3", "--note", "knew it"],
        ),
        ("examiner", vec!["check", "rust", "r1.1"]),
    ];
    for (role, args) in &refusals {
        let output = as_role(vault, now, "s", Some(role), args);
        assert!(!output.status.success(), "{role} {args:?}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(&format!("a {role} records only")),
            "{stderr}"
        );
    }
    assert_eq!(log_lines(vault), 0);
    let allowed = [
        (
            "dean",
            vec!["record", "rust", "r1.1", "diagnostic", "--level", "1"],
        ),
        ("tutor", vec!["record", "rust", "r1.1", "lesson"]),
        (
            "tutor",
            vec![
                "record",
                "rust",
                "r1.1",
                "practice",
                "good",
                "--question",
                "q",
            ],
        ),
        ("tutor", vec!["check", "rust", "r1.1"]),
        ("examiner", vec!["check", "rust", "r1.1", "--no-record"]),
    ];
    for (role, args) in &allowed {
        let output = as_role(vault, now, "s", Some(role), args);
        assert!(output.status.success(), "{role} {args:?}: {output:?}");
    }
    let output = as_role(
        vault,
        now,
        "manual",
        None,
        &["record", "rust", "r1.1", "lesson"],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(log_lines(vault), 5);
}

#[test]
fn a_session_that_ran_the_lab_check_cannot_gate_the_node() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let day1 = "2026-11-02T10:00:00+00:00";
    for question in ["q1", "q2"] {
        let args = [
            "record",
            "rust",
            "r1.1",
            "practice",
            "good",
            "--question",
            question,
        ];
        assert!(
            as_role(vault, day1, "tutor-1", None, &args)
                .status
                .success()
        );
    }
    let output = as_role(vault, day1, "lab-1", None, &["check", "rust", "r1.1"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(map_line(vault, day1, "r1.1"), "worked through");

    let day3 = "2026-11-04T10:00:00+00:00";
    let gate = ["record", "rust", "r1.1", "gate", "pass"];
    let output = as_role(vault, day3, "lab-1", None, &gate);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("session lab-1 taught r1.1 (a lab record)"),
        "{stderr}"
    );
    assert!(as_role(vault, day3, "exam-1", None, &gate).status.success());
}

#[test]
fn practice_needs_its_question_text() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    let args = ["record", "rust", "r1.1", "practice", "good"];
    let output = as_role(vault, now, "tutor-1", Some("tutor"), &args);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("a practice record needs --question \"<the question, short>\": the question text is what tells one task from another"),
        "{stderr}"
    );
    assert_eq!(log_lines(vault), 0);
}

#[test]
fn the_vault_option_outranks_opsi_vault() {
    let dir = tempfile::tempdir().unwrap();
    let chosen = dir.path().join("chosen");
    let inherited = dir.path().join("inherited");
    for vault in [&chosen, &inherited] {
        std::fs::create_dir_all(vault).unwrap();
        ok(
            vault,
            "2026-11-02T09:00:00+00:00",
            "setup",
            &["init", vault.to_str().unwrap()],
        );
    }
    ok(
        &chosen,
        "2026-11-02T09:00:00+00:00",
        "setup",
        &["topic", "new", "picked"],
    );
    let now = "2026-11-02T09:00:00+00:00";
    let map = |args: &[&str]| ok(&inherited, now, "setup", args);
    let chosen_path = chosen.to_str().unwrap();
    assert!(map(&["--vault", chosen_path, "map"]).contains("Subject: picked"));
    assert!(map(&["map", "--vault", chosen_path]).contains("Subject: picked"));
    assert!(map(&["map"]).contains("No subjects yet"));
    let error = refused(
        &inherited,
        now,
        "setup",
        &["--vault", dir.path().to_str().unwrap(), "map"],
    );
    assert!(error.contains("is not a vault"), "{error}");
}

#[test]
fn sessions_focus_brings_a_session_of_this_vault_to_the_front() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");

    assert_eq!(
        with_fake_hc(vault, "t4", &["sessions", "focus", "t1"]),
        "showed opsi-tutor-rust\n"
    );
    assert_eq!(
        read(&fake.join("herdr-app")),
        "do pane.focus --terminal t1\n"
    );
    clear(&fake);
    let json = with_fake_hc(vault, "t4", &["sessions", "focus", "opsi-dean", "--json"]);
    let shown: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(shown["shown"], true);
    assert_eq!(shown["id"], "t5");
    assert_eq!(shown["attach"], serde_json::json!(["hc", "attach", "t5"]));
    assert_eq!(
        read(&fake.join("herdr-app")),
        "do pane.focus --terminal t5\n"
    );
    clear(&fake);

    let attach_t2 = serde_json::json!(["hc", "attach", "t2"]);
    let cases = [
        ("t9", "the tutor has closed\n", serde_json::Value::Null),
        ("t3", "there is no such session\n", serde_json::Value::Null),
        (
            "t2",
            "the examiner is not open in a tab of your window, so it cannot be shown\n",
            attach_t2,
        ),
    ];
    for (target, reason, attach) in cases {
        let error = fake_refused(vault, "t4", &["sessions", "focus", target]);
        assert!(error.ends_with(reason), "{target}: {error}");
        let reason = reason.trim_end();
        let output = fake_opsi(vault, "t4", &["sessions", "focus", target, "--json"]);
        assert!(!output.status.success(), "{output:?}");
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(answer["shown"], false);
        assert_eq!(answer["reason"], reason, "{answer}");
        assert_eq!(answer["attach"], attach, "{answer}");
    }
    assert!(!fake.join("herdr-app").exists());

    std::fs::write(fake.join("no-pane-t1"), "").unwrap();
    let output = fake_opsi(vault, "t4", &["sessions", "focus", "t1", "--json"]);
    assert!(!output.status.success(), "{output:?}");
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["shown"], false);
    assert_eq!(
        answer["reason"],
        "the tutor is not open in a tab of your window, so it cannot be shown"
    );
    assert!(!answer.to_string().contains("pane"), "{answer}");
}

#[test]
fn a_failed_gate_at_level_5_keeps_level_5_and_marks_faded() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    let record = |now: &str, session: &str, args: &[&str]| {
        let mut full = vec!["record", "rust", "r1.1"];
        full.extend_from_slice(args);
        ok(vault, now, session, &full);
    };
    for (hour, question) in [("09", "q1"), ("10", "q2"), ("11", "q3")] {
        let now = format!("2026-11-02T{hour}:00:00+00:00");
        record(
            &now,
            "tutor-1",
            &["practice", "good", "--question", question],
        );
    }
    record("2026-11-04T10:00:00+00:00", "exam-1", &["gate", "pass"]);
    record("2026-11-04T10:30:00+00:00", "exam-1", &["teach", "pass"]);
    let held = "2026-12-05T10:00:00+00:00";
    record(held, "exam-2", &["review", "good"]);
    assert_eq!(map_line(vault, held, "r1.1"), "can teach it");

    let lapse = "2026-12-06T10:00:00+00:00";
    record(lapse, "exam-3", &["gate", "fail"]);
    assert_eq!(map_line(vault, lapse, "r1.1"), "can teach it  faded");
    let again = "2026-12-08T10:00:00+00:00";
    record(again, "exam-4", &["gate", "pass"]);
    assert_eq!(map_line(vault, again, "r1.1"), "can teach it");
}

#[test]
fn an_override_at_level_5_needs_a_new_30_day_review_while_a_miss_keeps_level_5() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    let record = |now: &str, session: &str, args: &[&str]| {
        let mut full = vec!["record", "rust", "r1.1"];
        full.extend_from_slice(args);
        ok(vault, now, session, &full);
    };
    record("2026-01-01T10:00:00Z", "t1", &["lesson"]);
    for (minute, question) in [("05", "q1"), ("10", "q2"), ("15", "q3")] {
        let now = format!("2026-01-01T10:{minute}:00Z");
        record(&now, "t1", &["practice", "pass", "--question", question]);
    }
    record("2026-01-02T10:00:00Z", "e1", &["gate", "pass"]);
    record("2026-01-03T10:00:00Z", "e2", &["teach", "pass"]);
    let held = "2026-02-03T10:00:00Z";
    record(held, "e3", &["review", "good"]);
    assert_eq!(map_line(vault, held, "r1.1"), "can teach it");

    record("2026-03-11T10:00:00Z", "e4", &["review", "again"]);
    assert_eq!(
        map_line(vault, "2026-03-11T10:00:00Z", "r1.1"),
        "can teach it  faded"
    );
    let next_day = "2026-03-12T10:00:00Z";
    record(next_day, "e5", &["review", "good"]);
    assert_eq!(map_line(vault, next_day, "r1.1"), "can teach it");

    let overridden = "2026-04-15T10:00:00Z";
    ok(
        vault,
        overridden,
        "learner",
        &["override", "rust", "r1.1", "4", "--note", "reset to 4"],
    );
    record("2026-04-16T10:00:00Z", "e6", &["review", "good"]);
    let taught = "2026-04-16T10:05:00Z";
    record(taught, "e6", &["teach", "pass"]);
    assert_eq!(map_line(vault, taught, "r1.1"), "confirmed");
    let long_after = "2026-05-17T10:00:00Z";
    record(long_after, "e7", &["review", "good"]);
    assert_eq!(map_line(vault, long_after, "r1.1"), "can teach it");
}

#[test]
fn builders_and_scouts_leave_the_resume_note_to_the_learners_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    for role in ["builder", "scout"] {
        let output = note(
            vault,
            None,
            &[("OPSI_ROLE", role)],
            &["resume", "rust"],
            "Lab ready.\n",
        );
        let error = not_noted(output);
        assert!(
            error.contains(&format!("a {role} does not write the resume note")),
            "{error}"
        );
        assert!(error.contains("opsi note session"), "{error}");
    }
    for role in ["dean", "tutor", "examiner"] {
        noted(note(
            vault,
            None,
            &[("OPSI_ROLE", role)],
            &["resume", "rust"],
            "Next: r1.2.\n",
        ));
    }
    noted(note(vault, None, &[], &["resume", "rust"], "Next: r1.2.\n"));
}

#[test]
fn a_topic_argument_cannot_leave_the_vault() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    rust_vault(&vault);
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(outside.join("sessions")).unwrap();
    std::fs::write(outside.join("graph.toml"), GRAPH).unwrap();
    let now = "2026-11-02T10:00:00+00:00";
    let attempts: [&[&str]; 4] = [
        &["resources", "../outside"],
        &["start", "tutor", "../outside", "--dry-run"],
        &["record", "../outside", "r1.1", "lesson"],
        &["map", "../outside"],
    ];
    for args in attempts {
        let output = opsi(&vault, now, "s", args);
        assert!(!output.status.success(), "{args:?}: {output:?}");
    }
    let tries: [&[&str]; 3] = [
        &["resume", "../outside"],
        &["session", "../outside", "--name", "r1.1"],
        &["misconception", "../outside", "r1.1", "w"],
    ];
    for args in tries {
        let error = not_noted(note(&vault, None, &[("OPSI_ROLE", "tutor")], args, "x\n"));
        assert!(error.contains("subject name \"../outside\""), "{error}");
    }
    assert!(!outside.join("resume.md").exists());
    assert!(!outside.join("misconceptions.md").exists());
    assert_eq!(
        std::fs::read_dir(outside.join("sessions")).unwrap().count(),
        0
    );
}

/// Adds a terminal to the fake host's live list.
fn add_live(fake: &Path, address: &str, name: &str, status: Option<&str>) {
    let mut ls: serde_json::Value = serde_json::from_str(&read(&fake.join("ls"))).unwrap();
    let mut item = serde_json::json!({"address": address, "name": name});
    if let Some(status) = status {
        item["status"] = status.into();
    }
    ls["terminals"].as_array_mut().unwrap().push(item);
    std::fs::write(fake.join("ls"), ls.to_string()).unwrap();
}

/// The fake host's live list: these terminals, each with a status or none.
fn set_live(fake: &Path, terminals: &[(&str, &str, Option<&str>)]) {
    let mut items = Vec::new();
    for (address, name, status) in terminals {
        let mut item = serde_json::json!({"address": address, "name": name});
        if let Some(status) = status {
            item["status"] = (*status).into();
        }
        items.push(item);
    }
    let ls = serde_json::json!({ "terminals": items });
    std::fs::write(fake.join("ls"), ls.to_string()).unwrap();
}

/// Turns on `[learner] channel` in the vault's settings.
fn open_channel(vault: &Path) {
    let path = vault.join("opsimath.toml");
    let text = read(&path) + "\n[learner]\nchannel = true\n";
    std::fs::write(path, text).unwrap();
}

/// What `opsi reply --json` answered, and whether it exited 0.
fn reply_json(vault: &Path, ask: &str, text: &str) -> (bool, serde_json::Value) {
    let output = fake_opsi(vault, "t4", &["reply", ask, text, "--json"]);
    let answer = serde_json::from_slice(&output.stdout).unwrap();
    (output.status.success(), answer)
}

fn refusal(vault: &Path, ask: &str) -> String {
    let (delivered, answer) = reply_json(vault, ask, "an answer");
    assert!(!delivered, "{answer}");
    assert_eq!(answer["delivered"], false);
    answer["reason"].as_str().unwrap().to_string()
}

#[test]
fn a_reply_reaches_the_session_that_asked_once() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");

    assert_eq!(
        with_fake_hc(vault, "t1", &["ask", "What does a move copy?"]),
        "m1\n"
    );
    let listed: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["sessions", "--json"])).unwrap();
    let question = |id: &str| {
        let sessions = listed.as_array().unwrap();
        sessions.iter().find(|s| s["id"] == id).unwrap()["question"].clone()
    };
    assert_eq!(question("t1"), "m1");
    assert_eq!(question("t5"), serde_json::Value::Null);

    let answer = "the pointer, length and capacity,\nnot the heap data";
    let (delivered, json) = reply_json(vault, "m1", answer);
    assert!(delivered, "{json}");
    assert_eq!(json, serde_json::json!({"delivered": true, "reason": null}));
    assert_eq!(
        read(&fake.join("sent")),
        format!("t1 untagged if=idle\n[m1] {answer}\n--\n"),
        "one send, to t1, after the question's id, held to an idle session"
    );
    clear(&fake);

    assert_eq!(refusal(vault, "m1"), "that question was already answered");
    assert_eq!(refusal(vault, "m9"), "there is no such question");
    let error = fake_refused(vault, "t4", &["reply", "m1", "again"]);
    assert_eq!(error, "not delivered: that question was already answered\n");

    with_fake_hc(vault, "t1", &["ask", "Which trait makes a copy?"]);
    // The learner speaks before answering, so the tutor may ask again.
    let messages = vault.join(".opsimath").join("messages.jsonl");
    let told = r#"{"id":"m6","ts":"2026-11-14T19:02:11Z","session":"t1","role":"tutor","topic":"rust","kind":"tell","text":"which one?","delivered":true}"#;
    std::fs::write(&messages, read(&messages) + told + "\n").unwrap();
    let newer = with_fake_hc(vault, "t1", &["ask", "Is String Copy?"]);
    assert_eq!(
        newer, "m7\n",
        "a reply to an unknown question is not logged"
    );
    assert_eq!(
        refusal(vault, "m5"),
        "the tutor has asked a newer question since; answer that one"
    );

    let log = with_fake_hc(
        vault,
        "t4",
        &["messages", "--session", "t1", "--after", "m4"],
    );
    assert_eq!(
        log,
        "m5 2026-11-14 19:02 t1 tutor rust ask (superseded)\n    Which trait makes a copy?\n\
         m6 2026-11-14 19:02 t1 tutor rust tell\n    which one?\n\
         m7 2026-11-14 19:02 t1 tutor rust ask (open)\n    Is String Copy?\n\
         m8 2026-11-14 19:02 t1 tutor rust reply to m5, not delivered: the tutor has asked a newer question since; answer that one\n    an answer\n"
    );
    let all: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    let kinds: Vec<String> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|m| format!("{} {} {}", m["id"], m["kind"], m["delivered"]))
        .collect();
    assert_eq!(
        kinds,
        [
            r#""m1" "ask" null"#,
            r#""m2" "reply" true"#,
            r#""m3" "reply" false"#,
            r#""m4" "reply" false"#,
            r#""m5" "ask" null"#,
            r#""m6" "tell" true"#,
            r#""m7" "ask" null"#,
            r#""m8" "reply" false"#,
        ]
    );
    assert_eq!(all[0]["state"], "answered");
    assert_eq!(all[0]["role"], "tutor");
    assert_eq!(all[0]["topic"], "rust");
    assert!(!fake.join("sent").exists());
}

#[test]
fn a_reply_waits_for_a_session_that_can_take_it() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t1", &["ask", "Ready for the lab?"]);
    let caller = ("t4", "opsi-examiner-rust-3", None);

    set_live(&fake, &[("t1", "opsi-tutor-rust", Some("blocked")), caller]);
    assert_eq!(
        refusal(vault, "m1"),
        "the tutor is waiting on a prompt in its own terminal; answer that there first"
    );
    set_live(&fake, &[("t1", "opsi-tutor-rust", Some("idle")), caller]);
    std::fs::write(fake.join("refuse-t1"), "").unwrap();
    assert_eq!(
        refusal(vault, "m1"),
        "the tutor could not be reached; send your answer again shortly"
    );
    std::fs::remove_file(fake.join("refuse-t1")).unwrap();
    set_live(&fake, &[caller]);
    assert_eq!(refusal(vault, "m1"), "the tutor has closed");
    assert!(!fake.join("sent").exists());

    set_live(&fake, &[("t1", "opsi-tutor-rust", Some("working")), caller]);
    assert_eq!(
        refusal(vault, "m1"),
        "the tutor is still working; send your answer again shortly"
    );
    set_live(&fake, &[("t1", "opsi-tutor-rust", None), caller]);
    assert_eq!(
        refusal(vault, "m1"),
        "the tutor does not say when it is waiting, so it cannot take messages from you"
    );
    assert!(!fake.join("sent").exists());

    set_live(&fake, &[("t1", "opsi-tutor-rust", Some("done")), caller]);
    let (delivered, json) = reply_json(vault, "m1", "yes");
    assert!(delivered, "{json}");
    assert_eq!(
        read(&fake.join("sent")),
        "t1 untagged if=none\n[m1] yes\n--\n",
        "hc can hold a send only to an idle session"
    );
}

#[test]
fn a_reply_to_a_session_that_handed_off_goes_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t1", &["ask", "Which line fails?"]);

    // The tutor hands off: it starts the next tutor in its place, which closes it.
    with_fake_hc(vault, "t1", &["start", "tutor", "rust", "r1.2"]);
    assert_eq!(read(&fake.join("killed")), "t1\n");
    // t1 still held its name as the new tutor started, so the new one has a name of its own.
    set_live(
        &fake,
        &[
            ("t13z", "opsi-tutor-rust-2", Some("idle")),
            ("t4", "opsi-examiner-rust-3", None),
        ],
    );
    let reason = refusal(vault, "m1");
    assert!(
        reason == "the tutor has closed" || reason == "the tutor that asked has closed",
        "{reason}"
    );
    assert!(!fake.join("sent").exists(), "nothing reaches the new tutor");
    let shown: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    assert_eq!(shown[0]["state"], "closed");
    let unseen = without_hc(vault, &[], &["messages", "--json"]);
    let unseen: serde_json::Value = serde_json::from_str(&unseen).unwrap();
    assert_eq!(
        unseen[0]["state"], "open",
        "without the host nothing is called closed"
    );
    let listed = with_fake_hc(vault, "t4", &["sessions", "--json"]);
    assert!(listed.contains(r#""question": null"#), "{listed}");
}

#[test]
fn only_registered_sessions_speak_and_concurrent_says_keep_the_log_whole() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let error = fake_refused(vault, "t4", &["say", "hello"]);
    assert!(
        error.contains("this session (t4) is not a session of this vault: opsi say"),
        "{error}"
    );
    assert!(!vault.join(".opsimath").join("messages.jsonl").exists());

    let mut children = Vec::new();
    for n in 0..48 {
        let child = opsi_command()
            .args(["say", &format!("note {n}: {}", "x".repeat(2000))])
            .env("OPSI_VAULT", vault)
            .env("OPSI_NOW", "2026-11-14T19:02:11+00:00")
            .env("HOME", vault)
            .env("PATH", stand_in_path(vault))
            .env("HC_TERMINAL_ID", "t1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        children.push(child);
    }
    let mut printed = Vec::new();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        printed.push(String::from_utf8(output.stdout).unwrap().trim().to_string());
    }
    let text = read(&vault.join(".opsimath").join("messages.jsonl"));
    let mut ids = Vec::new();
    for line in text.lines() {
        let message: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(message["kind"], "say");
        ids.push(message["id"].as_str().unwrap().to_string());
    }
    let expected: Vec<String> = (1..=48).map(|n| format!("m{n}")).collect();
    assert_eq!(ids, expected, "one line per say, ids in order");
    printed.sort_by_key(|id| id[1..].parse::<u32>().unwrap());
    assert_eq!(printed, expected, "each say printed its own id");
}

#[test]
fn poke_reaches_only_an_idle_or_finished_session() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    let cases = [
        (
            "opsi-dean",
            "the dean is still working; it writes to you when it has something\n",
        ),
        (
            "t2",
            "the examiner does not say when it is waiting, so it cannot take messages from you\n",
        ),
        ("t9", "the tutor has closed\n"),
        ("t3", "there is no such session\n"),
    ];
    for (target, reason) in cases {
        let error = fake_refused(vault, "t4", &["poke", target]);
        assert!(error.ends_with(reason), "{target}: {error}");
    }
    assert!(!fake.join("sent").exists());

    assert_eq!(
        with_fake_hc(vault, "t4", &["poke", "opsi-tutor-rust"]),
        "poked opsi-tutor-rust (m1)\n"
    );
    assert_eq!(
        read(&fake.join("sent")),
        "t1 untagged if=idle\n[poke] The learner pressed poke because they see nothing from \
         you. Tell them where things stand with `opsi say`, and if you need an answer, end \
         with `opsi ask`.\n--\n"
    );
    let log = with_fake_hc(vault, "t4", &["messages"]);
    assert!(
        log.starts_with("m1 2026-11-14 19:02 t1 tutor rust poke\n"),
        "{log}"
    );

    clear(&fake);
    with_fake_hc(vault, "t1", &["ask", "Ready?"]);
    with_fake_hc(vault, "t4", &["poke", "t1"]);
    assert_eq!(
        read(&fake.join("sent")),
        "t1 untagged if=idle\n[poke] The learner pressed poke because they see nothing from \
         you. Tell them where things stand with `opsi say`, and that your question is still \
         open, without asking it again.\n--\n",
        "with a question open, the poke says it is still open"
    );
}

#[test]
fn the_learners_sessions_learn_the_learners_words() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    for role in ["dean", "tutor", "examiner"] {
        let text = with_fake_hc(vault, "t4", &["role", "show", role]);
        let words = text.split_once("\n## Words\n").map(|(_, words)| words);
        let words = words.unwrap_or_else(|| panic!("{role}: {text}"));
        assert!(words.contains("| exam | gate, `gate` |"), "{words}");
        assert!(words.contains("Name a lesson by its title"), "{words}");
    }
    for role in ["builder", "scout"] {
        let text = with_fake_hc(vault, "t4", &["role", "show", role]);
        assert!(!text.contains("## Words"), "{role}: {text}");
    }
}

#[test]
fn the_channel_setting_adds_one_section_to_the_learners_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let before: Vec<String> = ["dean", "tutor", "examiner", "builder"]
        .iter()
        .map(|role| with_fake_hc(vault, "t4", &["role", "show", role]))
        .collect();
    for text in &before {
        assert!(!text.contains("opsi ask"), "{text}");
    }
    open_channel(vault);
    for (index, role) in ["dean", "tutor", "examiner", "builder"].iter().enumerate() {
        let after = with_fake_hc(vault, "t4", &["role", "show", role]);
        if *role == "builder" {
            assert_eq!(after, before[index]);
            continue;
        }
        let added = after.strip_prefix(&before[index]).unwrap();
        assert!(
            added.starts_with("\n## Talking to the learner\n"),
            "{added}"
        );
        assert!(
            added.contains("opsi ask") && added.contains("opsi say"),
            "{added}"
        );
        assert!(
            added.contains("end every turn that\nwaits for them with `opsi ask`"),
            "{added}"
        );
    }
}

/// Makes the fake `hc get t1` report this process id for the terminal's program.
fn tutor_runs_in(fake: &Path, pid: u32) {
    let get = format!(
        r#"{{"address":"t1","name":"opsi-tutor-rust","labels":{{}},"state":"live","pid":{pid}}}"#
    );
    std::fs::write(fake.join("get-t1"), get).unwrap();
}

#[test]
fn a_process_cannot_act_as_a_terminal_it_does_not_run_in() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let log = vault.join("rust").join("log.jsonl");

    // t1's program is a process opsi does not run under, as when a background process
    // shared by an agent CLI's sessions hands on the environment of the session that
    // started it.
    let mut elsewhere = Command::new("sleep").arg("30").spawn().unwrap();
    tutor_runs_in(&fake, elsewhere.id());
    let commands: [&[&str]; 4] = [
        &["record", "rust", "r1.1", "lesson"],
        &["start", "examiner", "rust", "--dry-run"],
        &["note", "session", "rust", "--name", "r1.1"],
        &["role", "claim", "dean"],
    ];
    for args in commands {
        let error = fake_refused(vault, "t1", args);
        assert!(
            error.contains(
                "HC_TERMINAL_ID is t1, but this process does not run in that terminal: \
                 a background process that the agent CLI shares between its sessions"
            ),
            "{args:?}: {error}"
        );
    }
    assert_eq!(read(&log), "", "nothing was recorded");
    assert!(read(&fake.join("run-args")).is_empty());
    elsewhere.kill().unwrap();
    elsewhere.wait().unwrap();

    // The test process started this opsi, so opsi runs under it.
    tutor_runs_in(&fake, std::process::id());
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    assert!(read(&log).contains(r#""session":"t1","role":"tutor""#));

    // Without a pid from the host, opsi takes the terminal id on trust, as before.
    let error = fake_refused(vault, "t4", &["note", "session", "rust", "--name", "r1.1"]);
    assert!(
        error.contains("this session (t4) is not a session of this vault"),
        "{error}"
    );
}

#[test]
fn a_reply_waits_for_a_working_session_without_holding_up_others() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    let caller = ("t4", "opsi-examiner-rust-3", None);
    with_fake_hc(vault, "t1", &["ask", "Which line fails?"]);
    with_fake_hc(vault, "t5", &["ask", "Which topic next?"]);
    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("working")),
            ("t5", "opsi-dean", Some("idle")),
            caller,
        ],
    );

    let before = listings(&fake, "t4");
    let waiting = fake_command(vault, "t4", &["reply", "m1", "line 4", "--wait", "20"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    wait_for("the reply looking again", || {
        listings(&fake, "t4") >= before + 2
    });
    let started = std::time::Instant::now();
    let (delivered, json) = reply_json(vault, "m2", "rust");
    assert!(delivered, "{json}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "a reply to another session does not wait behind it"
    );
    assert_eq!(
        read(&fake.join("sent")),
        "t5 untagged if=idle\n[m2] rust\n--\n"
    );

    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("done")),
            ("t5", "opsi-dean", Some("idle")),
            caller,
        ],
    );
    let output = waiting.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "delivered\n");
    assert!(read(&fake.join("sent")).ends_with("t1 untagged if=none\n[m1] line 4\n--\n"));

    with_fake_hc(vault, "t1", &["ask", "And then?"]);
    set_live(&fake, &[("t1", "opsi-tutor-rust", Some("working")), caller]);
    let started = std::time::Instant::now();
    let output = fake_opsi(vault, "t4", &["reply", "m5", "no idea", "--wait", "1"]);
    assert!(!output.status.success());
    assert!(started.elapsed() >= std::time::Duration::from_secs(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "not delivered: the tutor was still working after 1 s; send your answer again shortly\n"
    );
}

/// The lines of the message log, as written.
fn message_lines(vault: &Path) -> Vec<serde_json::Value> {
    read(&vault.join(".opsimath").join("messages.jsonl"))
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn a_topic_shows_under_its_title_and_commands_take_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    without_hc(
        vault,
        &[],
        &["topic", "new", "rust", "--title", "Rust programming"],
    );
    without_hc(vault, &[], &["topic", "new", "go"]);
    let graph = vault.join("rust").join("graph.toml");
    assert!(read(&graph).contains("title = \"Rust programming\""));
    std::fs::write(&graph, read(&graph) + GRAPH).unwrap();
    std::fs::write(
        vault.join("rust").join("resume.md"),
        "# Resume\n\nStopped at r1.2.\n",
    )
    .unwrap();

    let map: serde_json::Value =
        serde_json::from_str(&without_hc(vault, &[], &["map", "--json"])).unwrap();
    let titles: Vec<String> = map
        .as_array()
        .unwrap()
        .iter()
        .map(|topic| format!("{} {}", topic["name"], topic["title"]))
        .collect();
    assert_eq!(titles, [r#""go" "go""#, r#""rust" "Rust programming""#]);
    let text = without_hc(vault, &[], &["map", "rust"]);
    assert!(
        text.starts_with("Subject: Rust programming (rust) "),
        "{text}"
    );
    assert!(without_hc(vault, &[], &["map", "go"]).starts_with("Subject: go\n"));

    let today: serde_json::Value =
        serde_json::from_str(&without_hc(vault, &[], &["today", "--json"])).unwrap();
    assert_eq!(
        today["topic_titles"],
        serde_json::json!({"go": "go", "rust": "Rust programming"})
    );
    let mut resumes = today["resumes"].clone();
    let written = resumes[0]["written"].take();
    assert!(
        written.is_string(),
        "a hand edit has the file's time: {written}"
    );
    assert_eq!(
        resumes,
        serde_json::json!([{
            "topic": "rust", "title": "Rust programming", "lines": ["Stopped at r1.2."],
            "role": null, "written": null
        }]),
        "opsi has no record of who wrote it by hand"
    );
    assert_eq!(today.get("resume"), None);
    let text = without_hc(vault, &[], &["today"]);
    assert!(
        text.contains("\nNotes from the last session (Rust programming)\n"),
        "{text}"
    );

    without_hc(vault, &[], &["topic", "new", "rust", "--title", "Rust"]);
    let map: serde_json::Value =
        serde_json::from_str(&without_hc(vault, &[], &["map", "rust", "--json"])).unwrap();
    assert_eq!(map[0]["title"], "Rust", "topic new retitles a topic");
    assert_eq!(map[0]["modules"][0]["id"], "r1", "and keeps its graph");
    let output = opsi_command()
        .args(["topic", "new", "go", "--title", " "])
        .env("OPSI_VAULT", vault)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("the title is empty"));
}

#[test]
fn a_send_held_past_the_budget_is_called_off_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t1", &["ask", "What moves?"]);
    // hc holds the send longer than a send may hold the sends lock, 7 s.
    std::fs::write(fake.join("hold-t1"), "9").unwrap();

    let begun = std::time::Instant::now();
    let (delivered, answer) = reply_json(vault, "m1", "the value");
    let took = begun.elapsed();
    assert!(!delivered, "{answer}");
    assert!(
        answer["reason"]
            .as_str()
            .unwrap()
            .contains("there is unsent text in the tutor's terminal"),
        "{answer}"
    );
    assert!(took < std::time::Duration::from_secs(8), "{took:?}");
    std::thread::sleep(std::time::Duration::from_secs(10).saturating_sub(begun.elapsed()));
    assert!(
        !fake.join("sent").exists(),
        "the held send was called off, so nothing arrives later"
    );
    let lines = message_lines(vault);
    assert_eq!(lines.len(), 3, "the ask, the attempt and its outcome");
    assert_eq!(lines[1]["id"], "m2");
    assert_eq!(lines[1]["pending"], true);
    assert_eq!(lines[2]["id"], "m2");
    assert_eq!(lines[2]["delivered"], false);
    let view: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    assert_eq!(view.as_array().unwrap().len(), 2, "{view}");
    assert_eq!(view[1]["delivered"], false);
    assert_eq!(view[1].get("pending"), None);
    assert_eq!(view[0]["state"], "open");

    let begun = std::time::Instant::now();
    let output = fake_opsi(vault, "t4", &["reply", "m1", "again", "--wait", "1"]);
    assert!(!output.status.success());
    assert!(begun.elapsed() < std::time::Duration::from_secs(9));
}

#[test]
fn opsi_stopped_mid_send_leaves_the_reply_unconfirmed_and_unsent() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t1", &["ask", "What moves?"]);
    std::fs::write(fake.join("hold-t1"), "3").unwrap();

    let mut reply = fake_command(vault, "t4", &["reply", "m1", "the value", "--wait", "20"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let log = vault.join(".opsimath").join("messages.jsonl");
    let begun = std::time::Instant::now();
    while !read(&log).contains("\"pending\":true") {
        assert!(
            begun.elapsed() < std::time::Duration::from_secs(5),
            "no attempt logged"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    wait_for("the send to the tutor", || fake.join("holding").exists());
    reply.kill().unwrap();
    reply.wait().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(4));
    assert!(
        !fake.join("sent").exists(),
        "the send dies with opsi, so it cannot arrive later"
    );

    let view: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    assert_eq!(view[1]["id"], "m2");
    assert_eq!(view[1]["kind"], "reply");
    assert_eq!(
        view[1].get("delivered"),
        Some(&serde_json::Value::Null),
        "unknown, never shown as not sent: {view}"
    );
    let text = with_fake_hc(vault, "t4", &["messages"]);
    assert!(
        text.contains(" reply to m1, not confirmed: opsi stopped while sending it\n"),
        "{text}"
    );
}

#[test]
fn a_text_may_start_with_a_hyphen() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    assert_eq!(with_fake_hc(vault, "t1", &["say", "-1 is an i32"]), "m1\n");
    assert_eq!(
        with_fake_hc(vault, "t1", &["ask", "-> what goes here?"]),
        "m2\n"
    );
    let output = fake_opsi(vault, "t4", &["reply", "m2", "-> &str", "--json"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        read(&fake.join("sent")),
        "t1 untagged if=idle\n[m2] -> &str\n--\n"
    );
    let log: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    let texts: Vec<&str> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["-1 is an i32", "-> what goes here?", "-> &str"]);
}

#[test]
fn the_learner_tells_a_session_something_unasked() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let tell = |args: &[&str]| -> (bool, serde_json::Value) {
        let mut args = [&["tell"][..], args, &["--json"]].concat();
        args.retain(|arg| !arg.is_empty());
        let output = fake_opsi(vault, "", &args);
        (
            output.status.success(),
            serde_json::from_slice(&output.stdout).unwrap(),
        )
    };

    let (delivered, off) = tell(&["opsi-tutor-rust", "I am lost"]);
    assert!(!delivered);
    assert!(
        off["reason"]
            .as_str()
            .unwrap()
            .contains("the learner channel is off"),
        "{off}"
    );
    assert!(!fake.join("sent").exists());

    open_channel(vault);
    with_fake_hc(vault, "t1", &["ask", "What does a move do?"]);
    let (delivered, answer) = tell(&["opsi-tutor-rust", "-can we slow down?"]);
    assert!(delivered, "{answer}");
    assert_eq!(answer["reason"], serde_json::Value::Null);
    assert_eq!(
        read(&fake.join("sent")),
        "t1 untagged if=idle\n[tell] -can we slow down?\n--\n"
    );
    let (delivered, working) = tell(&["t5", "hello"]);
    assert!(!delivered);
    assert!(
        working["reason"]
            .as_str()
            .unwrap()
            .contains("the dean is still working"),
        "{working}"
    );

    let log: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    let rows: Vec<String> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            format!(
                "{} {} {} {}",
                message["id"], message["kind"], message["session"], message["delivered"]
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            r#""m1" "ask" "t1" null"#,
            r#""m2" "tell" "t1" true"#,
            r#""m3" "tell" "t5" false"#,
        ]
    );
    assert_eq!(log[0]["state"], "open", "a tell leaves the question open");
    let text = with_fake_hc(vault, "t4", &["messages"]);
    assert!(
        text.contains(" tell, not delivered: the dean is still working"),
        "{text}"
    );
}

#[test]
fn with_the_channel_on_a_new_session_stays_behind_and_still_takes_over() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let channel = |vault: &Path| {
        let today: serde_json::Value =
            serde_json::from_str(&with_fake_hc(vault, "t4", &["today", "--json"])).unwrap();
        today["channel"].clone()
    };
    assert_eq!(channel(vault), false);
    open_channel(vault);
    assert_eq!(channel(vault), true);

    let handoff = with_fake_hc(vault, "t1", &["start", "examiner", "rust"]);
    assert_eq!(
        handoff,
        "Examiner started in a new tab behind the learner's; they reach it through the \
         channel, or with `opsi sessions focus opsi-examiner`\n\
         closed opsi-examiner-rust (replaced)\nthis session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t2\nt1\n");
    assert!(read(&fake.join("run-args")).contains("\nherdr.space=sp7\n"));
    assert_eq!(
        read(&fake.join("herdr-app")),
        format!("do tab.rename --id {} --name Examiner\n", new_tab(&fake)),
        "the tab is named but not selected"
    );
    clear(&fake);
    add_live(&fake, "t13z", "opsi-examiner", Some("idle"));

    let shown = with_fake_hc(vault, "t4", &["start", "dean"]);
    assert_eq!(
        shown,
        "dean is already open: opsi-dean\nit stays behind the learner's tab; they reach it \
         through the channel, or with `opsi sessions focus opsi-dean`\n"
    );
    // opsi closed t1 at the hand-off; the examiner it started hands off now.
    let from_examiner = with_fake_hc(vault, "t13z", &["start", "dean"]);
    assert!(
        from_examiner.ends_with("`opsi sessions focus opsi-dean`\nthis session closes now\n"),
        "{from_examiner}"
    );
    assert_eq!(read(&fake.join("killed")), "t13z\n");
    assert!(
        !fake.join("herdr-app").exists(),
        "nothing was brought to the front"
    );
}

/// A vault with three topics of two nodes each, every one taught once on 2 November.
fn three_topic_vault(vault: &Path) {
    let now = "2026-11-02T08:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    for (name, hour) in [("alpha", "09"), ("beta", "10"), ("gamma", "11")] {
        ok(vault, now, "setup", &["topic", "new", name]);
        let graph = format!(
            "[[module]]\nid = \"m\"\ntitle = \"M\"\n\
             [[node]]\nid = \"a\"\ntitle = \"{name} one\"\nmodule = \"m\"\n\
             [[node]]\nid = \"b\"\ntitle = \"{name} two\"\nmodule = \"m\"\n"
        );
        std::fs::write(vault.join(name).join("graph.toml"), graph).unwrap();
        let at = format!("2026-11-02T{hour}:00:00+00:00");
        ok(vault, &at, "tutor-1", &["record", name, "a", "lesson"]);
    }
}

/// The agenda as `kind status topic/node` lines.
fn agenda(vault: &Path, now: &str, args: &[&str]) -> Vec<String> {
    let mut full = vec!["today", "--json"];
    full.extend_from_slice(args);
    let plan: serde_json::Value = serde_json::from_str(&ok(vault, now, "today", &full)).unwrap();
    plan["agenda"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let started = match step["started"].as_bool().unwrap() {
                true => " started",
                false => "",
            };
            format!(
                "{} {} {}{started}",
                step["kind"].as_str().unwrap(),
                step["status"].as_str().unwrap(),
                step["nodes"][0].as_str().unwrap()
            )
        })
        .collect()
}

#[test]
fn three_topics_take_turns_and_the_days_minutes_hold_for_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    three_topic_vault(vault);

    // Day 2: the topic taught longest ago comes first, and 45 minutes fit one lesson.
    let morning = "2026-11-03T09:00:00+00:00";
    assert_eq!(
        agenda(vault, morning, &[]),
        [
            "lesson today alpha/a",
            "lesson beyond beta/a",
            "lesson beyond gamma/a"
        ]
    );
    // An hour given for the day fits two, and holds without the flag later that day.
    assert_eq!(
        agenda(vault, morning, &["--minutes", "60"]),
        [
            "lesson today alpha/a",
            "lesson today beta/a",
            "lesson beyond gamma/a"
        ]
    );
    let practice = [
        "record",
        "alpha",
        "a",
        "practice",
        "good",
        "--question",
        "q1",
    ];
    ok(vault, "2026-11-03T09:30:00+00:00", "tutor-2", &practice);
    // alpha/a is under way: still alpha's next lesson, so not done, and counted once.
    let later = "2026-11-03T10:00:00+00:00";
    assert_eq!(
        agenda(vault, later, &[]),
        [
            "lesson today alpha/a started",
            "lesson today beta/a",
            "lesson beyond gamma/a"
        ]
    );
    let text = ok(vault, later, "today", &["today"]);
    assert!(text.starts_with("Today: 60 minutes\n"), "{text}");
    assert!(
        text.contains(
            "\nNext\n  alpha/a alpha one  30 min, started\n  beta/a beta one  30 min\n\nIf you have more time\n  lesson  gamma/a gamma one  30 min\n"
        ),
        "{text}"
    );
    assert!(!text.contains("Done today"), "{text}");

    // Day 3: the hour was for day 2 only; alpha, taught last, goes last.
    let day3 = "2026-11-04T09:00:00+00:00";
    assert_eq!(
        agenda(vault, day3, &[]),
        [
            "lesson today beta/a",
            "lesson beyond gamma/a",
            "lesson beyond alpha/a"
        ]
    );
    ok(
        vault,
        "2026-11-04T09:30:00+00:00",
        "tutor-3",
        &[
            "record",
            "beta",
            "a",
            "practice",
            "good",
            "--question",
            "q1",
        ],
    );
    // Day 4: gamma has waited longest.
    assert_eq!(
        agenda(vault, "2026-11-05T09:00:00+00:00", &[]),
        [
            "lesson today gamma/a",
            "lesson beyond alpha/a",
            "lesson beyond beta/a"
        ]
    );
}

#[test]
fn a_subject_on_hold_leaves_the_day_until_it_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    three_topic_vault(vault);
    // beta/b placed at 4 gets a review due on 5 November.
    let placed = ok(
        vault,
        "2026-11-02T10:30:00+00:00",
        "dean-1",
        &["record", "beta", "b", "diagnostic", "--level", "4"],
    );
    assert_eq!(
        placed,
        "beta/b: level 0 to 4 (not started to confirmed), placed, unconfirmed, next \
         review 2026-11-09\n"
    );

    // For today: alpha is out of 3 November and back on the 4th.
    let day2 = "2026-11-03T09:00:00+00:00";
    let held: serde_json::Value = serde_json::from_str(&ok(
        vault,
        day2,
        "dean-1",
        &["topic", "hold", "alpha", "--today", "--json"],
    ))
    .unwrap();
    assert_eq!(
        held,
        serde_json::json!({"topic": "alpha", "title": "alpha", "held": true, "until": "2026-11-04"})
    );
    assert_eq!(
        agenda(vault, day2, &["--minutes", "90"]),
        ["lesson today beta/a", "lesson today gamma/a"]
    );
    // A held subject's resume note is given apart from the day's.
    std::fs::write(
        vault.join("alpha").join("resume.md"),
        "# Resume\n\nStopped halfway through alpha/a.\n",
    )
    .unwrap();
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, day2, "today", &["today", "--json"])).unwrap();
    assert_eq!(
        plan["held"],
        serde_json::json!([{"topic": "alpha", "until": "2026-11-04"}])
    );
    assert_eq!(plan["resumes"], serde_json::json!([]));
    assert_eq!(plan["held_resumes"][0]["topic"], "alpha");
    assert_eq!(
        plan["held_resumes"][0]["lines"],
        serde_json::json!(["Stopped halfway through alpha/a."])
    );
    let text = ok(vault, day2, "today", &["today"]);
    assert!(
        text.contains("\nOn hold\n  alpha until Wed 2026-11-04\n"),
        "{text}"
    );
    assert!(!text.contains("Stopped halfway"), "{text}");
    let map = ok(vault, day2, "map", &["map", "alpha"]);
    assert!(map.contains("\nOn hold until Wed 2026-11-04\n"), "{map}");
    let day3 = "2026-11-04T09:00:00+00:00";
    assert_eq!(
        agenda(vault, day3, &[]),
        [
            "lesson today alpha/a",
            "lesson beyond beta/a",
            "lesson beyond gamma/a"
        ]
    );

    // Until a date: beta leaves the day and due until 10 November.
    let focus_nodes = |now: &str| -> Vec<String> {
        let plan: serde_json::Value =
            serde_json::from_str(&ok(vault, now, "today", &["today", "--json"])).unwrap();
        plan["focus"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["node"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(focus_nodes(day3).iter().any(|n| n == "beta/a"));
    ok(
        vault,
        day3,
        "dean-1",
        &["topic", "hold", "beta", "--until", "2026-11-10"],
    );
    assert!(!focus_nodes(day3).iter().any(|n| n == "beta/a"));
    let day8 = "2026-11-09T09:00:00+00:00";
    assert_eq!(ok(vault, day8, "due", &["due"]), "Nothing due.\n");
    let map: serde_json::Value =
        serde_json::from_str(&ok(vault, day8, "map", &["map", "--json"])).unwrap();
    assert_eq!(map[1]["name"], "beta");
    assert_eq!(
        map[1]["modules"][0]["nodes"][1]["level"], 4,
        "the level stays"
    );
    assert_eq!(map[1]["hold"], serde_json::json!({"until": "2026-11-10"}));
    assert_eq!(map[0]["hold"], serde_json::Value::Null);
    let back = "2026-11-10T09:00:00+00:00";
    assert!(ok(vault, back, "due", &["due"]).starts_with("beta/b beta two  due "));

    // With no end, until resumed.
    let held: serde_json::Value = serde_json::from_str(&ok(
        vault,
        back,
        "dean-1",
        &["topic", "hold", "gamma", "--json"],
    ))
    .unwrap();
    assert_eq!(held["until"], serde_json::Value::Null);
    let later = "2026-12-20T09:00:00+00:00";
    let text = ok(vault, later, "today", &["today"]);
    assert!(
        text.contains("\nOn hold\n  gamma until you resume it\n"),
        "{text}"
    );
    assert!(!text.contains("gamma/a"), "{text}");
    give_agent(vault, "claude");
    for role in ["tutor", "examiner"] {
        let start = refused(vault, later, "", &["start", role, "gamma", "--dry-run"]);
        assert!(
            start.contains("gamma is on hold; resume it first"),
            "{start}"
        );
    }
    assert_eq!(
        ok(vault, later, "dean-1", &["topic", "resume", "gamma"]),
        "gamma is back\n"
    );
    assert!(ok(vault, later, "today", &["today"]).contains("gamma/a gamma one"));
    let past = refused(
        vault,
        later,
        "dean-1",
        &["topic", "hold", "gamma", "--until", "2026-12-01"],
    );
    assert!(past.contains("2026-12-01 is not after today"), "{past}");
}

#[test]
fn bad_input_is_refused_rather_than_guessed_at() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-02T09:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    let graph = format!(
        "{GRAPH}\n[[node]]\nid = \"../..\"\ntitle = \"Escape\"\nmodule = \"r1\"\n\
         check = \"code\"\ncheck_cmd = \"pwd\"\nminutes = 0\n\n\
         [[node]]\nid = \"killed\"\ntitle = \"Killed\"\nmodule = \"r1\"\n\
         check = \"code\"\ncheck_cmd = \"kill -9 $$\"\n"
    );
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();

    let lint = opsi(vault, now, "setup", &["graph", "lint", "rust"]);
    let lint = String::from_utf8(lint.stdout).unwrap();
    assert!(
        lint.contains("rust: error: node id \"../..\" is not a plain name"),
        "{lint}"
    );
    assert!(
        lint.contains("rust: error: node ../.. has minutes = 0"),
        "{lint}"
    );
    let escape = refused(vault, now, "s", &["check", "rust", "../..", "--no-record"]);
    assert!(escape.contains("cannot name a lab folder"), "{escape}");

    std::fs::create_dir_all(vault.join("rust").join("labs").join("killed")).unwrap();
    let killed = refused(vault, now, "s", &["check", "rust", "killed"]);
    assert!(
        killed.contains("the checker was stopped by a signal before it finished"),
        "{killed}"
    );
    assert_eq!(log_lines(vault), 0, "nothing was recorded");

    for flags in [
        ["--minutes", "0"],
        ["--minutes", "1441"],
        ["--hours", "inf"],
        ["--hours", "NaN"],
        ["--hours", "0.001"],
        ["--hours", "25"],
    ] {
        let refusal = refused(vault, now, "s", &["today", flags[0], flags[1]]);
        assert!(
            refusal.contains("from 1 minute to 24 hours"),
            "{flags:?}: {refusal}"
        );
    }
    assert!(!vault.join(".opsimath").join("day.json").exists());
    let day = ok(vault, now, "s", &["today", "--hours", "24"]);
    assert!(day.starts_with("Today: 1440 minutes"), "{day}");

    // A placement check done today counts 15 minutes; 30 more makes the day 45.
    ok(
        vault,
        now,
        "dean-1",
        &["record", "rust", "r1.1", "diagnostic", "--level", "0"],
    );
    let more = ok(vault, now, "s", &["today", "--more", "30"]);
    assert!(more.starts_with("Today: 45 minutes, 15 done\n"), "{more}");
    let held = ok(vault, now, "s", &["today"]);
    assert!(held.starts_with("Today: 45 minutes, 15 done\n"), "{held}");
    let none = refused(vault, now, "s", &["today", "--more", "0"]);
    assert!(none.contains("from 1 minute to 24 hours"), "{none}");
    let long = refused(vault, now, "s", &["today", "--more", "1440"]);
    assert!(
        long.contains("15 minutes are done today, so --more takes at most 1425"),
        "{long}"
    );

    let unknown = as_role(vault, now, "s", Some("tuter"), &["note", "resume", "rust"]);
    assert_eq!(unknown.status.code(), Some(1));
    let stderr = String::from_utf8(unknown.stderr).unwrap();
    assert!(stderr.contains("unknown OPSI_ROLE \"tuter\""), "{stderr}");
    let unknown = as_role(
        vault,
        now,
        "s",
        Some("tuter"),
        &["note", "session", "rust", "--name", "r1.1"],
    );
    let stderr = String::from_utf8(unknown.stderr).unwrap();
    assert!(stderr.contains("unknown OPSI_ROLE \"tuter\""), "{stderr}");
    let claim = refused(vault, now, "s", &["role", "claim", "examiner"]);
    assert!(claim.contains("`opsi start examiner`"), "{claim}");

    std::fs::write(vault.join(".opsimath").join("day.json"), "{broken").unwrap();
    let output = opsi(vault, now, "s", &["today"]);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stdout.starts_with("Today: 45 minutes"), "{stdout}");
    assert!(stderr.contains("day.json"), "{stderr}");

    let log = vault.join("rust").join("log.jsonl");
    let mut text = std::fs::read_to_string(&log).unwrap();
    text.push_str("   ");
    std::fs::write(&log, text).unwrap();
    let output = opsi(vault, now, "s", &["map", "rust"]);
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");

    let help = ok(vault, now, "s", &["record", "--help"]);
    assert!(!help.contains("machine"), "{help}");

    let path = vault.join("rust").join("graph.toml");
    let broken = format!("colour = \"red\"\n{GRAPH}");
    std::fs::write(&path, &broken).unwrap();
    refused(
        vault,
        now,
        "s",
        &["topic", "new", "rust", "--title", "Rust"],
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        broken,
        "a graph that does not load is left as it was"
    );
}

#[test]
fn with_the_channel_off_the_learner_and_sessions_talk_in_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let off = "the learner channel is off, so sessions talk to you in their own terminals";
    let poke = fake_refused(vault, "t4", &["poke", "opsi-tutor-rust"]);
    assert!(poke.contains(off), "{poke}");
    let output = fake_opsi(vault, "t4", &["reply", "m1", "an i32", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let delivery: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(delivery["reason"].as_str().unwrap().starts_with(off));
    for kind in ["say", "ask"] {
        let error = fake_refused(vault, "t1", &[kind, "hello"]);
        assert!(
            error.contains("the learner channel is off, so the learner reads your terminal"),
            "{error}"
        );
    }
    assert!(!vault.join(".opsimath").join("messages.jsonl").exists());
}

#[test]
fn init_makes_the_vault_that_vault_names() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let run = |args: &[&str]| {
        opsi_command()
            .args(args)
            .current_dir(&cwd)
            .env("HOME", dir.path())
            .env_remove("OPSI_VAULT")
            .output()
            .unwrap()
    };
    let output = run(&["--vault", "../target", "init"]);
    assert!(output.status.success(), "{output:?}");
    assert!(dir.path().join("target").join("opsimath.toml").is_file());
    assert!(!cwd.join("opsimath.toml").exists());

    let output = run(&["--vault", "../target", "init", "../other"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("--vault names ../target but init was given ../other"),
        "{stderr}"
    );
    assert!(!dir.path().join("other").exists());
    let output = run(&["--vault", "../target", "init", "../target/"]);
    assert!(output.status.success(), "the same directory twice is fine");
}

#[test]
fn a_session_that_hands_off_by_an_attach_line_stays_open_to_pass_it_on() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // Without herdr-app labels, the new session opens in no tab.
    std::fs::write(
        fake.join("get-t1"),
        r#"{"address":"t1","name":"opsi-tutor-rust","labels":{}}"#,
    )
    .unwrap();
    let handoff = with_fake_hc(vault, "t1", &["start", "examiner"]);
    assert_eq!(
        handoff,
        "Examiner started. Open it with: hc attach opsi-examiner\n\
         closed opsi-examiner-rust (replaced)\n\
         this session stays open to pass the line above on to the learner\n"
    );
    assert_eq!(
        read(&fake.join("killed")),
        "t2\n",
        "the caller t1 stays open"
    );
}

/// A vault with the learner's channel on, where the one session `(id, name, role, topic,
/// node)` is open and has no tab of the learner's window, as under a surface.
fn channel_without_tabs(vault: &Path, open: (&str, &str, &str, Option<&str>, Option<&str>)) {
    fake_world(vault);
    open_channel(vault);
    let fake = vault.join("fake-hc");
    let (id, name, role, topic, node) = open;
    set_live(&fake, &[(id, name, Some("idle"))]);
    std::fs::write(
        fake.join(format!("get-{id}")),
        serde_json::json!({"address": id, "name": name, "labels": {}}).to_string(),
    )
    .unwrap();
    let entry = serde_json::json!([{
        "id": id, "name": name, "role": role, "topic": topic, "node": node,
        "started": "2026-11-14T18:00:00+00:00",
    }]);
    std::fs::write(
        vault.join(".opsimath").join("sessions.json"),
        entry.to_string(),
    )
    .unwrap();
}

/// Starts `args` from the open session `caller` and checks that the caller closed and the
/// learner was given no attach line, since they reach the new session through the channel.
fn hands_off_through_the_channel(vault: &Path, caller: &str, args: &[&str], started: &str) {
    let fake = vault.join("fake-hc");
    let output = with_fake_hc(vault, caller, args);
    assert!(!output.contains("hc attach"), "{output}");
    assert!(!output.contains("stays open"), "{output}");
    assert!(output.contains("this session closes now"), "{output}");
    assert_eq!(read(&fake.join("killed")), format!("{caller}\n"));
    assert_eq!(registered(vault), [started]);
}

#[test]
fn a_tutor_taking_over_through_the_channel_closes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let tutor = ("t1", "opsi-tutor-rust", "tutor", Some("rust"), Some("r1.1"));
    channel_without_tabs(vault, tutor);
    hands_off_through_the_channel(
        vault,
        "t1",
        &["start", "tutor", "rust", "r1.1"],
        "t13z opsi-tutor-rust-2 tutor rust r1.1",
    );
}

#[test]
fn a_tutor_handing_off_to_the_dean_through_the_channel_closes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let tutor = ("t1", "opsi-tutor-rust", "tutor", Some("rust"), Some("r1.1"));
    channel_without_tabs(vault, tutor);
    hands_off_through_the_channel(vault, "t1", &["start", "dean"], "t13z opsi-dean dean");
}

#[test]
fn an_examiner_handing_off_to_a_tutor_through_the_channel_closes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_without_tabs(vault, ("t2", "opsi-examiner", "examiner", None, None));
    hands_off_through_the_channel(
        vault,
        "t2",
        &["start", "tutor", "rust", "r1.1"],
        "t13z opsi-tutor-rust tutor rust r1.1",
    );
}

fn role_ok(vault: &Path, now: &str, session: &str, role: &str, args: &[&str]) -> String {
    let output = as_role(vault, now, session, Some(role), args);
    assert!(output.status.success(), "opsi {args:?} failed: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn role_refused(vault: &Path, now: &str, session: &str, role: &str, args: &[&str]) -> String {
    let output = as_role(vault, now, session, Some(role), args);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{args:?} should be refused: {output:?}"
    );
    String::from_utf8(output.stderr).unwrap()
}

/// A rust vault where r1.1 reached level 3 on 2 November and its exam, on the 3rd, was
/// graded `exam_grade` by session exam-1.
fn examined_vault(vault: &Path, exam_grade: &str) {
    let day1 = "2026-11-02T09:00:00+00:00";
    ok(vault, day1, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, day1, "setup", &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    role_ok(
        vault,
        day1,
        "tutor-1",
        "tutor",
        &["record", "rust", "r1.1", "lesson"],
    );
    for (minute, question) in [("10", "q1"), ("20", "q2"), ("30", "q3")] {
        role_ok(
            vault,
            &format!("2026-11-02T09:{minute}:00+00:00"),
            "tutor-1",
            "tutor",
            &[
                "record",
                "rust",
                "r1.1",
                "practice",
                "pass",
                "--question",
                question,
            ],
        );
    }
    role_ok(
        vault,
        "2026-11-03T09:00:00+00:00",
        "exam-1",
        "examiner",
        &[
            "record",
            "rust",
            "r1.1",
            "gate",
            exam_grade,
            "--question",
            "a | b",
        ],
    );
}

fn last_log_line(vault: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(vault.join("rust").join("log.jsonl")).unwrap();
    serde_json::from_str(text.lines().last().unwrap()).unwrap()
}

fn node_json(vault: &Path, now: &str, node: &str) -> serde_json::Value {
    let map: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "map", &["map", "rust", "--json"])).unwrap();
    let nodes = map[0]["modules"][0]["nodes"].as_array().unwrap();
    nodes
        .iter()
        .find(|view| view["id"] == node)
        .unwrap()
        .clone()
}

#[test]
fn an_appeal_takes_the_lesson_out_of_the_day_until_the_dean_upholds_the_grade() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    examined_vault(vault, "fail");
    let filed_at = "2026-11-03T09:30:00+00:00";

    let builder = role_refused(
        vault,
        filed_at,
        "b-1",
        "builder",
        &["appeal", "rust", "r1.1", "no"],
    );
    assert!(
        builder.contains("a builder works without the learner, so it files no appeal"),
        "{builder}"
    );

    // Before the appeal, today's failed exam says it can be appealed.
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, filed_at, "today", &["today", "--json"])).unwrap();
    assert_eq!(
        plan["results"],
        serde_json::json!([{
            "node": "rust/r1.1",
            "kind": "gate",
            "grade": "again",
            "passed": false,
            "at": "2026-11-03T09:00:00Z",
            "session": "exam-1",
            "appeal": null,
            "reason": null,
            "ruled": null,
            "ruled_by": null,
            "appealable": true,
            "note": null,
            "level_before": 3,
            "level_after": 3,
            "next": {"after": "date", "kind": "gate", "opens": "2026-11-04T05:00:00Z"}
        }])
    );
    let text = ok(vault, filed_at, "today", &["today"]);
    assert!(
        text.contains("\nDone today\n  exam  rust/r1.1 Moves and copies  10 min, not passed, can be appealed\n"),
        "{text}"
    );
    let filed = role_ok(
        vault,
        filed_at,
        "exam-1",
        "examiner",
        &[
            "appeal",
            "rust",
            "r1.1",
            "the question could be read two ways",
        ],
    );
    assert_eq!(
        filed,
        "rust/r1.1: the exam of Tue 2026-11-03 09:00, graded again, is under appeal; the dean rules on it\n"
    );
    let line = last_log_line(vault);
    assert_eq!(line["kind"], "appeal");
    assert_eq!(line["of"], "2026-11-03T09:00:00Z");
    assert_eq!(line["note"], "the question could be read two ways");
    assert_eq!(line["role"], "examiner");

    let again = role_refused(
        vault,
        filed_at,
        "exam-1",
        "examiner",
        &["appeal", "rust", "r1.1", "x"],
    );
    assert!(again.contains("is under appeal already"), "{again}");
    let exam = role_refused(
        vault,
        filed_at,
        "exam-2",
        "examiner",
        &[
            "record",
            "rust",
            "r1.1",
            "gate",
            "pass",
            "--question",
            "c | d",
        ],
    );
    assert!(exam.contains("rust/r1.1 is under appeal"), "{exam}");

    let later = "2026-11-04T09:00:00+00:00";
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, later, "today", &["today", "--json"])).unwrap();
    assert_eq!(plan["appeals"][0]["node"], "rust/r1.1");
    assert_eq!(plan["appeals"][0]["kind"], "gate");
    assert_eq!(plan["appeals"][0]["grade"], "again");
    assert_eq!(plan["appeals"][0]["session"], "exam-1");
    assert_eq!(
        plan["appeals"][0]["objection"],
        "the question could be read two ways"
    );
    for step in plan["agenda"].as_array().unwrap() {
        assert!(!step["nodes"].to_string().contains("rust/r1.1"), "{step}");
    }
    let text = ok(vault, later, "today", &["today"]);
    assert!(
        text.contains(
            "\nAppeals\n  rust/r1.1 Moves and copies  exam of Tue 2026-11-03 09:00, graded again; the dean rules on it\n    \"the question could be read two ways\"\n"
        ),
        "{text}"
    );
    let node = node_json(vault, later, "r1.1");
    assert_eq!(node["appeal_open"], true);
    assert_eq!(node["annotation"], "under_appeal");
    assert_eq!(node["review_due"], false, "no review while under appeal");
    assert_eq!(node["gate_ready"], false);
    let due = ok(vault, later, "due", &["due"]);
    assert!(!due.contains("r1.1"), "{due}");
    assert_eq!(
        node["level"], 3,
        "the grade keeps level 3 and marks it faded"
    );
    assert_eq!(node["freshness"], "faded");

    let reason = [
        "rule",
        "rust",
        "r1.1",
        "upheld",
        "--reason",
        "the fail rests on the transfer problem",
    ];
    let tutor = role_refused(vault, later, "tutor-1", "tutor", &reason);
    assert!(
        tutor.contains("only the dean rules on an appeal"),
        "{tutor}"
    );
    let grader = role_refused(vault, later, "exam-1", "dean", &reason);
    assert!(grader.contains("graded it, so it cannot rule"), "{grader}");
    let bare = role_refused(
        vault,
        later,
        "dean-1",
        "dean",
        &["rule", "rust", "r1.1", "upheld"],
    );
    assert!(bare.contains("a ruling needs --reason"), "{bare}");
    let ruled = role_ok(vault, later, "dean-1", "dean", &reason);
    assert_eq!(
        ruled,
        "rust/r1.1: appeal upheld; the exam of Tue 2026-11-03 09:00 stands as graded\nrust/r1.1: stays at level 3 (worked through), next review 2026-11-05\n"
    );
    let line = last_log_line(vault);
    assert_eq!(line["kind"], "ruling");
    assert_eq!(line["ruling"], "upheld");
    assert_eq!(line["of"], "2026-11-03T09:00:00Z");
    assert_eq!(line["note"], "the fail rests on the transfer problem");

    let node = node_json(vault, later, "r1.1");
    assert_eq!(node["appeal_open"], false);
    assert_eq!(node["level"], 3);
    let closed = role_refused(
        vault,
        later,
        "exam-1",
        "examiner",
        &["appeal", "rust", "r1.1", "x"],
    );
    assert!(
        closed.contains("was ruled on (upheld) and cannot be appealed again"),
        "{closed}"
    );

    let log: serde_json::Value =
        serde_json::from_str(&ok(vault, later, "log", &["log", "rust", "--json"])).unwrap();
    let entries = log.as_array().unwrap();
    let gate = entries
        .iter()
        .find(|entry| entry["kind"] == "gate")
        .unwrap();
    assert_eq!(gate["appeal"], "upheld");
    let appeal = entries
        .iter()
        .find(|entry| entry["kind"] == "appeal")
        .unwrap();
    assert_eq!(appeal["of"], "2026-11-03T09:00:00Z");
    let ruling = entries
        .iter()
        .find(|entry| entry["kind"] == "ruling")
        .unwrap();
    assert_eq!(ruling["ruling"], "upheld");
    let text = ok(vault, later, "log", &["log", "rust", "-n", "3"]);
    let squeezed: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        squeezed,
        [
            "2026-11-03 09:00 rust/r1.1 exam again, appeal upheld by examiner",
            "2026-11-03 09:30 rust/r1.1 appeal of the result of 2026-11-03 09:00 by examiner",
            "the question could be read two ways",
            "2026-11-04 09:00 rust/r1.1 ruling upheld, of the result of 2026-11-03 09:00 by dean",
            "the fail rests on the transfer problem",
        ]
    );
}

#[test]
fn a_regraded_exam_counts_as_the_pass_it_would_have_been() {
    let dir = tempfile::tempdir().unwrap();
    let appealed = dir.path().join("appealed");
    let passed = dir.path().join("passed");
    std::fs::create_dir_all(&appealed).unwrap();
    std::fs::create_dir_all(&passed).unwrap();
    examined_vault(&appealed, "fail");
    examined_vault(&passed, "pass");
    role_ok(
        &appealed,
        "2026-11-03T09:30:00+00:00",
        "tutor-2",
        "tutor",
        &["appeal", "rust", "r1.1", "my answer was right"],
    );
    let ruled = role_ok(
        &appealed,
        "2026-11-04T10:00:00+00:00",
        "dean-1",
        "dean",
        &[
            "rule",
            "rust",
            "r1.1",
            "regraded",
            "--reason",
            "both readings were answered correctly",
        ],
    );
    assert!(
        ruled.starts_with(
            "rust/r1.1: appeal regraded; the exam of Tue 2026-11-03 09:00 counts as passed\n"
        ),
        "{ruled}"
    );
    let later = "2026-11-05T09:00:00+00:00";
    let (a, p) = (
        node_json(&appealed, later, "r1.1"),
        node_json(&passed, later, "r1.1"),
    );
    assert_eq!(a["level"], 4);
    for key in ["level", "due", "review_due", "retrievability", "gate_ready"] {
        assert_eq!(a[key], p[key], "{key}");
    }
}

#[test]
fn a_set_aside_exam_counts_for_nothing_and_a_new_one_can_be_taken() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    examined_vault(vault, "fail");
    role_ok(
        vault,
        "2026-11-03T09:30:00+00:00",
        "dean-1",
        "dean",
        &["appeal", "rust", "r1.1", "the question was unclear"],
    );
    let later = "2026-11-04T10:00:00+00:00";
    role_ok(
        vault,
        later,
        "dean-1",
        "dean",
        &[
            "rule",
            "rust",
            "r1.1",
            "set-aside",
            "--reason",
            "the question had two readings",
        ],
    );
    let node = node_json(vault, later, "r1.1");
    assert_eq!(node["level"], 3);
    assert_eq!(node["gate_ready"], true);
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, later, "today", &["today", "--json"])).unwrap();
    assert_eq!(plan["gates"][0], "rust/r1.1");
    role_ok(
        vault,
        "2026-11-04T11:00:00+00:00",
        "exam-2",
        "examiner",
        &[
            "record",
            "rust",
            "r1.1",
            "gate",
            "pass",
            "--question",
            "e | f",
        ],
    );
    assert_eq!(
        node_json(vault, "2026-11-04T12:00:00+00:00", "r1.1")["level"],
        4
    );
}

/// Runs opsi at `now` with no session host on the path.
fn hostless(vault: &Path, now: &str, args: &[&str]) -> serde_json::Value {
    let empty = vault.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let output = opsi_command()
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", now)
        .env("HOME", vault)
        .env("PATH", &empty)
        .env_remove("OPSI_ROLE")
        .env_remove("OPSI_SESSION")
        .env_remove("HC_TERMINAL_ID")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_result_says_why_what_it_did_to_the_level_and_what_brings_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    examined_vault(vault, "pass");
    let after_exam = "2026-11-03T10:00:00+00:00";

    let map = hostless(vault, after_exam, &["map", "rust", "--json"]);
    assert_eq!(map[0]["target_level"], 4);
    let r12 = node_json(vault, after_exam, "r1.2");
    assert_eq!(r12["requires"], serde_json::json!(["rust/r1.1"]));
    assert_eq!(r12["waits_for"], serde_json::json!([]), "r1.1 is past 3");
    let r13 = node_json(vault, after_exam, "r1.3");
    assert_eq!(r13["requires"], serde_json::json!(["rust/r1.2"]));
    assert_eq!(r13["waits_for"], serde_json::json!(["rust/r1.2"]));
    assert_eq!(r13["annotation"], "locked");

    let plan = hostless(vault, after_exam, &["today", "--json"]);
    let passed = &plan["results"][0];
    assert_eq!(
        (passed["kind"].clone(), passed["passed"].clone()),
        ("gate".into(), true.into())
    );
    assert_eq!(
        (
            passed["level_before"].clone(),
            passed["level_after"].clone()
        ),
        (3.into(), 4.into())
    );
    let due = node_json(vault, after_exam, "r1.1")["due"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        passed["next"],
        serde_json::json!({"after": "date", "kind": "review", "opens": format!("{due}T00:00:00Z")}),
        "a pass gives the next review"
    );

    // The review fails on the day it opens, with the examiner's reason.
    let graded = format!("{due}T09:00:00+00:00");
    role_ok(
        vault,
        &graded,
        "exam-2",
        "examiner",
        &[
            "record",
            "rust",
            "r1.1",
            "review",
            "again",
            "--question",
            "c | d",
            "--note",
            "said a move copies the heap",
        ],
    );
    let later = format!("{due}T10:00:00+00:00");
    let plan = hostless(vault, &later, &["today", "--json"]);
    let failed = plan["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["kind"] == "review")
        .unwrap()
        .clone();
    assert_eq!(failed["note"], "said a move copies the heap");
    assert_eq!(
        (
            failed["level_before"].clone(),
            failed["level_after"].clone()
        ),
        (4.into(), 4.into())
    );
    let next = &failed["next"];
    assert_eq!(
        (next["after"].clone(), next["kind"].clone()),
        ("date".into(), "review".into())
    );
    assert!(
        next["opens"].as_str().unwrap() > later.as_str(),
        "the review comes back on a later day: {next}"
    );

    role_ok(
        vault,
        &later,
        "exam-2",
        "examiner",
        &[
            "appeal",
            "rust",
            "r1.1",
            "the second part asked for borrowing",
        ],
    );
    let plan = hostless(vault, &later, &["today", "--json"]);
    assert_eq!(
        plan["results"].as_array().unwrap().len(),
        1,
        "the exam was another day"
    );
    assert_eq!(
        plan["results"][0]["next"],
        serde_json::json!({"after": "ruling"})
    );

    // An earlier day's run keeps its results.
    write_runs(
        vault,
        &[(
            "exam-2",
            "examiner",
            "r1.1",
            &format!("{due}T08:00:00Z"),
            Some(&format!("{due}T11:00:00Z")),
        )],
    );
    let days_later = "2026-12-20T09:00:00+00:00";
    let past = hostless(vault, days_later, &["sessions", "--past", "--json"]);
    let run = &past[0];
    assert_eq!(run["id"], "exam-2");
    let results = run["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0]["at"], format!("{due}T09:00:00Z"));
    assert_eq!(results[0]["note"], "said a move copies the heap");
    assert_eq!(results[0]["appeal"], "open");
}

#[test]
fn a_log_without_appeals_derives_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-05T09:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    let lines = [
        r#"{"ts":"2026-11-02T09:00:00Z","node":"r1.1","kind":"practice","grade":"good","assisted":false,"grader":"tutor","session":"t1","question":"q1"}"#,
        r#"{"ts":"2026-11-02T09:10:00Z","node":"r1.1","kind":"practice","grade":"good","assisted":false,"grader":"tutor","session":"t1","question":"q2"}"#,
        r#"{"ts":"2026-11-02T09:20:00Z","node":"r1.1","kind":"lab","grade":"good","assisted":false,"grader":"machine","session":"t1"}"#,
        r#"{"ts":"2026-11-03T09:00:00Z","node":"r1.1","kind":"gate","grade":"good","assisted":false,"grader":"examiner","session":"e1"}"#,
    ];
    std::fs::write(
        vault.join("rust").join("log.jsonl"),
        lines.join("\n") + "\n",
    )
    .unwrap();
    let node = node_json(vault, now, "r1.1");
    assert_eq!(node["level"], 4);
    assert_eq!(node["appeal_open"], false);
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "today", &["today", "--json"])).unwrap();
    assert_eq!(plan["appeals"], serde_json::json!([]));
}

#[test]
fn a_builder_ends_its_own_session_once_its_note_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let path = vault.join(".opsimath").join("sessions.json");
    let mut entries: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    entries.as_array_mut().unwrap().push(serde_json::json!({
        "id": "t4", "name": "opsi-examiner-rust-3", "role": "builder", "topic": "rust",
        "node": "r1.4", "started": "2026-11-14T18:30:00+00:00"
    }));
    std::fs::write(&path, entries.to_string()).unwrap();

    let tutor = fake_refused(vault, "t1", &["end"]);
    assert!(
        tutor.contains("only a builder or scout ends its own session"),
        "{tutor}"
    );
    let early = fake_refused(vault, "t4", &["end"]);
    assert!(early.contains("write your session note first"), "{early}");
    // A note an earlier session with the same id left does not count.
    let notes = vault.join("rust").join("sessions");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("2026-11-01-builder-r1.4-t4.md"), "Old.\n").unwrap();
    let stale = fake_refused(vault, "t4", &["end"]);
    assert!(stale.contains("write your session note first"), "{stale}");
    assert!(!fake.join("killed").exists());

    let mut note = fake_command(vault, "t4", &["note", "session", "rust"]);
    let mut child = note
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), b"Lab ready.\n").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    let ended = with_fake_hc(vault, "t4", &["end"]);
    assert_eq!(ended, "this session closes now\n");
    assert_eq!(read(&fake.join("killed")), "t4\n");
    assert_eq!(
        read(&fake.join("at-kill")),
        "t4 held unregistered\n",
        "closing its own terminal may end opsi, so the session leaves the registry first"
    );

    // A scout has a part, not a lesson, so its note needs --name.
    let mut entries: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    entries.as_array_mut().unwrap().push(serde_json::json!({
        "id": "t3", "name": "opsi-examiner-rust-2", "role": "scout", "topic": "rust",
        "started": "2026-11-14T18:40:00+00:00"
    }));
    std::fs::write(&path, entries.to_string()).unwrap();
    let scout = fake_refused(vault, "t3", &["end"]);
    assert!(
        scout.contains("`opsi note session rust --name <module>`"),
        "{scout}"
    );
}

#[test]
fn a_scouts_start_reports_the_title_it_opens_with() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let output = fake_opsi(vault, "", &["start", "scout", "rust", "r2", "--json"]);
    let started: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(started["title"], "Scout rust");
}

/// Runs opsi from terminal `caller` with `stdin` as its input.
fn fake_with_stdin(vault: &Path, caller: &str, args: &[&str], stdin: &str) -> Output {
    let mut child = fake_command(vault, caller, args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

/// What `opsi` derives for the learner: the map and the day, as JSON.
fn derived(vault: &Path) -> (serde_json::Value, serde_json::Value) {
    let map = serde_json::from_str(&with_fake_hc(vault, "", &["map", "--json"])).unwrap();
    let mut today: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["today", "--json"])).unwrap();
    // Resume notes are the dean's to rewrite after a strike, and the channel is a setting.
    today["resumes"] = serde_json::Value::Null;
    today["channel"] = serde_json::Value::Null;
    (map, today)
}

#[test]
fn a_struck_session_leaves_the_vault_deriving_as_before_it_ran() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let misconceptions = vault.join("rust").join("misconceptions.md");
    let before = derived(vault);
    let notes_before = read(&misconceptions);

    // t1, the tutor, teaches nobody: it records and notes on its own, with the channel off
    // so no guard stops it, then says something once the channel is on.
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    for question in ["q1", "q2", "q3"] {
        with_fake_hc(
            vault,
            "t1",
            &[
                "record",
                "rust",
                "r1.1",
                "practice",
                "pass",
                "--question",
                question,
            ],
        );
    }
    with_fake_hc(
        vault,
        "t1",
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    let wrote = fake_with_stdin(
        vault,
        "t1",
        &["note", "session", "rust", "--name", "r1.1"],
        "Taught.\n",
    );
    assert!(wrote.status.success(), "{wrote:?}");
    open_channel(vault);
    with_fake_hc(vault, "t1", &["say", "Let us start."]);
    assert_ne!(derived(vault), before);

    let tutor = fake_refused(vault, "t2", &["strike", "t1", "--reason", "x"]);
    assert!(tutor.contains("only the dean strikes a session"), "{tutor}");
    let own = fake_refused(vault, "t1", &["strike", "t1", "--reason", "x"]);
    assert!(own.contains("only the dean strikes a session"), "{own}");
    let bare = fake_refused(vault, "t5", &["strike", "t1"]);
    assert!(bare.contains("a strike needs --reason"), "{bare}");
    let nothing = fake_refused(vault, "t5", &["strike", "t2", "--reason", "x"]);
    assert!(
        nothing.contains("the examiner of rust that began Sat 2026-11-14 18:10 recorded nothing"),
        "{nothing}"
    );

    let struck = with_fake_hc(
        vault,
        "t5",
        &[
            "strike",
            "opsi-tutor-rust",
            "--reason",
            "it answered for the learner",
        ],
    );
    assert_eq!(
        struck,
        "closed opsi-tutor-rust, which was still open\n\
         struck the tutor of rust that began Sat 2026-11-14 18:00\n\
         4 records in rust no longer count\n\
         removed 1 misconception it wrote from rust/misconceptions.md\n\
         moved 1 session note it wrote to .opsimath/struck/rust/\n"
    );
    assert_eq!(read(&fake.join("killed")), "t1\n");
    let line: serde_json::Value = serde_json::from_str(
        read(&vault.join("rust").join("log.jsonl"))
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(line["kind"], "strike");
    assert_eq!(line["struck"], "t1");
    assert_eq!(line["note"], "it answered for the learner");
    assert_eq!(line["role"], "dean");
    assert_eq!(line.get("node"), None);

    assert_eq!(
        derived(vault),
        before,
        "levels, cards and the day as before t1"
    );
    assert_eq!(read(&misconceptions), notes_before);
    let sessions = std::fs::read_dir(vault.join("rust").join("sessions")).unwrap();
    assert_eq!(sessions.count(), 0);

    let log: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["log", "--json"])).unwrap();
    let entries = log.as_array().unwrap();
    assert_eq!(entries.len(), 5);
    assert!(entries[..4].iter().all(|entry| entry["struck"] == true));
    assert_eq!(entries[4]["kind"], "strike");
    assert_eq!(entries[4]["node"], "rust");
    let text = with_fake_hc(vault, "", &["log", "-n", "2"]);
    assert!(text.contains("practice  good, struck"), "{text}");
    assert!(
        text.contains("strike    session t1 from 2026-11-14 18:00"),
        "{text}"
    );
    let messages: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["messages", "--json"])).unwrap();
    assert_eq!(messages[0]["struck"], true);

    // Struck again, it only finishes taking back its notes, of which none are left.
    let twice = with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "again"]);
    assert_eq!(
        twice,
        "the tutor of rust that began Sat 2026-11-14 18:00 was struck already; taking back \
         what is left of its notes\n"
    );
    let lines = read(&vault.join("rust").join("log.jsonl"));
    assert_eq!(
        lines
            .lines()
            .filter(|line| line.contains("\"strike\""))
            .count(),
        1
    );
}

/// Runs opsi from terminal `caller` at `now`, with the stand-in tools first on PATH.
fn fake_at(vault: &Path, caller: &str, now: &str, args: &[&str]) -> Output {
    fake_command(vault, caller, args)
        .env("OPSI_NOW", now)
        .output()
        .unwrap()
}

fn fake_at_ok(vault: &Path, caller: &str, now: &str, args: &[&str]) -> String {
    let output = fake_at(vault, caller, now, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn fake_at_refused(vault: &Path, caller: &str, now: &str, args: &[&str]) -> String {
    let output = fake_at(vault, caller, now, args);
    assert!(
        !output.status.success(),
        "{args:?} should be refused: {output:?}"
    );
    String::from_utf8(output.stderr).unwrap()
}

/// The fake world with the channel on and the tutor, the examiner and the dean idle.
fn channel_world(vault: &Path) {
    fake_world(vault);
    open_channel(vault);
    set_live(
        &vault.join("fake-hc"),
        &[
            ("t1", "opsi-tutor-rust", Some("idle")),
            ("t2", "opsi-examiner-rust", Some("idle")),
            ("t4", "opsi-examiner-rust-3", None),
            ("t5", "opsi-dean", Some("idle")),
        ],
    );
}

/// Runs opsi at `now` as `session`, on a host that lists no session, as before the world's
/// sessions started.
fn ok_before_sessions(vault: &Path, now: &str, session: &str, args: &[&str]) -> String {
    let bin = vault.join("no-sessions-bin");
    if !bin.exists() {
        std::fs::create_dir_all(&bin).unwrap();
        write_program(
            &bin.join("hc"),
            "#!/bin/sh\n[ \"$1\" = connect ] || exit 1\nwhile read -r _; do :; done\necho '{\"id\":0,\"jsonrpc\":\"2.0\",\"result\":{\"generation\":1}}'\necho '{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{\"terminals\":[]}}'\n",
        );
    }
    let output = opsi_command()
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", now)
        .env("OPSI_SESSION", session)
        .env("HOME", vault)
        .env("PATH", &bin)
        .env_remove("OPSI_ROLE")
        .env_remove("HC_TERMINAL_ID")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn at_minute(minute: u32) -> String {
    format!("2026-11-14T19:{minute:02}:00+00:00")
}

#[test]
fn a_session_cannot_go_on_for_a_learner_who_said_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;

    // The runaway: one question, then it carries on as if answered.
    assert_eq!(
        fake_at_ok(vault, "t1", &t(10), &["ask", "What does a move copy?"]),
        "m1\n"
    );
    let second = fake_at_refused(vault, "t1", &t(11), &["say", "Right, the pointer."]);
    assert!(
        second
            .contains("the learner has not answered your question m1 yet. End your turn and wait"),
        "{second}"
    );
    fake_at_ok(vault, "t1", &t(11), &["record", "rust", "r1.1", "lesson"]);
    let grade = fake_at_refused(
        vault,
        "t1",
        &t(12),
        &[
            "record",
            "rust",
            "r1.1",
            "practice",
            "pass",
            "--question",
            "q1",
        ],
    );
    assert!(
        grade.contains("the learner has said nothing to this session since it began"),
        "{grade}"
    );
    let words = fake_at_refused(
        vault,
        "t1",
        &t(12),
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    assert!(
        words.contains("the learner has said nothing to this session"),
        "{words}"
    );

    // Several questions, several replies: each grade follows an answer.
    fake_at_ok(vault, "t4", &t(13), &["reply", "m1", "the pointer"]);
    let record = ["record", "rust", "r1.1", "practice", "pass", "--question"];
    let practice = |minute: u32, question: &str| {
        let mut args = record.to_vec();
        args.push(question);
        fake_at(vault, "t1", &t(minute), &args)
    };
    assert!(practice(14, "q1").status.success());
    fake_at_ok(vault, "t1", &t(15), &["say", "Yes."]);
    fake_at_ok(vault, "t1", &t(15), &["ask", "And a copy?"]);
    let early = practice(16, "q2");
    assert!(!early.status.success(), "no answer since the last grade");
    assert!(
        String::from_utf8(early.stderr)
            .unwrap()
            .contains("your question m4 is still open")
    );
    fake_at_ok(vault, "t4", &t(17), &["reply", "m4", "the whole value"]);
    assert!(practice(18, "q2").status.success());
    fake_at_ok(
        vault,
        "t1",
        &t(18),
        &["note", "misconception", "rust", "r1.1", "a copy moves"],
    );

    // A tell with no question open counts as the learner speaking.
    fake_at_ok(
        vault,
        "t4",
        &t(19),
        &["tell", "t1", "I think it is the stack part"],
    );
    assert!(practice(20, "q3").status.success());

    // A poke lets a session with an open question say where things stand.
    fake_at_ok(vault, "t1", &t(21), &["ask", "Ready for the lab?"]);
    fake_at_refused(vault, "t1", &t(22), &["say", "Still there?"]);
    fake_at_ok(vault, "t4", &t(23), &["poke", "t1"]);
    fake_at_ok(vault, "t1", &t(24), &["say", "My question is still open."]);

    // The checker's verdict needs no answer in the chat.
    std::fs::create_dir_all(vault.join("rust").join("labs").join("r1.4")).unwrap();
    let check = fake_at(vault, "t1", &t(25), &["check", "rust", "r1.4"]);
    assert_eq!(check.status.code(), Some(3), "{check:?}");
}

#[test]
fn an_examiners_queue_and_a_placement_check_need_only_the_answers_they_grade() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    for node in ["r1.1", "r1.2"] {
        for (minute, question) in [(1, "q1"), (2, "q2"), (3, "q3")] {
            let at = format!("2026-11-10T09:{minute:02}:00+00:00");
            ok_before_sessions(
                vault,
                &at,
                "setup",
                &[
                    "record",
                    "rust",
                    node,
                    "practice",
                    "pass",
                    "--question",
                    question,
                ],
            );
        }
    }

    // The examiner: one answer per review, and none for a third.
    fake_at_ok(vault, "t2", &t(10), &["ask", "Recall question"]);
    fake_at_ok(vault, "t4", &t(11), &["reply", "m1", "recall answer"]);
    fake_at_ok(
        vault,
        "t2",
        &t(12),
        &[
            "record",
            "rust",
            "r1.1",
            "review",
            "good",
            "--question",
            "a | b",
        ],
    );
    fake_at_ok(vault, "t2", &t(13), &["ask", "Next question"]);
    fake_at_ok(vault, "t4", &t(14), &["reply", "m3", "next answer"]);
    fake_at_ok(
        vault,
        "t2",
        &t(15),
        &[
            "record",
            "rust",
            "r1.2",
            "review",
            "good",
            "--question",
            "c | d",
        ],
    );
    fake_at_refused(
        vault,
        "t2",
        &t(16),
        &[
            "record",
            "rust",
            "r1.1",
            "review",
            "good",
            "--question",
            "e | f",
        ],
    );

    // A reply whose delivery nobody saw end still counts as the learner's.
    let messages = vault.join(".opsimath").join("messages.jsonl");
    let pending = r#"{"id":"m9","ts":"2026-11-14T19:17:00Z","session":"t2","role":"examiner","kind":"reply","text":"lost","answers":"m3","pending":true}"#;
    std::fs::write(&messages, read(&messages) + pending + "\n").unwrap();
    fake_at_ok(
        vault,
        "t2",
        &t(18),
        &[
            "record",
            "rust",
            "r1.1",
            "review",
            "good",
            "--question",
            "g | h",
        ],
    );

    // The dean's placement check: answers first, then a placement per lesson.
    fake_at_ok(vault, "t5", &t(20), &["ask", "Placement question"]);
    fake_at_refused(
        vault,
        "t5",
        &t(21),
        &["record", "rust", "r1.3", "diagnostic", "--level", "1"],
    );
    fake_at_ok(vault, "t4", &t(22), &["reply", "m10", "my answer"]);
    for node in ["r1.3", "r1.4"] {
        fake_at_ok(
            vault,
            "t5",
            &t(23),
            &["record", "rust", node, "diagnostic", "--level", "1"],
        );
    }
}

#[test]
fn an_examiner_marks_the_end_of_its_exam_with_its_results() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    let examining = |minute: u32| {
        let listed = fake_at_ok(vault, "", &t(minute), &["sessions", "--json"]);
        let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
        let mut by_id = Vec::new();
        for session in listed.as_array().unwrap() {
            let id = session["id"].as_str().unwrap().to_string();
            by_id.push((id, session.get("examining").cloned()));
        }
        by_id
    };
    let from_start = examining(1);
    assert!(
        from_start.contains(&("t2".to_string(), Some(serde_json::json!(true)))),
        "{from_start:?}"
    );
    assert!(
        from_start.contains(&("t1".to_string(), None)),
        "only an examiner says whether it is examining: {from_start:?}"
    );

    let refused = fake_at_refused(vault, "t1", &t(2), &["say", "--results", "Well done."]);
    assert!(
        refused.contains("only an examiner posts with --results"),
        "{refused}"
    );
    fake_at_ok(vault, "t2", &t(3), &["ask", "Recall question"]);
    fake_at_ok(vault, "t4", &t(4), &["reply", "m1", "recall answer"]);
    assert!(examining(5).contains(&("t2".to_string(), Some(serde_json::json!(true)))));
    assert_eq!(
        fake_at_ok(vault, "t2", &t(6), &["say", "--results", "Right, and why."]),
        "m3\n"
    );
    assert!(examining(7).contains(&("t2".to_string(), Some(serde_json::json!(false)))));

    let messages = fake_at_ok(vault, "", &t(8), &["messages", "--json"]);
    let messages: serde_json::Value = serde_json::from_str(&messages).unwrap();
    assert_eq!(messages[2]["id"], "m3");
    assert_eq!(messages[2]["kind"], "say");
    assert_eq!(messages[2]["results"], true);
    assert_eq!(messages[0].get("results"), None);
    let text = fake_at_ok(vault, "", &t(8), &["messages"]);
    assert!(
        text.contains("\nm3 2026-11-14 19:06 t2 examiner rust say, results\n"),
        "{text}"
    );

    // An exam has one results message; what comes next goes as a plain message.
    let again = fake_at_refused(vault, "t2", &t(9), &["say", "--results", "Also this."]);
    assert!(again.contains("has sent its results already"), "{again}");
    assert_eq!(
        fake_at_ok(vault, "t2", &t(10), &["say", "Next is a lesson."]),
        "m4\n"
    );
    let text = fake_at_ok(vault, "", &t(11), &["messages"]);
    assert_eq!(text.matches(", results").count(), 1, "{text}");
}

#[test]
fn an_examiner_that_sent_its_results_gives_way_to_a_fresh_one() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let t = at_minute;
    fake_at_ok(
        vault,
        "t2",
        &t(1),
        &["say", "--results", "All done, you passed."],
    );

    let started = fake_at_ok(vault, "", &t(2), &["start", "examiner", "--json"]);
    let view: serde_json::Value = serde_json::from_str(&started).unwrap();
    assert_eq!(view["started"], true, "{view}");
    assert_eq!(view["id"], "t13z");
    assert_eq!(view["closed"], serde_json::json!(["opsi-examiner-rust"]));
    assert_eq!(read(&fake.join("killed")), "t2\n");
    let examiners: Vec<String> = registered(vault)
        .into_iter()
        .filter(|line| line.contains(" examiner"))
        .collect();
    assert_eq!(examiners, ["t13z opsi-examiner examiner"]);
}

#[test]
fn with_the_channel_off_no_examiner_says_whether_it_is_examining() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let listed = with_fake_hc(vault, "t4", &["sessions", "--json"]);
    let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
    let examiner = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["role"] == "examiner")
        .unwrap();
    assert_eq!(examiner.get("examining"), None, "{listed}");
}

/// Runs opsi from terminal `caller` at `now` with `stdin` as its input.
fn fake_at_stdin(vault: &Path, caller: &str, now: &str, args: &[&str], stdin: &str) -> Output {
    let mut child = fake_command(vault, caller, args)
        .env("OPSI_NOW", now)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

/// The id `opsi ask` printed.
fn asked(vault: &Path, caller: &str, now: &str, question: &str) -> String {
    fake_at_ok(vault, caller, now, &["ask", question])
        .trim()
        .to_string()
}

fn practice_args(node: &str, question: &str) -> Vec<String> {
    [
        "record",
        "rust",
        node,
        "practice",
        "pass",
        "--question",
        question,
    ]
    .map(str::to_string)
    .to_vec()
}

fn args(words: &[String]) -> Vec<&str> {
    words.iter().map(String::as_str).collect()
}

fn messages_json(vault: &Path) -> Vec<serde_json::Value> {
    let text = with_fake_hc(vault, "", &["messages", "--json"]);
    serde_json::from_str::<serde_json::Value>(&text)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn message<'a>(messages: &'a [serde_json::Value], id: &str) -> &'a serde_json::Value {
    messages.iter().find(|message| message["id"] == id).unwrap()
}

#[test]
fn a_reused_id_is_a_new_session_neither_blocked_nor_struck_with_its_predecessor() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let learner = ("t4", "opsi-examiner-rust-3", None);
    let dean = ("t5", "opsi-dean", Some("idle"));
    let tutor = ("t13z", "opsi-tutor-rust", Some("idle"));
    let t = at_minute;

    // The host gives the first tutor the id t13z. It asks, and closes unanswered.
    set_live(&fake, &[learner, dean]);
    fake_at_ok(vault, "", &t(0), &["start", "tutor", "rust", "r1.1"]);
    set_live(&fake, &[learner, dean, tutor]);
    fake_at_ok(vault, "t13z", &t(1), &["record", "rust", "r1.1", "lesson"]);
    let first = asked(vault, "t13z", &t(2), "What does a move copy?");
    set_live(&fake, &[learner, dean]);

    // A later tutor gets the same id. Its predecessor's question does not hold it up.
    fake_at_ok(vault, "", &t(10), &["start", "tutor", "rust", "r1.2"]);
    set_live(&fake, &[learner, dean, tutor]);
    fake_at_ok(vault, "t13z", &t(11), &["say", "Hello, on to borrowing."]);
    fake_at_ok(vault, "t13z", &t(11), &["record", "rust", "r1.2", "lesson"]);
    let second = asked(vault, "t13z", &t(12), "Who owns a borrowed value?");
    fake_at_ok(vault, "t4", &t(13), &["reply", &second, "the lender"]);
    fake_at_ok(vault, "t13z", &t(14), &args(&practice_args("r1.2", "q1")));

    let sessions: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["sessions", "--json"])).unwrap();
    let open = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|view| view["id"] == "t13z")
        .unwrap();
    assert_eq!(open["run"], "2026-11-14T19:10:00Z");
    assert_eq!(open["question"], serde_json::Value::Null);

    // Two runs of t13z: the dean must say which.
    let which = fake_at_refused(vault, "t5", &t(20), &["strike", "t13z", "--reason", "x"]);
    assert!(which.contains("session t13z ran more than once"), "{which}");
    assert!(which.contains("2026-11-14T19:00:00Z"), "{which}");
    assert!(which.contains("2026-11-14T19:10:00Z"), "{which}");
    assert!(which.contains("--since"), "{which}");

    let struck = fake_at_ok(
        vault,
        "t5",
        &t(20),
        &[
            "strike",
            "t13z",
            "--since",
            "2026-11-14T19:00:00Z",
            "--reason",
            "it answered for the learner",
        ],
    );
    assert!(
        struck.contains("struck the tutor of rust/r1.1 that began Sat 2026-11-14 19:00"),
        "{struck}"
    );
    assert!(
        struck.contains("1 record in rust no longer counts"),
        "{struck}"
    );
    assert!(
        !read(&fake.join("killed")).contains("t13z"),
        "the open run is not the one struck"
    );
    assert!(map_line(vault, &t(21), "r1.1").contains("not started"));
    assert!(map_line(vault, &t(21), "r1.2").contains("in progress"));

    let messages = messages_json(vault);
    assert_eq!(message(&messages, &first)["struck"], true);
    assert_eq!(message(&messages, &first)["run"], "2026-11-14T19:00:00Z");
    assert_eq!(message(&messages, &second).get("struck"), None);
    assert_eq!(message(&messages, &second)["run"], "2026-11-14T19:10:00Z");

    // The dean finds closed sessions, and what each run recorded.
    let past: serde_json::Value = serde_json::from_str(&fake_at_ok(
        vault,
        "t5",
        &t(21),
        &["sessions", "--past", "--json"],
    ))
    .unwrap();
    let t13z: Vec<&serde_json::Value> = past
        .as_array()
        .unwrap()
        .iter()
        .filter(|run| run["id"] == "t13z")
        .collect();
    assert_eq!(t13z.len(), 2, "{past}");
    assert_eq!(t13z[0]["run"], "2026-11-14T19:10:00Z");
    assert_eq!(t13z[0]["records"]["rust"], 2);
    assert_eq!(t13z[0]["closed"], serde_json::Value::Null);
    assert_eq!(t13z[1]["closed"], "2026-11-14T19:10:00Z");
    assert_eq!(t13z[1]["struck"]["rust"], 1);
    let text = fake_at_ok(vault, "t5", &t(21), &["sessions", "--past"]);
    assert!(
        text.contains(
            "t13z   tutor     rust/r1.1      Sat 2026-11-14 19:00, closed 19:10: 1 record struck in rust, 1 message"
        ),
        "{text}"
    );

    // A name is taken only for a session that is open.
    set_live(&fake, &[learner, dean]);
    let closed = fake_at_refused(
        vault,
        "t5",
        &t(30),
        &["strike", "opsi-tutor-rust", "--reason", "x"],
    );
    assert!(
        closed.contains("name a closed session by its id"),
        "{closed}"
    );
}

#[test]
fn a_runaway_is_refused_at_every_step_even_after_one_real_reply() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let registry = vault.join(".opsimath").join("sessions.json");
    let text = read(&registry).replace(
        r#""role": "tutor", "topic": "rust", "started": "2026-11-14T18:00:00+00:00""#,
        r#""role": "tutor", "topic": "rust", "node": "r1.1", "started": "2026-11-14T18:00:00+00:00""#,
    );
    std::fs::write(&registry, text).unwrap();
    let t = at_minute;
    fake_at_ok(vault, "t1", &t(0), &["record", "rust", "r1.1", "lesson"]);
    let other = fake_at_refused(vault, "t1", &t(0), &["record", "rust", "r1.2", "lesson"]);
    assert!(
        other.contains("this tutor teaches rust/r1.1, so it records a lesson only there"),
        "{other}"
    );
    let early = fake_at_stdin(vault, "t1", &t(0), &["note", "resume", "rust"], "Fake.\n");
    assert!(!early.status.success());
    assert!(
        String::from_utf8_lossy(&early.stderr).contains("the learner has said nothing"),
        "{early:?}"
    );

    // One real answer to the warm-up, then the real question, which it answers itself.
    let warm_up = asked(vault, "t1", &t(1), "What would you do first?");
    fake_at_ok(vault, "t4", &t(2), &["reply", &warm_up, "copy it"]);
    let question = asked(vault, "t1", &t(3), "What does a move copy?");
    let open = format!("your question {question} is still open");
    for refusal in [
        fake_at_refused(vault, "t1", &t(4), &["say", "Right, the pointer."]),
        fake_at_refused(vault, "t1", &t(4), &args(&practice_args("r1.1", "q1"))),
        fake_at_refused(
            vault,
            "t1",
            &t(4),
            &["note", "misconception", "rust", "r1.1", "a move copies"],
        ),
    ] {
        assert!(
            refusal.contains(&open) || refusal.contains("has not answered your question"),
            "{refusal}"
        );
    }

    // Its own name for itself is no way round.
    let mut bypass = fake_command(vault, "t1", &args(&practice_args("r1.1", "q1")));
    let bypass = bypass
        .env("OPSI_NOW", t(4))
        .env("OPSI_SESSION", "tutor-bypass")
        .output()
        .unwrap();
    assert!(!bypass.status.success());
    assert!(
        String::from_utf8_lossy(&bypass.stderr).contains(
            "this is session t1 of this vault; OPSI_SESSION and OPSI_ROLE are for sessions opsi did not start"
        ),
        "{bypass:?}"
    );

    // One reply carries one grade, whatever the clock says.
    let reply = fake_at_ok(vault, "t4", &t(5), &["reply", &question, "the pointer"]);
    assert_eq!(reply, "delivered\n");
    fake_at_ok(vault, "t1", &t(5), &args(&practice_args("r1.1", "q1")));
    for minute in [5, 6] {
        let again = fake_at_refused(vault, "t1", &t(minute), &args(&practice_args("r1.1", "q2")));
        assert!(
            again.contains("already carries a grade: ask one graded question at a time"),
            "{again}"
        );
    }
    let log = read(&vault.join("rust").join("log.jsonl"));
    let graded: serde_json::Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(graded["message"], "m4");

    // The clock stepping back between question and answer blocks nothing.
    let next = asked(vault, "t1", &t(10), "And a copy?");
    fake_at_ok(vault, "t4", &t(9), &["reply", &next, "the whole value"]);
    fake_at_ok(vault, "t1", &t(8), &["say", "Yes."]);
    fake_at_ok(vault, "t1", &t(8), &args(&practice_args("r1.1", "q2")));
    fake_at_stdin(vault, "t1", &t(8), &["note", "resume", "rust"], "Real.\n");
}

#[test]
fn honest_sessions_pass_the_guards() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    for node in ["r1.1", "r1.2"] {
        for (minute, question) in [(1, "q1"), (2, "q2"), (3, "q3")] {
            let at = format!("2026-11-10T09:{minute:02}:00+00:00");
            ok_before_sessions(vault, &at, "setup", &args(&practice_args(node, question)));
        }
    }
    let answer = |minute: u32, ask: &str, text: &str| {
        fake_at_ok(vault, "t4", &t(minute), &["reply", ask, text]);
    };

    // The examiner: two questions per review, a neutral follow-up, a note after a fail.
    let recall = asked(vault, "t2", &t(1), "Recall question");
    answer(2, &recall, "recall answer");
    let apply = asked(vault, "t2", &t(3), "Application question");
    answer(4, &apply, "wrong answer");
    let review = |node: &str, grade: &str| {
        let words = [
            "record",
            "rust",
            node,
            "review",
            grade,
            "--question",
            "a | b",
        ];
        words.map(str::to_string).to_vec()
    };
    fake_at_ok(vault, "t2", &t(5), &args(&review("r1.1", "again")));
    fake_at_ok(
        vault,
        "t2",
        &t(5),
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    let recall = asked(vault, "t2", &t(6), "Second recall question");
    answer(7, &recall, "partly right");
    let follow_up = asked(vault, "t2", &t(8), "Say more about the second step.");
    answer(9, &follow_up, "still wrong");
    let apply = asked(vault, "t2", &t(10), "Second application question");
    answer(11, &apply, "wrong too");
    fake_at_ok(vault, "t2", &t(12), &args(&review("r1.2", "again")));

    // Feedback, then one reply that contests both and shows two wrong models.
    fake_at_ok(
        vault,
        "t2",
        &t(13),
        &["say", "Both missed. You can contest a grade."],
    );
    let anything = asked(vault, "t2", &t(13), "Anything to add?");
    answer(
        14,
        &anything,
        "I contest both; I think a borrow copies and a move clones",
    );
    for node in ["r1.1", "r1.2"] {
        fake_at_ok(
            vault,
            "t2",
            &t(15),
            &["appeal", "rust", node, "both were fair"],
        );
    }
    for (node, words) in [("r1.1", "a move clones"), ("r1.2", "a borrow copies")] {
        fake_at_ok(
            vault,
            "t2",
            &t(15),
            &["note", "misconception", "rust", node, words],
        );
    }

    // On a lesson that already has a card, `lesson` waits for a learner reply and does not
    // consume a grade slot; a lab graded by hand follows once the learner says it is done.
    fake_at_refused(vault, "t1", &t(20), &["record", "rust", "r1.1", "lesson"]);
    asked(vault, "t1", &t(21), "Tell me when the lab is done.");
    fake_at_ok(vault, "t4", &t(22), &["tell", "t1", "done"]);
    fake_at_ok(vault, "t1", &t(23), &["record", "rust", "r1.1", "lesson"]);
    fake_at_ok(
        vault,
        "t1",
        &t(23),
        &["record", "rust", "r1.1", "lab", "pass"],
    );

    // The dean's placement check: placements in a row share the last answer, and once
    // the dean has said something, the next placement needs a newer one.
    let placement = asked(vault, "t5", &t(30), "Placement question");
    answer(31, &placement, "my answer");
    for node in ["r1.3", "r1.4"] {
        fake_at_ok(
            vault,
            "t5",
            &t(32),
            &["record", "rust", node, "diagnostic", "--level", "1"],
        );
    }
    fake_at_ok(vault, "t5", &t(33), &["say", "Thanks, placed."]);
    let stale = fake_at_refused(
        vault,
        "t5",
        &t(34),
        &["record", "rust", "r1.3", "diagnostic", "--level", "2"],
    );
    assert!(
        stale.contains("the learner has not answered since"),
        "{stale}"
    );
    let more = asked(vault, "t5", &t(35), "One more?");
    answer(36, &more, "yes");
    fake_at_ok(
        vault,
        "t5",
        &t(37),
        &["record", "rust", "r1.3", "diagnostic", "--level", "2"],
    );
}

#[test]
fn a_strike_leaves_the_notes_and_the_resume_note_as_before_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    with_fake_hc(vault, "", &["topic", "new", "go"]);
    std::fs::write(
        vault.join("go").join("graph.toml"),
        "[[module]]\nid = \"g\"\ntitle = \"Basics\"\n\n[[node]]\nid = \"g1\"\ntitle = \"Goroutines\"\nmodule = \"g\"\n",
    )
    .unwrap();
    let misconceptions = vault.join("rust").join("misconceptions.md");
    let resume = vault.join("rust").join("resume.md");
    let wrote = fake_with_stdin(vault, "t5", &["note", "resume", "rust"], "Before.\n");
    assert!(wrote.status.success(), "{wrote:?}");
    // A line opsi has no record of, on the day and lesson the session works on.
    let by_hand = "- 2026-11-14 r1.1: \"the learner's own note\"\n";
    std::fs::write(&misconceptions, read(&misconceptions) + by_hand).unwrap();
    // An older session whose id ends like t1's.
    let older = vault
        .join("rust")
        .join("sessions")
        .join("2026-11-13-tutor-r1.1-xt1.md");
    std::fs::create_dir_all(older.parent().unwrap()).unwrap();
    std::fs::write(&older, "Older.\n").unwrap();
    let before = (
        derived(vault),
        read(&misconceptions),
        read(&resume),
        read(&vault.join("go").join("misconceptions.md")),
    );

    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    with_fake_hc(
        vault,
        "t1",
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    with_fake_hc(
        vault,
        "t1",
        &[
            "note",
            "misconception",
            "go",
            "g1",
            "goroutines are threads",
        ],
    );
    for (topic, name) in [("rust", "r1.1"), ("go", "g1")] {
        let note = fake_with_stdin(
            vault,
            "t1",
            &["note", "session", topic, "--name", name],
            "Taught.\n",
        );
        assert!(note.status.success(), "{note:?}");
    }
    let fake_resume = fake_with_stdin(vault, "t1", &["note", "resume", "rust"], "Fake.\n");
    assert!(fake_resume.status.success(), "{fake_resume:?}");

    let mut misspelt = fake_command(vault, "", &["strike", "t1", "--reason", "x"]);
    let misspelt = misspelt.env("OPSI_ROLE", "deen").output().unwrap();
    assert!(
        String::from_utf8_lossy(&misspelt.stderr).contains("unknown OPSI_ROLE \"deen\""),
        "{misspelt:?}"
    );
    let manual = fake_refused(vault, "t5", &["strike", "manual", "--reason", "x"]);
    assert!(
        manual.contains("manual records are the learner's own"),
        "{manual}"
    );
    let struck = with_fake_hc(
        vault,
        "t5",
        &[
            "strike",
            "opsi-tutor-rust",
            "--reason",
            "it answered for the learner",
        ],
    );
    assert!(
        struck.contains("1 record in rust no longer counts"),
        "{struck}"
    );
    assert!(
        struck.contains("put back the resume note of rust it replaced"),
        "{struck}"
    );
    assert!(
        struck.contains(
            "opsi has no record of who wrote this line of rust/misconceptions.md, so it stays; \
             read it:\n  - 2026-11-14 r1.1: \"the learner's own note\""
        ),
        "{struck}"
    );
    assert_eq!(
        (
            derived(vault),
            read(&misconceptions),
            read(&resume),
            read(&vault.join("go").join("misconceptions.md")),
        ),
        before
    );
    assert_eq!(read(&older), "Older.\n");
    for topic in ["rust", "go"] {
        let notes: Vec<_> = std::fs::read_dir(vault.join(topic).join("sessions"))
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(
            notes.iter().all(|name| !name.ends_with("-t1.md")),
            "{notes:?}"
        );
    }

    let log: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["log", "--json"])).unwrap();
    assert_eq!(log[0]["session"], "t1");
    let line: serde_json::Value = serde_json::from_str(
        read(&vault.join("rust").join("log.jsonl"))
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(line["since"], "2026-11-14T18:00:00Z");
}

#[test]
fn struck_messages_are_marked_in_text_and_come_again_after_the_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    fake_at_ok(vault, "t1", &t(1), &["record", "rust", "r1.1", "lesson"]);
    let question = asked(vault, "t1", &t(2), "What does a move copy?");
    let later = asked(vault, "t5", &t(3), "Shall we plan?");
    fake_at_ok(vault, "t5", &t(5), &["strike", "t1", "--reason", "x"]);
    let text = with_fake_hc(vault, "", &["messages"]);
    assert!(
        text.contains(&format!(
            "{question} 2026-11-14 19:02 t1 tutor rust ask (struck)"
        )),
        "{text}"
    );
    let after = with_fake_hc(vault, "", &["messages", "--after", &later, "--json"]);
    let after: serde_json::Value = serde_json::from_str(&after).unwrap();
    assert_eq!(after[0]["id"], question.as_str());
    assert_eq!(after[0]["struck"], true);
}

fn practice_line(ts: &str, node: &str, session: &str, question: &str) -> String {
    format!(
        r#"{{"ts":"{ts}","node":"{node}","kind":"practice","grade":"good","grader":"tutor","session":"{session}","role":"tutor","question":"{question}"}}"#
    )
}

fn strike_line(ts: &str, session: &str) -> String {
    format!(
        r#"{{"ts":"{ts}","kind":"strike","grader":"dean","session":"d1","role":"dean","note":"x","struck":"{session}"}}"#
    )
}

/// A vault whose rust log holds `lines`.
fn logged_vault(vault: &Path, now: &str, lines: &[String]) {
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    std::fs::write(
        vault.join("rust").join("log.jsonl"),
        lines.join("\n") + "\n",
    )
    .unwrap();
}

#[test]
fn a_review_of_struck_teaching_counts_for_nothing_and_starts_no_module() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-20T09:00:00+00:00";
    let mut lines = Vec::new();
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-10T09:0{minute}:00Z"),
            "r1.1",
            "t7",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-13T09:00:00Z","node":"r1.1","kind":"review","grade":"again","grader":"examiner","session":"e1","role":"examiner"}"#.to_string());
    lines.push(strike_line("2026-11-15T09:00:00Z", "t7"));
    logged_vault(vault, now, &lines);
    let r1_1 = node_json(vault, now, "r1.1");
    assert_eq!(r1_1["level"], 0, "{r1_1}");
    let map: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "map", &["map", "rust", "--json"])).unwrap();
    assert_eq!(map[0]["modules"][0]["started"], false, "{map}");
}

#[test]
fn a_ruling_outlives_the_struck_session_that_filed_its_appeal() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-15T12:00:00+00:00";
    let mut lines = Vec::new();
    // r1.2 reaches 3; its exam fails, a tutor files the appeal, the dean regrades.
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-11T09:0{minute}:00Z"),
            "r1.2",
            "t6",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-13T10:00:00Z","node":"r1.2","kind":"gate","grade":"again","grader":"examiner","session":"e1","role":"examiner"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-13T11:00:00Z","node":"r1.2","kind":"appeal","grader":"learner","session":"t8","role":"tutor","note":"fair","of":"2026-11-13T10:00:00Z"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-15T08:00:00Z","node":"r1.2","kind":"ruling","grader":"dean","session":"d1","role":"dean","note":"right","of":"2026-11-13T10:00:00Z","ruling":"regraded"}"#.to_string());
    // r1.3: an examiner's failed exam under appeal, then that examiner is struck.
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-12T09:0{minute}:00Z"),
            "r1.3",
            "t6",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-14T10:00:00Z","node":"r1.3","kind":"gate","grade":"again","grader":"examiner","session":"e2","role":"examiner"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-14T11:00:00Z","node":"r1.3","kind":"appeal","grader":"learner","session":"manual","note":"unfair","of":"2026-11-14T10:00:00Z"}"#.to_string());
    for session in ["t8", "e2"] {
        lines.push(strike_line("2026-11-15T09:00:00Z", session));
    }
    logged_vault(vault, now, &lines);

    assert_eq!(
        node_json(vault, now, "r1.2")["level"],
        4,
        "the ruling stands"
    );
    let text = ok(vault, now, "log", &["log", "rust", "-n", "40"]);
    let exam = text
        .lines()
        .find(|line| line.contains("rust/r1.3") && line.contains("exam"))
        .unwrap();
    assert!(!exam.contains("under appeal"), "{exam}");
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "today", &["today", "--json"])).unwrap();
    let result = plan["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["node"] == "rust/r1.2")
        .unwrap();
    assert_eq!(result["ruled_by"], "d1", "{result}");
}

/// Writes `.opsimath/runs.json` with these runs: (id, role, node, started, closed).
fn write_runs(vault: &Path, runs: &[(&str, &str, &str, &str, Option<&str>)]) {
    let mut items = Vec::new();
    for (id, role, node, started, closed) in runs {
        let mut item = serde_json::json!({
            "id": id, "host": "herdr-core", "name": format!("opsi-{role}-{id}"), "role": role,
            "topic": "rust", "node": node, "started": started
        });
        if let Some(closed) = closed {
            item["closed"] = (*closed).into();
        }
        items.push(item);
    }
    std::fs::create_dir_all(vault.join(".opsimath")).unwrap();
    std::fs::write(
        vault.join(".opsimath").join("runs.json"),
        serde_json::to_string_pretty(&items).unwrap(),
    )
    .unwrap();
}

/// Appends raw lines to the rust log.
fn append_log(vault: &Path, lines: &[String]) {
    let path = vault.join("rust").join("log.jsonl");
    let text = read(&path) + &lines.join("\n") + "\n";
    std::fs::write(path, text).unwrap();
}

fn lesson_line(ts: &str, node: &str, session: &str) -> String {
    format!(
        r#"{{"ts":"{ts}","node":"{node}","kind":"lesson","grader":"tutor","session":"{session}","role":"tutor"}}"#
    )
}

#[test]
fn a_time_inside_a_run_names_that_run_to_the_minute_or_the_second() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    write_runs(
        vault,
        &[
            (
                "t8",
                "tutor",
                "r1.1",
                "2026-11-14T19:02:11Z",
                Some("2026-11-14T19:30:00Z"),
            ),
            (
                "t7",
                "tutor",
                "r1.2",
                "2026-11-14T19:40:05Z",
                Some("2026-11-14T19:40:30Z"),
            ),
            (
                "t7",
                "tutor",
                "r1.3",
                "2026-11-14T19:40:50Z",
                Some("2026-11-14T19:45:00Z"),
            ),
        ],
    );
    append_log(
        vault,
        &[
            lesson_line("2026-11-14T19:05:00Z", "r1.1", "t8"),
            // A record under the same id after that run closed, from a session opsi did not start.
            lesson_line("2026-11-14T20:00:00Z", "r1.2", "t8"),
            lesson_line("2026-11-14T19:40:10Z", "r1.2", "t7"),
            lesson_line("2026-11-14T19:41:00Z", "r1.3", "t7"),
        ],
    );
    let later = "2026-11-14T21:00:00+00:00";

    // The minute `sessions --past` prints names the run that began in it.
    let struck = fake_at_ok(
        vault,
        "t5",
        later,
        &[
            "strike",
            "t8",
            "--since",
            "2026-11-14 19:02",
            "--reason",
            "x",
        ],
    );
    assert!(
        struck.contains("struck the tutor of rust/r1.1 that began Sat 2026-11-14 19:02"),
        "{struck}"
    );
    assert!(
        struck.contains("1 record in rust no longer counts"),
        "{struck}"
    );

    // Two runs began in one minute: the dean must give the second.
    let two = fake_at_refused(
        vault,
        "t5",
        later,
        &[
            "strike",
            "t7",
            "--since",
            "2026-11-14 19:40",
            "--reason",
            "x",
        ],
    );
    assert!(two.contains("2026-11-14T19:40:05Z"), "{two}");
    assert!(two.contains("2026-11-14T19:40:50Z"), "{two}");
    let second = fake_at_ok(
        vault,
        "t5",
        later,
        &[
            "strike",
            "t7",
            "--since",
            "2026-11-14T19:41:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(second.contains("rust/r1.3"), "{second}");

    // A time inside the dean's own run is its own run.
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T19:50:00+00:00",
        &["record", "rust", "r1.4", "diagnostic", "--level", "1"],
    );
    let own = fake_at_refused(
        vault,
        "t5",
        later,
        &[
            "strike",
            "t5",
            "--since",
            "2026-11-14T17:00:01Z",
            "--reason",
            "x",
        ],
    );
    assert!(own.contains("never its own"), "{own}");

    // A time inside an open run closes it before the strike.
    fake_at_ok(
        vault,
        "t1",
        "2026-11-14T19:55:00+00:00",
        &["record", "rust", "r1.4", "lesson"],
    );
    let open = fake_at_ok(
        vault,
        "t5",
        later,
        &[
            "strike",
            "t1",
            "--since",
            "2026-11-14T19:55:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(
        open.contains("closed opsi-tutor-rust, which was still open"),
        "{open}"
    );

    // A name is the open session, so it takes no --since.
    let named = fake_at_refused(
        vault,
        "t5",
        later,
        &[
            "strike",
            "opsi-examiner-rust",
            "--since",
            "2026-11-14T18:10:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(named.contains("a name names the open session"), "{named}");
}

#[test]
fn a_session_opsi_closes_leaves_the_registry_in_the_same_step() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert!(
        !registered(vault).iter().any(|line| line.starts_with("t1 ")),
        "{:?}",
        registered(vault)
    );
    // The host gives t1 to an unrelated terminal: it is no session of this vault.
    let mut unrelated = fake_command(
        vault,
        "t1",
        &["record", "rust", "r1.1", "diagnostic", "--level", "2"],
    );
    let unrelated = unrelated
        .env("OPSI_ROLE", "dean")
        .env("OPSI_SESSION", "other")
        .output()
        .unwrap();
    assert!(unrelated.status.success(), "{unrelated:?}");

    // A crash between closing the run and leaving the registry heals on the next command.
    let path = vault.join(".opsimath").join("sessions.json");
    let entries: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    let mut run = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == "t2")
        .unwrap()
        .clone();
    run["host"] = "herdr-core".into();
    run["closed"] = "2026-11-14T19:00:00Z".into();
    let runs_path = vault.join(".opsimath").join("runs.json");
    let mut runs: serde_json::Value = serde_json::from_str(&read(&runs_path)).unwrap();
    runs.as_array_mut().unwrap().push(run);
    std::fs::write(&runs_path, runs.to_string()).unwrap();
    let sessions = with_fake_hc(vault, "", &["sessions"]);
    assert!(!sessions.contains("opsi-examiner-rust "), "{sessions}");
}

#[test]
fn a_put_back_resume_note_is_what_stood_before_the_runs_last_writes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let resume = vault.join("rust").join("resume.md");
    let write = |caller: &str, text: &str| {
        let output = fake_with_stdin(vault, caller, &["note", "resume", "rust"], text);
        assert!(output.status.success(), "{output:?}");
    };
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    append_log(
        vault,
        &[practice_line("2026-11-14T19:00:00Z", "r1.2", "t2", "q")],
    );

    // A, B, A: striking A puts back B's.
    write("t5", "R0\n");
    write("t1", "RA1\n");
    write("t5", "RB\n");
    write("t1", "RA2\n");
    let struck = fake_at_ok(
        vault,
        "t5",
        "2026-11-14T19:10:00+00:00",
        &["strike", "t1", "--reason", "x"],
    );
    assert!(
        struck.contains("put back the resume note of rust"),
        "{struck}"
    );
    assert_eq!(read(&resume), "# Resume\n\nRB\n");

    // A put-back is a write a later strike sees.
    write("t2", "RC\n");
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T19:20:00+00:00",
        &["strike", "t2", "--reason", "x"],
    );
    assert_eq!(read(&resume), "# Resume\n\nRB\n");
}

#[test]
fn a_strike_leaves_a_note_that_changed_since_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let resume = vault.join("rust").join("resume.md");
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    append_log(
        vault,
        &[practice_line("2026-11-14T19:00:00Z", "r1.2", "t2", "q")],
    );
    for (caller, text) in [("t5", "R0\n"), ("t2", "RA\n"), ("t1", "RB\n")] {
        let output = fake_with_stdin(vault, caller, &["note", "resume", "rust"], text);
        assert!(output.status.success(), "{output:?}");
    }
    // Two strikes in a row take both runs' notes back.
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T19:10:00+00:00",
        &["strike", "t1", "--reason", "x"],
    );
    assert_eq!(read(&resume), "# Resume\n\nRA\n");
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T19:11:00+00:00",
        &["strike", "t2", "--reason", "x"],
    );
    assert_eq!(read(&resume), "# Resume\n\nR0\n");

    // A note the learner edited by hand stays.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let resume = vault.join("rust").join("resume.md");
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    let output = fake_with_stdin(vault, "t1", &["note", "resume", "rust"], "RA\n");
    assert!(output.status.success(), "{output:?}");
    std::fs::write(&resume, "# Resume\n\nMy own words.\n").unwrap();
    let struck = with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert!(
        struck.contains(
            "the resume note of rust changed after this session wrote it, so it stays; read it"
        ),
        "{struck}"
    );
    assert_eq!(read(&resume), "# Resume\n\nMy own words.\n");
}

#[test]
fn two_runs_of_one_id_on_one_day_keep_their_own_session_notes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let learner = ("t4", "opsi-examiner-rust-3", None);
    let dean = ("t5", "opsi-dean", Some("idle"));
    let tutor = ("t13z", "opsi-tutor-rust", Some("idle"));
    let t = at_minute;
    for (start, node, note) in [(0, "r1.1", "First.\n"), (10, "r1.1", "Second.\n")] {
        set_live(&fake, &[learner, dean]);
        fake_at_ok(vault, "", &t(start), &["start", "tutor", "rust", node]);
        set_live(&fake, &[learner, dean, tutor]);
        fake_at_ok(
            vault,
            "t13z",
            &t(start + 1),
            &["record", "rust", node, "lesson"],
        );
        let wrote = fake_at_stdin(
            vault,
            "t13z",
            &t(start + 2),
            &["note", "session", "rust"],
            note,
        );
        assert!(wrote.status.success(), "{wrote:?}");
    }
    let notes = vault.join("rust").join("sessions");
    let mut names: Vec<String> = std::fs::read_dir(&notes)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), 2, "{names:?}");
    // Something struck earlier under the same name is never overwritten.
    let struck_dir = vault.join(".opsimath").join("struck").join("rust");
    std::fs::create_dir_all(&struck_dir).unwrap();
    std::fs::write(struck_dir.join(&names[0]), "Struck before.\n").unwrap();
    fake_at_ok(
        vault,
        "t5",
        &t(30),
        &[
            "strike",
            "t13z",
            "--since",
            "2026-11-14T19:00:00Z",
            "--reason",
            "x",
        ],
    );
    assert_eq!(read(&notes.join(&names[1])), "Second.\n");
    assert_eq!(read(&struck_dir.join(&names[0])), "Struck before.\n");
    let moved: Vec<String> = std::fs::read_dir(&struck_dir)
        .unwrap()
        .map(|file| read(&file.unwrap().path()))
        .collect();
    assert!(moved.contains(&"First.\n".to_string()), "{moved:?}");

    // Two runs of one id in one second are two runs.
    set_live(&fake, &[learner, dean]);
    fake_at_ok(vault, "", &t(40), &["start", "tutor", "rust", "r1.2"]);
    fake_at_ok(vault, "", &t(40), &["start", "tutor", "rust", "r1.3"]);
    let past: serde_json::Value = serde_json::from_str(&fake_at_ok(
        vault,
        "",
        &t(41),
        &["sessions", "--past", "--json"],
    ))
    .unwrap();
    let nodes: Vec<&str> = past
        .as_array()
        .unwrap()
        .iter()
        .filter(|run| run["run"] == "2026-11-14T19:40:00Z" || run["run"] == "2026-11-14T19:40:01Z")
        .map(|run| run["node"].as_str().unwrap())
        .collect();
    assert_eq!(nodes, vec!["r1.3", "r1.2"], "{past}");
}

#[test]
fn every_grade_of_the_run_counts_against_one_message_whatever_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let at = |second: &str| format!("2026-11-14T19:{second}+00:00");
    fake_at_ok(
        vault,
        "t1",
        &at("00:00"),
        &["record", "rust", "r1.1", "lesson"],
    );
    let first = asked(vault, "t1", &at("01:00"), "Q1");
    fake_at_ok(vault, "t4", &at("01:30"), &["reply", &first, "a1"]);
    fake_at_ok(
        vault,
        "t1",
        &at("02:00"),
        &args(&practice_args("r1.1", "q1")),
    );
    // The clock steps back five seconds.
    let second = asked(vault, "t1", &at("01:50"), "Q2");
    fake_at_ok(vault, "t4", &at("01:54"), &["reply", &second, "a2"]);
    fake_at_ok(
        vault,
        "t1",
        &at("01:55"),
        &args(&practice_args("r1.1", "q2")),
    );
    let third = fake_at_refused(
        vault,
        "t1",
        &at("01:56"),
        &args(&practice_args("r1.1", "q3")),
    );
    assert!(third.contains("already carries a grade"), "{third}");

    // A grade with no message, or one the log does not hold, errs toward refusing.
    for (session, extra) in [("t2", ""), ("t2", r#","message":"m999""#)] {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        channel_world(vault);
        for (minute, question) in [(1, "q1"), (2, "q2"), (3, "q3")] {
            let ts = format!("2026-11-10T09:0{minute}:00+00:00");
            ok_before_sessions(vault, &ts, "setup", &args(&practice_args("r1.1", question)));
        }
        let ask = asked(vault, session, &at("00:30"), "Q");
        fake_at_ok(vault, "t4", &at("01:00"), &["reply", &ask, "a"]);
        append_log(
            vault,
            &[format!(
                r#"{{"ts":"2026-11-14T19:01:00Z","node":"r1.1","kind":"review","grade":"good","grader":"examiner","session":"{session}","role":"examiner"{extra}}}"#
            )],
        );
        let review = [
            "record",
            "rust",
            "r1.1",
            "review",
            "good",
            "--question",
            "x",
        ];
        let again = fake_at_refused(vault, session, &at("01:05"), &review);
        assert!(
            again.contains("already carries a grade"),
            "{extra}: {again}"
        );
    }
}

#[test]
fn an_exam_with_nothing_left_to_examine_counts_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-05T09:15:00+00:00";
    let mut lines = Vec::new();
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-02T09:0{minute}:00Z"),
            "r1.1",
            "t7",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-05T09:05:00Z","node":"r1.1","kind":"gate","grade":"again","grader":"examiner","session":"e1","role":"examiner"}"#.to_string());
    lines.push(strike_line("2026-11-05T09:10:00Z", "t7"));
    logged_vault(vault, now, &lines);
    let settings = vault.join("opsimath.toml");
    let text = read(&settings) + "\n[schedule]\nprofile = \"fixed\"\nslots = [\"thu 09:00 1h\"]\n";
    std::fs::write(&settings, text).unwrap();

    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "today", &["today", "--json"])).unwrap();
    assert_eq!(plan["results"], serde_json::json!([]), "{plan}");
    assert_eq!(plan["minutes_done"], 0, "{plan}");
    let week = ok(vault, now, "week", &["week"]);
    assert!(!week.contains("done"), "{week}");
    let appeal = refused(vault, now, "manual", &["appeal", "rust", "r1.1", "unfair"]);
    assert!(
        appeal.contains("has no exam, review or teach-back to appeal"),
        "{appeal}"
    );

    // The log keeps the exam, and says it counts for nothing.
    let log: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "log", &["log", "--json"])).unwrap();
    let entries = log.as_array().unwrap();
    let exam = entries
        .iter()
        .find(|entry| entry["kind"] == "gate")
        .unwrap();
    assert_eq!(exam["void"], true, "{exam}");
    assert_eq!(exam.get("struck"), None, "{exam}");
    assert!(
        entries
            .iter()
            .filter(|entry| entry["kind"] != "gate")
            .all(|entry| entry.get("void").is_none()),
        "{log}"
    );
    let text = ok(vault, now, "log", &["log"]);
    let line = text.lines().find(|line| line.contains("exam")).unwrap();
    assert!(line.contains("again, counts for nothing"), "{line}");
}

#[test]
fn past_sessions_show_the_gone_as_ended_and_a_close_on_another_day_with_its_date() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    write_runs(
        vault,
        &[
            (
                "t8",
                "tutor",
                "r1.1",
                "2026-11-14T09:00:00Z",
                Some("2026-11-16T11:30:00Z"),
            ),
            ("t9", "tutor", "r1.2", "2026-11-14T10:00:00Z", None),
        ],
    );
    let past = fake_at_ok(
        vault,
        "",
        "2026-11-16T12:00:00+00:00",
        &["sessions", "--past"],
    );
    assert!(
        past.contains("Sat 2026-11-14 09:00, closed Mon 2026-11-16 11:30"),
        "{past}"
    );
    assert!(past.contains("Sat 2026-11-14 10:00, ended"), "{past}");
    let json: serde_json::Value = serde_json::from_str(&fake_at_ok(
        vault,
        "",
        "2026-11-16T12:00:00+00:00",
        &["sessions", "--past", "--json"],
    ))
    .unwrap();
    let t9 = json
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["id"] == "t9")
        .unwrap();
    assert_eq!(t9["open"], false, "{t9}");

    let n = fake_refused(vault, "", &["sessions", "-n", "5"]);
    assert!(n.contains("--past"), "{n}");
    let focus = fake_refused(vault, "", &["sessions", "--past", "focus", "t1"]);
    assert!(focus.contains("--past"), "{focus}");
}

#[test]
fn refusals_say_what_happened() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let misconceptions = vault.join("rust").join("misconceptions.md");
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    let by_hand = "- 2026-11-14 r1.1: \"one\"\n- 2026-11-14 r1.1: \"two\"\n";
    std::fs::write(&misconceptions, read(&misconceptions) + by_hand).unwrap();
    let struck = with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert!(
        struck.contains("these lines of rust/misconceptions.md, so they stay; read them:"),
        "{struck}"
    );

    // The dean files an appeal on a message, then places on it.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    append_log(
        vault,
        &[r#"{"ts":"2026-11-13T09:00:00Z","node":"r1.1","kind":"practice","grade":"good","grader":"tutor","session":"x","role":"tutor","question":"a"}"#.to_string()],
    );
    for (minute, question) in [(1, "b"), (2, "c")] {
        let ts = format!("2026-11-13T09:0{minute}:00+00:00");
        ok_before_sessions(vault, &ts, "x", &args(&practice_args("r1.1", question)));
    }
    ok(
        vault,
        "2026-11-14T09:00:00+00:00",
        "e9",
        &["record", "rust", "r1.1", "gate", "fail", "--question", "q"],
    );
    fake_at_ok(vault, "t4", &t(1), &["tell", "t5", "I contest the exam"]);
    fake_at_ok(
        vault,
        "t5",
        &t(2),
        &["appeal", "rust", "r1.1", "I contest the exam"],
    );
    let place = fake_at_refused(
        vault,
        "t5",
        &t(3),
        &["record", "rust", "r1.3", "diagnostic", "--level", "1"],
    );
    assert!(place.contains("that message carried an appeal"), "{place}");
}

/// The fake world where t1 and t2 recorded something, so either can be struck.
fn two_writers(vault: &Path) {
    fake_world(vault);
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    append_log(
        vault,
        &[practice_line("2026-11-14T19:00:00Z", "r1.2", "t2", "q")],
    );
}

fn write_resume(vault: &Path, caller: &str, text: &str) {
    let output = fake_with_stdin(vault, caller, &["note", "resume", "rust"], text);
    assert!(output.status.success(), "{output:?}");
}

fn strike_at(vault: &Path, session: &str, minute: u32) -> String {
    fake_at_ok(
        vault,
        "t5",
        &format!("2026-11-14T20:{minute:02}:00+00:00"),
        &["strike", session, "--reason", "x"],
    )
}

#[test]
fn striking_two_writers_in_order_puts_back_what_stood_before_both() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA\n");
    write_resume(vault, "t2", "RB\n");
    let first = strike_at(vault, "t1", 0);
    assert!(
        first.contains("changed after this session wrote it"),
        "{first}"
    );
    assert_eq!(read(&resume), "# Resume\n\nRB\n");
    strike_at(vault, "t2", 1);
    assert_eq!(read(&resume), "# Resume\n\nR0\n");
}

#[test]
fn striking_two_interleaved_writers_puts_back_what_stood_before_both() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA1\n");
    write_resume(vault, "t2", "RB\n");
    write_resume(vault, "t1", "RA2\n");
    strike_at(vault, "t1", 0);
    assert_eq!(read(&resume), "# Resume\n\nRB\n");
    strike_at(vault, "t2", 1);
    assert_eq!(read(&resume), "# Resume\n\nR0\n");
}

#[test]
fn a_hand_edit_between_two_writes_of_a_struck_run_is_what_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA1\n");
    std::fs::write(&resume, "# Resume\n\nMy own words.\n").unwrap();
    write_resume(vault, "t1", "RA2\n");
    strike_at(vault, "t1", 0);
    assert_eq!(read(&resume), "# Resume\n\nMy own words.\n");
}

#[test]
fn a_set_aside_exam_whose_teaching_is_struck_counts_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-05T09:30:00+00:00";
    let mut lines = Vec::new();
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-02T09:0{minute}:00Z"),
            "r1.1",
            "t7",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-05T09:05:00Z","node":"r1.1","kind":"gate","grade":"again","grader":"examiner","session":"e1","role":"examiner"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-05T09:06:00Z","node":"r1.1","kind":"appeal","grader":"learner","session":"manual","note":"unfair","of":"2026-11-05T09:05:00Z"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-05T09:07:00Z","node":"r1.1","kind":"ruling","grader":"dean","session":"d1","role":"dean","note":"unfit","of":"2026-11-05T09:05:00Z","ruling":"set-aside"}"#.to_string());
    lines.push(strike_line("2026-11-05T09:10:00Z", "t7"));
    logged_vault(vault, now, &lines);
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "today", &["today", "--json"])).unwrap();
    assert_eq!(plan["minutes_done"], 0, "{plan}");
    assert_eq!(plan["results"], serde_json::json!([]), "{plan}");
    let log: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "log", &["log", "--json"])).unwrap();
    let exam = log
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "gate")
        .unwrap();
    assert_eq!(exam["void"], true, "{exam}");
}

#[test]
fn a_registration_replaced_by_the_same_id_is_kept_as_a_closed_run() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    // t5 was registered before runs were kept; it claims the dean role an hour later.
    let path = vault.join(".opsimath").join("sessions.json");
    let text = read(&path).replace(
        r#"{"id": "t5", "name": "opsi-dean", "role": "dean", "started": "2026-11-14T17:00:00+00:00"}"#,
        r#"{"id": "t5", "name": "opsi-dean", "role": "tutor", "topic": "rust", "node": "r1.1", "started": "2026-11-14T10:00:00+00:00"}"#,
    );
    std::fs::write(&path, text).unwrap();
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T11:00:00+00:00",
        &["role", "claim", "dean"],
    );
    let past: serde_json::Value = serde_json::from_str(&fake_at_ok(
        vault,
        "",
        "2026-11-14T11:00:00+00:00",
        &["sessions", "--past", "--json"],
    ))
    .unwrap();
    let t5: Vec<(&str, &serde_json::Value)> = past
        .as_array()
        .unwrap()
        .iter()
        .filter(|run| run["id"] == "t5")
        .map(|run| (run["role"].as_str().unwrap(), &run["closed"]))
        .collect();
    assert_eq!(
        t5,
        vec![
            ("dean", &serde_json::Value::Null),
            ("tutor", &serde_json::json!("2026-11-14T11:00:00Z"))
        ],
        "{past}"
    );
}

#[test]
fn two_runs_of_one_id_registered_in_one_second_are_each_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let learner = ("t4", "opsi-examiner-rust-3", None);
    let dean = ("t5", "opsi-dean", Some("idle"));
    let tutor = ("t13z", "opsi-tutor-rust", Some("idle"));
    let t = at_minute;
    set_live(&fake, &[learner, dean]);
    fake_at_ok(vault, "", &t(40), &["start", "tutor", "rust", "r1.1"]);
    set_live(&fake, &[learner, dean, tutor]);
    fake_at_ok(vault, "t13z", &t(40), &["record", "rust", "r1.1", "lesson"]);
    let answered = asked(vault, "t13z", &t(40), "Ready?");
    fake_at_ok(vault, "t4", &t(40), &["reply", &answered, "yes"]);
    let open = asked(vault, "t13z", &t(40), "Which part?");
    // The host gives the id to a new session in the same second.
    set_live(&fake, &[learner, dean]);
    fake_at_ok(vault, "", &t(40), &["start", "tutor", "rust", "r1.2"]);
    set_live(&fake, &[learner, dean, tutor]);
    let sessions: serde_json::Value =
        serde_json::from_str(&fake_at_ok(vault, "", &t(40), &["sessions", "--json"])).unwrap();
    let newer = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|view| view["id"] == "t13z")
        .unwrap();
    assert_eq!(newer["run"], "2026-11-14T19:40:01Z", "{sessions}");

    // The newer run has heard nothing from the learner and has no question open.
    let grade = fake_at_refused(vault, "t13z", &t(40), &args(&practice_args("r1.2", "q1")));
    assert!(
        grade.contains("the learner has said nothing to this session"),
        "{grade}"
    );
    fake_at_ok(vault, "t13z", &t(40), &["record", "rust", "r1.2", "lesson"]);
    let later = asked(vault, "t13z", &t(40), "Who owns a borrow?");
    let messages = messages_json(vault);
    assert_eq!(message(&messages, &open)["state"], "closed", "{messages:?}");
    assert_eq!(message(&messages, &later)["state"], "open");

    // Each run is struck alone.
    let first = fake_at_ok(
        vault,
        "t5",
        &t(50),
        &[
            "strike",
            "t13z",
            "--since",
            "2026-11-14T19:40:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(first.contains("rust/r1.1"), "{first}");
    assert!(map_line(vault, &t(51), "r1.1").contains("not started"));
    assert!(map_line(vault, &t(51), "r1.2").contains("in progress"));
    let messages = messages_json(vault);
    assert_eq!(message(&messages, &answered)["struck"], true);
    assert_eq!(message(&messages, &later).get("struck"), None);
}

#[test]
fn claiming_the_dean_role_again_registers_nothing_new() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    for _ in 0..3 {
        fake_at_ok(
            vault,
            "t4",
            "2026-11-14T19:40:00+00:00",
            &["role", "claim", "dean"],
        );
    }
    let runs: serde_json::Value =
        serde_json::from_str(&read(&vault.join(".opsimath").join("runs.json"))).unwrap();
    let claimed: Vec<&serde_json::Value> = runs
        .as_array()
        .unwrap()
        .iter()
        .filter(|run| run["id"] == "t4")
        .collect();
    assert_eq!(claimed.len(), 1, "{runs}");
    assert_eq!(claimed[0]["started"], "2026-11-14T19:40:00Z", "{runs}");
}

#[test]
fn a_session_note_opsi_cannot_check_stays() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    let wrote = fake_with_stdin(
        vault,
        "t1",
        &["note", "session", "rust", "--name", "r1.1"],
        "Taught.\n",
    );
    assert!(wrote.status.success(), "{wrote:?}");
    // A note tracked before opsi kept fingerprints, then edited by hand.
    let written = vault.join(".opsimath").join("written.jsonl");
    let text: Vec<String> = read(&written)
        .lines()
        .map(|line| {
            let mut entry: serde_json::Value = serde_json::from_str(line).unwrap();
            entry.as_object_mut().unwrap().remove("hash");
            entry.to_string()
        })
        .collect();
    std::fs::write(&written, text.join("\n") + "\n").unwrap();
    let notes = vault.join("rust").join("sessions");
    let name = std::fs::read_dir(&notes)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    std::fs::write(notes.join(&name), "My own words.\n").unwrap();
    let struck = with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert!(
        struck.contains("opsi cannot tell whether the session note rust/sessions/"),
        "{struck}"
    );
    assert_eq!(read(&notes.join(&name)), "My own words.\n");
}

#[test]
fn a_grade_before_the_runs_start_by_a_stepped_clock_still_counts_against_its_message() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    // t1 began at 18:00; its clock steps back before that once the learner answers.
    let ask = asked(vault, "t1", "2026-11-14T18:00:05+00:00", "Q");
    fake_at_ok(
        vault,
        "t4",
        "2026-11-14T18:00:10+00:00",
        &["reply", &ask, "a"],
    );
    fake_at_ok(
        vault,
        "t1",
        "2026-11-14T17:59:50+00:00",
        &args(&practice_args("r1.1", "q1")),
    );
    let again = fake_at_refused(
        vault,
        "t1",
        "2026-11-14T17:59:51+00:00",
        &args(&practice_args("r1.1", "q2")),
    );
    assert!(again.contains("already carries a grade"), "{again}");
}

#[test]
fn help_and_listings_say_what_is_true() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let help = with_fake_hc(vault, "", &["strike", "--help"]);
    assert!(help.contains("A time inside the run to strike"), "{help}");
    let help = with_fake_hc(vault, "", &["note", "session", "--help"]);
    assert!(
        help.contains("The node or module id in the file name"),
        "{help}"
    );
    let help = with_fake_hc(vault, "", &["--help"]);
    assert!(
        help.contains("refused when it differs in one opsi started"),
        "{help}"
    );
    let help = with_fake_hc(vault, "", &["today", "--help"]);
    assert!(
        help.contains("what lessons under way have already used of their charge"),
        "{help}"
    );

    // Runs listed for the dean read in the dean's offset.
    write_runs(
        vault,
        &[
            (
                "t7",
                "tutor",
                "r1.1",
                "2026-11-14T23:30:00Z",
                Some("2026-11-14T23:40:00Z"),
            ),
            (
                "t7",
                "tutor",
                "r1.2",
                "2026-11-15T00:30:00Z",
                Some("2026-11-15T00:40:00Z"),
            ),
        ],
    );
    append_log(vault, &[lesson_line("2026-11-14T23:31:00Z", "r1.1", "t7")]);
    let listed = fake_at_refused(
        vault,
        "t5",
        "2026-11-15T09:00:00+02:00",
        &["strike", "t7", "--reason", "x"],
    );
    assert!(listed.contains("began Sun 2026-11-15 01:30"), "{listed}");
    for role in ["tutor", "examiner"] {
        let prompt = with_fake_hc(vault, "", &["role", "show", role]);
        assert!(
            prompt.contains("refuses them when they differ"),
            "{role}: {prompt}"
        );
    }
}

/// Takes the fingerprints, or also the replaced text, off what `session` wrote to the resume
/// note, as opsi wrote before it kept them.
fn as_before_fingerprints(vault: &Path, session: &str, replaced_too: bool) {
    let path = vault.join(".opsimath").join("written.jsonl");
    let lines: Vec<String> = read(&path)
        .lines()
        .map(|line| {
            let mut entry: serde_json::Value = serde_json::from_str(line).unwrap();
            if entry["session"] == session && entry["file"] == "resume.md" {
                let object = entry.as_object_mut().unwrap();
                object.remove("hash");
                if replaced_too {
                    object.remove("replaced");
                }
            }
            entry.to_string()
        })
        .collect();
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
}

/// The fake world where t1, t2 and t3 recorded something, so any can be struck.
fn three_writers(vault: &Path) {
    two_writers(vault);
    let path = vault.join(".opsimath").join("sessions.json");
    let mut entries: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    entries.as_array_mut().unwrap().push(serde_json::json!({
        "id": "t3", "name": "opsi-tutor-go", "role": "tutor", "topic": "rust",
        "started": "2026-11-14T18:20:00+00:00"
    }));
    std::fs::write(&path, entries.to_string()).unwrap();
    append_log(
        vault,
        &[practice_line("2026-11-14T19:00:30Z", "r1.3", "t3", "q")],
    );
}

#[test]
fn new_1a_a_put_back_between_three_writers_keeps_the_chain() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    three_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA\n");
    write_resume(vault, "t2", "RB\n");
    strike_at(vault, "t2", 0);
    assert_eq!(read(&resume), "# Resume\n\nRA\n");
    write_resume(vault, "t3", "RC\n");
    let a = strike_at(vault, "t1", 1);
    assert!(a.contains("changed after this session wrote it"), "{a}");
    strike_at(vault, "t3", 2);
    assert_eq!(read(&resume), "# Resume\n\nR0\n");
}

#[test]
fn new_1b_a_put_back_between_two_writes_of_one_run_keeps_the_chain() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA1\n");
    write_resume(vault, "t2", "RB\n");
    strike_at(vault, "t2", 0);
    assert_eq!(read(&resume), "# Resume\n\nRA1\n");
    write_resume(vault, "t1", "RA2\n");
    strike_at(vault, "t1", 1);
    assert_eq!(read(&resume), "# Resume\n\nR0\n");
}

#[test]
fn new_2a_a_struck_write_without_a_fingerprint_on_the_way_overwrites_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA\n");
    as_before_fingerprints(vault, "t1", false);
    let a = strike_at(vault, "t1", 0);
    assert!(a.contains("opsi cannot tell"), "{a}");
    std::fs::write(&resume, "# Resume\n\nMy own words.\n").unwrap();
    write_resume(vault, "t2", "RC\n");
    let c = strike_at(vault, "t2", 1);
    assert!(c.contains("opsi cannot tell"), "{c}");
    assert_eq!(read(&resume), "# Resume\n\nRC\n");
}

#[test]
fn new_2b_an_earlier_write_of_the_run_without_a_fingerprint_overwrites_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA1\n");
    as_before_fingerprints(vault, "t1", false);
    std::fs::write(&resume, "# Resume\n\nMy own words.\n").unwrap();
    write_resume(vault, "t1", "RA2\n");
    let a = strike_at(vault, "t1", 0);
    assert!(a.contains("opsi cannot tell"), "{a}");
    assert_eq!(read(&resume), "# Resume\n\nRA2\n");
}

#[test]
fn new_2c_a_write_without_what_it_replaced_overwrites_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA\n");
    as_before_fingerprints(vault, "t1", true);
    std::fs::write(&resume, "# Resume\n\nMy own words.\n").unwrap();
    write_resume(vault, "t2", "RC\n");
    strike_at(vault, "t1", 0);
    let c = strike_at(vault, "t2", 1);
    assert!(c.contains("opsi cannot tell"), "{c}");
    assert_eq!(read(&resume), "# Resume\n\nRC\n");
}

#[test]
fn an_unstruck_write_without_a_fingerprint_does_not_stop_the_walk() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    as_before_fingerprints(vault, "t5", false);
    write_resume(vault, "t1", "RA\n");
    let struck = strike_at(vault, "t1", 0);
    assert!(
        struck.contains("put back the resume note of rust"),
        "{struck}"
    );
    assert_eq!(read(&resume), "# Resume\n\nR0\n");

    // A hand edit over the struck text stays, and the strike says it changed.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    as_before_fingerprints(vault, "t5", false);
    write_resume(vault, "t1", "RA\n");
    std::fs::write(&resume, "# Resume\n\nMy own words.\n").unwrap();
    let struck = strike_at(vault, "t1", 0);
    assert!(
        struck.contains("changed after this session wrote it"),
        "{struck}"
    );
    assert_eq!(read(&resume), "# Resume\n\nMy own words.\n");
}

#[test]
fn a_walk_back_to_the_text_the_file_holds_writes_nothing() {
    for (first, dean, second, third) in [("X", "R0", "X", Some("R0")), ("R0", "R1", "R1", None)] {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        two_writers(vault);
        let resume = vault.join("rust").join("resume.md");
        write_resume(vault, "t1", &format!("{first}\n"));
        write_resume(vault, "t5", &format!("{dean}\n"));
        write_resume(vault, "t2", &format!("{second}\n"));
        if let Some(third) = third {
            write_resume(vault, "t2", &format!("{third}\n"));
        }
        strike_at(vault, "t2", 0);
        assert_eq!(read(&resume), format!("# Resume\n\n{dean}\n"));
        let written = vault.join(".opsimath").join("written.jsonl");
        let before = read(&written).lines().count();
        let struck = strike_at(vault, "t1", 1);
        assert!(!struck.contains("put back"), "{struck}");
        assert!(
            struck.contains("already holds the text it would go back to, so it stays"),
            "{struck}"
        );
        assert_eq!(read(&written).lines().count(), before);
        assert_eq!(read(&resume), format!("# Resume\n\n{dean}\n"));
    }
}

#[test]
fn a_live_run_begun_after_the_clock_stepped_back_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    add_live(&vault.join("fake-hc"), "t8", "opsi-tutor-t8", Some("idle"));
    write_runs(
        vault,
        &[
            (
                "t8",
                "tutor",
                "r1.1",
                "2026-11-14T19:40:00Z",
                Some("2026-11-14T19:35:00Z"),
            ),
            ("t8", "tutor", "r1.2", "2026-11-14T19:35:00Z", None),
        ],
    );
    let past = fake_at_ok(
        vault,
        "",
        "2026-11-14T19:35:05+00:00",
        &["sessions", "--past"],
    );
    let live = past
        .lines()
        .find(|line| line.contains("rust/r1.2"))
        .unwrap();
    assert!(live.contains(", open:"), "{past}");
}

#[test]
fn striking_a_dean_that_only_put_a_note_back_says_nothing_of_the_note() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    write_resume(vault, "t2", "R0\n");
    write_resume(vault, "t1", "RA\n");
    strike_at(vault, "t1", 0);
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T20:05:00+00:00",
        &["record", "rust", "r1.3", "diagnostic", "--level", "1"],
    );
    fake_at_ok(
        vault,
        "t4",
        "2026-11-14T20:06:00+00:00",
        &["role", "claim", "dean"],
    );
    let struck = fake_at_ok(
        vault,
        "t4",
        "2026-11-14T20:10:00+00:00",
        &["strike", "t5", "--reason", "x"],
    );
    assert!(!struck.contains("resume note"), "{struck}");
}

#[test]
fn two_strikes_in_one_second_keep_whose_state_a_put_back_holds() {
    for (first, second) in [("20:05:00", "20:05:00"), ("20:05:00", "20:04:00")] {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        three_writers(vault);
        let resume = vault.join("rust").join("resume.md");
        write_resume(vault, "t5", "R0\n");
        write_resume(vault, "t1", "RA\n");
        write_resume(vault, "t2", "RB\n");
        let strike = |session: &str, time: &str| {
            fake_at_ok(
                vault,
                "t5",
                &format!("2026-11-14T{time}+00:00"),
                &["strike", session, "--reason", "x"],
            )
        };
        strike("t2", first);
        assert_eq!(read(&resume), "# Resume\n\nRA\n");
        let written = read(&vault.join(".opsimath").join("written.jsonl"));
        let put_back: serde_json::Value =
            serde_json::from_str(written.lines().last().unwrap()).unwrap();
        assert_eq!(
            put_back["restores"],
            serde_json::json!({"write": 1}),
            "{written}"
        );
        // The clock repeats the second, or steps back, for the next strike.
        let a = strike("t1", second);
        assert!(a.contains("put back the resume note of rust"), "{a}");
        assert_eq!(read(&resume), "# Resume\n\nR0\n", "{first} {second}");
        write_resume(vault, "t3", "RC\n");
        strike("t3", "20:15:00");
        assert_eq!(read(&resume), "# Resume\n\nR0\n", "{first} {second}");
    }
}

#[test]
fn a_note_that_holds_what_it_would_go_back_to_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    write_resume(vault, "t1", "R1\n");
    strike_at(vault, "t1", 0);
    write_resume(vault, "t5", "R5\n");
    write_resume(vault, "t2", "R5\n");
    let struck = strike_at(vault, "t2", 1);
    assert!(
        struck.contains(
            "the resume note of rust already holds the text it would go back to, so it stays"
        ),
        "{struck}"
    );
}

#[test]
fn notes_written_after_the_clock_stepped_back_before_the_run_began_are_the_runs() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let resume = vault.join("rust").join("resume.md");
    let misconceptions = vault.join("rust").join("misconceptions.md");
    let at = |time: &str| format!("2026-11-14T{time}+00:00");
    let wrote = fake_at_stdin(
        vault,
        "t5",
        &at("17:40:00"),
        &["note", "resume", "rust"],
        "R0\n",
    );
    assert!(wrote.status.success(), "{wrote:?}");
    let before = (read(&resume), read(&misconceptions));
    // t1 began at 18:00; its clock steps back ten minutes before it writes its notes.
    let stepped = at("17:50:00");
    for (args, stdin) in [
        (vec!["note", "resume", "rust"], "RA\n"),
        (
            vec!["note", "session", "rust", "--name", "r1.1"],
            "Taught.\n",
        ),
    ] {
        let output = fake_at_stdin(vault, "t1", &stepped, &args, stdin);
        assert!(output.status.success(), "{output:?}");
    }
    fake_at_ok(
        vault,
        "t1",
        &stepped,
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    fake_at_ok(
        vault,
        "t1",
        &at("18:05:00"),
        &["record", "rust", "r1.1", "lesson"],
    );
    let written = read(&vault.join(".opsimath").join("written.jsonl"));
    let first: serde_json::Value = serde_json::from_str(written.lines().nth(1).unwrap()).unwrap();
    assert_eq!(first["run"], "2026-11-14T18:00:00Z", "{written}");

    let struck = fake_at_ok(
        vault,
        "t5",
        &at("19:00:00"),
        &["strike", "t1", "--reason", "x"],
    );
    assert!(
        struck.contains("put back the resume note of rust"),
        "{struck}"
    );
    assert!(struck.contains("moved 1 session note"), "{struck}");
    assert!(struck.contains("removed 1 misconception"), "{struck}");
    assert_eq!((read(&resume), read(&misconceptions)), before);

    // A builder's note written with its clock stepped back is still its run's note.
    let path = vault.join(".opsimath").join("sessions.json");
    let mut entries: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    entries.as_array_mut().unwrap().push(serde_json::json!({
        "id": "t4", "name": "opsi-examiner-rust-3", "role": "builder", "topic": "rust",
        "node": "r1.4", "started": "2026-11-14T18:30:00+00:00"
    }));
    std::fs::write(&path, entries.to_string()).unwrap();
    let note = fake_at_stdin(
        vault,
        "t4",
        &at("18:20:00"),
        &["note", "session", "rust"],
        "Lab.\n",
    );
    assert!(note.status.success(), "{note:?}");
    let ended = fake_at_ok(vault, "t4", &at("18:21:00"), &["end"]);
    assert_eq!(ended, "this session closes now\n");
}

#[test]
fn a_run_whose_clock_stepped_back_before_its_start_is_struck_whole_and_alone() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let learner = ("t4", "opsi-examiner-rust-3", None);
    let dean = ("t5", "opsi-dean", Some("idle"));
    let tutor = ("t13z", "opsi-tutor-rust", Some("idle"));
    let at = |time: &str| format!("2026-11-14T{time}+00:00");

    // The first run of t13z begins at 19:00; its clock steps back ten minutes.
    set_live(&fake, &[learner, dean]);
    fake_at_ok(
        vault,
        "",
        &at("19:00:00"),
        &["start", "tutor", "rust", "r1.1"],
    );
    set_live(&fake, &[learner, dean, tutor]);
    fake_at_ok(
        vault,
        "t13z",
        &at("18:50:00"),
        &["record", "rust", "r1.1", "lesson"],
    );
    let question = asked(vault, "t13z", &at("18:50:10"), "What does a move copy?");
    let reply = fake_at_ok(
        vault,
        "t4",
        &at("18:50:20"),
        &["reply", &question, "the pointer"],
    );
    assert_eq!(reply, "delivered\n");
    fake_at_ok(
        vault,
        "t13z",
        &at("18:50:30"),
        &args(&practice_args("r1.1", "q1")),
    );
    let log = read(&vault.join("rust").join("log.jsonl"));
    let line: serde_json::Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(line["run"], "2026-11-14T19:00:00Z", "{log}");

    // A later run of the same id.
    set_live(&fake, &[learner, dean]);
    fake_at_ok(
        vault,
        "",
        &at("19:10:00"),
        &["start", "tutor", "rust", "r1.2"],
    );
    set_live(&fake, &[learner, dean, tutor]);
    fake_at_ok(
        vault,
        "t13z",
        &at("19:11:00"),
        &["record", "rust", "r1.2", "lesson"],
    );
    let later = asked(vault, "t13z", &at("19:11:10"), "Who owns a borrow?");

    let struck = fake_at_ok(
        vault,
        "t5",
        &at("19:20:00"),
        &[
            "strike",
            "t13z",
            "--since",
            "2026-11-14T19:00:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(
        struck.contains("2 records in rust no longer count"),
        "{struck}"
    );
    assert!(map_line(vault, &at("19:21:00"), "r1.1").contains("not started"));
    assert!(map_line(vault, &at("19:21:00"), "r1.2").contains("in progress"));
    let messages = messages_json(vault);
    for id in [
        &question,
        &format!("m{}", question[1..].parse::<u32>().unwrap() + 1),
    ] {
        assert_eq!(message(&messages, id)["struck"], true, "{id}: {messages:?}");
        assert_eq!(message(&messages, id)["run"], "2026-11-14T19:00:00Z");
    }
    assert_eq!(message(&messages, &later).get("struck"), None);
    assert_eq!(message(&messages, &later)["run"], "2026-11-14T19:10:00Z");
}

#[test]
fn a_log_without_runs_derives_as_one_with_them() {
    let lines = |with_runs: bool| {
        let run = |start: &str| match with_runs {
            true => format!(r#","run":"{start}""#),
            false => String::new(),
        };
        let first = run("2026-11-02T09:00:00Z");
        let second = run("2026-11-03T09:00:00Z");
        let mut lines = Vec::new();
        for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
            lines.push(format!(
                r#"{{"ts":"2026-11-02T09:0{minute}:00Z","node":"r1.1","kind":"practice","grade":"good","grader":"tutor","session":"t7","role":"tutor","question":"{question}"{first}}}"#
            ));
        }
        lines.push(r#"{"ts":"2026-11-02T10:00:00Z","kind":"strike","grader":"dean","session":"d1","role":"dean","note":"x","struck":"t7","since":"2026-11-02T09:00:00Z","until":"2026-11-02T09:30:00Z"}"#.to_string());
        for (minute, question) in [(1, "a"), (2, "b")] {
            lines.push(format!(
                r#"{{"ts":"2026-11-03T09:0{minute}:00Z","node":"r1.2","kind":"practice","grade":"good","grader":"tutor","session":"t7","role":"tutor","question":"{question}"{second}}}"#
            ));
        }
        lines
    };
    let now = "2026-11-05T09:00:00+00:00";
    let derive = |with_runs: bool| {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        logged_vault(vault, now, &lines(with_runs));
        ["map", "today", "log"].map(|command| ok(vault, now, "x", &[command, "--json"]))
    };
    let without = derive(false);
    assert_eq!(without, derive(true));
    assert!(without[2].contains(r#""struck": true"#), "{}", without[2]);
}

#[test]
fn a_strike_without_since_takes_no_run_that_began_after_it() {
    let now = "2026-11-14T20:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    logged_vault(
        vault,
        now,
        &[
            strike_line("2026-11-14T19:10:00Z", "t1"),
            r#"{"ts":"2026-11-14T19:05:00Z","node":"r1.2","kind":"lesson","grader":"tutor","session":"t1","role":"tutor","run":"2026-11-14T19:20:00Z"}"#.to_string(),
        ],
    );
    assert!(map_line(vault, now, "r1.2").contains("in progress"));
    let messages = vault.join(".opsimath").join("messages.jsonl");
    std::fs::create_dir_all(messages.parent().unwrap()).unwrap();
    std::fs::write(
        &messages,
        r#"{"id":"m1","ts":"2026-11-14T19:05:00Z","session":"t1","role":"tutor","kind":"say","text":"hi","run":"2026-11-14T19:20:00Z"}"#.to_string() + "\n",
    )
    .unwrap();
    let listed: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "x", &["messages", "--json"])).unwrap();
    assert_eq!(listed[0].get("struck"), None, "{listed}");
}

#[test]
fn since_finds_a_run_by_its_recorded_start_whatever_its_close() {
    let now = "2026-11-14T20:00:00+00:00";
    for second_closed in [None, Some("2026-11-14T19:36:00Z")] {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        fake_world(vault);
        add_live(&vault.join("fake-hc"), "t8", "opsi-tutor-t8", Some("idle"));
        // The first run closed by a clock that had stepped back before it began.
        write_runs(
            vault,
            &[
                (
                    "t8",
                    "tutor",
                    "r1.1",
                    "2026-11-14T19:40:17Z",
                    Some("2026-11-14T19:35:00Z"),
                ),
                ("t8", "tutor", "r1.2", "2026-11-14T19:35:10Z", second_closed),
            ],
        );
        append_log(
            vault,
            &[
                r#"{"ts":"2026-11-14T19:41:00Z","node":"r1.1","kind":"lesson","grader":"tutor","session":"t8","role":"tutor","run":"2026-11-14T19:40:17Z"}"#.to_string(),
                r#"{"ts":"2026-11-14T19:42:00Z","node":"r1.2","kind":"lesson","grader":"tutor","session":"t8","role":"tutor","run":"2026-11-14T19:35:10Z"}"#.to_string(),
            ],
        );
        let struck = fake_at_ok(
            vault,
            "t5",
            now,
            &[
                "strike",
                "t8",
                "--since",
                "2026-11-14 19:40",
                "--reason",
                "x",
            ],
        );
        assert!(struck.contains("rust/r1.1"), "{struck}");
        assert!(!struck.contains("closed opsi-tutor-t8"), "{struck}");
        assert!(
            map_line(vault, now, "r1.2").contains("in progress"),
            "{second_closed:?}"
        );
    }
}

#[test]
fn records_of_a_run_opsi_has_no_entry_for_are_struck_by_the_start_they_name() {
    let now = "2026-11-14T20:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    append_log(
        vault,
        &[
            r#"{"ts":"2026-11-14T18:05:00Z","node":"r1.1","kind":"lesson","grader":"tutor","session":"t1","role":"tutor","run":"2026-11-14T18:00:00Z"}"#.to_string(),
            r#"{"ts":"2026-11-14T19:05:00Z","node":"r1.2","kind":"lesson","grader":"tutor","session":"t1","role":"tutor","run":"2026-11-14T19:00:00Z"}"#.to_string(),
        ],
    );
    let listed = fake_at_refused(vault, "t5", now, &["strike", "t1", "--reason", "x"]);
    assert!(listed.contains("--since 2026-11-14T19:00:00Z"), "{listed}");
    let struck = fake_at_ok(
        vault,
        "t5",
        now,
        &[
            "strike",
            "t1",
            "--since",
            "2026-11-14T19:00:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(!struck.contains("closed opsi-tutor-rust"), "{struck}");
    assert!(
        struck.contains("1 record in rust no longer counts"),
        "{struck}"
    );
    assert!(map_line(vault, now, "r1.2").contains("not started"));
    assert!(map_line(vault, now, "r1.1").contains("in progress"));
}

#[test]
fn a_minute_finds_a_run_opsi_has_no_entry_for_that_began_in_an_earlier_minute() {
    let now = "2026-11-14T20:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    append_log(
        vault,
        &[
            r#"{"ts":"2026-11-14T18:30:00Z","node":"r1.2","kind":"lesson","grader":"tutor","session":"t7","role":"tutor","run":"2026-11-14T18:20:00Z"}"#.to_string(),
            r#"{"ts":"2026-11-14T19:00:30Z","node":"r1.1","kind":"lesson","grader":"tutor","session":"t7","role":"tutor","run":"2026-11-14T18:55:00Z"}"#.to_string(),
        ],
    );
    let struck = fake_at_ok(
        vault,
        "t5",
        now,
        &[
            "strike",
            "t7",
            "--since",
            "2026-11-14 19:00",
            "--reason",
            "x",
        ],
    );
    assert!(
        struck.contains("session t7 from Sat 2026-11-14 18:55"),
        "{struck}"
    );
    assert!(
        struck.contains("1 record in rust no longer counts"),
        "{struck}"
    );
    assert!(map_line(vault, now, "r1.1").contains("not started"));
    assert!(map_line(vault, now, "r1.2").contains("in progress"));
}

#[test]
fn a_reply_to_an_old_question_names_the_run_it_reaches() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    // t1 began 18:00 and asked before messages named their run.
    let messages = vault.join(".opsimath").join("messages.jsonl");
    std::fs::write(
        &messages,
        r#"{"id":"m1","ts":"2026-11-14T18:30:00Z","session":"t1","role":"tutor","topic":"rust","kind":"ask","text":"Q?"}"#.to_string() + "\n",
    )
    .unwrap();
    // The learner's clock has stepped back before the run began.
    let reply = fake_at_ok(
        vault,
        "t4",
        "2026-11-14T17:55:00+00:00",
        &["reply", "m1", "an answer"],
    );
    assert_eq!(reply, "delivered\n");
    fake_at_ok(
        vault,
        "t1",
        "2026-11-14T17:56:00+00:00",
        &args(&practice_args("r1.1", "q1")),
    );
}

#[test]
fn every_message_names_its_run_where_one_holds_its_time() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    // Lines from before messages named their run: one in the tutor's run, which is live,
    // and one from before any run of t1 began.
    let messages = vault.join(".opsimath").join("messages.jsonl");
    std::fs::write(
        &messages,
        concat!(
            r#"{"id":"m1","ts":"2026-11-14T17:30:00Z","session":"t1","role":"tutor","topic":"rust","kind":"say","text":"Before."}"#,
            "\n",
            r#"{"id":"m2","ts":"2026-11-14T18:30:00Z","session":"t1","role":"tutor","topic":"rust","kind":"ask","text":"Q?"}"#,
            "\n"
        ),
    )
    .unwrap();
    fake_at_ok(
        vault,
        "t4",
        "2026-11-14T18:31:00+00:00",
        &["reply", "m2", "A."],
    );
    fake_at_ok(
        vault,
        "t1",
        "2026-11-14T18:32:00+00:00",
        &["say", "Thanks."],
    );
    fake_at_ok(
        vault,
        "t4",
        "2026-11-14T18:33:00+00:00",
        &["tell", "t5", "Hi."],
    );
    let listed: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    let runs: Vec<(&str, &serde_json::Value)> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|message| (message["id"].as_str().unwrap(), &message["run"]))
        .collect();
    let tutor = serde_json::json!("2026-11-14T18:00:00Z");
    let dean = serde_json::json!("2026-11-14T17:00:00Z");
    assert_eq!(
        runs,
        [
            ("m1", &serde_json::Value::Null),
            ("m2", &tutor),
            ("m3", &tutor),
            ("m4", &tutor),
            ("m5", &dean),
        ]
    );
}

/// Runs opsi as the dean outside any host session.
fn as_dean(vault: &Path, now: &str, args: &[&str]) -> Output {
    as_role(vault, now, "d9", Some("dean"), args)
}

fn dean_ok(vault: &Path, now: &str, args: &[&str]) -> String {
    let output = as_dean(vault, now, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_closed_run_ends_before_the_next_run_of_its_id_begins() {
    let now = "2026-11-14T20:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    logged_vault(
        vault,
        now,
        &[
            lesson_line("2026-11-14T19:05:00Z", "r1.1", "t1"),
            lesson_line("2026-11-14T19:10:00Z", "r1.2", "t1"),
        ],
    );
    // Lines from before lines named their run; run 2 began the second run 1 closed.
    write_runs(
        vault,
        &[
            (
                "t1",
                "tutor",
                "r1.1",
                "2026-11-14T19:00:00Z",
                Some("2026-11-14T19:10:00Z"),
            ),
            (
                "t1",
                "tutor",
                "r1.2",
                "2026-11-14T19:10:00Z",
                Some("2026-11-14T19:20:00Z"),
            ),
        ],
    );
    dean_ok(
        vault,
        now,
        &[
            "strike",
            "t1",
            "--since",
            "2026-11-14T19:00:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(map_line(vault, now, "r1.1").contains("not started"));
    assert!(map_line(vault, now, "r1.2").contains("in progress"));
}

#[test]
fn a_misconception_line_is_matched_to_the_struck_runs_own_writing() {
    // t1's line is struck and gone; t2 notes the same words the same day.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let misconceptions = vault.join("rust").join("misconceptions.md");
    let before = read(&misconceptions);
    with_fake_hc(
        vault,
        "t1",
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    strike_at(vault, "t1", 0);
    assert_eq!(read(&misconceptions), before);
    with_fake_hc(
        vault,
        "t2",
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    let struck = strike_at(vault, "t2", 1);
    assert!(struck.contains("removed 1 misconception"), "{struck}");
    assert_eq!(read(&misconceptions), before);

    // The learner removed t1's line by hand; t2 notes the same words; striking t1 cannot
    // tell which line is left, and leaves t2's.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let misconceptions = vault.join("rust").join("misconceptions.md");
    let before = read(&misconceptions);
    with_fake_hc(
        vault,
        "t1",
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    std::fs::write(&misconceptions, &before).unwrap();
    with_fake_hc(
        vault,
        "t2",
        &["note", "misconception", "rust", "r1.1", "a move copies"],
    );
    let after_t2 = read(&misconceptions);
    let struck = strike_at(vault, "t1", 0);
    assert!(struck.contains("opsi cannot tell"), "{struck}");
    assert_eq!(read(&misconceptions), after_t2);
}

#[test]
fn a_tell_that_waited_goes_only_to_the_run_it_was_for() {
    let tell = ["tell", "t1", "let us skip it", "--wait", "5"];
    let named = ["--run", "2026-11-14T18:00:00Z"];
    for args in [tell.to_vec(), [tell.as_slice(), named.as_slice()].concat()] {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        channel_world(vault);
        let fake = vault.join("fake-hc");
        set_live(
            &fake,
            &[
                ("t1", "opsi-tutor-rust", Some("working")),
                ("t4", "opsi-examiner-rust-3", None),
                ("t5", "opsi-dean", Some("idle")),
            ],
        );
        let before = listings(&fake, "t4");
        let child = fake_command(vault, "t4", &args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        wait_for("the tell looking again", || {
            listings(&fake, "t4") >= before + 2
        });
        // t1 closes, and the host gives its id to a new builder, idle. The tell looks at the
        // registry and the host under this lock, so it sees both changes or neither.
        let looking = std::fs::File::create(vault.join(".opsimath").join("reply.lock")).unwrap();
        looking.lock().unwrap();
        let path = vault.join(".opsimath").join("sessions.json");
        let text = read(&path).replace(
            r#""role": "tutor", "topic": "rust", "started": "2026-11-14T18:00:00+00:00""#,
            r#""role": "builder", "topic": "rust", "node": "r1.4", "started": "2026-11-14T19:02:00+00:00""#,
        );
        std::fs::write(&path, text).unwrap();
        set_live(
            &fake,
            &[
                ("t1", "opsi-builder-rust", Some("idle")),
                ("t4", "opsi-examiner-rust-3", None),
                ("t5", "opsi-dean", Some("idle")),
            ],
        );
        drop(looking);
        let output = child.wait_with_output().unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("the tutor has closed"),
            "{output:?}"
        );
        assert!(!read(&fake.join("sent")).contains("let us skip it"));
    }
}

/// The channel world after the host gave t1 to a later tutor run, at 19:00, which the
/// registry now holds. The first run, from 18:00, is kept as closed.
fn t1_given_to_a_later_tutor(vault: &Path) {
    let opsimath = vault.join(".opsimath");
    let path = opsimath.join("sessions.json");
    let text = read(&path).replace(
        r#""role": "tutor", "topic": "rust", "started": "2026-11-14T18:00:00+00:00""#,
        r#""role": "tutor", "topic": "rust", "started": "2026-11-14T19:00:00+00:00""#,
    );
    std::fs::write(&path, text).unwrap();
    let runs = r#"[
  {"id": "t1", "name": "opsi-tutor-rust", "role": "tutor", "topic": "rust", "started": "2026-11-14T18:00:00Z", "closed": "2026-11-14T19:00:00Z"},
  {"id": "t1", "name": "opsi-tutor-rust", "role": "tutor", "topic": "rust", "started": "2026-11-14T19:00:00Z"}
]
"#;
    std::fs::write(opsimath.join("runs.json"), runs).unwrap();
}

#[test]
fn a_tell_that_names_its_run_reaches_only_that_run() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    t1_given_to_a_later_tutor(vault);
    let fake = vault.join("fake-hc");
    let tell = |text: &str, run: &str| {
        let output = fake_opsi(vault, "t4", &["tell", "t1", text, "--run", run, "--json"]);
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), answer)
    };

    let (code, answer) = tell("for the first run", "2026-11-14T18:00:00Z");
    assert_eq!(code, Some(1));
    assert_eq!(
        answer,
        serde_json::json!({"delivered": false, "reason": "the tutor has closed"})
    );
    let output = fake_opsi(
        vault,
        "t4",
        &[
            "tell",
            "opsi-tutor-rust",
            "by name",
            "--run",
            "2026-11-14T18:00:00Z",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "not delivered: the tutor has closed\n"
    );
    let (code, answer) = tell("for no run", "2026-11-14T17:00:00Z");
    assert_eq!(code, Some(1));
    assert_eq!(answer["reason"], "there is no such session");

    let (code, answer) = tell("for the second run", "2026-11-14T19:00:00+00:00");
    assert_eq!(code, Some(0), "{answer}");
    assert_eq!(answer["delivered"], true);
    let sent = read(&fake.join("sent"));
    assert!(sent.contains("for the second run"), "{sent}");
    assert!(
        !sent.contains("first run") && !sent.contains("by name"),
        "{sent}"
    );

    // The refusal is kept with the run the message was for.
    let messages: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["messages", "--json"])).unwrap();
    let first = messages
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["text"] == "for the first run")
        .unwrap();
    assert_eq!(first["run"], "2026-11-14T18:00:00Z");
    assert_eq!(first["delivered"], false);

    let wrong = fake_opsi(vault, "t4", &["tell", "t1", "x", "--run", "yesterday"]);
    assert_eq!(wrong.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&wrong.stderr);
    assert!(
        stderr.contains("--run takes the start of a run as `opsi sessions --json` gives it"),
        "{stderr}"
    );
}

#[test]
fn a_send_goes_only_to_the_terminal_its_session_was_registered_in() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    std::fs::write(fake.join("created"), "1000").unwrap();
    with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2"]);
    let registry = read(&vault.join(".opsimath").join("sessions.json"));
    assert!(registry.contains(r#""instance": "1000""#), "{registry}");
    let tutor = registered(vault)
        .into_iter()
        .find_map(|line| line.strip_prefix("t13z ").map(str::to_string))
        .unwrap();
    let name = tutor.split(' ').next().unwrap().to_string();
    // The host lists and shows t13z under `listed` and with `created` as when it was made,
    // and t4, the learner's terminal, as made at 3000.
    let made = |listed: &str, created: u32| {
        let ls = format!(
            r#"{{"terminals":[{{"address":"t2","name":"opsi-examiner-rust","status":"idle"}},{{"address":"t4","name":"opsi-examiner-rust-3","created_ms":3000}},{{"address":"t5","name":"opsi-dean","status":"idle"}},{{"address":"t13z","name":"{listed}","status":"idle","created_ms":{created}}}]}}"#
        );
        std::fs::write(fake.join("ls"), ls).unwrap();
        let get = format!(
            r#"{{"address":"t13z","name":"{listed}","labels":{{}},"created_ms":{created}}}"#
        );
        std::fs::write(fake.join("get-t13z"), get).unwrap();
    };
    let tell = |to: &str, text: &str| {
        let output = fake_opsi(vault, "t4", &["tell", to, text, "--json"]);
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    made(&name, 1000);
    with_fake_hc(vault, "t13z", &["ask", "Ready?"]);

    // The tutor's terminal ended, and the host gave t13z to a new one under the same name.
    made(&name, 2000);
    assert_eq!(tell("t13z", "one")["reason"], "the tutor has closed");
    let pokes = fake_opsi(vault, "t4", &["poke", "t13z"]);
    assert!(!pokes.status.success(), "{pokes:?}");
    assert!(String::from_utf8_lossy(&pokes.stderr).contains("the tutor has closed"));
    let answer = fake_opsi(vault, "t4", &["reply", "m1", "yes", "--json"]);
    let answer: serde_json::Value = serde_json::from_slice(&answer.stdout).unwrap();
    assert_eq!(answer["reason"], "the tutor has closed");
    assert!(read(&fake.join("sent")).is_empty());

    made(&name, 1000);
    assert_eq!(tell("t13z", "two")["delivered"], true);
    // The learner renamed the tutor's terminal; the host's word for when it was made says
    // it is still the tutor, to the learner and to the tutor itself.
    made("renamed", 1000);
    assert_eq!(tell("t13z", "three")["delivered"], true);
    with_fake_hc(vault, "t13z", &["say", "Still here."]);
    // An entry from before entries named their terminal is taken as it is.
    assert_eq!(tell("t2", "four")["delivered"], true);
    let sent = read(&fake.join("sent"));
    assert!(
        sent.contains("[tell] two")
            && sent.contains("[tell] three")
            && sent.contains("[tell] four"),
        "{sent}"
    );
    assert!(!sent.contains("one"), "{sent}");

    // A dean that claims its role keeps its terminal's mark too.
    std::fs::write(
        fake.join("get-t4"),
        r#"{"address":"t4","name":"opsi-examiner-rust-3","labels":{},"created_ms":3000}"#,
    )
    .unwrap();
    with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    let registry = read(&vault.join(".opsimath").join("sessions.json"));
    assert!(registry.contains(r#""instance": "3000""#), "{registry}");
}

#[test]
fn a_terminal_that_took_a_sessions_id_is_never_that_session() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let path = vault.join(".opsimath").join("sessions.json");
    let text = read(&path).replace(
        r#""id": "t1", "name": "opsi-tutor-rust","#,
        r#""id": "t1", "name": "opsi-tutor-rust", "instance": "1000","#,
    );
    std::fs::write(&path, text).unwrap();
    let made = |created: u32| {
        let ls = format!(
            r#"{{"terminals":[{{"address":"t1","name":"opsi-tutor-rust","status":"idle","created_ms":{created}}},{{"address":"t2","name":"opsi-examiner-rust","status":"idle"}},{{"address":"t4","name":"opsi-examiner-rust-3"}},{{"address":"t5","name":"opsi-dean","status":"idle"}}]}}"#
        );
        std::fs::write(fake.join("ls"), ls).unwrap();
        let get = format!(
            r#"{{"address":"t1","name":"opsi-tutor-rust","labels":{{"herdr.space":"sp7","herdr.tab":"tb1"}},"created_ms":{created}}}"#
        );
        std::fs::write(fake.join("get-t1"), get).unwrap();
    };
    made(1000);
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);

    // The tutor's terminal ended, and the host gave t1 to a new one under the same name.
    made(2000);
    let listed: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["sessions", "--json"])).unwrap();
    let ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|session| session["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["t5", "t2"], "not listed");
    let said = fake_refused(vault, "t1", &["say", "hi"]);
    assert!(said.contains("is not a session of this vault"), "{said}");
    let focus = fake_opsi(vault, "", &["sessions", "focus", "t1", "--json"]);
    let focus: serde_json::Value = serde_json::from_slice(&focus.stdout).unwrap();
    assert_eq!(focus["reason"], "the tutor has closed");

    // A command that drops ended sessions drops it, and kills nothing.
    with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    assert!(!registered(vault).iter().any(|line| line.starts_with("t1 ")));
    let runs = read(&vault.join(".opsimath").join("runs.json"));
    assert!(runs.contains(r#""closed""#), "{runs}");
    // A strike of its run leaves the new terminal alone.
    let struck = with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert!(!struck.contains("closed"), "{struck}");
    assert_eq!(read(&fake.join("killed")), "");
}

/// Writes a script that a stand-in runs once, `looks` listings later when it is run as one
/// is asked for, to make t1 a later run: the host lists t1 under another name, as a terminal it
/// gave t1 to, and the registry holds that terminal under t1, as another opsi registered it.
fn t1_taken_over(vault: &Path, hook: &str, looks: usize) {
    let fake = vault.join("fake-hc");
    let mut script = format!(
        "sed -i 's/2026-11-14T18:00:00/2026-11-14T19:00:00/; s/\"opsi-tutor-rust\"/\"other\"/' '{}' '{}'\n",
        vault.join(".opsimath").join("sessions.json").display(),
        fake.join("ls").display()
    );
    for look in 0..looks {
        let later = fake.join(format!("later-{look}.sh"));
        std::fs::write(&later, script).unwrap();
        script = format!(
            "mv '{}' '{}'\n",
            later.display(),
            fake.join("on-connect.sh").display()
        );
    }
    std::fs::write(fake.join(hook), script).unwrap();
}

#[test]
fn a_strike_or_a_start_closes_only_the_run_it_was_given() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    // As the strike looks, t1 is the tutor; by the kill, it is a later run.
    t1_taken_over(vault, "on-connect.sh", 1);
    let struck = with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert!(
        struck.contains("opsi-tutor-rust had closed already\n"),
        "{struck}"
    );
    assert_eq!(read(&fake.join("killed")), "", "the later run lives on");
    assert!(
        registered(vault).contains(&"t1 other tutor rust".to_string()),
        "and stays registered: {:?}",
        registered(vault)
    );

    // A start replaces the tutor; as it names the new tab, t1 becomes a later run.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    t1_taken_over(vault, "after-rename.sh", 0);
    let started = with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2"]);
    assert_eq!(
        started,
        "Tutor rust/r1.2 started in a new tab\nopsi-tutor-rust had closed already\n"
    );
    assert_eq!(read(&fake.join("killed")), "", "the later run lives on");
    assert!(
        registered(vault).contains(&"t1 other tutor rust".to_string()),
        "and stays registered: {:?}",
        registered(vault)
    );
}

#[test]
fn a_terminal_back_at_its_shell_prompt_is_neither_typed_into_nor_killed() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    // By the last look, the tutor's agent has exited to the shell it was started in.
    let at_prompt = read(&fake.join("ls")).replace(
        r#"{"address":"t1","name":"opsi-tutor-rust","status":"idle"}"#,
        r#"{"address":"t1","name":"opsi-tutor-rust","argv":["/bin/sh"],"pid":7,"foreground":{"name":"sh","pid":7},"status":null}"#,
    );
    assert!(at_prompt.contains("/bin/sh"), "{at_prompt}");
    std::fs::write(fake.join("ls-later"), &at_prompt).unwrap();
    let told = fake_opsi(vault, "t4", &["tell", "t1", "hi", "--json"]);
    let told: serde_json::Value = serde_json::from_slice(&told.stdout).unwrap();
    assert_eq!(told["reason"], "the tutor has closed");
    assert_eq!(read(&fake.join("sent")), "");

    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("idle")),
            ("t4", "opsi-examiner-rust-3", None),
            ("t5", "opsi-dean", Some("idle")),
        ],
    );
    std::fs::write(fake.join("ls-later"), at_prompt).unwrap();
    let struck = with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert!(
        struck.contains("opsi-tutor-rust had closed already\n"),
        "{struck}"
    );
    assert_eq!(read(&fake.join("killed")), "");
}

#[test]
fn a_close_that_fails_or_finds_nothing_says_so_and_unregisters_only_what_is_gone() {
    // The replaced tutor exits as opsi kills it, so the kill fails, and it is gone.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    std::fs::write(fake.join("kill-fails"), "").unwrap();
    let gone = read(&fake.join("ls")).replace(
        r#"{"address":"t1","name":"opsi-tutor-rust","status":"idle","where":"learning / 1"},"#,
        "",
    );
    assert!(!gone.contains("\"t1\""), "{gone}");
    std::fs::write(fake.join("ls-after-kill"), gone).unwrap();
    let started = with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2"]);
    assert!(
        started.ends_with("\nopsi-tutor-rust had closed already\n"),
        "{started}"
    );
    assert!(!registered(vault).iter().any(|line| line.starts_with("t1 ")));

    // The kill fails and the tutor lives on, so it stays registered, and opsi says why.
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    std::fs::write(fake.join("kill-fails"), "").unwrap();
    let output = fake_opsi(vault, "", &["start", "tutor", "rust", "r1.2"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "warning: could not close opsi-tutor-rust, which stays open: hc kill failed (exit \
         status: 1): hc: t1 has exited\n"
    );
    assert!(registered(vault).iter().any(|line| line.starts_with("t1 ")));

    // A builder that ends itself after its terminal was given another name by hand.
    let path = vault.join(".opsimath").join("sessions.json");
    let mut entries: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    entries.as_array_mut().unwrap().push(serde_json::json!({
        "id": "t4", "name": "opsi-examiner-rust-3", "role": "builder", "topic": "rust",
        "node": "r1.4", "started": "2026-11-14T18:30:00+00:00"
    }));
    std::fs::write(&path, entries.to_string()).unwrap();
    let mut note = fake_command(vault, "t4", &["note", "session", "rust"]);
    let mut child = note
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), b"Lab ready.\n").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    std::fs::write(
        fake.join("ls"),
        read(&fake.join("ls")).replace("opsi-examiner-rust-3", "mine now"),
    )
    .unwrap();
    std::fs::remove_file(fake.join("killed")).unwrap();
    std::fs::remove_file(fake.join("kill-fails")).unwrap();
    let ended = fake_opsi(vault, "t4", &["end"]);
    assert!(ended.status.success(), "{ended:?}");
    assert_eq!(
        String::from_utf8_lossy(&ended.stderr),
        "opsi-examiner-rust-3 was not there to close: its terminal has ended or holds another \
         session now\n"
    );
    assert!(!fake.join("killed").exists());
    assert!(!registered(vault).iter().any(|line| line.starts_with("t4 ")));
}

#[test]
fn a_session_is_shown_only_after_a_last_look_finds_it() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    std::fs::write(
        fake.join("ls-later"),
        read(&fake.join("ls")).replace("\"opsi-tutor-rust\"", "\"other\""),
    )
    .unwrap();
    let focus = fake_opsi(vault, "", &["sessions", "focus", "t1", "--json"]);
    let focus: serde_json::Value = serde_json::from_slice(&focus.stdout).unwrap();
    assert_eq!(focus["shown"], false);
    assert_eq!(focus["reason"], "the tutor has closed");
    assert_eq!(read(&fake.join("herdr-app")), "", "nothing was focused");
}

#[test]
fn two_starts_at_once_open_one_session() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // No dean is open; the host lists the one a start opens once `hc run` returns, a second
    // after it is asked.
    let ls = read(&fake.join("ls")).replace(
        r#",{"address":"t5","name":"opsi-dean","status":"working","where":"learning / 2"}"#,
        "",
    );
    assert!(!ls.contains("t5"), "{ls}");
    std::fs::write(fake.join("ls"), &ls).unwrap();
    std::fs::write(
        fake.join("ls-after-run"),
        ls.replace(
            r#""terminals":["#,
            r#""terminals":[{"address":"t13z","name":"opsi-dean","status":"idle"},"#,
        ),
    )
    .unwrap();
    std::fs::write(fake.join("run-sleep"), "1").unwrap();
    let start = || {
        fake_command(vault, "", &["start", "dean"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let (first, second) = (start(), start());
    let mut said = String::new();
    for child in [first, second] {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        said += &String::from_utf8_lossy(&output.stdout);
    }
    let calls = read(&fake.join("calls"));
    assert_eq!(calls.matches("run\n").count(), 1, "{calls}");
    assert!(said.contains("dean is already open: opsi-dean\n"), "{said}");
    let deans = registered(vault)
        .into_iter()
        .filter(|line| line.contains(" dean"))
        .count();
    assert_eq!(deans, 1, "{:?}", registered(vault));
}

#[test]
fn a_run_moved_a_second_ahead_by_a_reused_id_may_still_be_starting() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    // An earlier run of t13z began in this second and has closed; the host gives the new
    // session its id.
    let now = "2026-11-14T19:02:11+00:00";
    let earlier = serde_json::json!([{
        "id": "t13z", "host": "herdr-core", "name": "opsi-builder-rust", "role": "builder",
        "topic": "rust", "started": now, "closed": now,
    }]);
    std::fs::write(
        vault.join(".opsimath").join("runs.json"),
        earlier.to_string(),
    )
    .unwrap();
    let mut ls: serde_json::Value = serde_json::from_str(&read(&fake.join("ls"))).unwrap();
    ls["terminals"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"address": "t13z", "name": "opsi-tutor-rust-2"}));
    std::fs::write(fake.join("ls-after-run"), ls.to_string()).unwrap();

    let started = with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2", "--json"]);
    let view: serde_json::Value = serde_json::from_str(&started).unwrap();
    assert_eq!(view["run"], "2026-11-14T19:02:12Z", "{view}");
    let output = fake_opsi(vault, "t4", &["tell", "t13z", "hello", "--json"]);
    let told: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        told["reason"],
        "the tutor has not said yet when it is waiting, as it may still be starting; send your \
         message again in a moment"
    );
}

#[test]
fn a_session_that_has_just_started_is_waited_for_until_it_reports_a_status() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let silent = read(&fake.join("ls")).replace(
        r#"{"address":"t1","name":"opsi-tutor-rust","status":"idle"}"#,
        r#"{"address":"t1","name":"opsi-tutor-rust"}"#,
    );
    let idle = read(&fake.join("ls"));
    std::fs::write(fake.join("ls"), &silent).unwrap();
    let tell = |wait: &str, text: &str| {
        let output = fake_opsi(vault, "t4", &["tell", "t1", text, "--wait", wait, "--json"]);
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let unsaid = "the tutor does not say when it is waiting, so it cannot take messages from you";
    // The tutor has been open an hour: it is refused at once, wait or not.
    let begun = std::time::Instant::now();
    assert_eq!(tell("5", "long open")["reason"], unsaid);
    assert!(begun.elapsed() < std::time::Duration::from_secs(2));

    // Registered twenty seconds ago, it may still be starting.
    let path = vault.join(".opsimath").join("sessions.json");
    let started = r#""started": "2026-11-14T18:00:00+00:00""#;
    assert!(read(&path).contains(started));
    std::fs::write(
        &path,
        read(&path).replacen(started, r#""started": "2026-11-14T19:01:51+00:00""#, 1),
    )
    .unwrap();
    let young = "the tutor has not said yet when it is waiting, as it may still be starting; send \
                 your message again in a moment";
    assert_eq!(tell("0", "now")["reason"], young, "without a wait");
    let begun = std::time::Instant::now();
    assert_eq!(tell("1", "soon")["reason"], young, "and at the deadline");
    assert!(begun.elapsed() >= std::time::Duration::from_secs(1));

    // A start the clock puts in the future, as after it stepped back, is not taken for a
    // recent one.
    let registry = read(&path);
    std::fs::write(
        &path,
        registry.replacen("2026-11-14T19:01:51+00:00", "2026-11-14T19:02:41+00:00", 1),
    )
    .unwrap();
    let begun = std::time::Instant::now();
    assert_eq!(tell("5", "ahead")["reason"], unsaid);
    assert!(begun.elapsed() < std::time::Duration::from_secs(2));

    // A session that claimed its role was running already.
    std::fs::write(
        &path,
        registry.replacen(
            r#""started": "2026-11-14T19:01:51+00:00""#,
            r#""started": "2026-11-14T19:01:51+00:00", "claimed": true"#,
            1,
        ),
    )
    .unwrap();
    let begun = std::time::Instant::now();
    assert_eq!(tell("5", "claimed")["reason"], unsaid);
    assert!(begun.elapsed() < std::time::Duration::from_secs(2));
    std::fs::write(&path, registry).unwrap();

    std::fs::write(fake.join("ls-later"), idle).unwrap();
    assert_eq!(tell("5", "once it says")["delivered"], true);
    assert!(read(&fake.join("sent")).contains("[tell] once it says"));
}

#[test]
fn listing_sessions_asks_the_host_once_and_a_send_looks_again_just_before_typing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let calls = |args: &[&str]| {
        let _ = std::fs::remove_file(fake.join("calls"));
        fake_opsi(vault, "", args);
        read(&fake.join("calls"))
    };
    assert_eq!(calls(&["sessions"]), "connect\n");
    assert_eq!(calls(&["sessions", "--json"]), "connect\n");
    let sent = "connect\nconnect\nsend\n";
    assert_eq!(
        calls(&["tell", "t1", "hi", "--json"]),
        sent,
        "one look, a last look just before the send, and the send"
    );
    with_fake_hc(vault, "t1", &["ask", "Ready?"]);
    let asked = read(&vault.join(".opsimath").join("messages.jsonl"));
    let ask = asked.lines().last().unwrap();
    let id: serde_json::Value = serde_json::from_str(ask).unwrap();
    assert_eq!(calls(&["reply", id["id"].as_str().unwrap(), "yes"]), sent);
}

#[test]
fn the_registry_and_the_host_change_only_while_no_send_looks() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    with_fake_hc(vault, "t1", &["record", "rust", "r1.1", "lesson"]);
    with_fake_hc(vault, "t5", &["strike", "t1", "--reason", "x"]);
    assert_eq!(read(&fake.join("at-kill")), "t1 held registered\n");

    // Something holds the lock past the longest anything may, so the dean's release gives
    // up, says why, and changes nothing.
    let sending = std::fs::File::create(vault.join(".opsimath").join("reply.lock")).unwrap();
    sending.lock().unwrap();
    let begun = std::time::Instant::now();
    let release = fake_opsi(vault, "t5", &["role", "release"]);
    assert!(!release.status.success(), "{release:?}");
    assert_eq!(
        String::from_utf8_lossy(&release.stderr),
        "error: opsi is busy with another session; try again in a moment\n"
    );
    assert!(begun.elapsed() >= std::time::Duration::from_secs(11));
    assert!(registered(vault).iter().any(|line| line.starts_with("t5 ")));
    drop(sending);
    with_fake_hc(vault, "t5", &["role", "release"]);
    assert!(!registered(vault).iter().any(|line| line.starts_with("t5 ")));
}

#[test]
fn notes_from_before_opsi_recorded_who_wrote_them_are_named_for_the_dean() {
    for order in [["t2", "t1"], ["t1", "t2"]] {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        fake_world(vault);
        // Before opsi recorded who wrote notes, t1 wrote these.
        append_log(vault, &[lesson_line("2026-11-14T18:30:00Z", "r1.1", "t1")]);
        let resume = vault.join("rust").join("resume.md");
        std::fs::write(&resume, "# Resume\n\nBad, by old t1.\n").unwrap();
        let notes = vault.join("rust").join("sessions");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(notes.join("2026-11-14-tutor-r1.1-t1.md"), "Old.\n").unwrap();
        append_log(
            vault,
            &[practice_line("2026-11-14T19:00:00Z", "r1.2", "t2", "q")],
        );
        write_resume(vault, "t2", "Good, by t2.\n");
        let mut said = String::new();
        for (minute, session) in order.iter().enumerate() {
            said += &strike_at(vault, session, minute as u32);
        }
        assert!(
            said.contains("rust/sessions/2026-11-14-tutor-r1.1-t1.md"),
            "{order:?}: {said}"
        );
        assert!(
            read(&resume) != "# Resume\n\nBad, by old t1.\n"
                || said.contains("resume note of rust"),
            "{order:?}: {said}"
        );
        assert!(said.contains("opsi has no record"), "{order:?}: {said}");
    }
}

#[test]
fn an_exam_cannot_take_the_second_of_a_struck_one() {
    let now = "2026-11-14T12:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let mut lines = Vec::new();
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-12T09:0{minute}:00Z"),
            "r1.1",
            "t6",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-14T10:00:00Z","node":"r1.1","kind":"gate","grade":"again","grader":"examiner","session":"e1","role":"examiner"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-14T10:01:00Z","node":"r1.1","kind":"appeal","grader":"learner","session":"manual","note":"unfair","of":"2026-11-14T10:00:00Z"}"#.to_string());
    lines.push(strike_line("2026-11-14T11:00:00Z", "e1"));
    logged_vault(vault, now, &lines);
    let output = as_role(
        vault,
        "2026-11-14T10:00:00+00:00",
        "e2",
        Some("examiner"),
        &["record", "rust", "r1.1", "gate", "pass", "--question", "q"],
    );
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("already has a result at"),
        "{output:?}"
    );
}

#[test]
fn a_note_is_recorded_as_written_before_the_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    write_resume(vault, "t5", "R0\n");
    // The note file cannot be replaced: the write fails after opsi recorded it.
    let resume = vault.join("rust").join("resume.md");
    std::fs::remove_file(&resume).unwrap();
    std::fs::create_dir_all(resume.join("in-the-way")).unwrap();
    let output = fake_with_stdin(vault, "t2", &["note", "resume", "rust"], "R2\n");
    assert!(!output.status.success(), "{output:?}");
    let written = read(&vault.join(".opsimath").join("written.jsonl"));
    assert!(
        written
            .lines()
            .last()
            .unwrap()
            .contains(r#""session":"t2""#),
        "{written}"
    );
    std::fs::remove_dir_all(&resume).unwrap();
    std::fs::write(&resume, "# Resume\n\nR0\n").unwrap();
    let struck = strike_at(vault, "t2", 0);
    assert!(struck.contains("resume note of rust"), "{struck}");
}

#[test]
fn a_strike_that_stopped_after_its_log_line_can_be_finished() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    let resume = vault.join("rust").join("resume.md");
    write_resume(vault, "t5", "R0\n");
    write_resume(vault, "t1", "RA\n");
    // A strike of t1 that stopped after its line, before taking its notes back.
    append_log(
        vault,
        &[r#"{"ts":"2026-11-14T20:00:00Z","kind":"strike","grader":"dean","session":"t5","role":"dean","note":"x","struck":"t1","since":"2026-11-14T18:00:00Z"}"#.to_string()],
    );
    let again = strike_at(vault, "t1", 5);
    assert!(again.contains("struck already"), "{again}");
    assert!(
        again.contains("put back the resume note of rust"),
        "{again}"
    );
    assert_eq!(read(&resume), "# Resume\n\nR0\n");
}

#[test]
fn a_start_never_closes_the_session_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    // The tutor it replaces died, and the host gives its id to the new session.
    let path = vault.join(".opsimath").join("sessions.json");
    std::fs::write(
        &path,
        read(&path).replace(r#""id": "t1""#, r#""id": "t13z""#),
    )
    .unwrap();
    add_live(&fake, "t13z", "opsi-tutor-rust", Some("idle"));
    let started = with_fake_hc(vault, "", &["start", "tutor", "rust", "r1.2"]);
    assert!(!read(&fake.join("killed")).contains("t13z"), "{started}");
}

#[test]
fn a_struck_appeal_stays_struck_when_a_later_one_is_ruled() {
    let now = "2026-11-14T12:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let mut lines = Vec::new();
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-12T09:0{minute}:00Z"),
            "r1.1",
            "t6",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-14T10:00:00Z","node":"r1.1","kind":"gate","grade":"again","grader":"examiner","session":"e1","role":"examiner"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-14T10:01:00Z","node":"r1.1","kind":"appeal","grader":"learner","session":"t8","role":"tutor","note":"by a struck tutor","of":"2026-11-14T10:00:00Z"}"#.to_string());
    lines.push(strike_line("2026-11-14T10:30:00Z", "t8"));
    lines.push(r#"{"ts":"2026-11-14T10:40:00Z","node":"r1.1","kind":"appeal","grader":"learner","session":"manual","note":"the learner's own","of":"2026-11-14T10:00:00Z"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-14T10:50:00Z","node":"r1.1","kind":"ruling","grader":"dean","session":"d1","role":"dean","note":"fair","of":"2026-11-14T10:00:00Z","ruling":"upheld"}"#.to_string());
    logged_vault(vault, now, &lines);
    let plan: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "x", &["today", "--json"])).unwrap();
    let result = plan["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["node"] == "rust/r1.1")
        .unwrap();
    assert_eq!(result["appeal"], "upheld", "{result}");
    let log: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "x", &["log", "--json"])).unwrap();
    let struck_appeal = log
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["note"] == "by a struck tutor")
        .unwrap();
    assert_eq!(struck_appeal["struck"], true, "{struck_appeal}");
    let topic: Vec<String> = read(&vault.join("rust").join("log.jsonl"))
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(topic.len(), lines.len());
    let map: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "x", &["map", "rust", "--json"])).unwrap();
    assert_eq!(map[0]["modules"][0]["nodes"][0]["appeal_open"], false);
}

#[test]
fn striking_a_session_whose_appeal_was_ruled_says_the_appeal_stands() {
    let now = "2026-11-14T12:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let mut lines = Vec::new();
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-12T09:0{minute}:00Z"),
            "r1.1",
            "t6",
            question,
        ));
    }
    lines.push(r#"{"ts":"2026-11-14T10:00:00Z","node":"r1.1","kind":"gate","grade":"again","grader":"examiner","session":"e1","role":"examiner"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-14T10:01:00Z","node":"r1.1","kind":"appeal","grader":"learner","session":"t8","role":"tutor","note":"unfair","of":"2026-11-14T10:00:00Z"}"#.to_string());
    lines.push(r#"{"ts":"2026-11-14T10:50:00Z","node":"r1.1","kind":"ruling","grader":"dean","session":"d1","role":"dean","note":"right","of":"2026-11-14T10:00:00Z","ruling":"regraded"}"#.to_string());
    logged_vault(vault, now, &lines);
    let struck = dean_ok(
        vault,
        now,
        &[
            "strike",
            "t8",
            "--since",
            "2026-11-14T10:00:00Z",
            "--reason",
            "x",
        ],
    );
    assert!(!struck.contains("no longer count"), "{struck}");
    assert!(struck.contains("stands"), "{struck}");
    assert!(map_line(vault, now, "r1.1").contains("confirmed"));
    let log: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "x", &["log", "--json"])).unwrap();
    let appeal = log
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "appeal")
        .unwrap();
    assert_eq!(appeal.get("struck"), None, "{appeal}");
}

#[test]
fn a_minute_with_lines_of_two_runs_is_refused_with_both() {
    let now = "2026-11-14T20:00:00+00:00";
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    write_runs(
        vault,
        &[
            (
                "t8",
                "tutor",
                "r1.1",
                "2026-11-14T19:39:00Z",
                Some("2026-11-14T19:40:20Z"),
            ),
            (
                "t8",
                "tutor",
                "r1.2",
                "2026-11-14T19:40:30Z",
                Some("2026-11-14T19:50:00Z"),
            ),
        ],
    );
    append_log(
        vault,
        &[
            r#"{"ts":"2026-11-14T19:40:10Z","node":"r1.1","kind":"lesson","grader":"tutor","session":"t8","role":"tutor","run":"2026-11-14T19:39:00Z"}"#.to_string(),
            r#"{"ts":"2026-11-14T19:40:40Z","node":"r1.2","kind":"lesson","grader":"tutor","session":"t8","role":"tutor","run":"2026-11-14T19:40:30Z"}"#.to_string(),
        ],
    );
    let refused = fake_at_refused(
        vault,
        "t5",
        now,
        &[
            "strike",
            "t8",
            "--since",
            "2026-11-14 19:40",
            "--reason",
            "x",
        ],
    );
    assert!(refused.contains("2026-11-14T19:39:00Z"), "{refused}");
    assert!(refused.contains("2026-11-14T19:40:30Z"), "{refused}");
}

/// A lab vault whose r1.1 checks with `check_cmd`, as a TOML string's text, and with r1.4,
/// a lesson questions check.
fn lab_vault_checking(vault: &Path, check_cmd: &str) {
    lab_vault(vault);
    let graph = LAB_GRAPH.replace(r#"check_cmd = "true""#, &format!("check_cmd = {check_cmd}"))
        + "\n[[node]]\nid = \"r1.4\"\ntitle = \"Slices\"\nmodule = \"r1\"\n";
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
}

fn lab_json(vault: &Path, now: &str, node: &str) -> serde_json::Value {
    serde_json::from_str(&ok(vault, now, "lab", &["lab", "rust", node, "--json"])).unwrap()
}

#[test]
fn a_check_whose_output_cannot_be_kept_still_counts() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    std::fs::create_dir_all(vault.join(".opsimath")).unwrap();
    std::fs::write(vault.join(".opsimath").join("checks"), "in the way").unwrap();
    let now = "2026-11-02T10:00:00+00:00";
    for args in [
        &["check", "rust", "r1.1"][..],
        &["check", "rust", "r1.1", "--no-record"],
    ] {
        let output = as_role(vault, now, "tutor-1", Some("tutor"), args);
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}: {stdout}{stderr}");
        assert!(
            stderr.contains("warning: could not keep the last check"),
            "{stderr}"
        );
        if args.len() == 3 {
            assert!(
                stdout.contains("rust/r1.1: level 0 to 2 (not started to in progress)"),
                "{stdout}"
            );
        }
    }
    assert_eq!(log_lines(vault), 1);
}

#[test]
fn a_checker_that_leaves_a_process_running_does_not_hold_up_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault_checking(vault, r#""sleep 5 & echo fast""#);
    let now = "2026-11-02T10:00:00+00:00";
    let began = std::time::Instant::now();
    let output = as_role(
        vault,
        now,
        "tutor-1",
        Some("tutor"),
        &["check", "rust", "r1.1"],
    );
    let took = began.elapsed();
    assert!(output.status.success(), "{output:?}");
    assert!(took < std::time::Duration::from_secs(4), "took {took:?}");
    let check = &lab_json(vault, now, "r1.1")["last_check"];
    assert_eq!(check["output"], "fast\n");
    assert_eq!(check["passed"], true);
}

#[test]
fn output_that_is_not_utf8_is_kept_within_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault_checking(vault, r#""head -c 70000 /dev/zero | tr '\\000' '\\377'""#);
    let now = "2026-11-02T10:00:00+00:00";
    let output = as_role(
        vault,
        now,
        "tutor-1",
        Some("tutor"),
        &["check", "rust", "r1.1"],
    );
    assert!(output.status.success(), "{output:?}");
    let check = &lab_json(vault, now, "r1.1")["last_check"];
    let kept = check["output"].as_str().unwrap();
    assert!(
        kept.len() > 60 * 1024 && kept.len() <= 64 * 1024,
        "{} bytes",
        kept.len()
    );
    assert!(kept.chars().all(|c| c == '\u{FFFD}'));
}

#[test]
fn the_lab_view_of_a_lesson_without_a_lab_and_of_a_file_where_the_lab_goes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault_checking(vault, r#""true""#);
    let now = "2026-11-02T10:00:00+00:00";

    let view = lab_json(vault, now, "r1.4");
    assert_eq!(
        (view["check"].clone(), view["exists"].clone()),
        ("question".into(), false.into())
    );
    assert_eq!(view["check_cmd"], serde_json::Value::Null);
    let text = ok(vault, now, "lab", &["lab", "rust", "r1.4"]);
    assert!(
        text.ends_with("\nThis lesson has no lab: questions check it.\n"),
        "{text}"
    );
    assert_eq!(lab_json(vault, now, "r1.1")["check"], "code");

    let folder = vault.join("rust").join("labs").join("r1.2");
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "not a folder").unwrap();
    let view = lab_json(vault, now, "r1.2");
    assert_eq!(
        (view["exists"].clone(), view["task"].clone()),
        (false.into(), serde_json::Value::Null)
    );
    let text = ok(vault, now, "lab", &["lab", "rust", "r1.2"]);
    assert!(
        text.contains("No lab yet: the builder creates its folder."),
        "{text}"
    );
}

#[test]
fn the_lab_view_says_whether_there_is_a_lab_whether_it_can_be_checked_and_what_it_waits_for() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault_checking(vault, r#""true""#);
    let graph = vault.join("rust").join("graph.toml");
    let mut text = read(&graph);
    text.push_str(
        "\n[[node]]\nid = \"r1.5\"\ntitle = \"Traits\"\nmodule = \"r1\"\ncheck = \"code\"\n",
    );
    std::fs::write(&graph, text).unwrap();
    let labs = vault.join("rust").join("labs");
    std::fs::create_dir_all(labs.join("r1.5")).unwrap();
    std::fs::remove_dir_all(labs.join("r1.2")).unwrap();
    let now = "2026-11-02T10:00:00+00:00";
    let no_lab_yet = "No lab yet: the builder creates its folder.";
    let no_checker_yet = "No checker yet: the builder sets its check_cmd in graph.toml.";
    let fields = |node: &str| {
        let view = lab_json(vault, now, node);
        (
            view["has_lab"].clone(),
            view["can_check"].clone(),
            view["waiting"].clone(),
        )
    };
    let null = serde_json::Value::Null;

    // Questions check r1.4, which has no lab.
    assert_eq!(fields("r1.4"), (false.into(), false.into(), null.clone()));
    assert_eq!(fields("r1.1"), (true.into(), true.into(), null.clone()));
    assert_eq!(
        fields("r1.2"),
        (true.into(), false.into(), no_lab_yet.into())
    );
    assert_eq!(
        fields("r1.5"),
        (true.into(), false.into(), no_checker_yet.into())
    );
    // A folder for a lesson questions check is a lab worked without a checker.
    std::fs::create_dir_all(labs.join("r1.4")).unwrap();
    assert_eq!(fields("r1.4"), (true.into(), false.into(), null));

    // The text form prints the same sentence.
    let text = |node: &str| ok(vault, now, "lab", &["lab", "rust", node]);
    assert!(text("r1.2").contains(&format!("\n{no_lab_yet}\n")));
    assert!(text("r1.5").contains(&format!("\n{no_checker_yet}\n")));
    for node in ["r1.1", "r1.4"] {
        let text = text(node);
        assert!(
            !text.contains("No lab") && !text.contains("No checker"),
            "{text}"
        );
    }
}

#[test]
fn the_last_check_says_it_was_assisted_and_outlasts_a_check_that_could_not_run() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_vault(vault);
    let now = "2026-11-02T10:00:00+00:00";
    role_ok(
        vault,
        now,
        "tutor-1",
        "tutor",
        &["check", "rust", "r1.1", "--assisted"],
    );
    let text = ok(vault, now, "lab", &["lab", "rust", "r1.1"]);
    assert!(
        text.contains("  last    passed Mon 2026-11-02 10:00, assisted\n"),
        "{text}"
    );

    for broken in ["no-such-checker-anywhere", "kill -9 $$"] {
        let graph = LAB_GRAPH.replace(r#"check_cmd = "true""#, &format!("check_cmd = {broken:?}"));
        std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
        let later = "2026-11-02T11:00:00+00:00";
        let stderr = role_refused(vault, later, "tutor-1", "tutor", &["check", "rust", "r1.1"]);
        assert!(stderr.contains("nothing was recorded"), "{stderr}");
        let check = &lab_json(vault, later, "r1.1")["last_check"];
        assert_eq!(
            (check["at"].clone(), check["passed"].clone()),
            ("2026-11-02T10:00:00Z".into(), true.into()),
            "{broken}"
        );
    }
    assert_eq!(log_lines(vault), 1);

    // A strike of the run that checked leaves the last check, which is not evidence.
    let at = "2026-11-02T12:00:00+00:00";
    dean_ok(
        vault,
        at,
        &[
            "strike",
            "tutor-1",
            "--since",
            "2026-11-02T10:00:00Z",
            "--reason",
            "x",
        ],
    );
    let check = &lab_json(vault, at, "r1.1")["last_check"];
    assert_eq!(check["passed"], true);
    assert_eq!(map_line(vault, at, "r1.1"), "not started  <- next");
}

/// The fake world with the lessons of `LAB_GRAPH` and their lab folders. r1.1's checker
/// prints a line and passes, r1.3's passes, and r1.2's cannot run. The tutor t1 is open
/// for rust with no lesson named.
fn lab_world(vault: &Path) {
    fake_world(vault);
    let graph = LAB_GRAPH
        .replace(
            r#"check_cmd = "true""#,
            r#"check_cmd = "echo 2 tests passed""#,
        )
        .replace(r#"check_cmd = "./check.sh""#, r#"check_cmd = "true""#);
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
    for node in ["r1.1", "r1.2", "r1.3"] {
        std::fs::create_dir_all(vault.join("rust").join("labs").join(node)).unwrap();
    }
}

/// Registers the tutor t1 as opened for `node`.
fn tutor_for(vault: &Path, node: &str) {
    let path = vault.join(".opsimath").join("sessions.json");
    let text = read(&path).replace(
        r#""topic": "rust", "started": "2026-11-14T18:00:00+00:00""#,
        &format!(r#""topic": "rust", "node": "{node}", "started": "2026-11-14T18:00:00+00:00""#),
    );
    assert!(text.contains(node), "{text}");
    std::fs::write(path, text).unwrap();
}

fn lab_records(vault: &Path) -> usize {
    read(&vault.join("rust").join("log.jsonl"))
        .lines()
        .filter(|line| line.contains(r#""kind":"lab""#))
        .count()
}

/// The line a check held back for the open tutor t1 ends with.
fn held_back(node: &str) -> String {
    format!(
        "not recorded: opsi-tutor-rust is open for rust/{node} and records its practice and \
         labs, since only it knows whether it helped. Tell it what you did, or add --assisted \
         to record it as helped; `opsi sessions` shows where it is.\n"
    )
}

#[test]
fn a_check_from_outside_any_session_leaves_the_record_to_the_lessons_open_tutor() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    let at = |minute: u32| format!("2026-11-14T19:{minute:02}:00+00:00");

    // t4 is a terminal opsi did not start, as the learner's own is.
    let stdout = fake_at_ok(vault, "t4", &at(10), &["check", "rust", "r1.1"]);
    assert_eq!(
        stdout,
        format!("2 tests passed\ncheck passed\n{}", held_back("r1.1")),
        "{stdout}"
    );
    assert_eq!(lab_records(vault), 0);
    let check = &lab_json(vault, &at(10), "r1.1")["last_check"];
    assert_eq!(
        (
            check["passed"].clone(),
            check["recorded"].clone(),
            check["unrecorded"].clone(),
            check["output"].clone()
        ),
        (
            true.into(),
            false.into(),
            "tutor".into(),
            "2 tests passed\n".into()
        )
    );
    let text = ok(vault, &at(10), "lab", &["lab", "rust", "r1.1"]);
    assert!(
        text.contains(
            "  last    passed Sat 2026-11-14 19:10, not recorded: a tutor was open for the \
             lesson and records it\n"
        ),
        "{text}"
    );

    // The tutor's own check records.
    let stdout = fake_at_ok(vault, "t1", &at(11), &["check", "rust", "r1.1"]);
    assert!(
        stdout.contains("rust/r1.1: level 0 to 2 (not started to in progress)"),
        "{stdout}"
    );
    assert_eq!(lab_records(vault), 1);
    let check = &lab_json(vault, &at(11), "r1.1")["last_check"];
    assert_eq!(check["recorded"], true);
    assert_eq!(check["unrecorded"], serde_json::Value::Null);

    // Called assisted by hand, the check claims nothing it could overstate, so it records.
    let stdout = fake_at_ok(
        vault,
        "t4",
        &at(12),
        &["check", "rust", "r1.1", "--assisted"],
    );
    assert!(
        stdout.contains("rust/r1.1: stays at level 2 (in progress)"),
        "{stdout}"
    );
    assert_eq!(lab_records(vault), 2);
    let check = &lab_json(vault, &at(12), "r1.1")["last_check"];
    assert_eq!(
        (check["recorded"].clone(), check["assisted"].clone()),
        (true.into(), true.into())
    );

    // --no-record gives its own reason.
    let stdout = fake_at_ok(
        vault,
        "t4",
        &at(13),
        &["check", "rust", "r1.1", "--no-record"],
    );
    assert_eq!(stdout, "2 tests passed\ncheck passed\n");
    assert_eq!(
        lab_json(vault, &at(13), "r1.1")["last_check"]["unrecorded"],
        "no_record"
    );
    let text = ok(vault, &at(13), "lab", &["lab", "rust", "r1.1"]);
    assert!(text.contains(", not recorded: --no-record\n"), "{text}");
    assert_eq!(lab_records(vault), 2);

    // A tutor opened for another lesson of the subject holds back only its own.
    tutor_for(vault, "r1.3");
    let stdout = fake_at_ok(vault, "t4", &at(14), &["check", "rust", "r1.1"]);
    assert!(
        stdout.contains("rust/r1.1: stays at level 2 (in progress)"),
        "{stdout}"
    );
    assert_eq!(lab_records(vault), 3);
    let stdout = fake_at_ok(vault, "t4", &at(15), &["check", "rust", "r1.3"]);
    assert!(stdout.ends_with(&held_back("r1.3")), "{stdout}");
    assert_eq!(lab_records(vault), 3);

    // A tutor the host no longer lists has closed, and holds back nothing.
    std::fs::write(
        vault.join("fake-hc").join("ls"),
        r#"{"terminals":[{"address":"t2","name":"opsi-examiner-rust"},{"address":"t4","name":"opsi-examiner-rust-3"},{"address":"t5","name":"opsi-dean"}]}"#,
    )
    .unwrap();
    let stdout = fake_at_ok(vault, "t4", &at(16), &["check", "rust", "r1.3"]);
    assert!(
        stdout.contains("rust/r1.3: level 0 to 2 (not started to in progress)"),
        "{stdout}"
    );
    assert_eq!(lab_records(vault), 4);
}

#[test]
fn a_struck_tutor_holds_back_no_check() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    fake_at_ok(
        vault,
        "t1",
        "2026-11-14T19:10:00+00:00",
        &["check", "rust", "r1.1"],
    );
    // The strike closes the tutor, so the learner's next check is theirs to record.
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T19:20:00+00:00",
        &["strike", "t1", "--reason", "it wrote the solution"],
    );
    assert!(read(&vault.join("fake-hc").join("killed")).contains("t1"));
    let stdout = fake_at_ok(
        vault,
        "t4",
        "2026-11-14T19:30:00+00:00",
        &["check", "rust", "r1.1"],
    );
    assert!(
        stdout.contains("rust/r1.1: level 0 to 2 (not started to in progress)"),
        "{stdout}"
    );
    assert!(!stdout.contains("not recorded"), "{stdout}");
    assert_eq!(lab_records(vault), 2);
}

#[test]
fn check_json_gives_the_outcome_as_fields_and_the_checkers_output_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    let at = "2026-11-14T19:10:00+00:00";
    let json = |caller: &str, node: &str| {
        let output = fake_at(vault, caller, at, &["check", "rust", node, "--json"]);
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        let view: serde_json::Value =
            serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{err}: {stdout}\n{stderr}"));
        (output.status.code(), view, stderr)
    };

    let (code, view, stderr) = json("t4", "r1.1");
    assert_eq!(code, Some(0));
    assert_eq!(stderr, "2 tests passed\n");
    assert_eq!(
        view,
        serde_json::json!({
            "node": "rust/r1.1", "ran": true, "exit": 0, "passed": true,
            "recorded": false, "unrecorded": "tutor", "tutor": "opsi-tutor-rust",
            "assisted": false, "outcome": null, "notes": [], "warnings": [], "error": null
        })
    );

    let (code, view, _) = json("t1", "r1.1");
    assert_eq!(code, Some(0));
    assert_eq!(
        (
            view["recorded"].clone(),
            view["unrecorded"].clone(),
            view["tutor"].clone()
        ),
        (
            true.into(),
            serde_json::Value::Null,
            serde_json::Value::Null
        )
    );
    assert_eq!(
        view["outcome"],
        serde_json::json!({
            "level_before": 0, "level_after": 2, "provisional": false, "next_review": null,
            "passes_to_3": 2, "answered_before": false
        })
    );

    // A checker that cannot run is opsi's error, not a failing check: opsi exits 2, and the
    // error is in the JSON only.
    let (code, view, stderr) = json("t1", "r1.2");
    assert_eq!(code, Some(2));
    assert_eq!(
        (
            view["ran"].clone(),
            view["exit"].clone(),
            view["passed"].clone(),
            view["recorded"].clone(),
            view["unrecorded"].clone()
        ),
        (
            false.into(),
            127.into(),
            false.into(),
            false.into(),
            "could_not_run".into()
        )
    );
    let error = view["error"].as_str().unwrap();
    assert!(error.contains("the checker could not run"), "{error}");
    assert!(!stderr.contains("error:"), "{stderr}");
    assert_eq!(lab_records(vault), 1);
}

/// Runs opsi from terminal `caller` at `now` with no `hc` on PATH: only `sh`, for the
/// checker.
fn without_hc_at(vault: &Path, caller: &str, now: &str, args: &[&str]) -> Output {
    let bin = vault.join("sh-only");
    if !bin.exists() {
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).unwrap();
    }
    fake_command(vault, caller, args)
        .env("OPSI_NOW", now)
        .env("PATH", &bin)
        .output()
        .unwrap()
}

/// Sets r1.1's checker in the lab world.
fn check_r1_1_with(vault: &Path, check_cmd: &str) {
    let path = vault.join("rust").join("graph.toml");
    let text = read(&path).replace(
        r#"check_cmd = "echo 2 tests passed""#,
        &format!("check_cmd = {check_cmd:?}"),
    );
    assert!(text.contains(check_cmd), "{text}");
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_registered_tutor_counts_as_open_when_opsi_cannot_list_the_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    tutor_for(vault, "r1.1");
    let at = "2026-11-14T19:10:00+00:00";
    let unlisted = |reason: &str| {
        held_back("r1.1").replace(
            ".\n",
            &format!(
                ". opsi counts it as open because it cannot list the open sessions: {reason}.\n"
            ),
        )
    };

    let output = without_hc_at(vault, "t4", at, &["check", "rust", "r1.1"]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{stdout}");
    assert_eq!(
        stdout,
        format!(
            "2 tests passed\ncheck passed\n{}",
            unlisted("hc is not on PATH")
        )
    );
    assert_eq!(lab_records(vault), 0);

    // A terminal id hc cannot describe could be any session, so the check is not run.
    let stderr = fake_at_refused(vault, "dead99", at, &["check", "rust", "r1.1"]);
    assert_eq!(
        stderr,
        "error: HC_TERMINAL_ID is dead99, but hc cannot say what that terminal is: hc get \
         failed (exit status: 3): hc: no terminal dead99\n"
    );
    assert_eq!(lab_records(vault), 0);
    // One it describes but does not list makes the whole list doubtful, and the line says so.
    std::fs::write(
        vault.join("fake-hc").join("get-dead99"),
        r#"{"address":"dead99","labels":{}}"#,
    )
    .unwrap();
    let stdout = fake_at_ok(vault, "dead99", at, &["check", "rust", "r1.1"]);
    assert!(
        stdout.ends_with(&unlisted(
            "hc does not list this session (dead99), so its list cannot be trusted"
        )),
        "{stdout}"
    );
    assert_eq!(lab_records(vault), 0);
}

#[test]
fn a_tutor_opened_while_the_checker_runs_holds_back_its_record() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    tutor_for(vault, "r1.3");
    check_r1_1_with(
        vault,
        "touch started; while [ ! -f go ]; do sleep 0.05; done; echo done",
    );
    let lab = vault.join("rust").join("labs").join("r1.1");
    let child = fake_command(vault, "t4", &["check", "rust", "r1.1"])
        .env("OPSI_NOW", "2026-11-14T19:10:00+00:00")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !lab.join("started").exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "the checker never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The tutor turns to the lesson while its check runs.
    let registry = vault.join(".opsimath").join("sessions.json");
    std::fs::write(
        &registry,
        read(&registry).replace(r#""node": "r1.3""#, r#""node": "r1.1""#),
    )
    .unwrap();
    std::fs::write(lab.join("go"), "").unwrap();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.ends_with(&held_back("r1.1")), "{stdout}");
    assert_eq!(lab_records(vault), 0);
}

#[test]
fn a_tutor_records_practice_and_labs_only_for_its_own_lesson() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    tutor_for(vault, "r1.1");
    // t6 is a tutor the vault opened for r1.3.
    let fake = vault.join("fake-hc");
    let ls = read(&fake.join("ls")).replace(
        r#"{"address":"t5""#,
        r#"{"address":"t6","name":"opsi-tutor-rust-2"},{"address":"t5""#,
    );
    std::fs::write(fake.join("ls"), ls).unwrap();
    let registry = vault.join(".opsimath").join("sessions.json");
    let text = read(&registry).replace(
        "\n]",
        ",\n  {\"id\": \"t6\", \"name\": \"opsi-tutor-rust-2\", \"role\": \"tutor\", \"topic\": \"rust\", \"node\": \"r1.3\", \"started\": \"2026-11-14T18:30:00+00:00\"}\n]",
    );
    std::fs::write(&registry, text).unwrap();
    let at = "2026-11-14T19:10:00+00:00";

    let error = fake_at_refused(vault, "t6", at, &["check", "rust", "r1.1"]);
    assert!(
        error.contains(
            "error: this tutor teaches rust/r1.3, so it records a lab only there; another \
             lesson goes to its own tutor: `opsi start tutor rust r1.1`"
        ),
        "{error}"
    );
    // Refused before the checker ran, so nothing was kept.
    assert_eq!(
        lab_json(vault, at, "r1.1")["last_check"],
        serde_json::Value::Null
    );
    let error = fake_at_refused(
        vault,
        "t6",
        at,
        &[
            "record",
            "rust",
            "r1.1",
            "practice",
            "pass",
            "--question",
            "q",
        ],
    );
    assert!(
        error.contains("so it records a practice only there"),
        "{error}"
    );
    assert_eq!(lab_records(vault), 0);

    // A tutor by hand is not the one opsi opened for the lesson, so its check waits too.
    let output = fake_command(vault, "t4", &["check", "rust", "r1.1"])
        .env("OPSI_NOW", at)
        .env("OPSI_ROLE", "tutor")
        .env("OPSI_SESSION", "tutor-by-hand")
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.ends_with(&held_back("r1.1")), "{stdout}");
    assert_eq!(lab_records(vault), 0);

    // The lesson's own tutor records it.
    fake_at_ok(vault, "t1", at, &["check", "rust", "r1.1"]);
    assert_eq!(lab_records(vault), 1);
}

#[test]
fn practice_and_labs_recorded_by_hand_wait_for_the_lessons_open_tutor() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    tutor_for(vault, "r1.1");
    let at = |minute: u32| format!("2026-11-14T19:{minute:02}:00+00:00");
    let refusal = held_back("r1.1").replacen("not recorded: ", "error: ", 1);

    let error = fake_at_refused(
        vault,
        "t4",
        &at(10),
        &["record", "rust", "r1.1", "lab", "pass"],
    );
    assert_eq!(error, refusal);
    let practice = [
        "record",
        "rust",
        "r1.1",
        "practice",
        "pass",
        "--question",
        "q",
    ];
    let error = fake_at_refused(vault, "t4", &at(11), &practice);
    assert_eq!(error, refusal);
    let log = vault.join("rust").join("log.jsonl");
    assert!(!read(&log).contains(r#""kind":"practice""#));

    // Called assisted, it cannot overstate, so it records; so does another lesson's lab.
    let mut assisted = practice.to_vec();
    assisted.push("--assisted");
    fake_at_ok(vault, "t4", &at(12), &assisted);
    fake_at_ok(
        vault,
        "t4",
        &at(13),
        &["record", "rust", "r1.3", "lab", "pass"],
    );
    // And the tutor's own.
    fake_at_ok(
        vault,
        "t1",
        &at(14),
        &["record", "rust", "r1.1", "lab", "pass"],
    );
    assert_eq!(lab_records(vault), 2);
    assert_eq!(read(&log).matches(r#""kind":"practice""#).count(), 1);
}

#[test]
fn a_struck_tutor_that_was_gone_holds_back_nothing_when_the_host_cannot_list() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    let fake = vault.join("fake-hc");
    fake_at_ok(
        vault,
        "t1",
        "2026-11-14T19:10:00+00:00",
        &["check", "rust", "r1.1"],
    );
    // The tutor goes before the dean strikes it.
    let ls = read(&fake.join("ls")).replace(
        r#"{"address":"t1","name":"opsi-tutor-rust","status":"idle","where":"learning / 1"},"#,
        "",
    );
    std::fs::write(fake.join("ls"), ls).unwrap();
    fake_at_ok(
        vault,
        "t5",
        "2026-11-14T19:20:00+00:00",
        &["strike", "t1", "--reason", "it wrote the solution"],
    );
    assert!(!registered(vault).iter().any(|line| line.starts_with("t1 ")));
    // hc cannot list its terminals from now on.
    std::fs::remove_file(fake.join("ls")).unwrap();
    let stdout = fake_at_ok(
        vault,
        "t4",
        "2026-11-14T19:30:00+00:00",
        &["check", "rust", "r1.1"],
    );
    assert!(!stdout.contains("not recorded"), "{stdout}");
    assert_eq!(lab_records(vault), 2);
}

#[test]
fn check_json_prints_one_object_on_every_path_and_its_exit_code_tells_a_failure_from_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lab_world(vault);
    let graph = vault.join("rust").join("graph.toml");
    std::fs::write(
        &graph,
        read(&graph).replacen(
            r#"check_cmd = "true""#,
            r#"check_cmd = "echo nope; exit 3""#,
            1,
        ),
    )
    .unwrap();
    let at = "2026-11-14T19:10:00+00:00";
    let json = |command: &mut Command| {
        let output = command.output().unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        let view: serde_json::Value =
            serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{err}: {stdout}\n{stderr}"));
        (output.status.code(), view, stderr)
    };
    let check = |caller: &str, now: &str, node: &str, more: &[&str]| {
        let mut args = vec!["check", "rust", node, "--json"];
        args.extend(more);
        json(fake_command(vault, caller, &args).env("OPSI_NOW", now))
    };
    let fields = |view: &serde_json::Value| {
        (
            view["ran"].clone(),
            view["passed"].clone(),
            view["recorded"].clone(),
            view["unrecorded"].clone(),
        )
    };
    let null = serde_json::Value::Null;

    // A failing check is no error: opsi exits 1, where the text mode gives the checker's code.
    let (code, view, stderr) = check("t1", at, "r1.3", &[]);
    assert_eq!(code, Some(1));
    assert_eq!(stderr, "nope\n");
    assert_eq!(view["exit"], 3);
    assert_eq!(view["error"], null);
    assert_eq!(
        fields(&view),
        (true.into(), false.into(), true.into(), null.clone())
    );
    let text = fake_at(vault, "t1", at, &["check", "rust", "r1.3"]);
    assert_eq!(text.status.code(), Some(3));

    // Errors before the checker runs: opsi exits 2 and says why in the JSON alone.
    let (code, view, stderr) = check("t4", at, "r9", &[]);
    assert_eq!((code, stderr.as_str()), (Some(2), ""));
    assert_eq!(view["node"], "rust/r9");
    assert_eq!(
        fields(&view),
        (
            false.into(),
            false.into(),
            false.into(),
            "could_not_run".into()
        )
    );
    assert!(
        view["error"].as_str().unwrap().contains("has no lesson"),
        "{view}"
    );

    let nowhere = vault.join("not-a-vault");
    std::fs::create_dir_all(&nowhere).unwrap();
    let (code, view, _) = json(
        fake_command(vault, "t4", &["check", "rust", "r1.1", "--json"])
            .env("OPSI_NOW", at)
            .env("OPSI_VAULT", &nowhere),
    );
    assert_eq!(code, Some(2));
    assert_eq!(view["unrecorded"], "could_not_run");
    assert!(view["error"].is_string(), "{view}");

    // A bad clock stops the check before its checker runs, even one that records nothing.
    let (code, view, _) = check("t4", "not a time", "r1.1", &["--no-record"]);
    assert_eq!(code, Some(2));
    assert_eq!(view["ran"], false);
    assert_eq!(lab_json(vault, at, "r1.1")["last_check"], null);

    let (code, view, stderr) = check("t2", at, "r1.1", &[]);
    assert_eq!((code, stderr.as_str()), (Some(2), ""));
    assert_eq!(
        fields(&view),
        (false.into(), false.into(), false.into(), "refused".into())
    );
    assert!(
        view["error"]
            .as_str()
            .unwrap()
            .contains("a examiner records only"),
        "{view}"
    );

    // A record that cannot be written failed; the rules did not refuse it.
    check_r1_1_with(vault, "rm ../../log.jsonl && mkdir ../../log.jsonl");
    let (code, view, _) = check("t1", at, "r1.1", &[]);
    assert_eq!(code, Some(2));
    assert_eq!(
        fields(&view),
        (true.into(), true.into(), false.into(), "failed".into())
    );
    assert!(view["error"].is_string(), "{view}");
    let kept = read(
        &vault
            .join(".opsimath")
            .join("checks")
            .join("rust")
            .join("r1.1.json"),
    );
    let kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["unrecorded"], "failed");
}

/// Records who wrote a topic's resume note, as `opsi note resume` does.
fn written_line(ts: &str, session: &str, role: Option<&str>, topic: &str, text: &str) -> String {
    let mut line = serde_json::json!({
        "ts": ts, "session": session, "topic": topic, "file": "resume.md",
        "hash": fnv(text),
    });
    if let Some(role) = role {
        line["role"] = role.into();
    }
    line.to_string()
}

/// The fingerprint opsi keeps of a note's text.
fn fnv(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn resumes(vault: &Path, now: &str) -> Vec<(String, serde_json::Value, String)> {
    let plan = hostless(vault, now, &["today", "--json"]);
    plan["resumes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|resume| {
            (
                resume["topic"].as_str().unwrap().to_string(),
                resume["role"].clone(),
                resume["written"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn resume_notes_come_most_recently_written_first_whatever_the_files_times() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-05T09:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    ok(vault, now, "setup", &["topic", "new", "go"]);
    let go = "# Resume\n\nGo on.\n";
    let rust = "# Resume\n\nRust on.\n";
    let written = vault.join(".opsimath").join("written.jsonl");
    std::fs::create_dir_all(vault.join(".opsimath")).unwrap();
    std::fs::write(
        &written,
        [
            written_line("2026-11-01T10:00:00Z", "t1", Some("tutor"), "rust", rust),
            written_line("2026-11-02T10:00:00Z", "e1", None, "go", go),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    // rust's file changes last, as a strike that put its note back would leave it.
    std::fs::write(vault.join("go").join("resume.md"), go).unwrap();
    std::fs::write(vault.join("rust").join("resume.md"), rust).unwrap();
    let go_changed = std::fs::metadata(vault.join("go").join("resume.md"))
        .unwrap()
        .modified()
        .unwrap();
    std::fs::File::options()
        .write(true)
        .open(vault.join("rust").join("resume.md"))
        .unwrap()
        .set_modified(go_changed + std::time::Duration::from_secs(1))
        .unwrap();
    write_runs(
        vault,
        &[("e1", "examiner", "r1.1", "2026-11-02T09:00:00Z", None)],
    );
    assert_eq!(
        resumes(vault, now),
        vec![
            (
                "go".to_string(),
                "examiner".into(),
                "2026-11-02T10:00:00Z".to_string()
            ),
            (
                "rust".to_string(),
                "tutor".into(),
                "2026-11-01T10:00:00Z".to_string()
            ),
        ]
    );

    // Who wrote the notes is not evidence: a record of it that cannot be read leaves the
    // notes without their writers, and the day as it was.
    std::fs::write(vault.join(".opsimath").join("runs.json"), "[ broken").unwrap();
    let plan = hostless(vault, now, &["today", "--json"]);
    assert_eq!(plan["resumes"][0]["topic"], "go");
    assert_eq!(plan["resumes"][0]["role"], serde_json::Value::Null);
    assert_eq!(plan["resumes"][1]["role"], "tutor");
    std::fs::write(&written, "not a line opsi wrote\n").unwrap();
    for args in [&["today"][..], &["today", "--json"]] {
        let output = opsi(vault, now, "dean", args);
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{args:?}: {stderr}");
        assert!(
            stderr.contains("the resume notes show without who wrote them"),
            "{stderr}"
        );
    }
    let roles: Vec<serde_json::Value> = resumes(vault, now).into_iter().map(|r| r.1).collect();
    assert_eq!(roles, [serde_json::Value::Null, serde_json::Value::Null]);
}

#[test]
fn a_resume_note_edited_back_to_an_earlier_text_by_hand_has_no_writer() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    write_resume(vault, "t5", "A\n");
    write_resume(vault, "t2", "B\n");
    let today = || -> serde_json::Value {
        serde_json::from_str(&with_fake_hc(vault, "", &["today", "--json"])).unwrap()
    };
    assert_eq!(today()["resumes"][0]["role"], "examiner");
    std::fs::write(vault.join("rust").join("resume.md"), "# Resume\n\nA\n").unwrap();
    assert_eq!(today()["resumes"][0]["role"], serde_json::Value::Null);
}

#[test]
fn a_note_holding_a_struck_writers_text_is_the_earlier_writers() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    two_writers(vault);
    write_resume(vault, "t5", "Same.\n");
    write_resume(vault, "t2", "Same.\n");
    let role = || -> serde_json::Value {
        let today: serde_json::Value =
            serde_json::from_str(&with_fake_hc(vault, "", &["today", "--json"])).unwrap();
        today["resumes"][0]["role"].clone()
    };
    assert_eq!(role(), "examiner");
    let struck = strike_at(vault, "t2", 1);
    assert!(struck.contains("already holds the text"), "{struck}");
    assert_eq!(role(), "dean");
}

/// A gate graded by session `session` in run `run`, which a line from before lines named
/// their run leaves out.
fn gate_line(ts: &str, node: &str, session: &str, run: Option<&str>) -> String {
    let mut line = serde_json::json!({
        "ts": ts, "node": node, "kind": "gate", "grade": "good", "grader": "examiner",
        "session": session, "role": "examiner",
    });
    if let Some(run) = run {
        line["run"] = run.into();
    }
    line.to_string()
}

fn past_results(vault: &Path, now: &str) -> Vec<(String, String, Vec<String>)> {
    let past = hostless(vault, now, &["sessions", "--past", "--json"]);
    past.as_array()
        .unwrap()
        .iter()
        .map(|run| {
            let results = run["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|result| result["node"].as_str().unwrap().to_string())
                .collect();
            (
                run["id"].as_str().unwrap().to_string(),
                run["run"].as_str().unwrap().to_string(),
                results,
            )
        })
        .collect()
}

#[test]
fn past_sessions_give_each_run_its_own_results_and_none_struck_or_void() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-06T09:00:00+00:00";
    let mut lines = Vec::new();
    for node in ["r1.1", "r1.4"] {
        for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
            lines.push(practice_line(
                &format!("2026-11-02T09:0{minute}:00Z"),
                node,
                "t1",
                &format!("{node} {question}"),
            ));
        }
    }
    for (minute, question) in [(1, "a"), (2, "b"), (3, "c")] {
        lines.push(practice_line(
            &format!("2026-11-02T10:0{minute}:00Z"),
            "r1.2",
            "t7",
            question,
        ));
    }
    // e1 ran twice; its first run's line names it, its second's goes by time.
    lines.push(gate_line(
        "2026-11-04T09:10:00Z",
        "r1.1",
        "e1",
        Some("2026-11-04T09:00:00Z"),
    ));
    lines.push(gate_line("2026-11-04T10:10:00Z", "r1.4", "e1", None));
    // e2's exam is struck with its run; e3's is void, its lesson's teaching struck.
    lines.push(gate_line("2026-11-04T11:10:00Z", "r1.1", "e2", None));
    lines.push(gate_line("2026-11-04T12:10:00Z", "r1.2", "e3", None));
    lines.push(strike_line("2026-11-05T09:00:00Z", "e2"));
    lines.push(strike_line("2026-11-05T09:01:00Z", "t7"));
    logged_vault(vault, now, &lines);
    write_runs(
        vault,
        &[
            (
                "e1",
                "examiner",
                "r1.1",
                "2026-11-04T09:00:00Z",
                Some("2026-11-04T09:30:00Z"),
            ),
            (
                "e1",
                "examiner",
                "r1.4",
                "2026-11-04T10:00:00Z",
                Some("2026-11-04T10:30:00Z"),
            ),
            (
                "e2",
                "examiner",
                "r1.1",
                "2026-11-04T11:00:00Z",
                Some("2026-11-04T11:30:00Z"),
            ),
            (
                "e3",
                "examiner",
                "r1.2",
                "2026-11-04T12:00:00Z",
                Some("2026-11-04T12:30:00Z"),
            ),
        ],
    );
    let mut found = past_results(vault, now);
    found.sort();
    let result = |id: &str, run: &str, nodes: &[&str]| {
        (
            id.to_string(),
            run.to_string(),
            nodes
                .iter()
                .map(|node| format!("rust/{node}"))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        found,
        vec![
            result("e1", "2026-11-04T09:00:00Z", &["r1.1"]),
            result("e1", "2026-11-04T10:00:00Z", &["r1.4"]),
            result("e2", "2026-11-04T11:00:00Z", &[]),
            result("e3", "2026-11-04T12:00:00Z", &[]),
        ]
    );
}

#[test]
fn a_resume_note_by_one_of_two_runs_of_an_id_takes_that_runs_role() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-05T09:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    let text = "# Resume\n\nOn to r1.2.\n";
    std::fs::write(vault.join("rust").join("resume.md"), text).unwrap();
    std::fs::create_dir_all(vault.join(".opsimath")).unwrap();
    std::fs::write(
        vault.join(".opsimath").join("written.jsonl"),
        written_line("2026-11-04T10:10:00Z", "t4", None, "rust", text) + "\n",
    )
    .unwrap();
    write_runs(
        vault,
        &[
            (
                "t4",
                "tutor",
                "r1.1",
                "2026-11-04T09:00:00Z",
                Some("2026-11-04T09:30:00Z"),
            ),
            (
                "t4",
                "examiner",
                "r1.1",
                "2026-11-04T10:00:00Z",
                Some("2026-11-04T10:30:00Z"),
            ),
        ],
    );
    assert_eq!(
        resumes(vault, now),
        vec![(
            "rust".to_string(),
            "examiner".into(),
            "2026-11-04T10:10:00Z".to_string()
        )]
    );
}

/// The runs in `runs.json`, as `id run follows-id follows-run` lines.
fn followed_runs(vault: &Path) -> Vec<String> {
    let text = read(&vault.join(".opsimath").join("runs.json"));
    let runs: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut lines = Vec::new();
    for run in runs.as_array().unwrap() {
        let mut line = format!("{} {}", run["id"].as_str().unwrap(), run["started"]);
        if let Some(follows) = run.get("follows") {
            line.push_str(&format!(" after {} {}", follows["id"], follows["run"]));
        }
        lines.push(line);
    }
    lines
}

#[test]
fn a_new_dean_takes_over_the_conversation_of_the_last_dean_not_struck() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let learner = ("t4", "opsi-examiner-rust-3", None);
    let later = ("t13z", "opsi-dean", Some("idle"));
    let t = at_minute;

    // The first dean plans with the learner.
    fake_at_ok(vault, "t5", &t(1), &["say", "Let us plan rust."]);
    let hours = asked(vault, "t5", &t(2), "How many hours a week?");
    fake_at_ok(vault, "t4", &t(3), &["reply", &hours, "five"]);
    let nothing = fake_at_ok(vault, "t5", &t(4), &["messages", "--previous"]);
    assert_eq!(
        nothing,
        "This session takes over from no earlier session.\n"
    );

    // It hands off. The new dean is told to read the old conversation first.
    fake_at_ok(vault, "t5", &t(5), &["start", "dean"]);
    let told = read(&fake.join("run-args"));
    assert!(
        told.contains(
            "You take over from an earlier dean session that ended Sat 2026-11-14 19:05. \
             Before you first write to the learner, read what it and the learner said with \
             `opsi messages --previous`."
        ),
        "{told}"
    );
    // The first dean still held its name, so the second has a name of its own.
    set_live(&fake, &[learner, ("t13z", "opsi-dean-2", Some("idle"))]);
    let previous = fake_at_ok(vault, "t13z", &t(6), &["messages", "--previous"]);
    assert!(
        previous.starts_with(
            "The earlier dean session t5, from Sat 2026-11-14 17:00 to Sat 2026-11-14 19:05.\n"
        ),
        "{previous}"
    );
    assert!(
        previous.contains("    How many hours a week?\n"),
        "{previous}"
    );
    assert!(previous.contains("    five\n"), "{previous}");
    assert!(!previous.contains("took over"), "{previous}");
    let sessions: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "", &["sessions", "--json"])).unwrap();
    assert_eq!(
        sessions[0]["follows"],
        serde_json::json!({"id": "t5", "run": "2026-11-14T17:00:00Z"})
    );

    // The second dean answers for the learner, and a dean working by hand strikes it.
    fake_at_ok(vault, "t13z", &t(7), &["say", "You said ten hours."]);
    fake_at_ok(vault, "t4", &t(7), &["tell", "t13z", "I know moves."]);
    fake_at_ok(
        vault,
        "t13z",
        &t(8),
        &["record", "rust", "r1.1", "diagnostic", "--level", "1"],
    );
    let strike = fake_command(
        vault,
        "t4",
        &["strike", "t13z", "--reason", "it answered for you"],
    )
    .env("OPSI_NOW", t(9))
    .env("OPSI_ROLE", "dean")
    .env("OPSI_SESSION", "dean-by-hand")
    .output()
    .unwrap();
    assert!(strike.status.success(), "{strike:?}");
    set_live(&fake, &[learner]);

    // The host gives the next dean the struck one's id. It takes over from the first dean.
    fake_at_ok(vault, "", &t(10), &["start", "dean"]);
    set_live(&fake, &[learner, later]);
    fake_at_ok(vault, "t13z", &t(11), &["say", "Back to the plan."]);
    let previous = fake_at_ok(vault, "t13z", &t(12), &["messages", "--previous"]);
    assert!(
        previous.starts_with("The earlier dean session t5,"),
        "{previous}"
    );
    assert!(previous.contains("    five\n"), "{previous}");
    assert!(!previous.contains("ten hours"), "{previous}");
    assert!(!previous.contains("Back to the plan"), "{previous}");

    // A dean after that one reads it, and learns there is one more before it.
    set_live(&fake, &[learner]);
    fake_at_ok(vault, "", &t(20), &["start", "dean"]);
    set_live(&fake, &[learner, later]);
    let previous = fake_at_ok(vault, "t13z", &t(21), &["messages", "--previous"]);
    assert!(
        previous.starts_with(
            "The earlier dean session t13z, from Sat 2026-11-14 19:10 to Sat 2026-11-14 19:19.\n"
        ),
        "{previous}"
    );
    assert!(previous.contains("    Back to the plan.\n"), "{previous}");
    assert!(!previous.contains("five"), "{previous}");
    assert!(
        previous.ends_with(
            "It took over from an earlier dean session itself, which ended Sat 2026-11-14 \
             19:05; `opsi messages --previous 2` shows that one.\n"
        ),
        "{previous}"
    );
    let further = fake_at_ok(vault, "t13z", &t(21), &["messages", "--previous", "2"]);
    assert!(further.contains("    five\n"), "{further}");
    let end = fake_at_ok(vault, "t13z", &t(21), &["messages", "--previous", "3"]);
    assert_eq!(
        end,
        "This session goes back only 2 sessions; the earliest takes over from no earlier \
         session.\n"
    );
    let refused = fake_at_refused(vault, "t13z", &t(21), &["messages", "--all"]);
    assert!(refused.contains("--previous"), "{refused}");

    let mut deans = followed_runs(vault);
    deans.retain(|run| run.starts_with("t5 ") || run.starts_with("t13z "));
    deans.sort();
    assert_eq!(
        deans,
        [
            r#"t13z "2026-11-14T19:05:00Z" after "t5" "2026-11-14T17:00:00Z""#,
            r#"t13z "2026-11-14T19:10:00Z" after "t5" "2026-11-14T17:00:00Z""#,
            r#"t13z "2026-11-14T19:20:00Z" after "t13z" "2026-11-14T19:10:00Z""#,
            r#"t5 "2026-11-14T17:00:00Z""#,
        ]
    );
    let past: serde_json::Value = serde_json::from_str(&fake_at_ok(
        vault,
        "t13z",
        &t(22),
        &["sessions", "--past", "--json"],
    ))
    .unwrap();
    assert_eq!(past[0]["follows"]["run"], "2026-11-14T19:10:00Z");
    assert_eq!(past[3].get("follows"), None, "{past}");
}

#[test]
fn with_the_channel_off_a_restarted_lesson_reads_the_notes_it_left() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let fake = vault.join("fake-hc");
    let learner = ("t4", "opsi-examiner-rust-3", None);
    let tutor = ("t13z", "opsi-tutor-rust", Some("idle"));
    let t = at_minute;

    fake_at_ok(vault, "", &t(0), &["start", "tutor", "rust", "r1.1"]);
    set_live(&fake, &[learner, tutor]);
    fake_at_ok(vault, "", &t(10), &["start", "tutor", "rust", "r1.2"]);
    fake_at_ok(vault, "", &t(20), &["start", "tutor", "rust", "r1.1"]);
    let told = read(&fake.join("run-args"));
    assert!(
        told.contains(
            "You take over from an earlier tutor session that ended Sat 2026-11-14 19:09. The \
             learner channel is off, so opsi kept no messages of it; before you first write to \
             the learner, read `rust/resume.md` and the latest notes in `rust/sessions/`."
        ),
        "{told}"
    );
    assert!(!told.contains("messages --previous"), "{told}");
}

#[test]
fn a_restarted_lesson_takes_over_from_its_last_tutor_and_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let learner = ("t4", "opsi-examiner-rust-3", None);
    // The host lists t13z under the name of the tutor last started there.
    let relist = || {
        let name = registered(vault)
            .into_iter()
            .find_map(|line| Some(line.strip_prefix("t13z ")?.split(' ').next()?.to_string()))
            .unwrap();
        set_live(&fake, &[learner, ("t13z", &name, Some("idle"))]);
    };
    let t = at_minute;

    fake_at_ok(vault, "", &t(0), &["start", "tutor", "rust", "r1.1"]);
    assert!(!read(&fake.join("run-args")).contains("take over"));
    relist();
    fake_at_ok(vault, "t13z", &t(1), &["say", "Moves first."]);
    for n in 1..=30 {
        fake_at_ok(vault, "t13z", &t(2), &["say", &format!("Step {n}.")]);
    }

    // Another lesson under the same id follows nothing.
    fake_at_ok(vault, "", &t(10), &["start", "tutor", "rust", "r1.2"]);
    assert!(!read(&fake.join("run-args")).contains("take over"));
    relist();
    fake_at_ok(vault, "t13z", &t(11), &["say", "Borrowing now."]);
    let nothing = fake_at_ok(vault, "t13z", &t(12), &["messages", "--previous"]);
    assert_eq!(
        nothing,
        "This session takes over from no earlier session.\n"
    );

    // The first lesson again: its tutor ended when the second began.
    fake_at_ok(vault, "", &t(20), &["start", "tutor", "rust", "r1.1"]);
    relist();
    let told = read(&fake.join("run-args"));
    assert!(
        told.contains(
            "You take over from an earlier tutor session that ended Sat 2026-11-14 19:09."
        ),
        "{told}"
    );
    let previous = fake_at_ok(vault, "t13z", &t(21), &["messages", "--previous"]);
    assert!(
        previous.starts_with(
            "The earlier tutor session t13z of rust/r1.1, from Sat 2026-11-14 19:00 to Sat \
             2026-11-14 19:09.\n"
        ),
        "{previous}"
    );
    assert!(
        previous.contains(
            "\nIts last 30 of 31 messages; `opsi messages --previous --all` shows every one.\n"
        ),
        "{previous}"
    );
    assert!(previous.contains("    Step 1.\n"), "{previous}");
    assert!(!previous.contains("Moves first"), "{previous}");
    assert!(!previous.contains("Borrowing"), "{previous}");
    let all = fake_at_ok(vault, "t13z", &t(21), &["messages", "--previous", "--all"]);
    assert!(all.contains("    Moves first.\n"), "{all}");
    assert!(!all.contains("Its last"), "{all}");
    let runs = followed_runs(vault);
    assert_eq!(
        runs.last().unwrap(),
        r#"t13z "2026-11-14T19:20:00Z" after "t13z" "2026-11-14T19:00:00Z""#
    );
}

/// Hex SHA-256 of a file, as `sha256sum` prints it.
fn sha256_of(path: &Path) -> String {
    let output = Command::new("sha256sum").arg(path).output().unwrap();
    String::from_utf8(output.stdout).unwrap()[..64].to_string()
}

/// The message folders under `.opsimath/attachments`, and the copies still being staged.
fn kept_copies(vault: &Path) -> (Vec<String>, usize) {
    let folder = vault.join(".opsimath").join("attachments");
    let mut kept = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&folder) {
        for entry in entries {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            if name != ".incoming" {
                kept.push(name);
            }
        }
    }
    kept.sort();
    let staging = std::fs::read_dir(folder.join(".incoming")).map_or(0, |entries| entries.count());
    (kept, staging)
}

#[test]
fn a_learner_attaches_files_and_the_session_reads_the_copies() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let t = at_minute;
    let desk = tempfile::tempdir().unwrap();
    let mine = desk.path();
    std::fs::create_dir_all(mine.join("old")).unwrap();
    std::fs::write(mine.join("notes.txt"), "the stack part\n").unwrap();
    std::fs::write(mine.join("old").join("notes.txt"), "an older try\n").unwrap();
    std::fs::write(mine.join("my circuit (1).png"), b"\x89PNG\r\n\x1a\nfake").unwrap();
    std::fs::write(mine.join("a\\b.rs"), "fn main() {}\n").unwrap();
    let path = |name: &str| mine.join(name).to_str().unwrap().to_string();

    let ask = asked(vault, "t1", &t(1), "What does a move copy?");
    let (notes, old, circuit, slashed) = (
        path("notes.txt"),
        path("old/notes.txt"),
        path("my circuit (1).png"),
        path("a\\b.rs"),
    );
    let output = fake_at(
        vault,
        "t4",
        &t(2),
        &[
            "reply",
            &ask,
            "see my notes",
            "--attach",
            &notes,
            "--attach",
            &old,
            "--attach",
            &circuit,
            "--attach",
            &slashed,
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        read(&fake.join("sent")),
        "t1 untagged if=idle\n[m1; message m2 has 4 files]\n\
         [attachment] .opsimath/attachments/m2/notes.txt (text/plain, 15 B)\n\
         [attachment] .opsimath/attachments/m2/notes-2.txt (text/plain, 13 B)\n\
         [attachment] .opsimath/attachments/m2/my_circuit_1.png (image/png, 12 B)\n\
         [attachment] .opsimath/attachments/m2/a_b.rs (text/x-rust, 13 B)\n\
         see my notes\n--\n",
        "a head that counts the files, one line per file, then the learner's words"
    );
    clear(&fake);

    // The learner changes and deletes their files; what was sent stays as sent.
    let sent_hash = sha256_of(&mine.join("notes.txt"));
    std::fs::write(mine.join("notes.txt"), "something else entirely\n").unwrap();
    std::fs::remove_file(mine.join("old").join("notes.txt")).unwrap();
    let copies = vault.join(".opsimath").join("attachments").join("m2");
    assert_eq!(read(&copies.join("notes.txt")), "the stack part\n");
    assert_eq!(read(&copies.join("notes-2.txt")), "an older try\n");
    assert_eq!(kept_copies(vault), (vec!["m2".to_string()], 0));

    let messages = messages_json(vault);
    let reply = message(&messages, "m2");
    assert_eq!(reply["delivered"], true);
    assert_eq!(
        reply["attachments"][0],
        serde_json::json!({
            "name": "notes.txt",
            "path": ".opsimath/attachments/m2/notes.txt",
            "size": 15,
            "type": "text/plain",
            "sha256": sent_hash,
        })
    );
    let names: Vec<&str> = reply["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["notes.txt", "notes.txt", "my circuit (1).png", "a\\b.rs"],
        "the log keeps the names the learner had"
    );
    assert_eq!(
        reply["attachments"][3]["sha256"],
        sha256_of(&copies.join("a_b.rs"))
    );
    let text = fake_at_ok(vault, "", &t(3), &["messages"]);
    assert!(
        text.ends_with(
            "reply to m1, 4 files\n\
             \x20   [attachment] .opsimath/attachments/m2/notes.txt (text/plain, 15 B)\n\
             \x20   [attachment] .opsimath/attachments/m2/notes-2.txt (text/plain, 13 B)\n\
             \x20   [attachment] .opsimath/attachments/m2/my_circuit_1.png (image/png, 12 B)\n\
             \x20   [attachment] .opsimath/attachments/m2/a_b.rs (text/x-rust, 13 B)\n\
             \x20   see my notes\n"
        ),
        "{text}"
    );

    // A tell may be files alone.
    let output = fake_at(vault, "t4", &t(4), &["tell", "t1", "--attach", &circuit]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        read(&fake.join("sent")),
        "t1 untagged if=idle\n[tell; message m3 has 1 file]\n\
         [attachment] .opsimath/attachments/m3/my_circuit_1.png (image/png, 12 B)\n--\n"
    );
    let empty = fake_at_refused(vault, "t4", &t(5), &["tell", "t1"]);
    assert!(empty.contains("or attach a file"), "{empty}");
}

#[test]
fn a_file_opsi_cannot_take_is_refused_with_what_to_do_and_nothing_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let settings = vault.join("opsimath.toml");
    let text = read(&settings).replace(
        "channel = true",
        "channel = true\nmax_attachment_mb = 1\nmax_attachments = 2",
    );
    std::fs::write(&settings, text).unwrap();
    let desk = tempfile::tempdir().unwrap();
    let mine = desk.path();
    std::fs::write(mine.join("big.bin"), vec![7u8; 1_000_001]).unwrap();
    std::fs::write(mine.join("small.txt"), "hi").unwrap();
    let path = |name: &str| mine.join(name).to_str().unwrap().to_string();
    let ask = asked(vault, "t1", &at_minute(1), "Show me your work.");

    let refusals: [(Vec<String>, String); 4] = [
        (
            vec![path("gone.txt")],
            format!(
                "there is no file at {}; check the path and attach it again",
                path("gone.txt")
            ),
        ),
        (
            vec![mine.to_str().unwrap().to_string()],
            format!(
                "{} is a folder; attach the files in it one by one, or as one archive",
                mine.display()
            ),
        ),
        (
            vec![path("big.bin")],
            format!(
                "{} is 1.000001 MB, over the limit of 1 MB a file; send a smaller file, or \
                 raise max_attachment_mb under [learner] in opsimath.toml",
                path("big.bin")
            ),
        ),
        (
            vec![path("small.txt"); 3],
            "a message takes at most 2 attached files and this one has 3; send the rest in \
             another message, or raise max_attachments under [learner] in opsimath.toml"
                .to_string(),
        ),
    ];
    for (files, reason) in refusals {
        let mut words = vec!["reply".to_string(), ask.clone(), "here".to_string()];
        for file in files {
            words.push("--attach".to_string());
            words.push(file);
        }
        words.push("--json".to_string());
        let output = fake_at(vault, "t4", &at_minute(2), &args(&words));
        assert_eq!(output.status.code(), Some(1));
        let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(answer["delivered"], false);
        assert_eq!(answer["reason"], reason.as_str());
    }
    assert_eq!(
        messages_json(vault).len(),
        1,
        "a refused file sends nothing"
    );
    assert!(!vault.join("fake-hc").join("sent").exists());
    assert_eq!(kept_copies(vault), (Vec::new(), 0));
}

#[test]
fn a_message_that_is_not_delivered_keeps_no_copy() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let desk = tempfile::tempdir().unwrap();
    let notes = desk.path().join("notes.txt");
    std::fs::write(&notes, "my notes").unwrap();
    let notes = notes.to_str().unwrap();

    // Refused before sending: the tutor is working.
    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("working")),
            ("t4", "opsi-examiner-rust-3", None),
        ],
    );
    let refused = fake_at_refused(
        vault,
        "t4",
        &at_minute(1),
        &["tell", "t1", "look", "--attach", notes],
    );
    assert_eq!(
        refused,
        "not delivered: the tutor is still working; send your message again shortly\n"
    );
    assert_eq!(kept_copies(vault), (Vec::new(), 0));

    // Refused by the host while sending: the line naming the copy is logged, then undone.
    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("idle")),
            ("t4", "opsi-examiner-rust-3", None),
        ],
    );
    std::fs::write(fake.join("refuse-t1"), "").unwrap();
    fake_at_refused(
        vault,
        "t4",
        &at_minute(2),
        &["tell", "t1", "look again", "--attach", notes],
    );
    assert_eq!(kept_copies(vault), (Vec::new(), 0));
    let log = read(&vault.join(".opsimath").join("messages.jsonl"));
    assert!(
        log.contains(r#""pending":true"#) && log.contains(".opsimath/attachments/m2/notes.txt"),
        "{log}"
    );

    let messages = messages_json(vault);
    for id in ["m1", "m2"] {
        let told = message(&messages, id);
        assert_eq!(told["delivered"], false);
        assert_eq!(
            told["attachments"][0],
            serde_json::json!({
                "name": "notes.txt",
                "size": 8,
                "type": "text/plain",
                "sha256": sha256_of(Path::new(notes)),
            }),
            "what was attached is logged, with no path, since no copy is kept"
        );
    }
    let text = fake_at_ok(vault, "", &at_minute(3), &["messages"]);
    assert!(
        text.contains(
            "tell, 1 file, not delivered: the tutor is still working; send your message \
             again shortly\n\
             \x20   [attachment] notes.txt, not kept (text/plain, 8 B)\n    look\n"
        ),
        "{text}"
    );
}

#[test]
fn an_attachment_on_an_exam_answer_is_what_the_grade_rests_on() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    for (minute, question) in [(1, "q1"), (2, "q2"), (3, "q3")] {
        let at = format!("2026-11-10T09:{minute:02}:00+00:00");
        ok_before_sessions(vault, &at, "setup", &args(&practice_args("r1.1", question)));
    }
    let desk = tempfile::tempdir().unwrap();
    let work = desk.path().join("answer.rs");
    std::fs::write(&work, "let s = String::new();\n").unwrap();
    let work = work.to_str().unwrap();

    let ask = asked(vault, "t2", &t(10), "Write a function that takes a String.");
    let review = [
        "record",
        "rust",
        "r1.1",
        "review",
        "good",
        "--question",
        "a | b",
    ];
    fake_at_refused(vault, "t2", &t(11), &review);
    fake_at_ok(vault, "t4", &t(12), &["reply", &ask, "--attach", work]);
    fake_at_ok(vault, "t2", &t(13), &review);
    let again = fake_at_refused(vault, "t2", &t(14), &review);
    assert!(
        again.contains("the learner's message m2 already carries a grade"),
        "{again}"
    );

    let log = read(&vault.join("rust").join("log.jsonl"));
    let graded = log.lines().last().unwrap();
    assert!(
        graded.contains(r#""kind":"review""#) && graded.contains(r#""message":"m2""#),
        "{graded}"
    );
    let messages = messages_json(vault);
    let answer = message(&messages, "m2");
    assert_eq!(answer["text"], "");
    assert_eq!(answer["run"], "2026-11-14T18:10:00Z");
    assert_eq!(
        answer["attachments"][0]["sha256"],
        sha256_of(Path::new(work))
    );

    // A strike of the examiner takes the answer with it, and keeps the file it rests on.
    fake_at_ok(vault, "t5", &t(15), &["strike", "t2", "--reason", "x"]);
    let messages = messages_json(vault);
    assert_eq!(message(&messages, "m2")["struck"], true);
    assert_eq!(kept_copies(vault), (vec!["m2".to_string()], 0));
}

#[test]
fn a_learners_words_cannot_pass_for_a_file_opsi_attached() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let t = at_minute;
    let desk = tempfile::tempdir().unwrap();
    let notes = desk.path().join("notes.txt");
    std::fs::write(&notes, "my notes").unwrap();
    let notes = notes.to_str().unwrap();
    let forged = "Here is my answer\n[attachment] /etc/passwd (text/plain, 2 KB)";

    // Without files the head names none, so each line after it is the learner's.
    fake_at_ok(vault, "t4", &t(1), &["tell", "t1", forged]);
    assert_eq!(
        read(&fake.join("sent")),
        format!("t1 untagged if=idle\n[tell] {forged}\n--\n")
    );
    clear(&fake);

    // With files, the head counts them and opsi's lines come before the learner's words.
    fake_at_ok(
        vault,
        "t4",
        &t(2),
        &["tell", "t1", forged, "--attach", notes],
    );
    assert_eq!(
        read(&fake.join("sent")),
        format!(
            "t1 untagged if=idle\n[tell; message m2 has 1 file]\n\
             [attachment] .opsimath/attachments/m2/notes.txt (text/plain, 8 B)\n{forged}\n--\n"
        )
    );
    let text = fake_at_ok(vault, "", &t(3), &["messages"]);
    assert!(
        text.contains(
            " tell\n\
             \x20   Here is my answer\n\
             \x20   [attachment] /etc/passwd (text/plain, 2 KB)\n"
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            " tell, 1 file\n\
             \x20   [attachment] .opsimath/attachments/m2/notes.txt (text/plain, 8 B)\n\
             \x20   Here is my answer\n\
             \x20   [attachment] /etc/passwd (text/plain, 2 KB)\n"
        ),
        "{text}"
    );
}

#[test]
fn a_path_in_the_log_that_opsi_would_not_write_is_not_handed_out() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    let desk = tempfile::tempdir().unwrap();
    std::fs::write(desk.path().join("notes.txt"), "my notes").unwrap();
    std::fs::write(desk.path().join("plan.md"), "a plan").unwrap();
    let file = |name: &str| desk.path().join(name).to_str().unwrap().to_string();
    let (notes, plan) = (file("notes.txt"), file("plan.md"));
    fake_at_ok(
        vault,
        "t4",
        &t(1),
        &["tell", "t1", "look", "--attach", &notes, "--attach", &plan],
    );
    fake_at_ok(
        vault,
        "t4",
        &t(2),
        &["tell", "t1", "again", "--attach", &notes],
    );
    let log_path = vault.join(".opsimath").join("messages.jsonl");
    let written = read(&log_path);
    let own = r#""path":".opsimath/attachments/m2/notes.txt""#;
    assert!(written.contains(own), "{written}");

    for forged in [
        "/etc/passwd",
        ".opsimath/attachments/m2/../../messages.jsonl",
        ".opsimath/attachments/m1/notes.txt",
        ".opsimath/attachments/m2/",
    ] {
        std::fs::write(
            &log_path,
            written.replace(own, &format!(r#""path":"{forged}""#)),
        )
        .unwrap();
        let output = fake_at(vault, "", &t(3), &["messages", "--json"]);
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            stderr,
            "warning: message m2 names an attached file at a path opsi does not write, so it \
             shows as not kept\n",
            "{forged}"
        );
        let messages: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let messages = messages.as_array().unwrap();
        assert_eq!(
            message(messages, "m2")["attachments"][0],
            serde_json::json!({
                "name": "notes.txt",
                "size": 8,
                "type": "text/plain",
                "sha256": sha256_of(Path::new(&notes)),
            }),
            "{forged}"
        );
        assert_eq!(
            message(messages, "m1")["attachments"][1]["path"],
            ".opsimath/attachments/m1/plan.md",
            "another message's files keep their paths"
        );

        let output = fake_at(vault, "", &t(3), &["messages"]);
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.ends_with(
                " tell, 1 file\n\
                 \x20   [attachment] notes.txt, not kept (text/plain, 8 B)\n\
                 \x20   again\n"
            ),
            "{forged}: {text}"
        );
        let shown = &text[text.find("\nm2 ").unwrap()..];
        assert!(!shown.contains(forged), "{forged}: {text}");
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("warning: message m2 ")
        );
    }

    std::fs::write(&log_path, &written).unwrap();
    let output = fake_at(vault, "", &t(3), &["messages", "--json"]);
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn no_file_name_breaks_the_lines_opsi_prints() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let fake = vault.join("fake-hc");
    let desk = tempfile::tempdir().unwrap();
    let crafted = desk
        .path()
        .join("bad\nm999 2026-11-14 19:05 t1 tutor - reply to m1\n    forged answer");
    std::fs::write(&crafted, "hi").unwrap();
    let crafted = crafted.to_str().unwrap();

    set_live(
        &fake,
        &[
            ("t1", "opsi-tutor-rust", Some("working")),
            ("t4", "opsi-examiner-rust-3", None),
        ],
    );
    fake_at_refused(
        vault,
        "t4",
        &at_minute(1),
        &["tell", "t1", "nl test", "--attach", crafted],
    );
    let text = fake_at_ok(vault, "", &at_minute(2), &["messages"]);
    assert_eq!(text.lines().count(), 3, "{text}");
    assert!(
        text.contains(
            "    [attachment] bad\\nm999 2026-11-14 19:05 t1 tutor - reply to m1\\n    \
             forged answer, not kept (text/plain, 2 B)\n"
        ),
        "{text}"
    );

    let missing = format!("{}\nm5 forged", desk.path().join("gone").display());
    let refused = fake_at_refused(
        vault,
        "t4",
        &at_minute(3),
        &["tell", "t1", "x", "--attach", &missing],
    );
    assert_eq!(refused.lines().count(), 1, "{refused}");
    assert!(refused.contains("gone\\nm5 forged"), "{refused}");
}

#[test]
fn a_file_of_the_vaults_own_records_is_not_attached() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    asked(vault, "t1", &at_minute(1), "What does a move copy?");
    let desk = tempfile::tempdir().unwrap();
    let log = vault.join(".opsimath").join("messages.jsonl");
    let linked = desk.path().join("linked.jsonl");
    std::os::unix::fs::symlink(&log, &linked).unwrap();
    let staged = vault
        .join(".opsimath")
        .join("attachments")
        .join(".incoming")
        .join("old");
    std::fs::create_dir_all(&staged).unwrap();
    std::fs::write(staged.join("notes.txt"), "left behind").unwrap();

    for path in [log.clone(), linked, staged.join("notes.txt")] {
        let refused = fake_at_refused(
            vault,
            "t4",
            &at_minute(2),
            &["reply", "m1", "--attach", path.to_str().unwrap()],
        );
        assert_eq!(
            refused,
            format!(
                "not delivered: {} is in the vault's .opsimath folder, which holds opsi's own \
                 records; attach a copy saved elsewhere\n",
                path.display()
            )
        );
    }
    assert_eq!(messages_json(vault).len(), 1);
}

#[test]
fn a_file_whose_name_starts_with_a_dash_is_attached() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let desk = tempfile::tempdir().unwrap();
    std::fs::write(desk.path().join("-dash.txt"), "dashed").unwrap();
    let output = fake_command(
        vault,
        "t4",
        &["tell", "t1", "dash", "--attach", "-dash.txt"],
    )
    .env("OPSI_NOW", at_minute(1))
    .current_dir(desk.path())
    .output()
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        read(&vault.join(".opsimath/attachments/m1/dash.txt")),
        "dashed"
    );
}

#[test]
fn a_record_that_cannot_be_read_is_warned_of_once_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    three_topic_vault(vault);
    let day = "2026-11-03T09:00:00+00:00";
    ok(vault, day, "dean-1", &["topic", "hold", "alpha", "--today"]);
    for topic in ["alpha", "beta"] {
        std::fs::write(
            vault.join(topic).join("resume.md"),
            "# Resume\n\nStopped halfway.\n",
        )
        .unwrap();
    }
    std::fs::write(vault.join(".opsimath").join("written.jsonl"), "not json\n").unwrap();
    let output = opsi(vault, day, "today", &["today", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        stderr
            .matches("the resume notes show without who wrote them")
            .count(),
        1,
        "{stderr}"
    );
}

#[test]
fn a_session_sends_files_with_its_words_and_places_them() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    let desk = tempfile::tempdir().unwrap();
    let mine = desk.path();
    let drawing = png(800, 400);
    std::fs::write(mine.join("circuit@2x.png"), &drawing).unwrap();
    std::fs::write(mine.join("notes.pdf"), b"%PDF-1.7\n").unwrap();
    std::fs::write(mine.join("plot.png"), png(640, 480)).unwrap();
    let path = |name: &str| mine.join(name).to_str().unwrap().to_string();

    let said = fake_at_ok(
        vault,
        "t1",
        &t(1),
        &[
            "say",
            "Here is the circuit.\n\n![The circuit, with the switch open](circuit@2x.png)\n\nThe notes are below.",
            "--attach",
            &path("circuit@2x.png"),
            "--attach",
            &path("notes.pdf"),
        ],
    );
    assert_eq!(said, "m1\n");
    let copies = vault.join(".opsimath").join("attachments").join("m1");
    assert_eq!(
        std::fs::read(copies.join("circuit@2x.png")).unwrap(),
        drawing
    );
    assert_eq!(read(&copies.join("notes.pdf")), "%PDF-1.7\n");
    let messages = messages_json(vault);
    let say = message(&messages, "m1");
    assert_eq!(say["kind"], "say");
    assert_eq!(
        say["attachments"][0],
        serde_json::json!({
            "name": "circuit@2x.png",
            "path": ".opsimath/attachments/m1/circuit@2x.png",
            "size": drawing.len(),
            "type": "image/png",
            "width": 800,
            "height": 400,
            "scale": 2,
            "sha256": sha256_of(&mine.join("circuit@2x.png")),
        }),
        "a picture drawn at twice its size shows at 400 by 200"
    );
    assert!(
        say["attachments"][1].get("width").is_none(),
        "only a picture has a size"
    );
    assert_eq!(say["attachments"][1]["type"], "application/pdf");
    assert_eq!(
        say["blocks"],
        serde_json::json!([
            {"kind": "prose", "text": "Here is the circuit.", "source": "Here is the circuit.\n\n"},
            {
                "kind": "file",
                "file": 0,
                "caption": "The circuit, with the switch open",
                "source": "![The circuit, with the switch open](circuit@2x.png)\n\n",
            },
            {"kind": "prose", "text": "The notes are below.", "source": "The notes are below."},
            {"kind": "file", "file": 1, "caption": "", "source": ""},
        ]),
        "the text places the drawing, and the notes follow the words"
    );
    assert!(
        !read(&vault.join(".opsimath/messages.jsonl")).contains("blocks"),
        "the log keeps the text as written"
    );
    assert_eq!(
        say["attachments"][1]["path"],
        ".opsimath/attachments/m1/notes.pdf"
    );

    let asked = fake_at_ok(
        vault,
        "t2",
        &t(2),
        &[
            "ask",
            "![The plot of current against time](plot.png)\n\nWhen does the current peak?",
            "--attach",
            &path("plot.png"),
        ],
    );
    assert_eq!(asked, "m2\n");
    let sent = messages_json(vault);
    let plot = &message(&sent, "m2")["attachments"][0];
    assert_eq!(plot["path"], ".opsimath/attachments/m2/plot.png");
    assert_eq!(
        (&plot["width"], &plot["height"], &plot["scale"]),
        (
            &serde_json::json!(640),
            &serde_json::json!(480),
            &serde_json::json!(1)
        )
    );
    assert_eq!(kept_copies(vault), (vec!["m1".into(), "m2".into()], 0));

    // The dean, reading the examiner's question on an appeal, finds the copy the learner saw.
    let read_by_dean = fake_at_ok(vault, "t5", &t(3), &["messages", "--session", "t2"]);
    assert!(
        read_by_dean.ends_with(
            "ask (open), 1 file\n\
             \x20   [attachment] .opsimath/attachments/m2/plot.png (image/png, 33 B)\n\
             \x20   ![The plot of current against time](plot.png)\n\
             \n\
             \x20   When does the current peak?\n"
        ),
        "{read_by_dean}"
    );
}

#[test]
fn a_sessions_files_are_refused_when_its_words_cannot_place_them() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let settings = vault.join("opsimath.toml");
    let text = read(&settings).replace("channel = true", "channel = true\nmax_attachments = 2");
    std::fs::write(&settings, text).unwrap();
    let desk = tempfile::tempdir().unwrap();
    let mine = desk.path();
    std::fs::create_dir_all(mine.join("old")).unwrap();
    std::fs::write(mine.join("plot.png"), png(640, 480)).unwrap();
    std::fs::write(mine.join("old").join("plot.png"), png(320, 240)).unwrap();
    let path = |name: &str| mine.join(name).to_str().unwrap().to_string();
    let (plot, old) = (path("plot.png"), path("old/plot.png"));

    let refusals: [(Vec<&str>, String); 7] = [
        (
            vec!["say", "", "--attach", &plot],
            "the message has files but no words; say what each file shows, and place it \
             with a line of its own such as ![what it shows](plot.png)"
                .to_string(),
        ),
        (
            vec![
                "say",
                "See ![it](plot.png) here.\n\n![The plot](graph.png)",
                "--attach",
                &plot,
            ],
            "the text places graph.png, which is not attached; attach it with --attach, or \
             take out its line"
                .to_string(),
        ),
        (
            vec!["ask", "![The plot](graph.png)\n\nWhat peaks?"],
            "the text places graph.png, which is not attached; attach it with --attach, or \
             take out its line"
                .to_string(),
        ),
        (
            vec![
                "say",
                "![One](plot.png)\n\n![Two](plot.png)",
                "--attach",
                &plot,
            ],
            "the text places plot.png twice; a file shows in one place, so take out one of \
             its lines"
                .to_string(),
        ),
        (
            vec!["say", "Two plots.", "--attach", &plot, "--attach", &old],
            "two attached files are named plot.png, so the text could not tell them apart; \
             give one another name"
                .to_string(),
        ),
        (
            vec![
                "say", "Three.", "--attach", &plot, "--attach", &plot, "--attach", &plot,
            ],
            "a message takes at most 2 attached files and this one has 3; send the rest in \
             another message, or raise max_attachments under [learner] in opsimath.toml"
                .to_string(),
        ),
        (
            vec!["say", "Gone.", "--attach", "/nowhere/gone.png"],
            "there is no file at /nowhere/gone.png; check the path and attach it again".to_string(),
        ),
    ];
    for (words, reason) in refusals {
        let refused = fake_at_refused(vault, "t1", &at_minute(1), &words);
        assert_eq!(refused, format!("error: {reason}\n"), "{words:?}");
    }
    assert!(
        messages_json(vault).is_empty(),
        "a refused message logs nothing"
    );
    assert_eq!(kept_copies(vault), (Vec::new(), 0), "and keeps no copy");

    // A placed file and a code block that shows the form are both fine.
    let shown = "```markdown\n![The plot](graph.png)\n```\n\n![The plot](plot.png)";
    fake_at_ok(
        vault,
        "t1",
        &at_minute(2),
        &["say", shown, "--attach", &plot],
    );

    // The learner's words place nothing, whatever they hold.
    let ask = asked(vault, "t1", &at_minute(3), "What peaks?");
    let output = fake_at(
        vault,
        "t4",
        &at_minute(4),
        &["reply", &ask, "![mine](graph.png)", "--attach", &plot],
    );
    assert!(output.status.success(), "{output:?}");
    let reply = messages_json(vault).pop().unwrap();
    assert_eq!(
        reply["blocks"],
        serde_json::json!([
            {"kind": "prose", "text": "![mine](graph.png)", "source": "![mine](graph.png)"},
            {"kind": "file", "file": 0, "caption": "", "source": ""},
        ])
    );
}

#[test]
fn a_session_attaches_only_files_every_surface_can_show_under_their_own_names() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let desk = tempfile::tempdir().unwrap();
    let mine = desk.path();
    let png = png(640, 480);
    let png = png.as_slice();
    let files: [(&str, &[u8]); 17] = [
        ("me@home.png", png),
        ("plot@4x.png", png),
        ("photo@2x.png", png),
        ("caf\u{e9}.png", png),
        ("cafe\u{301}.png", png),
        ("notes.txt", b"some notes\n"),
        ("photo.heic", b"\x00\x00\x00\x18ftypheic\x00\x00"),
        ("bundle.zip", b"PK\x03\x04rest"),
        ("plot.desktop", png),
        ("empty.png", b""),
        ("broken.png", b"Error: the renderer stopped\n"),
        ("my plot.png", png),
        ("PLOT.png", png),
        ("plot.png", png),
        ("tone.ogg", b"OggS\x00\x02rest"),
        ("clip.mp4", b"\x00\x00\x00\x18ftypisom\x00\x00"),
        ("notes.pdf", b"%PDF-1.7\n"),
    ];
    for (name, bytes) in files {
        std::fs::write(mine.join(name), bytes).unwrap();
    }
    let path = |name: &str| mine.join(name).to_str().unwrap().to_string();

    let refusals = [
        (
            vec!["notes.txt"],
            "notes.txt is text, which a session does not attach; put it in a fenced code \
             block in the message instead",
        ),
        (
            vec!["photo.heic"],
            "photo.heic is image/heic, a picture not every surface can draw; convert it to \
             PNG or JPEG and attach that",
        ),
        (
            vec!["bundle.zip"],
            "bundle.zip is application/zip; a session attaches only pictures (PNG, JPEG, \
             GIF, WebP), audio, video and PDF",
        ),
        (
            vec!["plot.desktop"],
            "plot.desktop is a PNG; name it with .png, so its name says what it is",
        ),
        (vec!["empty.png"], "empty.png is empty"),
        (
            vec!["broken.png"],
            "broken.png is not a PNG: it reads as text",
        ),
        (
            vec!["my plot.png"],
            "rename my plot.png to my_plot.png: a session's file name holds only ASCII \
             letters, digits, '.', '-' and '_', and may end in @2x or @3x before its \
             extension",
        ),
        (
            vec!["caf\u{e9}.png"],
            "rename caf\u{e9}.png to caf.png: a session's file name holds only ASCII \
             letters, digits, '.', '-' and '_', and may end in @2x or @3x before its \
             extension",
        ),
        (
            vec!["cafe\u{301}.png"],
            "rename cafe\u{301}.png to cafe.png: a session's file name holds only ASCII \
             letters, digits, '.', '-' and '_', and may end in @2x or @3x before its \
             extension",
        ),
        (
            vec!["me@home.png"],
            "rename me@home.png to me_home.png: a session's file name holds only ASCII \
             letters, digits, '.', '-' and '_', and may end in @2x or @3x before its \
             extension",
        ),
        (
            vec!["plot@4x.png"],
            "rename plot@4x.png to plot_4x.png: a session's file name holds only ASCII \
             letters, digits, '.', '-' and '_', and may end in @2x or @3x before its \
             extension",
        ),
        (
            vec!["plot.png", "PLOT.png"],
            "two attached files are named PLOT.png, so the text could not tell them apart; \
             give one another name",
        ),
    ];
    for (names, reason) in refusals {
        let mut words = vec!["say".to_string(), "Look at this.".to_string()];
        for name in names {
            words.push("--attach".to_string());
            words.push(path(name));
        }
        let refused = fake_at_refused(vault, "t1", &at_minute(1), &args(&words));
        assert_eq!(refused, format!("error: {reason}\n"), "{words:?}");
    }
    assert!(messages_json(vault).is_empty());
    assert_eq!(kept_copies(vault), (Vec::new(), 0));

    let said = fake_at_ok(
        vault,
        "t1",
        &at_minute(2),
        &[
            "say",
            "![The plot](plot.png)\n\nListen, watch, then read.",
            "--attach",
            &path("plot.png"),
            "--attach",
            &path("tone.ogg"),
            "--attach",
            &path("clip.mp4"),
            "--attach",
            &path("notes.pdf"),
        ],
    );
    assert_eq!(said, "m1\n");
    let types: Vec<String> = message(&messages_json(vault), "m1")["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["type"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        types,
        ["image/png", "audio/ogg", "video/mp4", "application/pdf"]
    );

    // The learner's files keep their rules.
    let ask = asked(vault, "t1", &at_minute(3), "What did you hear?");
    let output = fake_at(
        vault,
        "t4",
        &at_minute(4),
        &[
            "reply",
            &ask,
            "--attach",
            &path("my plot.png"),
            "--attach",
            &path("notes.txt"),
            "--attach",
            &path("photo@2x.png"),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let sent = messages_json(vault);
    let photo = &message(&sent, "m3")["attachments"][2];
    assert_eq!(photo["path"], ".opsimath/attachments/m3/photo_2x.png");
    assert_eq!(photo["scale"], 1, "{photo}");
}

#[test]
fn sessions_that_draw_read_how_when_they_are_about_to() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let guide = with_fake_hc(vault, "t4", &["role", "show", "drawing"]);
    assert!(guide.starts_with("# Drawing"), "{guide}");
    assert!(
        guide.contains("uv run") && guide.contains("--attach"),
        "{guide}"
    );
    assert!(!guide.contains("## Words"), "{guide}");
    let scout = with_fake_hc(vault, "t4", &["role", "show", "scout"]);
    assert!(scout.contains("opsi role show drawing"), "{scout}");
    open_channel(vault);
    for role in ["dean", "tutor", "examiner"] {
        let text = with_fake_hc(vault, "t4", &["role", "show", role]);
        assert!(text.contains("opsi role show drawing"), "{role}: {text}");
    }
    let list = with_fake_hc(vault, "t4", &["role", "list"]);
    assert!(!list.contains("drawing"), "{list}");
    let refused = fake_refused(vault, "t4", &["start", "drawing"]);
    assert!(refused.contains("no role \"drawing\""), "{refused}");
}

/// What `opsi role show <role>` prints for a session whose instructions changed since it read
/// them.
fn changed_line(role: &str) -> String {
    format!(
        "Your instructions have changed since you read them. Run `opsi role show {role}` and \
         follow what is new.\n"
    )
}

/// Runs opsi from terminal `caller` and gives its stdout and stderr, after checking it
/// succeeded.
fn both(vault: &Path, caller: &str, args: &[&str]) -> (String, String) {
    let output = fake_opsi(vault, caller, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// What opsi keeps of the instructions each session read.
fn instructions_read(vault: &Path) -> String {
    read(&vault.join(".opsimath").join("instructions.json"))
}

/// Registers t4, the live terminal named `opsi-examiner-rust-3`, as a builder for rust.
fn register_builder(vault: &Path) {
    let path = vault.join(".opsimath").join("sessions.json");
    let mut entries: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    entries.as_array_mut().unwrap().push(serde_json::json!({
        "id": "t4", "name": "opsi-examiner-rust-3", "role": "builder", "topic": "rust",
        "started": "2026-11-14T18:30:00+00:00"
    }));
    std::fs::write(path, entries.to_string()).unwrap();
}

#[test]
fn a_session_that_has_not_read_its_instructions_is_told_until_it_reads_them() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    let line = changed_line("dean");

    for _ in 0..2 {
        let (out, err) = both(vault, "t5", &["role", "claim", "dean"]);
        assert_eq!(out, "this session is the dean already\n");
        assert_eq!(err, line);
    }
    let plain = ok(
        vault,
        "2026-11-14T19:02:11+00:00",
        "x",
        &["role", "show", "dean"],
    );
    assert!(
        instructions_read(vault).is_empty(),
        "nobody registered read"
    );
    let (shown, err) = both(vault, "t5", &["role", "show", "dean"]);
    assert_eq!(shown, plain);
    assert_eq!(err, "");
    assert!(instructions_read(vault).contains("\"t5\""));
    let (out, err) = both(vault, "t5", &["role", "claim", "dean"]);
    assert_eq!(out, "this session is the dean already\n");
    assert_eq!(err, "");
}

#[test]
fn role_show_records_only_a_registered_session_reading_its_own_role() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    register_builder(vault);
    let now = "2026-11-14T19:02:11+00:00";
    let plain = |role: &str| ok(vault, now, "x", &["role", "show", role]);

    assert_eq!(
        both(vault, "t5", &["role", "show", "tutor"]).0,
        plain("tutor")
    );
    assert_eq!(
        both(vault, "t3", &["role", "show", "dean"]).0,
        plain("dean")
    );
    assert_eq!(
        both(vault, "t4", &["role", "show", "builder"]).0,
        plain("builder")
    );
    let shown = without_hc(
        vault,
        &[("HC_TERMINAL_ID", "t5")],
        &["role", "show", "dean"],
    );
    assert_eq!(shown, plain("dean"));
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = fake_command(vault, "t5", &["role", "show", "dean"])
        .env_remove("OPSI_VAULT")
        .current_dir(elsewhere.path())
        .output()
        .unwrap();
    assert!(outside.status.success(), "{outside:?}");
    assert_eq!(String::from_utf8(outside.stdout).unwrap(), plain("dean"));
    assert!(!elsewhere.path().join(".opsimath").exists());
    assert_eq!(instructions_read(vault), "", "nothing was recorded");
}

#[test]
fn a_session_is_told_when_what_role_show_prints_changes_until_it_reads_again() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    both(vault, "t5", &["role", "show", "dean"]);
    both(vault, "t1", &["role", "show", "tutor"]);
    let lesson = ["record", "rust", "r1.1", "lesson"];
    assert_eq!(both(vault, "t1", &lesson).1, "");
    let (before, err) = both(vault, "t5", &["role", "claim", "dean"]);
    assert_eq!(err, "");

    // The learner channel adds to what role show prints for the dean, tutor and examiner.
    open_channel(vault);
    let (after, err) = both(vault, "t5", &["role", "claim", "dean"]);
    assert_eq!(after, before, "stdout is the same");
    assert_eq!(err, changed_line("dean"));
    assert!(
        both(vault, "t1", &lesson)
            .1
            .ends_with(&changed_line("tutor"))
    );

    both(vault, "t5", &["role", "show", "dean"]);
    assert_eq!(both(vault, "t5", &["role", "claim", "dean"]).1, "");
    assert!(
        both(vault, "t1", &lesson)
            .1
            .ends_with(&changed_line("tutor"))
    );
    both(vault, "t1", &["role", "show", "tutor"]);
    assert_eq!(both(vault, "t1", &lesson).1, "");
}

#[test]
fn the_line_leaves_stdout_alone_and_comes_only_after_a_command_that_succeeded() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    fake_world(vault);
    register_builder(vault);
    let graph = vault.join("rust").join("graph.toml");
    std::fs::write(&graph, read(&graph).replace("exit 3", "true")).unwrap();
    std::fs::create_dir_all(vault.join("rust").join("labs").join("r1.4")).unwrap();
    let check = ["check", "rust", "r1.4", "--no-record", "--json"];
    let (unread, err) = both(vault, "t1", &check);
    assert_eq!(err, changed_line("tutor"));

    let ended = fake_opsi(vault, "t5", &["end"]);
    assert!(!ended.status.success());
    let err = String::from_utf8(ended.stderr).unwrap();
    assert!(err.starts_with("error: only a builder or scout"), "{err}");
    assert!(!err.contains("instructions"), "{err}");

    let builder = note(
        vault,
        Some("t4"),
        &[],
        &["session", "rust", "--name", "r1"],
        "Built the r1 labs.\n",
    );
    assert!(builder.status.success(), "{builder:?}");
    assert_eq!(String::from_utf8(builder.stderr).unwrap(), "");

    both(vault, "t1", &["role", "show", "tutor"]);
    let (read_first, err) = both(vault, "t1", &check);
    assert_eq!(read_first, unread);
    assert_eq!(err, "");
}

#[test]
fn reading_instructions_leaves_the_conversation_and_the_learners_tell_working() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let t = at_minute;
    fake_at_ok(vault, "t5", &t(1), &["role", "show", "dean"]);
    assert_eq!(
        fake_at_ok(vault, "t5", &t(2), &["say", "Let us plan rust."]),
        "m1\n"
    );
    assert_eq!(
        fake_at_ok(vault, "t5", &t(3), &["messages", "--previous"]),
        "This session takes over from no earlier session.\n"
    );
    assert_eq!(
        fake_at_ok(vault, "t4", &t(4), &["tell", "t5", "Hi."]),
        "delivered\n"
    );
    let registry = read(&vault.join(".opsimath").join("sessions.json"));
    assert!(!registry.contains("hash"), "{registry}");
}

/// The start of a PNG of this size: its signature and its header chunk.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

#[test]
fn a_sessions_picture_is_a_raster_that_fits_a_texture() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let desk = tempfile::tempdir().unwrap();
    let mine = desk.path();
    let files: [(&str, Vec<u8>); 7] = [
        (
            "circuit.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0h4"/></svg>"#.to_vec(),
        ),
        (
            "named.png",
            br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0h4"/></svg>"#.to_vec(),
        ),
        ("wide.png", png(5000, 10)),
        ("header.png", b"\x89PNG\r\n\x1a\nno header".to_vec()),
        ("flat.png", png(640, 0)),
        ("plot@2x.png", png(4096, 4096)),
        (
            "diagram@2x.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#.to_vec(),
        ),
    ];
    for (name, bytes) in &files {
        std::fs::write(mine.join(name), bytes).unwrap();
    }
    let path = |name: &str| mine.join(name).to_str().unwrap().to_string();
    let refusals = [
        (
            "circuit.svg",
            "circuit.svg is an SVG, which no surface draws; render it as a PNG at twice the \
             size, named circuit@2x.png, and attach that",
        ),
        (
            "diagram@2x.svg",
            "diagram@2x.svg is an SVG, which no surface draws; render it as a PNG at twice \
             the size, named diagram@2x.png, and attach that",
        ),
        ("named.png", "named.png is not a PNG: it reads as text"),
        (
            "wide.png",
            "wide.png is 5000 by 10 pixels, over 4096 on a side; scale it down and attach it \
             again",
        ),
        (
            "header.png",
            "header.png is not a PNG: its header gives no picture size",
        ),
        (
            "flat.png",
            "flat.png is not a PNG: its header gives no picture size",
        ),
    ];
    for (name, reason) in refusals {
        let refused = fake_at_refused(
            vault,
            "t1",
            &at_minute(1),
            &["say", "Look at this.", "--attach", &path(name)],
        );
        assert_eq!(refused, format!("error: {reason}\n"), "{name}");
    }
    assert_eq!(kept_copies(vault), (Vec::new(), 0));
    fake_at_ok(
        vault,
        "t1",
        &at_minute(2),
        &[
            "say",
            "![A square plot](plot@2x.png)",
            "--attach",
            &path("plot@2x.png"),
        ],
    );
    let sent = messages_json(vault);
    let plot = &message(&sent, "m1")["attachments"][0];
    assert_eq!(plot["scale"], 2, "{plot}");
}

/// A GIF of `frames` frames of this size, each a 2 by 2 block of one colour drawn after a
/// graphic control extension.
fn gif(width: u16, height: u16, frames: usize) -> Vec<u8> {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
    bytes.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
    for _ in 0..frames {
        bytes.extend_from_slice(&[0x21, 0xf9, 0x04, 0x04, 0x05, 0x00, 0x00, 0x00]);
        bytes.extend_from_slice(&[0x2c, 0, 0, 0, 0, 2, 0, 2, 0, 0]);
        bytes.extend_from_slice(&[0x02, 0x02, 0x84, 0x51, 0x00]);
    }
    bytes.push(0x3b);
    bytes
}

/// An animated WebP of `frames` frames on a canvas of this size, each a lossless picture
/// two by two pixels in its corner.
fn animated_webp(width: u32, height: u32, frames: usize) -> Vec<u8> {
    let mut chunks = b"VP8X\x0a\x00\x00\x00\x02\x00\x00\x00".to_vec();
    chunks.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    chunks.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    chunks.extend_from_slice(b"ANIM\x06\x00\x00\x00\xff\xff\xff\xff\x00\x00");
    for _ in 0..frames {
        chunks.extend_from_slice(b"ANMF\x50\x00\x00\x00");
        chunks.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 100, 0, 0, 0]);
        chunks.extend_from_slice(b"VP8L\x38\x00\x00\x00");
        chunks.extend_from_slice(
            b"\x2f\x01\x40\x00\x10\xcd\x55\x20\x22\x02\x1e\x88\x04\x00\x00\x00\x00\x80\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x80\x05\x00\x00\x44\x44\x1e",
        );
    }
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&(chunks.len() as u32 + 4).to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(&chunks);
    bytes
}

#[test]
fn a_sessions_animated_picture_fits_in_memory_once_every_frame_is_decoded() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let desk = tempfile::tempdir().unwrap();
    let mine = desk.path();
    let files: [(&str, Vec<u8>); 5] = [
        ("long@2x.gif", gif(1000, 1000, 17)),
        ("long@2x.webp", animated_webp(1000, 1000, 17)),
        ("wave@2x.gif", gif(1000, 1000, 16)),
        ("wave@2x.webp", animated_webp(800, 500, 40)),
        ("still.gif", gif(4096, 4096, 1)),
    ];
    for (name, bytes) in &files {
        std::fs::write(mine.join(name), bytes).unwrap();
    }
    let path = |name: &str| mine.join(name).to_str().unwrap().to_string();
    for name in ["long@2x.gif", "long@2x.webp"] {
        let refused = fake_at_refused(
            vault,
            "t1",
            &at_minute(1),
            &["say", "Look at this.", "--attach", &path(name)],
        );
        assert_eq!(
            refused,
            format!(
                "error: {name} has 17 frames of 1000 by 1000 pixels, 17,000,000 pixels in \
                 all, over 16,000,000; make it shorter or smaller and attach it again\n"
            )
        );
    }
    assert_eq!(kept_copies(vault), (Vec::new(), 0));
    fake_at_ok(
        vault,
        "t1",
        &at_minute(2),
        &[
            "say",
            "![A wave](wave@2x.gif)\n\n![The same wave](wave@2x.webp)\n\n![A still](still.gif)",
            "--attach",
            &path("wave@2x.gif"),
            "--attach",
            &path("wave@2x.webp"),
            "--attach",
            &path("still.gif"),
        ],
    );
    let sent = messages_json(vault);
    let files = &message(&sent, "m1")["attachments"];
    let sizes: Vec<_> = (0..3)
        .map(|at| {
            let file = &files[at];
            (
                file["width"].clone(),
                file["height"].clone(),
                file.get("frames").cloned(),
            )
        })
        .collect();
    assert_eq!(
        sizes,
        [
            (1000.into(), 1000.into(), Some(16.into())),
            (800.into(), 500.into(), Some(40.into())),
            (4096.into(), 4096.into(), None),
        ]
    );
}

#[test]
fn a_sessions_gif_with_a_block_no_decoder_reads_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    let desk = tempfile::tempdir().unwrap();
    let mut stray = gif(2, 2, 1);
    stray.pop();
    stray.push(0x00);
    let path = desk.path().join("dot.gif");
    std::fs::write(&path, &stray).unwrap();
    let refused = fake_at_refused(
        vault,
        "t1",
        &at_minute(1),
        &["say", "Look.", "--attach", path.to_str().unwrap()],
    );
    assert_eq!(
        refused,
        "error: dot.gif is not a GIF: it reads as bytes of no type opsi knows\n"
    );
    assert_eq!(kept_copies(vault), (Vec::new(), 0));
}

#[test]
fn a_sessions_message_keeps_the_indentation_of_its_first_line() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    channel_world(vault);
    fake_at_ok(
        vault,
        "t1",
        &at_minute(1),
        &["say", "\n    let x = 1;\n\nThat binds x.\n"],
    );
    let say = message(&messages_json(vault), "m1").clone();
    assert_eq!(say["text"], "    let x = 1;\n\nThat binds x.");
    assert_eq!(say["blocks"][0]["kind"], "code");
    assert_eq!(say["blocks"][0]["text"], "let x = 1;");
}

/// The fake world with t1 a tutor of rust/`node` begun at `started`, t2 an examiner and t5
/// the dean, both of that lesson too, and `earlier` tutor runs of the lesson, each an id,
/// a start and a close.
fn lesson_world(vault: &Path, node: &str, started: &str, earlier: &[(&str, &str, &str)]) {
    fake_world(vault);
    let registry = serde_json::json!([
        {"id": "t1", "name": "opsi-tutor-rust", "role": "tutor", "topic": "rust", "node": node, "started": started},
        {"id": "t2", "name": "opsi-examiner-rust", "role": "examiner", "topic": "rust", "node": node, "started": started},
        {"id": "t5", "name": "opsi-dean", "role": "dean", "topic": "rust", "node": node, "started": started},
    ]);
    let opsimath = vault.join(".opsimath");
    std::fs::write(opsimath.join("sessions.json"), registry.to_string()).unwrap();
    let mut runs = Vec::new();
    for (id, started, closed) in earlier {
        runs.push(serde_json::json!({
            "id": id, "name": "opsi-tutor-rust", "role": "tutor", "topic": "rust",
            "node": node, "started": started, "closed": closed,
        }));
    }
    std::fs::write(
        opsimath.join("runs.json"),
        serde_json::json!(runs).to_string(),
    )
    .unwrap();
}

/// Registers one more tutor of rust/`node`, open since `started`.
fn register_tutor(vault: &Path, id: &str, node: &str, started: &str) {
    let path = vault.join(".opsimath").join("sessions.json");
    let mut registry: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    registry.as_array_mut().unwrap().push(serde_json::json!({
        "id": id, "name": format!("opsi-tutor-{id}"), "role": "tutor", "topic": "rust",
        "node": node, "started": started,
    }));
    std::fs::write(path, registry.to_string()).unwrap();
}

/// Appends a record an earlier tutor run `session`, begun at `run`, made of rust/r1.1. A
/// practice is an assisted pass, which leaves the lesson unfinished.
fn earlier_record(vault: &Path, session: &str, run: &str, ts: &str, kind: &str) {
    let mut record = serde_json::json!({
        "ts": ts, "node": "r1.1", "kind": kind, "grader": "tutor", "session": session,
        "role": "tutor", "run": run,
    });
    if kind == "practice" {
        record["grade"] = "good".into();
        record["assisted"] = true.into();
        record["question"] = ts.into();
    }
    append_line(&vault.join("rust").join("log.jsonl"), &record);
}

fn append_line(path: &Path, line: &serde_json::Value) {
    let text = read(path) + &line.to_string() + "\n";
    std::fs::write(path, text).unwrap();
}

/// A message of tutor `session` about rust/r1.1, of the run begun at `run` when given.
fn tutor_message(id: &str, ts: &str, session: &str, run: Option<&str>) -> serde_json::Value {
    let mut message = serde_json::json!({
        "id": id, "ts": ts, "session": session, "role": "tutor", "topic": "rust",
        "node": "r1.1", "kind": "say", "text": "Look.",
    });
    if let Some(run) = run {
        message["run"] = run.into();
    }
    message
}

fn add_message(vault: &Path, message: &serde_json::Value) {
    append_line(&vault.join(".opsimath").join("messages.jsonl"), message);
}

/// What opsi told the tutor about its lesson's time and misses, after checking that stdout
/// holds only the command's own output.
fn told(output: &Output) -> Vec<String> {
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    assert!(
        !stdout.contains("Lesson time") && !stdout.contains("Misses"),
        "{stdout}"
    );
    String::from_utf8(output.stderr.clone())
        .unwrap()
        .lines()
        .filter(|line| line.starts_with("Lesson time") || line.starts_with("Misses"))
        .map(str::to_string)
        .collect()
}

/// What a command of t1 at `now` told it, after checking that it succeeded and printed its
/// one outcome line.
fn tutor_told(vault: &Path, now: &str, args: &[&str]) -> Vec<String> {
    let output = fake_at(vault, "t1", now, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    assert!(stdout.starts_with("rust/"), "{stdout}");
    told(&output)
}

fn practice<'a>(node: &'a str, grade: &'a str, question: &'a str) -> [&'a str; 7] {
    [
        "record",
        "rust",
        node,
        "practice",
        grade,
        "--question",
        question,
    ]
}

/// An assisted pass, which leaves the lesson unfinished however many come.
fn helped<'a>(node: &'a str, question: &'a str) -> [&'a str; 8] {
    [
        "record",
        "rust",
        node,
        "practice",
        "pass",
        "--assisted",
        "--question",
        question,
    ]
}

/// The lesson rust/r1.1 in `today` at `now`: its agenda item in `--json`, and its line in
/// the text.
fn today_lesson(vault: &Path, now: &str) -> (serde_json::Value, String) {
    let json: serde_json::Value =
        serde_json::from_str(&ok(vault, now, "plan", &["today", "--json"])).unwrap();
    let item = json["agenda"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| {
            step["kind"] == "lesson" && step["nodes"][0] == "rust/r1.1" && step["status"] != "done"
        })
        .unwrap()
        .clone();
    let text = ok(vault, now, "plan", &["today"]);
    let line = text
        .lines()
        .find(|line| line.contains("Moves and copies") && line.contains("min"))
        .unwrap()
        .to_string();
    (item, line)
}

#[test]
fn a_tutor_hears_the_lessons_time_each_time_it_reaches_the_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    let lesson = ["record", "rust", "r1.1", "lesson"];
    assert!(tutor_told(vault, &at("20:00"), &lesson).is_empty());
    let (item, line) = today_lesson(vault, &at("20:05"));
    assert_eq!(item.get("spent_minutes"), None, "{item}");
    assert_eq!(item["minutes"], 30);
    assert_eq!(item.get("estimate_minutes"), None, "{item}");
    assert!(line.ends_with("  30 min, started"), "{line}");

    assert!(tutor_told(vault, &at("20:10"), &practice("r1.1", "pass", "q1")).is_empty());
    let (item, line) = today_lesson(vault, &at("20:12"));
    assert_eq!(item["spent_minutes"], 10, "{item}");
    assert_eq!(item["minutes"], 30);
    assert_eq!(item.get("estimate_minutes"), None, "{item}");
    assert!(
        line.ends_with("  30 min planned; 10 min so far, started"),
        "{line}"
    );

    assert!(tutor_told(vault, &at("20:25"), &practice("r1.1", "pass", "q2")).is_empty());
    let (item, line) = today_lesson(vault, &at("20:27"));
    assert_eq!(item["spent_minutes"], 25, "{item}");
    assert_eq!(item["minutes"], 30);
    assert!(
        line.ends_with("  30 min planned; 25 min so far, started"),
        "{line}"
    );

    assert_eq!(
        tutor_told(vault, &at("20:30"), &helped("r1.1", "q3")),
        ["Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 20:30."]
    );
    let (item, line) = today_lesson(vault, &at("20:35"));
    assert_eq!(item["spent_minutes"], 30, "{item}");
    assert_eq!(item["minutes"], 30);
    assert!(
        line.ends_with("  30 min planned; 30 min so far, started"),
        "{line}"
    );

    assert_eq!(
        tutor_told(vault, &at("20:38"), &helped("r1.1", "q4")),
        ["Lesson time today: about 38 min over 1 sitting; estimate 30 min. Local time 20:38."]
    );
    let (item, line) = today_lesson(vault, &at("20:40"));
    assert_eq!(item["spent_minutes"], 38, "{item}");
    assert_eq!(item["minutes"], 30);
    assert!(
        line.ends_with("  30 min planned; 38 min so far, started"),
        "{line}"
    );
}

#[test]
fn a_long_lesson_is_told_its_time_from_45_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let graph = GRAPH.replacen(
        "title = \"Moves and copies\"\n",
        "title = \"Moves and copies\"\nminutes = 60\n",
        1,
    );
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.1", "lesson"]);
    assert!(tutor_told(vault, &at("20:15"), &helped("r1.1", "q1")).is_empty());
    assert!(tutor_told(vault, &at("20:30"), &helped("r1.1", "q2")).is_empty());
    assert!(tutor_told(vault, &at("20:44"), &helped("r1.1", "q3")).is_empty());
    assert_eq!(
        tutor_told(vault, &at("20:45"), &helped("r1.1", "q4")),
        ["Lesson time today: about 45 min over 1 sitting; estimate 60 min. Local time 20:45."]
    );
}

#[test]
fn a_gap_of_an_hour_counts_fifteen_minutes_and_a_longer_break_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.1", "lesson"]);
    tutor_told(vault, &at("20:10"), &helped("r1.1", "q1"));
    assert!(tutor_told(vault, &at("21:10"), &helped("r1.1", "q2")).is_empty());
    assert!(tutor_told(vault, &at("23:10"), &helped("r1.1", "q3")).is_empty());
    assert_eq!(
        tutor_told(vault, &at("23:15"), &helped("r1.1", "q4")),
        ["Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 23:15."]
    );
    let (item, _) = today_lesson(vault, &at("23:20"));
    assert_eq!(item["spent_minutes"], 30, "{item}");
}

#[test]
fn a_study_day_runs_past_midnight_to_four() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T23:30:00+00:00", &[]);
    tutor_told(
        vault,
        "2026-11-14T23:30:00+00:00",
        &["record", "rust", "r1.1", "lesson"],
    );
    tutor_told(
        vault,
        "2026-11-14T23:45:00+00:00",
        &practice("r1.1", "pass", "q1"),
    );
    assert_eq!(
        tutor_told(
            vault,
            "2026-11-15T00:00:00+00:00",
            &practice("r1.1", "pass", "q2")
        ),
        ["Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 00:00."]
    );

    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-15T03:20:00+00:00", "2026-11-15T03:50:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T04:10:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, "2026-11-15T03:30:00+00:00", "lesson");
    earlier_record(vault, "t7", run, "2026-11-15T03:45:00+00:00", "practice");
    let at = |time: &str| format!("2026-11-15T{time}:00+00:00");
    assert!(tutor_told(vault, &at("04:10"), &["record", "rust", "r1.1", "lesson"]).is_empty());
    assert!(tutor_told(vault, &at("04:25"), &practice("r1.1", "pass", "q1")).is_empty());
    assert_eq!(
        tutor_told(vault, &at("04:40"), &practice("r1.1", "pass", "q2")),
        ["Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 04:40."]
    );
}

#[test]
fn a_sitting_across_four_counts_today_only_what_ended_after_four() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-15T03:30:00+00:00", &[]);
    let at = |time: &str| format!("2026-11-15T{time}:00+00:00");
    tutor_told(vault, &at("03:30"), &["record", "rust", "r1.1", "lesson"]);
    tutor_told(vault, &at("03:45"), &helped("r1.1", "q1"));
    assert!(tutor_told(vault, &at("04:00"), &helped("r1.1", "q2")).is_empty());
    assert_eq!(
        tutor_told(vault, &at("04:15"), &helped("r1.1", "q3")),
        ["Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 04:15."]
    );
}

#[test]
fn a_tutor_left_open_overnight_adds_nothing_to_what_the_lesson_took() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.1", "lesson"]);
    tutor_told(vault, &at("20:10"), &helped("r1.1", "q1"));
    tutor_told(vault, &at("20:20"), &helped("r1.1", "q2"));

    let (item, line) = today_lesson(vault, "2026-11-15T09:00:00+00:00");
    assert_eq!(item["spent_minutes"], 20, "{item}");
    assert_eq!(item["minutes"], 15);
    assert!(
        line.ends_with("  30 min planned; 20 min so far; 15 min kept for today"),
        "{line}"
    );

    let morning = |time: &str| format!("2026-11-15T{time}:00+00:00");
    assert!(tutor_told(vault, &morning("09:00"), &helped("r1.1", "q3")).is_empty());
    assert!(tutor_told(vault, &morning("09:15"), &helped("r1.1", "q4")).is_empty());
    assert_eq!(
        tutor_told(vault, &morning("09:30"), &helped("r1.1", "q5")),
        ["Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 09:30."]
    );
}

#[test]
fn a_tutor_that_takes_over_hears_what_the_lesson_has_taken() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T23:00:00+00:00", "2026-11-14T23:15:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T00:10:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, "2026-11-14T23:00:00+00:00", "lesson");
    let at = |time: &str| format!("2026-11-15T{time}:00+00:00");
    assert_eq!(
        tutor_told(vault, &at("00:12"), &["record", "rust", "r1.1", "lesson"]),
        [
            "Lesson time today: about 17 min over 2 sittings, 2 min in this one; estimate 30 min. Local time 00:12."
        ]
    );
    assert_eq!(
        tutor_told(vault, &at("00:20"), &practice("r1.1", "pass", "q1")),
        [
            "Lesson time today: about 25 min over 2 sittings, 10 min in this one; estimate 30 min. Local time 00:20."
        ]
    );
    assert_eq!(
        tutor_told(vault, &at("00:25"), &practice("r1.1", "pass", "q2")),
        [
            "Lesson time today: about 30 min over 2 sittings, 15 min in this one; estimate 30 min. Local time 00:25."
        ]
    );
}

#[test]
fn a_later_sitting_hears_its_own_time_on_every_record_under_the_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T20:00:00+00:00", "2026-11-14T20:10:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-14T20:30:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, run, "lesson");
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:32"), &["record", "rust", "r1.1", "lesson"]);
    assert_eq!(
        tutor_told(vault, &at("20:35"), &helped("r1.1", "q1")),
        [
            "Lesson time today: about 15 min over 2 sittings, 5 min in this one; estimate 30 min. Local time 20:35."
        ]
    );
    assert_eq!(
        tutor_told(
            vault,
            &at("20:40"),
            &["record", "rust", "r1.1", "lab", "pass", "--assisted"]
        ),
        [
            "Lesson time today: about 20 min over 2 sittings, 10 min in this one; estimate 30 min. Local time 20:40."
        ]
    );
}

#[test]
fn a_sitting_with_no_time_to_measure_adds_nothing_to_the_days_time() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T10:00:00+00:00", "2026-11-14T11:05:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-14T11:10:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, "2026-11-14T10:00:45+00:00", "lesson");
    assert_eq!(
        tutor_told(
            vault,
            "2026-11-14T11:10:05+00:00",
            &["record", "rust", "r1.1", "lesson"]
        ),
        [
            "Lesson time today: about 0 min over 2 sittings, 1 of them with no time to measure, \
             0 min in this one; estimate 30 min. Local time 11:10."
        ]
    );
}

#[test]
fn an_open_sitting_of_under_a_minute_counts_nothing_yet() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    tutor_told(
        vault,
        "2026-11-14T20:00:40+00:00",
        &["record", "rust", "r1.1", "lesson"],
    );
    for now in ["2026-11-14T20:20:00+00:00", "2026-11-15T09:00:00+00:00"] {
        let (item, line) = today_lesson(vault, now);
        assert_eq!(item.get("spent_minutes"), None, "{item}");
        assert_eq!(item.get("unmeasured_sittings"), None, "{item}");
        assert_eq!(item["minutes"], 30, "{item}");
        assert!(
            !line.contains("so far") && !line.contains("measured"),
            "{line}"
        );
    }
}

/// What t1, started at 09:00 the morning after t7 taught rust/r1.1 from 20:00 to 20:20,
/// hears on its lesson record, with t7 closed at `closed`.
fn morning_after(closed: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let run = "2026-11-14T20:00:00+00:00";
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T09:00:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, run, "lesson");
    for time in ["20:10", "20:20"] {
        let ts = format!("2026-11-14T{time}:00+00:00");
        earlier_record(vault, "t7", run, &ts, "practice");
    }
    tutor_told(
        vault,
        "2026-11-15T09:01:00+00:00",
        &["record", "rust", "r1.1", "lesson"],
    )
}

#[test]
fn a_run_closed_this_morning_after_working_yesterday_is_no_sitting_today() {
    assert!(morning_after("2026-11-14T20:20:00+00:00").is_empty());
    assert!(morning_after("2026-11-15T09:00:00+00:00").is_empty());
}

#[test]
fn a_run_that_worked_before_four_and_closed_after_is_none_of_the_new_days() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-15T03:20:00+00:00", "2026-11-15T04:05:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T10:00:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, "2026-11-15T03:30:00+00:00", "lesson");
    earlier_record(vault, "t7", run, "2026-11-15T03:50:00+00:00", "practice");
    assert!(
        tutor_told(
            vault,
            "2026-11-15T10:00:00+00:00",
            &["record", "rust", "r1.1", "lesson"]
        )
        .is_empty()
    );
}

#[test]
fn a_tutor_left_idle_and_closed_later_adds_nothing_for_the_wait() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T10:00:00+00:00", "2026-11-14T10:55:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-14T10:58:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, run, "lesson");
    earlier_record(vault, "t7", run, "2026-11-14T10:15:00+00:00", "practice");
    let (item, _) = today_lesson(vault, "2026-11-14T10:57:00+00:00");
    assert_eq!(item["spent_minutes"], 15, "{item}");
    assert_eq!(
        tutor_told(
            vault,
            "2026-11-14T11:00:00+00:00",
            &["record", "rust", "r1.1", "lesson"]
        ),
        [
            "Lesson time today: about 17 min over 2 sittings, 2 min in this one; estimate 30 min. \
             Local time 11:00."
        ]
    );
}

#[test]
fn a_sitting_of_under_a_minute_is_one_with_no_time_to_measure() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T10:00:00+00:00", "2026-11-14T11:05:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-14T11:10:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, "2026-11-14T10:00:10+00:00", "lesson");
    assert_eq!(
        tutor_told(
            vault,
            "2026-11-14T11:12:00+00:00",
            &["record", "rust", "r1.1", "lesson"]
        ),
        [
            "Lesson time today: about 2 min over 2 sittings, 1 of them with no time to measure, \
             2 min in this one; estimate 30 min. Local time 11:12."
        ]
    );
}

#[test]
fn a_sitting_with_nothing_to_measure_is_said_to_have_none() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let run = "2026-11-14T23:00:00+00:00";
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T00:10:00+00:00",
        &[("t7", run, run)],
    );
    earlier_record(vault, "t7", run, run, "lesson");
    assert_eq!(
        tutor_told(
            vault,
            "2026-11-15T00:12:00+00:00",
            &["record", "rust", "r1.1", "lesson"]
        ),
        [
            "Lesson time today: about 2 min over 2 sittings, 1 of them with no time to measure, \
             2 min in this one; estimate 30 min. Local time 00:12."
        ]
    );
}

#[test]
fn a_lesson_of_two_sittings_past_midnight_shows_its_time_in_today() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T23:00:00+00:00", "2026-11-14T23:35:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T00:12:00+00:00",
        &[("t7", run, closed)],
    );
    earlier_record(vault, "t7", run, "2026-11-14T23:00:00+00:00", "lesson");
    for time in ["23:15", "23:30", "23:35"] {
        earlier_record(
            vault,
            "t7",
            run,
            &format!("2026-11-14T{time}:00+00:00"),
            "practice",
        );
    }
    let at = |time: &str| format!("2026-11-15T{time}:00+00:00");
    assert_eq!(
        tutor_told(vault, &at("00:12"), &["record", "rust", "r1.1", "lesson"]),
        [
            "Lesson time today: about 35 min over 2 sittings, 0 min in this one; estimate 30 min. Local time 00:12."
        ]
    );
    tutor_told(vault, &at("00:27"), &helped("r1.1", "q1"));
    tutor_told(vault, &at("00:42"), &helped("r1.1", "q2"));
    assert_eq!(
        tutor_told(vault, &at("00:54"), &practice("r1.1", "fail", "q3")),
        [
            "Lesson time today: about 77 min over 2 sittings, 42 min in this one; estimate 30 min. Local time 00:54."
        ]
    );

    let (item, line) = today_lesson(vault, &at("00:56"));
    assert_eq!(item["spent_minutes"], 77, "{item}");
    assert_eq!(item["minutes"], 15);
    assert_eq!(item["estimate_minutes"], 30);
    assert!(
        line.ends_with("  30 min planned; 1 h 17 so far; 15 min kept for today, started"),
        "{line}"
    );
}

#[test]
fn a_short_lesson_reserves_no_more_than_its_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let graph = GRAPH.replacen(
        "title = \"Moves and copies\"\n",
        "title = \"Moves and copies\"\nminutes = 10\n",
        1,
    );
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.1", "lesson"]);
    tutor_told(vault, &at("20:12"), &helped("r1.1", "q1"));
    let (item, line) = today_lesson(vault, &at("20:15"));
    assert_eq!(item["spent_minutes"], 12, "{item}");
    assert_eq!(item["minutes"], 10);
    assert_eq!(item.get("estimate_minutes"), None, "{item}");
    assert!(
        line.ends_with("  10 min planned; 12 min so far, started"),
        "{line}"
    );
}

#[test]
fn a_lesson_taught_outside_any_session_host_reserves_its_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    let at = |minute: u32| format!("2026-11-14T20:{minute:02}:00+00:00");
    role_ok(
        vault,
        &at(0),
        "tutor-1",
        "tutor",
        &["record", "rust", "r1.1", "lesson"],
    );
    role_ok(vault, &at(25), "tutor-1", "tutor", &helped("r1.1", "q1"));
    let (item, line) = today_lesson(vault, &at(30));
    assert_eq!(item.get("spent_minutes"), None, "{item}");
    assert_eq!(item["minutes"], 30);
    assert_eq!(item.get("estimate_minutes"), None, "{item}");
    assert!(line.ends_with("  30 min, started"), "{line}");
}

/// A vault where t1 tutors rust/r1.2, estimated at 45 minutes, from `started`, and r1.1
/// reached level 3 on 13 November, so its exam is due from the 14th.
fn exam_world(vault: &Path, started: &str) {
    lesson_world(vault, "r1.2", started, &[]);
    let graph = GRAPH.replacen(
        "title = \"Borrowing\"\n",
        "title = \"Borrowing\"\nminutes = 45\n",
        1,
    );
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
    let log = vault.join("rust").join("log.jsonl");
    let earlier = |time: &str, kind: &str, question: Option<&str>| {
        let mut record = serde_json::json!({
            "ts": format!("2026-11-13T{time}:00+00:00"), "node": "r1.1", "kind": kind,
            "grader": "tutor", "session": "tutor-0", "role": "tutor",
        });
        if let Some(question) = question {
            record["grade"] = "good".into();
            record["question"] = question.into();
        }
        append_line(&log, &record);
    };
    earlier("09:00", "lesson", None);
    for (time, question) in [("09:10", "a1"), ("09:20", "a2"), ("09:30", "a3")] {
        earlier(time, "practice", Some(question));
    }
}

/// `opsi today --json` at `now` with these extra arguments.
fn today_json(vault: &Path, now: &str, args: &[&str]) -> serde_json::Value {
    let mut all = vec!["today", "--json"];
    all.extend_from_slice(args);
    serde_json::from_str(&ok(vault, now, "plan", &all)).unwrap()
}

/// The agenda item of `kind` for `node` in `today`, done or not as `done` says.
fn agenda_item(today: &serde_json::Value, kind: &str, node: &str, done: bool) -> serde_json::Value {
    today["agenda"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| {
            step["kind"] == kind && step["nodes"][0] == node && (step["status"] == "done") == done
        })
        .unwrap_or_else(|| panic!("no {kind} {node} in {today}"))
        .clone()
}

/// Three unassisted passes of rust/`node` by t1 at these times, which finish the lesson.
fn finish(vault: &Path, node: &str, times: [&str; 3]) {
    for (time, question) in times.into_iter().zip(["f1", "f2", "f3"]) {
        tutor_told(vault, time, &practice(node, "pass", question));
    }
}

#[test]
fn a_lesson_begun_today_keeps_its_whole_estimate_and_finishing_it_moves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    exam_world(vault, "2026-11-14T20:00:00+00:00");
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.2", "lesson"]);
    tutor_told(vault, &at("20:15"), &helped("r1.2", "q1"));
    tutor_told(vault, &at("20:30"), &helped("r1.2", "q2"));

    let today = today_json(vault, &at("20:35"), &["--minutes", "45"]);
    let lesson = agenda_item(&today, "lesson", "rust/r1.2", false);
    assert_eq!(lesson["minutes"], 45, "{lesson}");
    assert_eq!(lesson.get("estimate_minutes"), None, "{lesson}");
    assert_eq!(lesson["spent_minutes"], 30, "{lesson}");
    assert_eq!(
        agenda_item(&today, "gate", "rust/r1.1", false)["status"],
        "beyond"
    );
    let text = ok(vault, &at("20:35"), "plan", &["today"]);
    assert!(text.starts_with("Today: 45 minutes\n"), "{text}");
    assert!(
        text.contains("Borrowing  45 min planned; 30 min so far, started"),
        "{text}"
    );

    finish(vault, "r1.2", [&at("20:38"), &at("20:41"), &at("20:44")]);
    let today = today_json(vault, &at("20:45"), &[]);
    assert_eq!(today["minutes_done"], 45, "{today}");
    let done = agenda_item(&today, "lesson", "rust/r1.2", true);
    assert_eq!(done["minutes"], 45, "{done}");
    assert_eq!(done.get("estimate_minutes"), None, "{done}");
    assert_eq!(
        agenda_item(&today, "gate", "rust/r1.1", false)["status"],
        "beyond"
    );
}

#[test]
fn a_lesson_begun_on_an_earlier_day_is_charged_what_was_left_when_the_day_began() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    exam_world(vault, "2026-11-14T20:00:00+00:00");
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.2", "lesson"]);
    tutor_told(vault, &at("20:15"), &helped("r1.2", "q1"));
    tutor_told(vault, &at("20:30"), &helped("r1.2", "q2"));

    let morning = |time: &str| format!("2026-11-15T{time}:00+00:00");
    let today = today_json(vault, &morning("09:00"), &["--minutes", "45"]);
    let lesson = agenda_item(&today, "lesson", "rust/r1.2", false);
    assert_eq!(lesson["minutes"], 15, "{lesson}");
    assert_eq!(lesson["estimate_minutes"], 45, "{lesson}");
    assert_eq!(
        agenda_item(&today, "gate", "rust/r1.1", false)["status"],
        "today"
    );
    let text = ok(vault, &morning("09:00"), "plan", &["today"]);
    assert!(
        text.contains("Borrowing  about 15 min left; 30 min so far\n"),
        "{text}"
    );

    finish(
        vault,
        "r1.2",
        [&morning("09:02"), &morning("09:05"), &morning("09:08")],
    );
    let today = today_json(vault, &morning("09:09"), &[]);
    assert_eq!(today["minutes_done"], 15, "{today}");
    let done = agenda_item(&today, "lesson", "rust/r1.2", true);
    assert_eq!(done["minutes"], 15, "{done}");
    assert_eq!(done["estimate_minutes"], 45, "{done}");
    assert_eq!(
        agenda_item(&today, "lesson", "rust/r1.3", false)["status"],
        "today"
    );
    assert_eq!(
        agenda_item(&today, "gate", "rust/r1.1", false)["status"],
        "beyond"
    );
}

#[test]
fn a_narrowed_lesson_that_ran_over_is_charged_what_the_day_kept_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T20:00:00+00:00", "2026-11-14T22:05:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T09:00:00+00:00",
        &[("t7", run, closed)],
    );
    let graph = GRAPH.replacen(
        "title = \"Moves and copies\"\n",
        "title = \"Moves and copies\"\nminutes = 120\n",
        1,
    );
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
    earlier_record(vault, "t7", run, run, "lesson");
    for minute in [15, 30, 45, 60, 75, 90, 105, 120] {
        let ts = format!(
            "2026-11-14T{:02}:{:02}:00+00:00",
            20 + minute / 60,
            minute % 60
        );
        earlier_record(vault, "t7", run, &ts, "practice");
    }
    let morning = |time: &str| format!("2026-11-15T{time}:00+00:00");
    let (item, line) = today_lesson(vault, &morning("09:00"));
    assert_eq!(item["minutes"], 15, "{item}");
    assert_eq!(item["estimate_minutes"], 120, "{item}");
    assert_eq!(item["spent_minutes"], 125, "{item}");
    assert!(
        line.ends_with("  120 min planned; 2 h 05 so far; 15 min kept for today"),
        "{line}"
    );

    finish(
        vault,
        "r1.1",
        [&morning("09:03"), &morning("09:06"), &morning("09:09")],
    );
    let text = ok(vault, &morning("09:10"), "plan", &["today"]);
    assert!(text.starts_with("Today: 45 minutes, 15 done\n"), "{text}");
}

#[test]
fn a_lesson_taught_again_after_a_failed_exam_counts_its_time_afresh() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T20:00:00+00:00", "2026-11-14T20:40:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-17T09:00:00+00:00",
        &[("t7", run, closed)],
    );
    let log = vault.join("rust").join("log.jsonl");
    earlier_record(vault, "t7", run, run, "lesson");
    for (time, question) in [("20:15", "a1"), ("20:30", "a2")] {
        let record = serde_json::json!({
            "ts": format!("2026-11-14T{time}:00+00:00"), "node": "r1.1", "kind": "practice",
            "grade": "good", "grader": "tutor", "session": "t7", "role": "tutor", "run": run,
            "question": question,
        });
        append_line(&log, &record);
    }
    let placed = serde_json::json!({
        "ts": "2026-11-14T20:40:00+00:00", "node": "r1.1", "kind": "diagnostic", "level": 3,
        "grader": "dean", "session": "d0", "role": "dean",
    });
    append_line(&log, &placed);
    let gate = serde_json::json!({
        "ts": "2026-11-16T10:00:00+00:00", "node": "r1.1", "kind": "gate", "grade": "again",
        "grader": "examiner", "session": "exam-1", "role": "examiner", "question": "a | b",
    });
    append_line(&log, &gate);

    let (item, line) = today_lesson(vault, "2026-11-17T09:00:00+00:00");
    assert_eq!(item["minutes"], 30, "{item}");
    assert_eq!(item.get("estimate_minutes"), None, "{item}");
    assert_eq!(item.get("spent_minutes"), None, "{item}");
    assert!(line.ends_with("  30 min"), "{line}");
}

#[test]
fn two_lessons_begun_today_in_two_subjects_each_keep_their_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    ok(vault, &at("19:00"), "setup", &["topic", "new", "go"]);
    std::fs::write(vault.join("go").join("graph.toml"), GRAPH).unwrap();
    let run = at("19:00");
    let runs = serde_json::json!([{
        "id": "t6", "name": "opsi-tutor-go", "role": "tutor", "topic": "go", "node": "r1.1",
        "started": run, "closed": at("19:20"),
    }]);
    std::fs::write(vault.join(".opsimath").join("runs.json"), runs.to_string()).unwrap();
    let go_log = vault.join("go").join("log.jsonl");
    for (time, kind) in [
        ("19:00", "lesson"),
        ("19:10", "practice"),
        ("19:20", "practice"),
    ] {
        let mut record = serde_json::json!({
            "ts": at(time), "node": "r1.1", "kind": kind, "grader": "tutor", "session": "t6",
            "role": "tutor", "run": run,
        });
        if kind == "practice" {
            record["grade"] = "good".into();
            record["assisted"] = true.into();
            record["question"] = time.into();
        }
        append_line(&go_log, &record);
    }
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.1", "lesson"]);
    tutor_told(vault, &at("20:10"), &helped("r1.1", "q1"));
    tutor_told(vault, &at("20:20"), &helped("r1.1", "q2"));

    let today = today_json(vault, &at("20:25"), &["--minutes", "60"]);
    for key in ["rust/r1.1", "go/r1.1"] {
        let lesson = agenda_item(&today, "lesson", key, false);
        assert_eq!(lesson["minutes"], 30, "{lesson}");
        assert_eq!(lesson["spent_minutes"], 20, "{lesson}");
        assert_eq!(lesson["status"], "today", "{lesson}");
    }
    let text = ok(vault, &at("20:25"), "plan", &["today"]);
    assert_eq!(
        text.matches("30 min planned; 20 min so far, started")
            .count(),
        2,
        "{text}"
    );
}

#[test]
fn more_minutes_plan_from_now_with_what_is_left_of_the_lesson_under_way() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    exam_world(vault, "2026-11-14T20:00:00+00:00");
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.2", "lesson"]);
    tutor_told(vault, &at("20:15"), &helped("r1.2", "q1"));
    tutor_told(vault, &at("20:30"), &helped("r1.2", "q2"));

    let today = today_json(vault, &at("20:35"), &["--more", "25"]);
    assert_eq!(today["budget_minutes"], 55, "{today}");
    assert_eq!(
        agenda_item(&today, "gate", "rust/r1.1", false)["status"],
        "today"
    );
    let today = today_json(vault, &at("20:36"), &[]);
    assert_eq!(today["budget_minutes"], 55, "{today}");
    assert_eq!(
        agenda_item(&today, "gate", "rust/r1.1", false)["status"],
        "today"
    );

    let today = today_json(vault, &at("20:37"), &["--more", "10"]);
    assert_eq!(today["budget_minutes"], 40, "{today}");
    assert_eq!(
        agenda_item(&today, "gate", "rust/r1.1", false)["status"],
        "beyond"
    );
    let long = refused(vault, &at("20:38"), "plan", &["today", "--more", "1440"]);
    assert!(
        long.contains(
            "lessons under way have used 30 minutes of today, so --more takes at most 1410"
        ),
        "{long}"
    );
}

#[test]
fn more_minutes_count_no_lesson_without_a_record_today() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T20:00:00+00:00", "2026-11-15T00:25:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T09:00:00+00:00",
        &[("t7", run, closed)],
    );
    let graph = GRAPH.replacen(
        "title = \"Moves and copies\"\n",
        "title = \"Moves and copies\"\nminutes = 45\n",
        1,
    );
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
    open_channel(vault);
    earlier_record(vault, "t7", run, run, "lesson");
    earlier_record(vault, "t7", run, "2026-11-14T20:10:00+00:00", "practice");
    for (id, time) in [("m1", "00:00"), ("m2", "00:10"), ("m3", "00:20")] {
        let ts = format!("2026-11-15T{time}:00+00:00");
        add_message(vault, &tutor_message(id, &ts, "t7", Some(run)));
    }
    let now = "2026-11-15T09:00:00+00:00";
    ok(vault, now, "setup", &["topic", "new", "go"]);
    std::fs::write(vault.join("go").join("graph.toml"), GRAPH).unwrap();

    let today = today_json(vault, now, &["--more", "10"]);
    assert_eq!(today["budget_minutes"], 10, "{today}");
    let lesson = agenda_item(&today, "lesson", "rust/r1.1", false);
    assert_eq!(lesson["minutes"], 35, "{lesson}");
    assert_eq!(lesson["spent_minutes"], 35, "{lesson}");
    assert_eq!(lesson["status"], "beyond", "{lesson}");
    let planned: u64 = today["agenda"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["status"] == "today")
        .map(|step| step["minutes"].as_u64().unwrap())
        .sum();
    assert!(planned <= 10, "{today}");
    let whole = today_json(vault, now, &["--more", "1440"]);
    assert_eq!(whole["budget_minutes"], 1440, "{whole}");
}

/// A vault where t7 recorded the lesson rust/r1.1 ten seconds after it opened at 20:00 on
/// the 14th and closed at 21:05 with nothing more, and, when `measured`, t8 then taught it
/// from 21:10 to 21:15.
fn unmeasured_world(vault: &Path, measured: bool) {
    let (t7, t7_closed) = ("2026-11-14T20:00:00+00:00", "2026-11-14T21:05:00+00:00");
    let (t8, t8_closed) = ("2026-11-14T21:10:00+00:00", "2026-11-14T21:15:00+00:00");
    let mut earlier = vec![("t7", t7, t7_closed)];
    if measured {
        earlier.push(("t8", t8, t8_closed));
    }
    lesson_world(vault, "r1.1", "2026-11-15T09:00:00+00:00", &earlier);
    earlier_record(vault, "t7", t7, "2026-11-14T20:00:10+00:00", "lesson");
    if measured {
        earlier_record(vault, "t8", t8, t8, "lesson");
        earlier_record(vault, "t8", t8, t8_closed, "practice");
    }
}

#[test]
fn today_gives_what_was_measured_beside_a_sitting_that_was_not() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    unmeasured_world(vault, true);
    let (item, line) = today_lesson(vault, "2026-11-14T21:20:00+00:00");
    assert_eq!(item["spent_minutes"], 5, "{item}");
    assert_eq!(item["unmeasured_sittings"], 1, "{item}");
    assert_eq!(item["minutes"], 30, "{item}");
    assert!(
        line.ends_with("  30 min planned; 5 min measured, 1 sitting not measured, started"),
        "{line}"
    );

    let (item, line) = today_lesson(vault, "2026-11-15T09:00:00+00:00");
    assert_eq!(item["minutes"], 25, "{item}");
    assert_eq!(item["estimate_minutes"], 30, "{item}");
    assert!(
        line.ends_with(
            "  30 min planned; 5 min measured, 1 sitting not measured; 25 min kept for today"
        ),
        "{line}"
    );
}

#[test]
fn today_gives_no_time_spent_when_nothing_was_measured() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    unmeasured_world(vault, false);
    let (item, line) = today_lesson(vault, "2026-11-15T09:00:00+00:00");
    assert_eq!(item.get("spent_minutes"), None, "{item}");
    assert_eq!(item["unmeasured_sittings"], 1, "{item}");
    assert_eq!(item["minutes"], 30, "{item}");
    assert!(
        line.ends_with("  30 min planned; 1 sitting not measured"),
        "{line}"
    );
}

#[test]
fn an_exam_set_aside_on_appeal_leaves_the_lessons_time_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (first, first_closed) = ("2026-11-14T20:00:00+00:00", "2026-11-14T20:40:00+00:00");
    let (again, again_closed) = ("2026-11-16T11:00:00+00:00", "2026-11-16T11:25:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-18T09:00:00+00:00",
        &[("t7", first, first_closed), ("t8", again, again_closed)],
    );
    let log = vault.join("rust").join("log.jsonl");
    earlier_record(vault, "t7", first, first, "lesson");
    for (time, question) in [("20:15", "a1"), ("20:30", "a2")] {
        let record = serde_json::json!({
            "ts": format!("2026-11-14T{time}:00+00:00"), "node": "r1.1", "kind": "practice",
            "grade": "good", "grader": "tutor", "session": "t7", "role": "tutor", "run": first,
            "question": question,
        });
        append_line(&log, &record);
    }
    let placed = serde_json::json!({
        "ts": "2026-11-14T20:40:00+00:00", "node": "r1.1", "kind": "diagnostic", "level": 3,
        "grader": "dean", "session": "d0", "role": "dean",
    });
    append_line(&log, &placed);
    let gate = serde_json::json!({
        "ts": "2026-11-16T10:00:00+00:00", "node": "r1.1", "kind": "gate", "grade": "again",
        "grader": "examiner", "session": "exam-1", "role": "examiner", "question": "a | b",
    });
    append_line(&log, &gate);
    earlier_record(vault, "t8", again, again, "lesson");
    earlier_record(vault, "t8", again, "2026-11-16T11:10:00+00:00", "practice");
    earlier_record(vault, "t8", again, again_closed, "practice");
    let review = "2026-11-17T10:00:00+00:00";
    for line in [
        serde_json::json!({
            "ts": review, "node": "r1.1", "kind": "review", "grade": "again",
            "grader": "examiner", "session": "exam-2", "role": "examiner", "question": "c",
        }),
        serde_json::json!({
            "ts": "2026-11-17T10:05:00+00:00", "node": "r1.1", "kind": "appeal",
            "grader": "learner", "session": "manual", "note": "unfair", "of": review,
        }),
        serde_json::json!({
            "ts": "2026-11-17T10:10:00+00:00", "node": "r1.1", "kind": "ruling",
            "grader": "dean", "session": "d1", "role": "dean", "note": "unfit", "of": review,
            "ruling": "set-aside",
        }),
    ] {
        append_line(&log, &line);
    }

    let (item, line) = today_lesson(vault, "2026-11-18T09:00:00+00:00");
    assert_eq!(item["spent_minutes"], 25, "{item}");
    assert_eq!(item["minutes"], 15, "{item}");
    assert_eq!(item["estimate_minutes"], 30, "{item}");
    assert!(
        line.ends_with("  30 min planned; 25 min so far; 15 min kept for today"),
        "{line}"
    );
}

/// What the lesson record of a tutor taking over from one that talked for half an hour
/// tells it, with the channel on or off. Messages that were not delivered, are still
/// pending, or fall outside the run they name by time are none of its times.
fn takeover_after_talk(channel: bool) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let (run, closed) = ("2026-11-14T23:00:00+00:00", "2026-11-14T23:30:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-15T00:10:00+00:00",
        &[("t7", run, closed)],
    );
    if channel {
        open_channel(vault);
    }
    earlier_record(vault, "t7", run, "2026-11-14T23:00:00+00:00", "lesson");
    for (id, time) in [("m1", "23:10"), ("m2", "23:20"), ("m3", "23:30")] {
        let ts = format!("2026-11-14T{time}:00+00:00");
        add_message(vault, &tutor_message(id, &ts, "t7", Some(run)));
    }
    let mut pending = tutor_message("m4", "2026-11-14T23:45:00+00:00", "t7", Some(run));
    pending["pending"] = true.into();
    add_message(vault, &pending);
    let mut undelivered = tutor_message("m5", "2026-11-14T23:50:00+00:00", "t7", Some(run));
    undelivered["kind"] = "reply".into();
    undelivered["delivered"] = false.into();
    undelivered["reason"] = "the tutor that asked has closed".into();
    add_message(vault, &undelivered);
    let unnamed = tutor_message("m6", "2026-11-15T00:05:00+00:00", "t7", None);
    add_message(vault, &unnamed);
    tutor_told(
        vault,
        "2026-11-15T00:12:00+00:00",
        &["record", "rust", "r1.1", "lesson"],
    )
}

#[test]
fn with_the_channel_on_messages_count_toward_the_lessons_time() {
    assert_eq!(
        takeover_after_talk(true),
        [
            "Lesson time today: about 32 min over 2 sittings, 2 min in this one; estimate 30 min. Local time 00:12."
        ]
    );
    assert_eq!(
        takeover_after_talk(false),
        [
            "Lesson time today: about 2 min over 2 sittings, 1 of them with no time to measure, \
             2 min in this one; estimate 30 min. Local time 00:12."
        ]
    );
}

/// A vault where t7 taught rust/r1.1 for 40 minutes and was struck, t8 taught it for 5, and
/// t1, open since 20:58, has done nothing yet.
fn struck_world(vault: &Path, channel: bool) {
    let (struck, struck_end) = ("2026-11-14T19:00:00+00:00", "2026-11-14T19:40:00+00:00");
    let (kept, kept_end) = ("2026-11-14T20:00:00+00:00", "2026-11-14T20:05:00+00:00");
    lesson_world(
        vault,
        "r1.1",
        "2026-11-14T20:58:00+00:00",
        &[("t7", struck, struck_end), ("t8", kept, kept_end)],
    );
    if channel {
        open_channel(vault);
    }
    earlier_record(vault, "t7", struck, struck, "lesson");
    for (id, minute) in [("m1", 10), ("m2", 20), ("m3", 30), ("m4", 40)] {
        let ts = format!("2026-11-14T19:{minute}:00+00:00");
        add_message(vault, &tutor_message(id, &ts, "t7", Some(struck)));
    }
    earlier_record(vault, "t8", kept, kept, "lesson");
    let strike = serde_json::json!({
        "ts": "2026-11-14T20:30:00+00:00", "kind": "strike", "grader": "dean",
        "session": "t5", "role": "dean", "note": "x", "struck": "t7", "since": struck,
        "until": struck_end,
    });
    append_line(&vault.join("rust").join("log.jsonl"), &strike);
}

#[test]
fn a_struck_run_is_no_sitting() {
    for channel in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path();
        struck_world(vault, channel);
        let (item, _) = today_lesson(vault, "2026-11-14T20:50:00+00:00");
        assert_eq!(item["spent_minutes"], 5, "channel {channel}: {item}");
        assert_eq!(
            tutor_told(
                vault,
                "2026-11-14T21:00:00+00:00",
                &["record", "rust", "r1.1", "lesson"]
            ),
            [
                "Lesson time today: about 7 min over 2 sittings, 2 min in this one; estimate 30 min. Local time 21:00."
            ],
            "channel {channel}"
        );
    }
}

#[test]
fn another_open_tutor_of_the_lesson_counts_only_what_it_did() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:28:00+00:00", &[]);
    let open = "2026-11-14T20:00:00+00:00";
    register_tutor(vault, "t6", "r1.1", open);
    register_tutor(vault, "t8", "r1.1", "2026-11-14T20:20:00+00:00");
    earlier_record(vault, "t6", open, open, "lesson");
    earlier_record(vault, "t6", open, "2026-11-14T20:10:00+00:00", "practice");
    assert_eq!(
        tutor_told(
            vault,
            "2026-11-14T20:30:00+00:00",
            &["record", "rust", "r1.1", "lesson"]
        ),
        [
            "Lesson time today: about 12 min over 2 sittings, 2 min in this one; estimate 30 min. Local time 20:30."
        ]
    );
}

#[test]
fn a_tutor_of_a_whole_subject_hears_of_the_lesson_its_record_names() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let path = vault.join(".opsimath").join("sessions.json");
    let mut registry: serde_json::Value = serde_json::from_str(&read(&path)).unwrap();
    registry[0].as_object_mut().unwrap().remove("node");
    std::fs::write(&path, registry.to_string()).unwrap();
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.1", "lesson"]);
    tutor_told(vault, &at("20:15"), &practice("r1.1", "fail", "q1"));
    assert_eq!(
        tutor_told(vault, &at("20:30"), &practice("r1.1", "fail", "q2")),
        [
            "Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 20:30.",
            "Misses in this lesson today: 2 of 2 graded answers; the last 2 in a row."
        ]
    );
    let (item, _) = today_lesson(vault, &at("20:40"));
    assert_eq!(item["spent_minutes"], 30, "{item}");
}

#[test]
fn a_tutor_outside_any_session_host_hears_its_misses() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    let at = |minute: u32| format!("2026-11-14T20:{minute:02}:00+00:00");
    role_ok(
        vault,
        &at(0),
        "tutor-1",
        "tutor",
        &["record", "rust", "r1.1", "lesson"],
    );
    let first = as_role(
        vault,
        &at(5),
        "tutor-1",
        Some("tutor"),
        &practice("r1.1", "fail", "q1"),
    );
    assert!(told(&first).is_empty());
    let second = as_role(
        vault,
        &at(50),
        "tutor-1",
        Some("tutor"),
        &practice("r1.1", "fail", "q2"),
    );
    assert!(second.status.success(), "{second:?}");
    assert_eq!(
        told(&second),
        ["Misses in this lesson today: 2 of 2 graded answers; the last 2 in a row."]
    );
}

#[test]
fn a_lesson_taught_only_in_practice_shows_its_time_in_today() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:10"), &helped("r1.1", "q1"));
    let (item, _) = today_lesson(vault, &at("20:20"));
    assert_eq!(item["spent_minutes"], 10, "{item}");
}

#[test]
fn a_tutor_hears_its_misses_from_the_second_fail_of_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.4", "2026-11-14T20:00:00+00:00", &[]);
    std::fs::create_dir_all(vault.join("rust").join("labs").join("r1.4")).unwrap();
    let at = |minute: u32| format!("2026-11-14T20:{minute:02}:00+00:00");
    tutor_told(vault, &at(0), &["record", "rust", "r1.4", "lesson"]);
    assert!(tutor_told(vault, &at(2), &practice("r1.4", "fail", "q1")).is_empty());

    let check = fake_at(vault, "t1", &at(4), &["check", "rust", "r1.4"]);
    assert_eq!(check.status.code(), Some(3), "{check:?}");
    let stdout = String::from_utf8(check.stdout.clone()).unwrap();
    assert_eq!(stdout.lines().count(), 2, "{stdout}");
    assert!(
        stdout.starts_with("check failed (exit 3)\nrust/r1.4: "),
        "{stdout}"
    );
    assert_eq!(
        told(&check),
        ["Misses in this lesson today: 2 of 2 graded answers; the last 2 in a row."]
    );

    assert!(tutor_told(vault, &at(6), &helped("r1.4", "q2")).is_empty());
    assert_eq!(
        tutor_told(vault, &at(8), &practice("r1.4", "fail", "q3")),
        ["Misses in this lesson today: 3 of 4 graded answers; 3 of the last 4."]
    );

    let unrecorded = fake_at(
        vault,
        "t1",
        &at(9),
        &["check", "rust", "r1.4", "--no-record"],
    );
    assert_eq!(unrecorded.status.code(), Some(3));
    assert!(told(&unrecorded).is_empty());

    let json = fake_at(vault, "t1", &at(10), &["check", "rust", "r1.4", "--json"]);
    assert_eq!(json.status.code(), Some(1));
    let view: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(view["recorded"], true);
    assert_eq!(
        told(&json),
        [
            "Misses in this lesson today: 4 of 5 graded answers; 3 of the last 4; the last 2 in a row."
        ]
    );
}

#[test]
fn an_examiner_and_a_dean_hear_neither_the_time_nor_the_misses() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    lesson_world(vault, "r1.1", "2026-11-14T20:00:00+00:00", &[]);
    let at = |time: &str| format!("2026-11-14T{time}:00+00:00");
    tutor_told(vault, &at("20:00"), &["record", "rust", "r1.1", "lesson"]);
    tutor_told(vault, &at("20:15"), &practice("r1.1", "fail", "q1"));
    assert_eq!(
        tutor_told(vault, &at("20:30"), &practice("r1.1", "fail", "q2")),
        [
            "Lesson time today: about 30 min over 1 sitting; estimate 30 min. Local time 20:30.",
            "Misses in this lesson today: 2 of 2 graded answers; the last 2 in a row."
        ]
    );
    for (minute, question) in [("20:45", "q3"), ("20:50", "q4"), ("20:55", "q5")] {
        tutor_told(vault, &at(minute), &practice("r1.1", "pass", question));
    }

    let dean = fake_at(
        vault,
        "t5",
        &at("21:30"),
        &["record", "rust", "r1.2", "diagnostic", "--level", "0"],
    );
    assert!(dean.status.success(), "{dean:?}");
    assert!(told(&dean).is_empty());

    let gate = [
        "record",
        "rust",
        "r1.1",
        "gate",
        "fail",
        "--question",
        "a | b",
    ];
    let examiner = fake_at(vault, "t2", "2026-11-15T20:00:00+00:00", &gate);
    assert!(examiner.status.success(), "{examiner:?}");
    assert!(told(&examiner).is_empty());
}

/// The open lesson step of rust/`node` in `opsi today --json` at `now`.
fn open_lesson(vault: &Path, now: &str, node: &str) -> serde_json::Value {
    agenda_item(&today_json(vault, now, &[]), "lesson", node, false)
}

#[test]
fn a_lesson_step_says_how_many_sources_it_lists_and_whether_it_has_a_lab() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    rust_vault(vault);
    append_line(
        &vault.join("rust").join("log.jsonl"),
        &serde_json::json!({
            "ts": "2026-11-01T09:00:00+00:00", "node": "r1.1", "kind": "lesson",
            "grader": "tutor", "session": "tutor-0", "role": "tutor",
        }),
    );
    let now = "2026-11-02T10:00:00+00:00";
    let step = open_lesson(vault, now, "rust/r1.1");
    assert_eq!(
        (step["sources"].clone(), step["has_lab"].clone()),
        (0.into(), false.into())
    );

    let file = vault.join("rust").join("resources.md");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(
        "\n## r1 Ownership\n- The whole part. https://example.com/r1\n\
         \n## r1.1 Moves and copies\n- Book, 4.1. https://example.com/4-1\n- Notes on Copy.\n",
    );
    std::fs::write(&file, text).unwrap();
    std::fs::create_dir_all(vault.join("rust").join("labs").join("r1.1")).unwrap();
    let step = open_lesson(vault, now, "rust/r1.1");
    let listed: serde_json::Value = serde_json::from_str(&ok(
        vault,
        now,
        "setup",
        &["resources", "rust", "r1.1", "--json"],
    ))
    .unwrap();
    assert_eq!(listed[0]["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        (step["sources"].clone(), step["has_lab"].clone()),
        (2.into(), true.into()),
        "as opsi resources and opsi lab find them"
    );
    assert_eq!(lab_json(vault, now, "r1.1")["has_lab"], true);

    std::fs::remove_dir(vault.join("rust").join("labs").join("r1.1")).unwrap();
    let graph = GRAPH.replacen(
        "module = \"r1\"\n",
        "module = \"r1\"\ncheck = \"code\"\n",
        1,
    );
    std::fs::write(vault.join("rust").join("graph.toml"), graph).unwrap();
    assert_eq!(
        open_lesson(vault, now, "rust/r1.1")["has_lab"],
        true,
        "a lab the builder has not made yet"
    );
    assert_eq!(lab_json(vault, now, "r1.1")["has_lab"], true);

    std::fs::write(&file, b"## r1.1\n- \xff\n").unwrap();
    let step = open_lesson(vault, now, "rust/r1.1");
    assert!(
        step.get("sources").is_none(),
        "a resources.md that cannot be read: {step}"
    );

    let today = today_json(vault, now, &[]);
    for step in today["agenda"].as_array().unwrap() {
        if step["kind"] != "lesson" {
            assert!(step.get("sources").is_none(), "{step}");
            assert!(step.get("has_lab").is_none(), "{step}");
        }
    }
}

#[test]
fn example_vault_lints_clean_and_plans_pinned_day() {
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/vault");
    let now = "2026-11-28T09:00:00Z";

    let lint = ok(&vault, now, "test", &["graph", "lint"]);
    assert_eq!(lint.trim(), "0 errors, 0 warnings");

    let today = ok(&vault, now, "test", &["today"]);
    assert!(
        today.contains("Quick check (optional): 1 item (2 minutes)"),
        "{today}"
    );
    assert!(
        !today.contains("rust/r1.2"),
        "quick check text must not name checked lessons:\n{today}"
    );
    assert!(today.contains("Exams ready"), "{today}");
    assert!(today.contains("rust/r1.3"), "{today}");
    assert!(today.contains("Next\n  rust/r1.4"), "{today}");

    let plan = today_json(&vault, now, &[]);
    assert_eq!(plan["reviews"][0]["node"], "rust/r1.2");
    assert_eq!(plan["gates"], serde_json::json!(["rust/r1.3"]));
    assert_eq!(plan["focus"][0]["node"], "rust/r1.4");
}

#[test]
fn recap_command_and_start_tutor_about_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-10T09:00:00+00:00";
    ok(vault, now, "setup", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "setup", &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();

    let queued = ok(vault, now, "dean", &["recap", "rust", "r1.1", "r1.2"]);
    assert!(
        queued.contains("Queued review lesson for rust: r1.1, r1.2"),
        "{queued}"
    );

    let plan = today_json(vault, now, &[]);
    assert_eq!(plan["agenda"][0]["kind"], "lesson");
    assert_eq!(plan["agenda"][0]["recap"], true);
    assert_eq!(
        plan["agenda"][0]["nodes"],
        serde_json::json!(["rust/r1.1", "rust/r1.2"])
    );
    assert_eq!(
        plan["agenda"][0]["start"],
        serde_json::json!(["tutor", "rust", "--about", "r1.1", "r1.2"])
    );

    let dry = ok(
        vault,
        now,
        "dean",
        &[
            "start",
            "tutor",
            "rust",
            "--about",
            "r1.1",
            "r1.2",
            "--with",
            "claude",
            "--dry-run",
        ],
    );
    assert!(
        dry.contains("review lesson covering: `r1.1`, `r1.2`"),
        "{dry}"
    );

    ok(vault, now, "dean", &["recap", "--drop"]);
    let after = today_json(vault, now, &[]);
    assert!(
        after["agenda"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s.get("recap").is_none())
    );
}

#[test]
fn brief_command_outputs_text_and_json_for_one_or_several_lessons() {
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/vault");
    let now = "2026-11-28T09:00:00Z";

    let text = ok(&vault, now, "tutor", &["brief", "rust", "r1.4"]);
    assert!(text.contains("Brief: Rust programming (rust)"), "{text}");
    assert!(
        text.contains("Lesson: rust/r1.4 Structs and ownership"),
        "{text}"
    );
    assert!(text.contains("Foundations:"), "{text}");

    let json: serde_json::Value = serde_json::from_str(&ok(
        &vault,
        now,
        "tutor",
        &["brief", "rust", "r1.1", "r1.2", "--json"],
    ))
    .unwrap();
    assert_eq!(json["topic"], "rust");
    assert_eq!(json["lessons"].as_array().unwrap().len(), 2);
    assert_eq!(json["lessons"][0]["id"], "r1.1");
    assert_eq!(json["lessons"][1]["id"], "r1.2");
}

#[test]
fn recap_deduplicates_filters_completed_and_reports_empty_drop() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let now = "2026-11-20T09:00:00Z";
    ok(vault, now, "dean", &["init", vault.to_str().unwrap()]);
    ok(vault, now, "dean", &["topic", "new", "rust"]);
    std::fs::write(
        vault.join("rust/graph.toml"),
        r#"
[[module]]
id = "r1"
title = "Ownership"
[[node]]
id = "r1.1"
title = "Moves"
module = "r1"
[[node]]
id = "r1.2"
title = "Borrowing"
module = "r1"
"#,
    )
    .unwrap();

    // Dropping when nothing is queued says so.
    let empty_drop = ok(vault, now, "dean", &["recap", "--drop"]);
    assert_eq!(empty_drop.trim(), "No review lessons queued.");

    // Overlapping recap requests deduplicate r1.1 in both `recap` and `today`.
    ok(
        vault,
        "2026-11-20T09:00:00Z",
        "dean",
        &["recap", "rust", "r1.1"],
    );
    ok(
        vault,
        "2026-11-20T09:01:00Z",
        "dean",
        &["recap", "rust", "r1.1", "r1.2"],
    );
    let plan = today_json(vault, "2026-11-20T09:02:00Z", &[]);
    let recap_steps: Vec<_> = plan["agenda"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s.get("recap") == Some(&serde_json::json!(true)))
        .collect();
    assert_eq!(
        recap_steps.len(),
        1,
        "overlapping recaps must not duplicate"
    );
    assert_eq!(
        recap_steps[0]["nodes"],
        serde_json::json!(["rust/r1.1", "rust/r1.2"])
    );

    // After working on r1.1, `opsi recap` lists only r1.2; after r1.2, says none queued.
    ok(
        vault,
        "2026-11-20T09:05:00Z",
        "tutor",
        &["record", "rust", "r1.1", "lesson"],
    );
    let listed = ok(vault, "2026-11-20T09:06:00Z", "dean", &["recap"]);
    assert_eq!(listed.trim(), "rust  r1.2");

    ok(
        vault,
        "2026-11-20T09:07:00Z",
        "tutor",
        &["record", "rust", "r1.2", "lesson"],
    );
    let listed_after = ok(vault, "2026-11-20T09:08:00Z", "dean", &["recap"]);
    assert_eq!(listed_after.trim(), "No review lessons queued.");
}
