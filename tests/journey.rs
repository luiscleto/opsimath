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

    let command = ok(
        vault,
        now,
        "s",
        &["start", "tutor", "rust", "r1.2", "--dry-run"],
    );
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

/// Runs opsi from terminal `t1` with a stand-in `hc` that shows `t1` in space `sp7`,
/// writes the arguments of `hc run` to `run-args`, and prints what hc prints.
fn with_fake_hc(vault: &Path, args: &[&str]) -> String {
    let bin = vault.join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = get ]; then\n  printf '%s\\n' '{{\"address\":\"t1\",\"labels\":{{\"herdr.space\":\"sp7\",\"herdr.tab\":\"tb1\"}}}}'\nelse\n  printf '%s\\n' \"$@\" > {}\n  echo 't13z started'\nfi\n",
        vault.join("run-args").display()
    );
    let hc = bin.join("hc");
    std::fs::write(&hc, script).unwrap();
    std::fs::set_permissions(&hc, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_opsi"))
        .args(args)
        .env("OPSI_VAULT", vault)
        .env("OPSI_NOW", "2026-11-14T19:02:11+00:00")
        .env("HOME", vault)
        .env("PATH", &bin)
        .env("HC_TERMINAL_ID", "t1")
        .env_remove("OPSI_ROLE")
        .env_remove("OPSI_SESSION")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn tutor_and_examiner_open_in_a_new_tab_of_the_callers_space() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path();
    without_hc(vault, &[], &["init", vault.to_str().unwrap()]);
    without_hc(vault, &[], &["topic", "new", "rust"]);
    std::fs::write(vault.join("rust").join("graph.toml"), GRAPH).unwrap();

    let dry = with_fake_hc(vault, &["start", "examiner", "rust", "--dry-run"]);
    assert!(
        dry.contains(" --label opsi_topic=rust --label herdr.space=sp7 --label herdr.tab=tb"),
        "{dry}"
    );
    assert!(!vault.join("run-args").exists());

    let started = with_fake_hc(vault, &["start", "tutor", "rust", "r1.1"]);
    assert_eq!(
        started,
        "opsi-tutor-rust started in a new tab of this space\n"
    );
    let run_args = std::fs::read_to_string(vault.join("run-args")).unwrap();
    assert!(run_args.contains("\nherdr.space=sp7\n"), "{run_args}");
    let tab = run_args
        .lines()
        .find_map(|line| line.strip_prefix("herdr.tab="))
        .unwrap();
    assert_eq!(tab.len(), 34);
    assert!(tab.starts_with("tb") && tab != "tb1", "{tab}");

    let builder = with_fake_hc(vault, &["start", "builder", "rust", "r1.4"]);
    assert_eq!(builder, "opsi-builder-rust started\n");
    let run_args = std::fs::read_to_string(vault.join("run-args")).unwrap();
    assert!(!run_args.contains("herdr."), "{run_args}");
}
