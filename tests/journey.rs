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

fn opsi(vault: &Path, now: &str, session: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_opsi"))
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

/// The map line for one node, with its label padding squeezed out.
fn map_line(vault: &Path, now: &str, node: &str) -> String {
    let map = ok(vault, now, "map", &["map", "rust"]);
    for line in map.lines() {
        if line.trim_start().starts_with(&format!("{node} ")) {
            let (_, rest) = line.split_once('[').unwrap();
            return format!("[{rest}");
        }
    }
    panic!("no line for {node} in\n{map}");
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
    assert_eq!(map_line(vault, day1, "r1.1"), "[░░░░░░░░░░]  0/5  <- focus");

    // Day 1: placement, a lesson, and three unassisted passes.
    ok(
        vault,
        day1,
        "tutor-1",
        &["record", "rust", "r1.1", "diagnostic", "--level", "1"],
    );
    assert_eq!(map_line(vault, day1, "r1.1"), "[██░░░░░░░░]  1/5  <- focus");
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
        &["record", "rust", "r1.1", "practice", "pass", "--assisted"],
    );
    assert_eq!(
        map_line(vault, "2026-11-02T10:00:00+00:00", "r1.1"),
        "[████░░░░░░]  2/5  <- focus"
    );
    for minute in ["10:10", "10:20"] {
        let now = format!("2026-11-02T{minute}:00+00:00");
        ok(
            vault,
            &now,
            "tutor-1",
            &["record", "rust", "r1.1", "practice", "good"],
        );
    }
    let third = ok(
        vault,
        "2026-11-02T10:30:00+00:00",
        "tutor-1",
        &["record", "rust", "r1.1", "practice", "good"],
    );
    assert_eq!(
        third,
        "rust/r1.1: level 3 (provisional), next review 2026-11-05\n"
    );
    let afternoon = "2026-11-02T15:00:00+00:00";
    assert_eq!(
        map_line(vault, afternoon, "r1.1"),
        "[██████░░░░]  3/5  provisional"
    );
    assert_eq!(
        map_line(vault, afternoon, "r1.2"),
        "[░░░░░░░░░░]  0/5  <- focus"
    );
    assert_eq!(
        map_line(vault, afternoon, "r1.3"),
        "[░░░░░░░░░░]  0/5  locked"
    );

    // The same evening: too soon for the gate, and the teaching session may not run it.
    let before = log_lines(vault);
    let evening = "2026-11-02T20:00:00+00:00";
    let soon = refused(
        vault,
        evening,
        "exam-1",
        &["record", "rust", "r1.1", "gate", "pass"],
    );
    assert!(soon.contains("its gate opens 20 hours later"), "{soon}");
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
    assert_eq!(
        map_line(vault, day2, "r1.1"),
        "[██████░░░░]  3/5  gate ready"
    );
    let today = ok(vault, day2, "today", &["today"]);
    assert!(
        today.contains("Gates ready\n  rust/r1.1 Moves and copies\n"),
        "{today}"
    );
    assert!(today.contains("Focus\n  rust/r1.2 Borrowing\n"), "{today}");
    assert!(!today.contains("Resume"), "{today}");
    let gate = ok(
        vault,
        day2,
        "exam-1",
        &["record", "rust", "r1.1", "gate", "pass"],
    );
    assert!(
        gate.starts_with("rust/r1.1: level 4, next review "),
        "{gate}"
    );
    assert_eq!(map_line(vault, day2, "r1.1"), "[████████░░]  4/5");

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

    // A month later the review is due and fails.
    let later = "2026-12-20T09:00:00+00:00";
    assert_eq!(
        map_line(vault, later, "r1.1"),
        "[████████░░]  4/5  review due"
    );
    let due = ok(vault, later, "due", &["due"]);
    assert!(due.starts_with("rust/r1.1 Moves and copies  due "), "{due}");
    let failed = ok(
        vault,
        later,
        "exam-2",
        &["record", "rust", "r1.1", "review", "fail"],
    );
    assert!(
        failed.starts_with("rust/r1.1: level 3, next review "),
        "{failed}"
    );
    assert_eq!(map_line(vault, later, "r1.1"), "[██████░░░░]  3/5");

    // The lapse restarts the wait for the gate.
    let regate = refused(
        vault,
        "2026-12-21T04:00:00+00:00",
        "exam-3",
        &["record", "rust", "r1.1", "gate", "pass"],
    );
    assert!(regate.contains("its gate opens 20 hours later"), "{regate}");
    let next = "2026-12-21T05:00:00+00:00";
    assert_eq!(
        map_line(vault, next, "r1.1"),
        "[██████░░░░]  3/5  gate ready"
    );

    let state: serde_json::Value =
        serde_json::from_str(&ok(vault, next, "state", &["state", "--json"])).unwrap();
    let node = &state["topics"][0]["modules"][0]["nodes"][0];
    assert_eq!(node["id"], "r1.1");
    assert_eq!(node["level"], 3);
    assert_eq!(state["today"]["gates"][0], "rust/r1.1");
    assert_eq!(state["today"]["reviews"], serde_json::json!([]));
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
        command.starts_with("hc run --bg --outlive-parent --name opsi-tutor-rust --cwd "),
        "{command}"
    );
    assert!(command.contains(
        " -- claude --model opus 'You are the tutor for the topic `rust`, subskill `r1.2`"
    ));
    assert!(!command.contains("env "), "{command}");
    refused(
        vault,
        now,
        "s",
        &["start", "tutor", "rust", "r9.9", "--dry-run"],
    );

    let install = ok(vault, now, "s", &["roles", "install", "--dry-run"]);
    assert_eq!(install.lines().count(), 4);
    assert!(install.starts_with("would create "));
    assert!(!vault.join(".config").exists());
}

