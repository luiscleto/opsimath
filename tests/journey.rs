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

/// Runs opsi from terminal `caller` with a stand-in `hc` that serves `hc ls` and `hc get`
/// from files in `<vault>/fake-hc` and records `hc run` and `hc kill` there.
fn with_fake_hc(vault: &Path, caller: &str, args: &[&str]) -> String {
    let dir = vault.join("fake-hc");
    let bin = vault.join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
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
esac
"#,
        dir.display()
    );
    let hc = bin.join("hc");
    std::fs::write(&hc, script).unwrap();
    std::fs::set_permissions(&hc, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_opsi"))
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", "2026-11-14T19:02:11+00:00")
        .env("HOME", vault)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HC_TERMINAL_ID", caller)
        .env_remove("OPSI_ROLE")
        .env_remove("OPSI_SESSION")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn start_replaces_sessions_and_hands_off_from_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    without_hc(vault, &[], &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();
    let root = std::fs::canonicalize(vault).unwrap();
    let root = root.display();

    // t1 is a tutor in space sp7 and t2 an examiner, both of this vault. t3 is an
    // examiner of another vault and t4 an unlabelled terminal; both hold names.
    let fake = vault.join("fake-hc");
    std::fs::create_dir_all(&fake).unwrap();
    let files = [
        (
            "ls-all",
            r#"{"terminals":[{"address":"t1","name":"opsi-tutor-rust"},{"address":"t2","name":"opsi-examiner-rust"},{"address":"t3","name":"opsi-examiner-rust-2"},{"address":"t4","name":"opsi-examiner-rust-3"}]}"#.to_string(),
        ),
        (
            "ls-vault",
            r#"{"terminals":[{"address":"t1"},{"address":"t2"},{"address":"t3"}]}"#.to_string(),
        ),
        (
            "get-t1",
            format!(
                r#"{{"address":"t1","name":"opsi-tutor-rust","labels":{{"opsi_vault":"{root}","opsi_role":"tutor","opsi_topic":"rust","herdr.space":"sp7","herdr.tab":"tb1"}}}}"#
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
    ];
    for (name, text) in files {
        std::fs::write(fake.join(name), text).unwrap();
    }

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

    let builder = with_fake_hc(vault, "t1", &["start", "builder", "rust", "r1.4"]);
    assert_eq!(builder, "opsi-builder-rust started\n");
    assert!(!read(&fake.join("run-args")).contains("herdr."));
    assert!(!fake.join("killed").exists());

    let clash = with_fake_hc(vault, "t4", &["start", "tutor", "rust", "r1.1"]);
    assert_eq!(
        clash,
        "opsi-tutor-rust-2 started. Open it with: hc attach opsi-tutor-rust-2\nclosed opsi-tutor-rust (replaced)\n"
    );
    assert_eq!(read(&fake.join("killed")), "t1\n");
    std::fs::remove_file(fake.join("killed")).unwrap();

    let handoff = with_fake_hc(vault, "t1", &["start", "examiner", "rust"]);
    assert_eq!(
        handoff,
        "opsi-examiner-rust-4 started in a new tab of this space\nclosed opsi-examiner-rust (replaced)\nthis session closes now\n"
    );
    assert_eq!(read(&fake.join("killed")), "t2\nt1\n");
    let run_args = read(&fake.join("run-args"));
    assert!(run_args.contains("\nherdr.space=sp7\n"), "{run_args}");
    assert!(
        run_args.contains(&format!("\nopsi_vault={root}\n")),
        "{run_args}"
    );
    let tab = run_args
        .lines()
        .find_map(|line| line.strip_prefix("herdr.tab="))
        .unwrap();
    assert_eq!(tab.len(), 34);
    assert!(tab.starts_with("tb") && tab != "tb1", "{tab}");
}