/// Runs opsi with no `hc` on PATH and only the given variables set.
fn without_hc(vault: &Path, vars: &[(&str, &str)], args: &[&str]) -> String {
    let empty = vault.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_opsi"));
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
fn without_hc_the_terminal_id_is_the_session_and_start_prints_env() {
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
    assert!(log.contains(r#""session":"t9z""#), "{log}");
    assert!(!log.contains(r#""role""#), "{log}");

    let by_hand = without_hc(vault, &[], &["start", "examiner", "rust"]);
    assert!(by_hand.starts_with("hc is not on PATH."), "{by_hand}");
    assert!(
        by_hand.contains(" && env OPSI_ROLE=examiner OPSI_SESSION=examiner-rust-20261114-190211 claude --model opus "),
        "{by_hand}"
    );
}

/// Writes a stand-in `hc` that serves `hc ls` and `hc get` from files in
/// `<vault>/fake-hc` and records `hc run`, `hc kill` and `hc label` there, and a
/// stand-in `herdr-app` that records its calls and fails the first renames while
/// `rename-fails` counts down.
fn fake_tools(vault: &Path) {
    let dir = vault.join("fake-hc");
    let bin = vault.join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let hc = format!(
        r#"#!/bin/sh
dir='{}'
case "$1" in
get)
  if [ -f "$dir/get-$2" ]; then cat "$dir/get-$2"; else echo '{{"error":{{"kind":"not_found"}}}}'; exit 3; fi ;;
ls)
  case "$*" in *--label*) echo "$*" > "$dir/ls-filter"; cat "$dir/ls-vault" ;; *) cat "$dir/ls-all" ;; esac ;;
run)
  printf '%s\n' "$@" > "$dir/run-args"; echo 't13z started' ;;
kill)
  echo "$2" >> "$dir/killed"; echo "$2 killed" ;;
label)
  echo "$*" >> "$dir/labelled"; echo ok ;;
esac
"#,
        dir.display()
    );
    let herdr_app = format!(
        r#"#!/bin/sh
dir='{}'
echo "$*" >> "$dir/herdr-app"
if [ "$2" = tab.rename ] && [ -f "$dir/rename-fails" ]; then
  n=$(cat "$dir/rename-fails")
  if [ "$n" -gt 0 ]; then echo $((n - 1)) > "$dir/rename-fails"; echo '{{"error": "no tab"}}'; exit 1; fi
fi
echo '{{"ok": true}}'
"#,
        dir.display()
    );
    for (name, script) in [("hc", hc), ("herdr-app", herdr_app)] {
        let path = bin.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }
}

/// Runs opsi from terminal `caller` with the stand-in tools first on PATH.
fn fake_opsi(vault: &Path, caller: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_opsi"))
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", "2026-11-14T19:02:11+00:00")
        .env("HOME", vault)
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", vault.join("fake-bin").display()),
        )
        .env("HC_TERMINAL_ID", caller)
        .env_remove("OPSI_ROLE")
        .env_remove("OPSI_SESSION")
        .output()
        .unwrap()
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
    for name in ["run-args", "killed", "labelled", "herdr-app", "ls-filter"] {
        let _ = std::fs::remove_file(fake.join(name));
    }
}

/// A vault with the topic `rust` and these live terminals:
/// - t1: a tutor of this vault, in space sp7
/// - t2: an examiner of this vault
/// - t3: an examiner of another vault
/// - t4: an unlabelled terminal holding the name `opsi-examiner-rust-3`
/// - t5: the dean of this vault, in tab tbD of space sp7
fn fake_world(vault: &Path) -> String {
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    give_agent(vault, "claude --model opus");
    without_hc(vault, &[], &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    fake_tools(vault);
    let root = std::fs::canonicalize(vault).unwrap().display().to_string();
    let fake = vault.join("fake-hc");
    let files = [
        (
            "ls-all",
            r#"{"terminals":[{"address":"t1","name":"opsi-tutor-rust"},{"address":"t2","name":"opsi-examiner-rust"},{"address":"t3","name":"opsi-examiner-rust-2"},{"address":"t4","name":"opsi-examiner-rust-3"},{"address":"t5","name":"opsi-dean"}]}"#.to_string(),
        ),
        (
            "ls-vault",
            r#"{"terminals":[{"address":"t1"},{"address":"t2"},{"address":"t3"},{"address":"t5"}]}"#.to_string(),
        ),
        (
            "get-t1",
            format!(
                r#"{{"address":"t1","name":"opsi-tutor-rust","status":{{"app":"claude-code","state":"idle"}},"labels":{{"opsi_vault":"{root}","opsi_role":"tutor","opsi_topic":"rust","herdr.space":"sp7","herdr.tab":"tb1","where":"learning / 1"}}}}"#
            ),
        ),
        (
            "get-t2",
            format!(
                r#"{{"address":"t2","name":"opsi-examiner-rust","labels":{{"opsi_vault":"{root}","opsi_role":"examiner","opsi_topic":"rust"}}}}"#
            ),
        ),
        (
            "get-t3",
            r#"{"address":"t3","name":"opsi-examiner-rust-2","labels":{"opsi_vault":"/elsewhere","opsi_role":"examiner","opsi_topic":"rust"}}"#.to_string(),
        ),
        (
            "get-t4",
            r#"{"address":"t4","name":"opsi-examiner-rust-3","labels":{}}"#.to_string(),
        ),
        (
            "get-t5",
            format!(
                r#"{{"address":"t5","name":"opsi-dean","status":{{"app":"claude-code","state":"working"}},"labels":{{"opsi_vault":"{root}","opsi_role":"dean","herdr.space":"sp7","herdr.tab":"tbD","where":"learning / 2"}}}}"#
            ),
        ),
    ];
    std::fs::create_dir_all(&fake).unwrap();
    for (name, text) in files {
        std::fs::write(fake.join(name), text).unwrap();
    }
    root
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
    let root = fake_world(vault);
    let fake = vault.join("fake-hc");

    let dry = with_fake_hc(vault, "t1", &["start", "examiner", "rust", "--dry-run"]);
    let lines: Vec<&str> = dry.lines().collect();
    assert_eq!(lines.len(), 3, "{dry}");
    assert!(lines[0].contains(" --name opsi-examiner-rust-4 "), "{dry}");
    assert!(
        lines[0].contains(&format!(
            " --label opsi_vault={root} --label opsi_role=examiner --label opsi_topic=rust --label herdr.space=sp7 --label herdr.tab=tb"
        )),
        "{dry}"
    );
    assert_eq!(
        lines[1..],
        [
            "would close opsi-examiner-rust",
            "would close opsi-tutor-rust"
        ]
    );
    assert_eq!(
        read(&fake.join("ls-filter")),
        format!("ls --json --label opsi_vault={root}\n")
    );
    assert!(!fake.join("run-args").exists());
    assert!(!fake.join("killed").exists());
    assert!(!fake.join("herdr-app").exists());

    let builder = with_fake_hc(vault, "t1", &["start", "builder", "rust", "r1.4"]);
    assert_eq!(builder, "opsi-builder-rust started\n");
    assert!(!read(&fake.join("run-args")).contains("herdr."));
    assert!(!fake.join("killed").exists());
    clear(&fake);

    let clash = with_fake_hc(vault, "t4", &["start", "tutor", "rust", "r1.1"]);
    assert_eq!(
        clash,
        "Tutor rust/r1.1 started. Open it with: hc attach opsi-tutor-rust-2\nclosed opsi-tutor-rust (replaced)\n"
    );
    assert_eq!(read(&fake.join("killed")), "t1\n");
    assert!(!fake.join("herdr-app").exists());
    clear(&fake);

    std::fs::write(fake.join("rename-fails"), "2").unwrap();
    let handoff = with_fake_hc(vault, "t1", &["start", "examiner", "rust"]);
    assert_eq!(
        handoff,
        "Examiner started in a new tab\nclosed opsi-examiner-rust (replaced)\nthis session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t2\nt1\n");
    let run_args = read(&fake.join("run-args"));
    assert!(run_args.contains("\nherdr.space=sp7\n"), "{run_args}");
    assert!(
        run_args.contains(&format!("\nopsi_vault={root}\n")),
        "{run_args}"
    );
    let tab = new_tab(&fake);
    let rename = format!("do tab.rename --id {tab} --name Examiner\n");
    assert_eq!(
        read(&fake.join("herdr-app")),
        format!("{rename}{rename}{rename}do tab.select --id {tab}\n")
    );
}

#[test]
fn the_dean_is_one_per_vault_and_hands_off() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let root = fake_world(vault);
    let fake = vault.join("fake-hc");

    let shown = with_fake_hc(vault, "t4", &["start", "dean"]);
    assert_eq!(shown, "dean is already open: opsi-dean\n");
    assert_eq!(read(&fake.join("herdr-app")), "do tab.select --id tbD\n");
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
        lines[0].contains(&format!(
            " --label opsi_vault={root} --label opsi_role=dean --label herdr.space=sp7 --label herdr.tab=tb"
        )),
        "{dry}"
    );
    assert!(!lines[0].contains("opsi_topic"), "{dry}");
    assert_eq!(lines[1..], ["would close opsi-dean"]);

    let handoff = with_fake_hc(vault, "t5", &["start", "dean"]);
    assert_eq!(
        handoff,
        "Dean started in a new tab\nthis session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t5\n");
    let tab = new_tab(&fake);
    assert_eq!(
        read(&fake.join("herdr-app")),
        format!("do tab.rename --id {tab} --name Dean\ndo tab.select --id {tab}\n")
    );

    let topic = fake_refused(vault, "t4", &["start", "dean", "rust"]);
    assert!(topic.contains("the dean takes no topic"), "{topic}");
    let no_topic = fake_refused(vault, "t4", &["start", "tutor"]);
    assert!(no_topic.contains("tutor needs a topic"), "{no_topic}");
}

#[test]
fn an_agent_claims_the_dean_role_and_sessions_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    let root = fake_world(vault);
    let fake = vault.join("fake-hc");

    let claimed = with_fake_hc(vault, "t4", &["role", "claim", "dean"]);
    assert_eq!(
        claimed,
        "this session is now the dean\nanother dean session is open: opsi-dean\n"
    );
    assert_eq!(
        read(&fake.join("labelled")),
        format!("label t4 opsi_role=dean opsi_vault={root}\n")
    );
    let again = with_fake_hc(vault, "t5", &["role", "claim", "dean"]);
    assert_eq!(again, "this session is now the dean\n");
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
    let json: serde_json::Value =
        serde_json::from_str(&with_fake_hc(vault, "t4", &["sessions", "--json"])).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 3);
    assert_eq!(json[0]["role"], "dean");
    assert_eq!(json[0]["where"], "learning / 2");
    let without = without_hc(vault, &[], &["sessions"]);
    assert_eq!(
        without,
        "hc is not on PATH, so opsi cannot see live sessions\n"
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
    let run_args = read(&fake.join("run-args"));
    let fresh_root = std::fs::canonicalize(&fresh).unwrap();
    assert!(
        run_args.contains(&format!("\nopsi_vault={}\n", fresh_root.display())),
        "{run_args}"
    );
}

#[test]
fn skill_prints_the_agent_manual_outside_a_vault() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_opsi"))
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

    let help = Command::new(env!("CARGO_BIN_EXE_opsi"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(
        help.lines()
            .any(|line| line.trim() == "--skill    Print the manual for agents"),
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
    let output = Command::new(env!("CARGO_BIN_EXE_opsi"))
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
    let lines: serde_json::Value = serde_json::from_str(&shown).unwrap();
    let lines = lines.as_array().unwrap();
    assert_eq!(lines.len(), 5);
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
        with.contains(" -- codex --no-daemon 'You are the examiner"),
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
        raw.contains(" -- my-agent --x 'a b' 'You are the builder"),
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
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let pi = bin.join("pi");
    std::fs::write(&pi, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&pi, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let vault = dir.path().join("vault");
    let output = Command::new(env!("CARGO_BIN_EXE_opsi"))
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
