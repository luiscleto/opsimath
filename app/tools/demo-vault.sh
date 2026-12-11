#!/usr/bin/env bash
# Builds a vault for trying the app without agents: two subjects, a conversation and a
# stand-in `hc` that serves the live sessions from files, as tests/journey.rs does.
#
#   demo-vault.sh DIR SCENE
#
# home: no session open, yesterday's lesson and Rust's resume note, the dean's words from
#   today and a note the dean wrote for Go since. The app lands on the home page.
# earlier: as home, with a dean's session two days ago too, for reaching back.
# hold: as home, with Go put off until next week.
# home-lab: as home, and Rust's next lesson has a lab, not yet checked, and two readings.
# days: as lesson, with a conversation with the dean on each of the four days before, for
#   reaching back a day at a time.
# lesson: the dean planned the day and is still open; the tutor took over and its
#   question waits for the learner. A handoff.
# writing: the tutor works on the learner's last message.
# ended: today's lesson ended a few minutes ago and nothing is open.
# next: as ended, with the dean open since the morning, so the thread shows the lesson
#   just ended and the next step under it, above the dean's chapter.
# asking: as home, with the dean open and its question waiting.
# dean-blocked: as asking, and the dean waits on a prompt in its own terminal (lands on
#   the thread because the dean is open; press Ctrl+1 to see the blocked dean on Home).
# chapters: as home, with two dean conversations earlier today, both closed, and the
#   dean open now.
# struck: the dean struck today's lesson and says so; the dean is open.
# exam: an examiner has graded a review and asked its second question, which the learner
#   asked about.
# exam-long: as exam, with yesterday's lesson behind it and a long multi-paragraph
#   question and code block that overflows the 800 px window height.
# ten-subjects: as home (lands on Home), with ten subjects in the map so Subjects' tab
#   strip overflows.
# results: the examiner has graded the exam too, given its feedback and asked what next.
# subjects: as results; the shot opens Rust on the Subjects sheet.
# graded: as results, but the examiner has closed, so the card ends with the next step.
# beyond: as graded, with a day of 20 minutes, so nothing is left within it.
# empty: as home, with a third subject, Chemistry, that has no lessons yet and a note
#   from the dean. empty-held: the same, with Chemistry on hold.
# placements: as home, with two more subjects, AI models and training and Electronics and
#   circuit design, each waiting for its placement check, and a two-hour day.
# files: as lesson, and before the tutor's question the learner sent it a screenshot and a
#   text file.
# shell: the dean is open and has given commands to run: a bash figure, and a console
#   figure wider than its box.
# callouts: as lesson, and the tutor then wrote a note, a tip and a warning, each with a
#   link and inline code inside.
# hints: as lesson, and the tutor then gave two hints in one message, and a hint whose body
#   holds a list and a code block in another.
# exam-blocked: as exam, and the examiner waits on a prompt in its own terminal.
# blocked: as lesson, and the tutor waits on a prompt in its own terminal.
# Every scene has stand-ins for xdg-terminal-exec and notify-send, which keep what they
# were asked in fake-hc/terminal-args and, one call to a line, fake-hc/notify-args.
# lab: as lesson, and the lesson has a lab, not yet checked. lab-failed: its check failed
#   a few minutes ago, with the test runner's output. lab-passed: its check passed.
#   lab-example: as lab-failed, and the lab has a worked example. lab-held: the learner
#   ran the check while the tutor is open, so opsi left its record to the tutor.
# math: as lesson, and the tutor's last message holds formulas on their own lines: a
#   fraction, a sum with limits, a 3x3 matrix and an aligned derivation.
# math-prose: as lesson, and the tutor's last message holds formulas in sentences, prices
#   and shell variables that are not formulas, a formula that does not parse, and one
#   wider than the column.
# math-asides: as lesson, and the tutor's last message holds a tip with formulas and a
#   price in it, and a hint with formulas in it.
# exam-math: an examiner's question holds formulas, and so does its answer to the
#   learner's question about it.
# part-project-build: a part whose lessons are worked through and whose part project is ready to build.
# capstone-ready: a part project built and waiting for its walkthrough with the examiner.
# capstone-confirmed: a part project walkthrough just confirmed, with its results card and next step.
# walkthrough-partial: a part project walkthrough that passed with one idea missed and left for a short recap.
# part-confirm: after a partial walkthrough and its recap, one short confirming question finishes the part.
# recap: a recap step after a missed quick check, alongside the next lesson.
# quick-check: a week-old optional quick check quietly at the end of today's plan.
# faded: a subject with fading and faded lessons, for the Subjects sheet and Go over.
# reentry: two finished parts with faded lessons, offering the quiet re-entry sitting.
# long-SCENE: SCENE with 40-character subject names and 60-character lesson titles.
#
# Run the app with the PATH it prints, so `opsi` finds the stand-in `hc` and starts no
# real session. A session the app starts shows as working until DIR/fake-hc/ls changes.
# A file DIR/fake-hc/refuse-<terminal> makes sends to that terminal fail.
# OPSI is the opsi binary to use (default: opsi on PATH).
set -eu
dir=$1
scene=$2
rust="Rust"
go="Go"
moves="Moves and copies"
recoverable="Recoverable errors with Result"
question="Result and the ? operator"
case $scene in long-*)
  scene=${scene#long-}
  rust="Systems programming in Rust from scratch"
  go="Electronics and circuit design, hands-on"
  moves="Moves, copies and clones, and what each one costs at run time"
  recoverable="Recoverable errors with Result and when to reach for a panic"
  question="Result, the question-mark operator, and the From conversions"
  ;;
esac
# The scene a lesson's lab is made for, kept as the scene it is like.
labbed=$scene
[ "$scene" = home-lab ] && scene=home
opsi=${OPSI:-opsi}
rm -rf "$dir"
mkdir -p "$dir/fake-bin" "$dir/fake-hc"
dir=$(cd "$dir" && pwd)
fake=$dir/fake-hc

cat >"$dir/fake-bin/hc" <<EOF
#!/bin/sh
dir='$fake'
case "\$1" in
connect) cat >/dev/null
  echo '{"id":0,"jsonrpc":"2.0","result":{"generation":1}}'
  printf '{"id":1,"jsonrpc":"2.0","result":%s}\n' "\$(cat "\$dir/ls")" ;;
get) if [ -f "\$dir/get-\$2" ]; then cat "\$dir/get-\$2"; else echo '{"error":{"kind":"not_found"}}'; exit 3; fi ;;
ls) cat "\$dir/ls" ;;
run) printf '%s\n' "\$@" >"\$dir/run-args"
  name=opsi; while [ \$# -gt 0 ]; do [ "\$1" = --name ] && name=\$2; shift; done
  printf '{"terminals":[{"address":"t13z","name":"%s","status":"working"}]}\n' "\$name" >"\$dir/ls"
  echo '{"address":"t13z","labels":{},"state":"live"}' ;;
kill) echo "\$2" >>"\$dir/killed"; echo "\$2 killed" ;;
send) shift; while [ "\$1" != "--" ]; do shift; done; shift
  if [ -f "\$dir/refuse-\$1" ]; then echo '{"error":{"kind":"blocked","message":"'"\$1"' is blocked (waiting)"}}'; exit 9; fi
  printf '%s\n%s\n--\n' "\$1" "\$2" >>"\$dir/sent"; echo '{"started":true}' ;;
esac
EOF
cat >"$dir/fake-bin/herdr-app" <<'EOF'
#!/bin/sh
echo '{"ok": true}'
EOF
cat >"$dir/fake-bin/xdg-terminal-exec" <<EOF
#!/bin/sh
printf '%s\n' "\$@" >'$fake/terminal-args'
EOF
cat >"$dir/fake-bin/notify-send" <<EOF
#!/bin/sh
echo "\$*" >>'$fake/notify-args'
EOF
chmod +x "$dir/fake-bin/hc" "$dir/fake-bin/herdr-app" "$dir/fake-bin/xdg-terminal-exec" \
  "$dir/fake-bin/notify-send"
export PATH="$dir/fake-bin:$PATH" HOME="$dir"
unset OPSI_SESSION OPSI_ROLE HC_TERMINAL_ID OPSI_VAULT

ago() { date --iso-8601=seconds -d "$1 minutes ago"; }
as() {
  local who=$1 minutes=$2
  shift 2
  HC_TERMINAL_ID=$who OPSI_NOW=$(ago "$minutes") "$opsi" --vault "$dir" "$@" >/dev/null
}
register() {
  mkdir -p "$dir/.opsimath"
  printf '[%s]\n' "$1" >"$dir/.opsimath/sessions.json"
}
# Every run, kept as opsi keeps them in runs.json, so `opsi sessions --past` sees the
# closed ones: keep ENTRY [MINUTES_AGO_CLOSED].
kept=""
keep() {
  local run=$1
  [ -n "${2:-}" ] && run="${run%\}},\"closed\":\"$(ago "$2")\"}"
  kept="${kept:+$kept,}$run"
  printf '[%s]\n' "$kept" >"$dir/.opsimath/runs.json"
}
entry() { printf '{"id":"%s","name":"%s","role":"%s"%s,"started":"%s"}' "$1" "$2" "$3" "$4" "$(ago "$5")"; }
live() { printf '{"terminals":[%s]}\n' "$1" >"$fake/ls"; }
term() { printf '{"address":"%s","name":"%s","status":"%s"}' "$1" "$2" "$3"; }

echo '{"terminals":[]}' >"$fake/ls"
"$opsi" init "$dir" --agent claude >/dev/null
printf '\n[learner]\nchannel = true\n' >>"$dir/opsimath.toml"
"$opsi" --vault "$dir" topic new rust >/dev/null
"$opsi" --vault "$dir" topic new go >/dev/null
cat >"$dir/rust/graph.toml" <<EOF
title = "$rust"

[[module]]
id = "r4"
title = "Ownership"

[[node]]
id = "r4.1"
title = "$moves"
module = "r4"

[[module]]
id = "r9"
title = "Errors"

[[node]]
id = "r9.1"
title = "$recoverable"
module = "r9"

[[node]]
id = "r9.2"
title = "$question"
module = "r9"
requires = ["r9.1"]
EOF
case $labbed in lab* | home-lab)
  printf 'check = "code"\ncheck_cmd = "sh check.sh"\n' >>"$dir/rust/graph.toml"
  ;;
esac
cat >>"$dir/rust/graph.toml" <<EOF

[[node]]
id = "r9.3"
title = "Errors part project"
module = "r9"
capstone = true
requires = ["r9.1", "r9.2"]
covers = { "r9.1" = 0.8, "r9.2" = 0.8 }
EOF
cat >"$dir/go/graph.toml" <<EOF
title = "$go"

[[module]]
id = "g3"
title = "Errors"

[[node]]
id = "g3.1"
title = "Errors as values"
module = "g3"
EOF
case $labbed in lab* | home-lab)
  lab=$dir/rust/labs/r9.2
  mkdir -p "$lab/src"
  cat >"$lab/README.md" <<'EOF'
# Read the port

Finish `parse_port` in `src/lib.rs`. It reads the number after `port=` and hands any
parse error back to its caller with `?`, rather than a default. The checker runs the
tests and decides when it is done.
EOF
  cat >"$lab/check.sh" <<'EOF'
echo "   Compiling port v0.1.0 (labs/r9.2)"
echo "    Finished \`test\` profile [unoptimized + debuginfo] target(s) in 0.61s"
echo "     Running unittests src/lib.rs (target/debug/deps/port-5c1e)"
echo
echo "running 3 tests"
echo "test tests::reads_a_port ... ok"
echo "test tests::rejects_a_big_number ... ok"
if [ -f passes ]; then
  echo "test tests::hands_back_the_parse_error ... ok"
  echo
  echo "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
  exit 0
fi
echo "test tests::hands_back_the_parse_error ... FAILED"
echo
echo "failures:"
echo
echo "---- tests::hands_back_the_parse_error stdout ----"
echo
echo "thread 'tests::hands_back_the_parse_error' panicked at src/lib.rs:24:9:"
echo "assertion \`left == right\` failed: port=x should give the error from parse, not a port"
echo "  left: Ok(0)"
echo " right: Err(ParseIntError { kind: InvalidDigit })"
echo
echo "failures:"
echo "    tests::hands_back_the_parse_error"
echo
echo "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
echo
echo "error: test failed, to rerun pass \`--lib\`" >&2
exit 101
EOF
  if [ "$scene" = lab-example ]; then
    cat >"$lab/example.md" <<'EOF'
# The caller's side

What `?` hands back reaches the caller as it was, so the caller can tell a bad port from
a missing line:

```rust
match parse_port("port=x") {
    Ok(port) => serve(port),
    Err(error) => eprintln!("bad port: {error}"),
}
```
EOF
  fi
  [ "$scene" = lab-passed ] && touch "$lab/passes"
  ;;
esac
if [ "$scene" = placements ]; then
  for subject in "ai:AI models and training:Neural networks" "electronics:Electronics and circuit design:Ohm's law"; do
    IFS=: read -r topic title first <<<"$subject"
    "$opsi" --vault "$dir" topic new "$topic" >/dev/null
    printf 'title = "%s"\n\n[[module]]\nid = "m1"\ntitle = "Basics"\n\n[[node]]\nid = "m1.1"\ntitle = "%s"\nmodule = "m1"\n' \
      "$title" "$first" >"$dir/$topic/graph.toml"
  done
fi
if [ "$scene" = ten-subjects ]; then
  for subject in \
    "linalg:Linear algebra:Vector spaces" \
    "os:Operating systems:Virtual memory" \
    "networks:Computer networks:TCP congestion control" \
    "databases:Database internals:B-tree indexes" \
    "compilers:Compilers and interpreters:Recursive descent parsing" \
    "discrete:Discrete mathematics:Induction and recurrence" \
    "distributed:Distributed systems:Raft consensus" \
    "crypto:Cryptography:Authenticated encryption"; do
    IFS=: read -r topic title first <<<"$subject"
    "$opsi" --vault "$dir" topic new "$topic" >/dev/null
    printf 'title = "%s"\n\n[[module]]\nid = "m1"\ntitle = "Foundations"\n\n[[node]]\nid = "m1.1"\ntitle = "%s"\nmodule = "m1"\n' \
      "$title" "$first" >"$dir/$topic/graph.toml"
  done
fi
case $scene in
part-project-build | capstone-ready | capstone-confirmed | walkthrough-partial | part-confirm | recap | quick-check | faded | reentry)
  if [ "$scene" = reentry ]; then
    cat >"$dir/rust/graph.toml" <<EOF
title = "$rust"

[[module]]
id = "r1"
title = "Basics"

[[node]]
id = "r1.1"
title = "Variables and types"
module = "r1"

[[node]]
id = "r1.2"
title = "Basics part project"
module = "r1"
capstone = true
requires = ["r1.1"]
covers = { "r1.1" = 0.8 }

[[module]]
id = "r4"
title = "Ownership"

[[node]]
id = "r4.1"
title = "$moves"
module = "r4"
requires = ["r1.2"]

[[node]]
id = "r4.2"
title = "Ownership part project"
module = "r4"
capstone = true
requires = ["r4.1"]
covers = { "r4.1" = 0.8 }

[[module]]
id = "r9"
title = "Errors"

[[node]]
id = "r9.1"
title = "$recoverable"
module = "r9"
requires = ["r4.2"]

[[node]]
id = "r9.2"
title = "$question"
module = "r9"
requires = ["r9.1"]
EOF
  elif [ "$scene" = faded ]; then
    cat >"$dir/rust/graph.toml" <<EOF
title = "$rust"

[[module]]
id = "r4"
title = "Ownership"

[[node]]
id = "r4.1"
title = "$moves"
module = "r4"

[[node]]
id = "r4.2"
title = "Borrowing and slices"
module = "r4"
requires = ["r4.1"]

[[node]]
id = "r4.3"
title = "Ownership part project"
module = "r4"
capstone = true
requires = ["r4.1", "r4.2"]
covers = { "r4.1" = 0.8, "r4.2" = 0.8 }

[[module]]
id = "r9"
title = "Errors"

[[node]]
id = "r9.1"
title = "$recoverable"
module = "r9"
requires = ["r4.3"]

[[node]]
id = "r9.2"
title = "$question"
module = "r9"
requires = ["r9.1"]

[[node]]
id = "r9.3"
title = "Errors part project"
module = "r9"
capstone = true
requires = ["r9.1", "r9.2"]
covers = { "r9.1" = 0.8, "r9.2" = 0.8 }
EOF
  else
    cat >"$dir/rust/graph.toml" <<EOF
title = "$rust"

[[module]]
id = "r4"
title = "Ownership"

[[node]]
id = "r4.1"
title = "$moves"
module = "r4"

[[node]]
id = "r4.2"
title = "Borrowing and slices"
module = "r4"
requires = ["r4.1"]

[[node]]
id = "r4.3"
title = "Ownership part project"
module = "r4"
capstone = true
requires = ["r4.1", "r4.2"]
covers = { "r4.1" = 0.8, "r4.2" = 0.8 }

[[module]]
id = "r9"
title = "Errors"

[[node]]
id = "r9.1"
title = "$recoverable"
module = "r9"
requires = ["r4.3"]

[[node]]
id = "r9.2"
title = "$question"
module = "r9"
requires = ["r9.1"]

[[node]]
id = "r9.3"
title = "Errors part project"
module = "r9"
capstone = true
requires = ["r9.1", "r9.2"]
covers = { "r9.1" = 0.8, "r9.2" = 0.8 }
EOF
  fi
  mkdir -p "$dir/.opsimath"
  dean=$(entry t5 opsi-dean dean "" 40)
  echo '{"address":"t5","name":"opsi-dean","labels":{}}' >"$fake/get-t5"
  echo '{"address":"t2","name":"opsi-examiner","labels":{}}' >"$fake/get-t2"
  register "$dean"
  live "$(term t5 opsi-dean idle)"
  exam_record() {
    local at_min=$1
    shift
    local ex
    ex=$(entry t2 opsi-examiner examiner "" $((at_min + 10)))
    register "$dean,$ex"
    live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
    local q
    q=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago $((at_min + 5))) "$opsi" --vault "$dir" ask "Explain the key idea.")
    as "" $((at_min + 2)) reply "$q" "Answered in full."
    as t2 "$at_min" "$@"
    keep "$ex" $((at_min - 2))
  }
  case $scene in
  part-project-build)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    OPSI_NOW=$(ago 4320) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 3000) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    as t5 30 say "Ownership's lessons are worked through. Next is building the Ownership part project with the tutor."
    register ""
    live ""
    keep "$dean" 28
    ;;
  capstone-ready)
    OPSI_NOW=$(ago 4320) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 3000) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 2800) "$opsi" --vault "$dir" override rust r4.3 3 --note "built and checked" >/dev/null
    as t5 30 say "Your Ownership part project is built. Its walkthrough with the examiner is open whenever you are ready."
    register ""
    live ""
    keep "$dean" 28
    ;;
  capstone-confirmed)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    OPSI_NOW=$(ago 4320) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 3000) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 2800) "$opsi" --vault "$dir" override rust r4.3 3 --note "built and checked" >/dev/null
    OPSI_NOW=$(ago 2700) "$opsi" --vault "$dir" override rust r9.1 1 --note "placed by hand" >/dev/null
    exam=$(entry t2 opsi-examiner examiner "" 30)
    register "$dean,$exam"
    live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
    as t2 28 say "Part project walkthrough on Ownership. Walk me through what you built. No hints, and feedback at the end."
    q=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 26) "$opsi" --vault "$dir" ask "Walk through why returning a \`&str\` slice into a local \`String\` fails to compile, and show how moving ownership or borrowing from the caller fixes it.")
    as "" 15 reply "$q" "The local String is dropped when the function returns, so a slice into it would dangle. Either return the owned String or take a &str borrowed from the caller so the slice lives as long as the input."
    as t2 11 record rust r4.3 gate pass --question "ownership part project walkthrough" \
      --note "Clear on ownership transfer, borrowed slices and lifetime tie-back to the caller."
    as t2 9 say --results "Part “Ownership” is confirmed: Moves and copies, and Borrowing and slices. Next is Recoverable errors with Result."
    register "$dean"
    live "$(term t5 opsi-dean idle)"
    keep "$dean"
    keep "$exam" 5
    "$opsi" --vault "$dir" today --minutes 60 >/dev/null
    ;;
  walkthrough-partial)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    OPSI_NOW=$(ago 4320) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 3000) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 2800) "$opsi" --vault "$dir" override rust r4.3 3 --note "built and checked" >/dev/null
    OPSI_NOW=$(ago 2700) "$opsi" --vault "$dir" override rust r9.1 1 --note "placed by hand" >/dev/null
    exam=$(entry t2 opsi-examiner examiner "" 30)
    register "$dean,$exam"
    live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
    as t2 28 say "Part project walkthrough on Ownership. Walk me through what you built. No hints, and feedback at the end."
    q1=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 26) "$opsi" --vault "$dir" ask "When does a mutable borrow block another reader in your parser?")
    as "" 20 reply "$q1" "I think a mutable borrow and an immutable borrow can overlap as long as you do not write through the mutable one."
    as t2 18 record rust r4.2 review fail --question "mutable vs shared borrows" \
      --note "A mutable borrow is exclusive for its active span, even if you have not written through it yet."
    q2=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 16) "$opsi" --vault "$dir" ask "Why can your parser return slices into the caller's input without allocating, and what happens if it tried to return a slice into a local \`String\`?")
    as "" 13 reply "$q2" "The slices borrow from the caller's buffer so their lifetime is tied to the input; a local String is dropped on return, so returning a slice into it would dangle and fails to compile."
    as t2 11 record rust r4.3 gate pass --question "ownership part project walkthrough" \
      --note "Your project and move semantics are solid; one borrowing rule needs a short recap."
    as t2 9 say --results "Walkthrough passed. Moves and copies is confirmed; Borrowing and slices stays worked through for a short recap."
    register "$dean"
    live "$(term t5 opsi-dean idle)"
    keep "$dean"
    keep "$exam" 5
    "$opsi" --vault "$dir" today --minutes 60 >/dev/null
    ;;
  part-confirm)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    OPSI_NOW=$(ago 14400) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 14300) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 14200) "$opsi" --vault "$dir" override rust r4.3 3 --note "built and checked" >/dev/null
    # Five days ago: walkthrough passed on r4.3, with one miss on r4.2.
    ex_walk=$(entry t2 opsi-examiner examiner "" 7220)
    register "$dean,$ex_walk"
    live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
    q1=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 7215) "$opsi" --vault "$dir" ask "When does a mutable borrow block another reader?")
    as "" 7212 reply "$q1" "Only when you write through it."
    as t2 7210 record rust r4.2 review fail --question "mutable vs shared borrows" --note "A mutable borrow is exclusive for its active span."
    q2=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 7208) "$opsi" --vault "$dir" ask "Explain why returning a slice into a local String fails.")
    as "" 7205 reply "$q2" "The local String drops on return so the slice would dangle."
    as t2 7202 record rust r4.3 gate pass --question "ownership part project walkthrough" --note "Project and move semantics are solid; borrowing needs a short recap."
    keep "$ex_walk" 7200
    # Two days ago: tutor recapped r4.2; the hold has now passed, so one short confirming question is open today.
    echo '{"address":"t1","name":"opsi-tutor-rust","labels":{}}' >"$fake/get-t1"
    tut_recap=$(entry t1 opsi-tutor-rust tutor ',"topic":"rust"' 2900)
    register "$dean,$tut_recap"
    live "$(term t5 opsi-dean idle),$(term t1 opsi-tutor-rust idle)"
    qt=$(HC_TERMINAL_ID=t1 OPSI_NOW=$(ago 2890) "$opsi" --vault "$dir" ask "Can a shared reference overlap with an active mutable borrow?")
    as "" 2885 reply "$qt" "No — a mutable borrow is exclusive for its whole active span, even before any write happens."
    as t1 2880 record rust r4.2 lesson --note "Recapped exclusive vs shared borrow spans."
    keep "$tut_recap" 2875
    OPSI_NOW=$(ago 2000) "$opsi" --vault "$dir" override rust r9.1 1 --note "placed by hand" >/dev/null
    as t5 30 say "Your recap is done and the hold has passed. One short question with the examiner finishes Ownership."
    register ""
    live ""
    keep "$dean" 28
    ;;
  recap)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    "$opsi" --vault "$dir" today --minutes 60 >/dev/null
    OPSI_NOW=$(ago 20000) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 19000) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 18000) "$opsi" --vault "$dir" override rust r4.3 3 --note "built and checked" >/dev/null
    exam_record 14400 record rust r4.3 gate pass --question "ownership capstone"
    OPSI_NOW=$(ago 2000) "$opsi" --vault "$dir" override rust r9.1 1 --note "placed by hand" >/dev/null
    exam=$(entry t2 opsi-examiner examiner "" 30)
    register "$dean,$exam"
    live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
    as t2 25 say "A quick check on Ownership."
    q=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 24) "$opsi" --vault "$dir" ask "Does assigning a \`String\` to a second binding copy its bytes or move ownership?")
    as "" 22 reply "$q" "It copies the header and shares the buffer, so both bindings stay valid."
    as t2 20 record rust r4.1 review fail --question "String move vs copy" \
      --note "String moves ownership on assignment; the first binding is no longer usable."
    as t2 18 say --results "Quick check finished. Moves and copies slipped; a short recap is on today's plan."
    register ""
    live ""
    keep "$dean" 28
    keep "$exam" 15
    ;;
  quick-check)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    OPSI_NOW=$(ago 50000) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 49000) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 48000) "$opsi" --vault "$dir" override rust r4.3 3 --note "built and checked" >/dev/null
    exam_record 45000 record rust r4.3 gate pass --question "ownership capstone"
    exam_record 14400 record rust r4.2 review good --question "borrowing and slices"
    OPSI_NOW=$(ago 2000) "$opsi" --vault "$dir" override rust r9.1 1 --note "placed by hand" >/dev/null
    as t5 30 say "Today starts with Recoverable errors with Result. An optional quick check is at the end if you feel like one."
    register ""
    live ""
    keep "$dean" 28
    ;;
  faded)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    OPSI_NOW=$(ago 400000) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 399000) "$opsi" --vault "$dir" override rust r4.2 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 398000) "$opsi" --vault "$dir" override rust r4.3 3 --note "built and checked" >/dev/null
    exam_record 395000 record rust r4.3 gate pass --question "ownership capstone"
    exam_record 180000 record rust r4.2 review good --question "borrowing and slices"
    OPSI_NOW=$(ago 45000) "$opsi" --vault "$dir" override rust r9.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 1500) "$opsi" --vault "$dir" override rust r9.2 2 --note "placed by hand" >/dev/null
    as t5 30 say "Continue with Result and the ? operator whenever you are ready."
    register ""
    live ""
    keep "$dean" 28
    ;;
  reentry)
    "$opsi" --vault "$dir" topic hold go >/dev/null
    OPSI_NOW=$(ago 430000) "$opsi" --vault "$dir" override rust r1.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 429000) "$opsi" --vault "$dir" override rust r1.2 3 --note "built and checked" >/dev/null
    exam_record 425000 record rust r1.2 gate pass --question "basics capstone"
    OPSI_NOW=$(ago 405000) "$opsi" --vault "$dir" override rust r4.1 3 --note "placed by hand" >/dev/null
    OPSI_NOW=$(ago 404000) "$opsi" --vault "$dir" override rust r4.2 3 --note "built and checked" >/dev/null
    exam_record 400000 record rust r4.2 gate pass --question "ownership capstone"
    OPSI_NOW=$(ago 2000) "$opsi" --vault "$dir" override rust r9.1 1 --note "placed by hand" >/dev/null
    as t5 30 say "Welcome back. You can pick up with Recoverable errors with Result, or start with a sitting to see what has slipped."
    register ""
    live ""
    keep "$dean" 28
    ;;
  esac
  echo "PATH=$dir/fake-bin:\$PATH"
  exit 0
  ;;
esac

OPSI_NOW=$(ago 3000) "$opsi" --vault "$dir" override rust r9.1 3 --note "placed by hand" >/dev/null
OPSI_NOW=$(ago 2000) "$opsi" --vault "$dir" override rust r9.2 1 --note "placed by hand" >/dev/null
OPSI_NOW=$(ago 43200) "$opsi" --vault "$dir" override rust r4.1 4 --note "placed by hand" >/dev/null
case $scene in
placements | results | subjects | graded | beyond) ;;
*)
  OPSI_NOW=$(ago 4000) "$opsi" --vault "$dir" override go g3.1 1 --note "placed by hand" >/dev/null
  ;;
esac
cat >>"$dir/rust/resources.md" <<'EOF'

## r9.2

- Book 9.2 · Recoverable errors with Result https://doc.rust-lang.org/book/ch09-02-recoverable-errors-with-result.html
EOF
case $labbed in lab* | home-lab)
  echo "- Rust by Example · The ? operator https://doc.rust-lang.org/rust-by-example/std/result/question_mark.html" \
    >>"$dir/rust/resources.md"
  ;;
esac

# The lesson ran yesterday on the home scenes and the examiner's, and runs now on the others.
back=0
case $scene in home | earlier | hold | placements | empty | empty-held | asking | dean-blocked | chapters | exam | exam-long | exam-math | results | subjects | graded | beyond | ten-subjects) back=1440 ;; esac
mkdir -p "$dir/.opsimath"
dean=$(entry t5 opsi-dean dean "" 40)
tutor=$(entry t1 opsi-tutor-rust tutor ',"topic":"rust","node":"r9.2"' $((back + 25)))
echo '{"address":"t5","name":"opsi-dean","labels":{}}' >"$fake/get-t5"
echo '{"address":"t1","name":"opsi-tutor-rust","labels":{}}' >"$fake/get-t1"
if [ "$scene" = earlier ]; then
  old=$(entry t5 opsi-dean dean "" 2900)
  register "$old"
  live "$(term t5 opsi-dean idle)"
  as t5 2890 say "Welcome. I have set up **Rust** and **Go** for you. We start with Rust's errors tomorrow."
  as "" 2885 tell t5 "Sounds good. Is an hour a day enough?"
  as t5 2884 say "An hour is plenty. Some days will be shorter, and nothing is lost by a gap."
  keep "$old" 2860
fi
if [ "$scene" = days ]; then
  for n in 4 3 2 1; do
    echo "{\"address\":\"t$((5 + n))\",\"name\":\"opsi-dean\",\"labels\":{}}" >"$fake/get-t$((5 + n))"
    old=$(entry "t$((5 + n))" opsi-dean dean "" $((n * 1440 + 60)))
    register "$old"
    live "$(term "t$((5 + n))" opsi-dean idle)"
    as "t$((5 + n))" $((n * 1440 + 55)) say "Day $n back: the plan was one lesson of Rust and a quick check."
    as "" $((n * 1440 + 50)) tell "t$((5 + n))" "Fine. I have about an hour on day $n back."
    as "t$((5 + n))" $((n * 1440 + 45)) say "An hour fits both. The tutor takes it from here."
    keep "$old" $((n * 1440 + 30))
  done
fi
register "$dean,$tutor"
live "$(term t5 opsi-dean idle),$(term t1 opsi-tutor-rust idle)"

[ "$back" = 0 ] && as t5 38 say "Your plan for today: continue **Result and the ? operator**."

as t1 $((back + 20)) say "$(cat <<'EOF'
On `Ok(v)`, `?` hands you `v`. On `Err(e)`, it returns `Err(e)` at once. So:

1. The function must return a `Result` or an `Option`.
2. The error must fit the function's error type, through `From`.
3. You get the plain value back: a `u16`, not a `Result`.

This one trips on the third, and `cargo build` says so:

```rust
use std::num::ParseIntError;
fn port(s: &str) -> Result<u16, ParseIntError> {
    let n = s.parse::<u16>()?;
    n
}
```

```text
error[E0308]: mismatched types
 --> src/lib.rs:4:5
  |
2 | fn port(s: &str) -> Result<u16, ParseIntError> {
  |                     -------------------------- expected `Result<u16, ParseIntError>` because of return type
3 |     let n = s.parse::<u16>()?;
4 |     n
  |     ^ expected `Result<u16, ParseIntError>`, found `u16`
```
EOF
)"
first=$(HC_TERMINAL_ID=t1 OPSI_NOW=$(ago $((back + 19))) "$opsi" --vault "$dir" ask "Before we fix it: what does \`s.parse::<u16>()\` return here?")
as "" $((back + 18)) reply "$first" "A Result<u16, ParseIntError>."
as t1 $((back + 17)) say "Right. And \`?\` unwraps it, so \`n\` is a plain \`u16\`."
as "" $((back + 15)) tell t1 "Oh. I thought ? only checked for an error and left the value wrapped."

examiner() {
  echo '{"address":"t2","name":"opsi-examiner","labels":{}}' >"$fake/get-t2"
  exam=$(entry t2 opsi-examiner examiner "" 30)
  register "$dean,$exam"
  live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
  as t2 28 say "Two questions, across your subjects. No hints, and feedback once at the end."
  first=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 27) "$opsi" --vault "$dir" ask "Why does \`let b = a;\` leave \`a\` unusable when \`a\` is a \`Vec<i32>\`, but not when it is an \`i32\`?")
  as "" 25 reply "$first" "A Vec owns its buffer on the heap, so the assignment moves it and a is left empty. An i32 is Copy, so b gets a copy."
  as t2 24 record rust r4.1 review good --question "why a Vec moves | when a copy happens"
  second=$(HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 23) "$opsi" --vault "$dir" ask "$(cat <<'EOF'
This function reads a port from a config line. Write its body with `?`, and say what the caller gets when the line is `port=x`.

```rust
use std::num::ParseIntError;

fn parse_port(line: &str) -> Result<u16, ParseIntError> {
    let value = line.strip_prefix("port=").unwrap_or(line);
    todo!()
}
```
EOF
)")
  as "" 21 tell t2 "Does \"the caller\" mean main, or any function?"
  as t2 20 say "Any function that calls \`parse_port\`. Say what that function gets back."
}

go_note() {
  if [ "$scene" = placements ]; then
    printf '%s\n' "Go starts with a placement check, about 15 minutes." \
      "The check sets where to begin in Errors." |
      HC_TERMINAL_ID=t5 OPSI_NOW=$(ago 29) "$opsi" --vault "$dir" note resume go >/dev/null
  else
    printf '%s\n' "Errors as values is in progress." \
      "Next: wrapping errors with \`fmt.Errorf\`." |
      HC_TERMINAL_ID=t5 OPSI_NOW=$(ago 29) "$opsi" --vault "$dir" note resume go >/dev/null
  fi
}

case $scene in
asking | dean-blocked)
  printf '%s\n' \
    "Result and the ? operator is in progress." \
    "To clear up: you thought \`?\` works in any function, \`main\` included." |
    HC_TERMINAL_ID=t1 OPSI_NOW=$(ago $((back + 5))) "$opsi" --vault "$dir" note resume rust >/dev/null
  as t5 30 say "Yesterday's lesson ended with one point to clear up. Today continues with Result and the ? operator."
  go_note
  as t5 4 ask "Before we continue: would you rather pick up Result and the ? operator now, or start with Go?"
  register "$dean"
  if [ "$scene" = dean-blocked ]; then
    live "$(term t5 opsi-dean blocked)"
  else
    live "$(term t5 opsi-dean idle)"
  fi
  keep "$tutor" $((back + 3))
  keep "$dean"
  ;;
chapters)
  echo '{"address":"t4","name":"opsi-dean","labels":{}}' >"$fake/get-t4"
  echo '{"address":"t6","name":"opsi-dean","labels":{}}' >"$fake/get-t6"
  morning=$(entry t4 opsi-dean dean "" 300)
  noon=$(entry t6 opsi-dean dean "" 200)
  register "$morning,$noon,$dean"
  live "$(term t4 opsi-dean idle),$(term t6 opsi-dean idle),$(term t5 opsi-dean idle)"
  as t4 298 say "Good morning. Today: **Result and the ? operator**, then **Errors as values** in Go."
  as "" 296 tell t4 "Can Go wait until tomorrow?"
  as t4 290 say "Done: Go waits until tomorrow. Nothing is lost by the gap."
  as t6 199 say "Go is back on today's plan, as you asked."
  as "" 197 tell t6 "Thanks. I will start after lunch."
  as t5 30 say "Welcome back. Rust is first today, about 30 minutes."
  register "$dean"
  live "$(term t5 opsi-dean idle)"
  keep "$tutor" $((back + 3))
  keep "$morning" 285
  keep "$noon" 195
  keep "$dean"
  ;;
home | earlier | hold | placements | empty | empty-held | ten-subjects)
  printf '%s\n' \
    "Result and the ? operator is in progress." \
    "To clear up: you thought \`?\` works in any function, \`main\` included." \
    "The tutor starts next time from \`?\` inside \`main\`." |
    HC_TERMINAL_ID=t1 OPSI_NOW=$(ago $((back + 5))) "$opsi" --vault "$dir" note resume rust >/dev/null
  as t5 30 say "Yesterday's lesson ended with one point to clear up. Today continues with Result and the ? operator."
  go_note
  register ""
  live ""
  keep "$tutor" $((back + 3))
  keep "$dean" 28
  if [ "$scene" = placements ]; then
    "$opsi" --vault "$dir" today --minutes 120 >/dev/null
  fi
  case $scene in empty | empty-held)
    "$opsi" --vault "$dir" topic new chem >/dev/null
    printf 'title = "Chemistry"\n' >"$dir/chem/graph.toml"
    printf '%s\n' "You asked for chemistry from the start, for the lab course in spring." \
      "Planning waits until Rust's exam is done." |
      HC_TERMINAL_ID=t5 OPSI_NOW=$(ago 29) "$opsi" --vault "$dir" note resume chem >/dev/null
    [ "$scene" = empty-held ] && "$opsi" --vault "$dir" topic hold chem >/dev/null
    ;;
  esac
  if [ "$scene" = hold ]; then
    "$opsi" --vault "$dir" topic hold go --until "$(date -d '7 days' +%F)" >/dev/null
  fi
  ;;
ended | next)
  as "" 12 tell t1 "Got it: in main I need main to return a Result too."
  as t1 10 say "Exactly. That is the lesson for today: \`?\` needs a function that returns a \`Result\`, and \`main\` can be one. Next time we write our own error type."
  printf '%s\n' "Result and the ? operator is in progress." \
    "Next: our own error type." |
    HC_TERMINAL_ID=t1 OPSI_NOW=$(ago 9) "$opsi" --vault "$dir" note resume rust >/dev/null
  if [ "$scene" = next ]; then
    register "$dean"
    live "$(term t5 opsi-dean idle)"
    keep "$dean"
  else
    register ""
    live ""
    keep "$dean" 30
  fi
  keep "$tutor" 8
  ;;
struck)
  as t1 12 record rust r9.2 practice good --question "rewrite port without ?"
  register "$dean,$tutor"
  live "$(term t5 opsi-dean idle)"
  HC_TERMINAL_ID=t5 OPSI_NOW=$(ago 6) "$opsi" --vault "$dir" strike t1 \
    --reason "The tutor marked a practice as unassisted when it was helped." >/dev/null
  register "$dean"
  keep "$dean"
  keep "$tutor" 6
  as t5 5 say "I struck today's lesson from the record: the tutor counted a helped practice as your own work. Nothing you did is lost; the lesson simply does not count yet."
  ;;
writing)
  live "$(term t5 opsi-dean idle),$(term t1 opsi-tutor-rust working)"
  ;;
files)
  keep "$dean"
  keep "$tutor"
  mkdir -p "$dir/../$scene-sent"
  sent=$(cd "$dir/../$scene-sent" && pwd)
  base64 -d >"$sent/build-error.png" <<'EOF'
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
EOF
  printf '%s\n' 'error[E0308]: mismatched types' ' --> src/lib.rs:4:5' '  |' '4 |     n' \
    '  |     ^ expected `Result<u16, ParseIntError>`, found `u16`' >"$sent/cargo-build.txt"
  as "" 6 tell t1 "This is what I get when I build it." \
    --attach "$sent/build-error.png" --attach "$sent/cargo-build.txt"
  as t1 4 say "Thanks, that is the error from before: \`n\` is a \`u16\`, and the function returns a \`Result\`."
  as t1 2 ask "Let's test that. Write line 3 without \`?\`, as a \`match\` on \`s.parse::<u16>()\`. What goes in each arm?"
  ;;
callouts)
  keep "$dean"
  keep "$tutor"
  as t1 2 say "$(cat <<'EOF'
Three things to keep in mind before the exercise.

> [!note]
> `?` works on `Option` too. See [the Book's chapter](https://doc.rust-lang.org/book/ch09-02-recoverable-errors-with-result.html) for both.

> [!tip]
> Run `cargo clippy` after `cargo build`: it names the [`?` lint](https://rust-lang.github.io/rust-clippy/) when a `match` could be one.

> [!caution]
> `unwrap()` in `main` hides the error. Read [the error handling guide](https://doc.rust-lang.org/rust-by-example/error.html) before you reach for it.

> A plain quote stays a quote.
EOF
)"
  ;;
math-asides)
  keep "$dean"
  keep "$tutor"
  as t1 2 say "$(cat <<'EOF'
One law, read two ways.

> [!tip]
> Keep $V = IR$ in mind, and turn it round when you want the current:
> $$
> I = \frac{V}{R}
> $$
> A $5 resistor kit is enough to try it.

```hint
With $V = 9\,\mathrm{V}$ across $R = 4.7\,\mathrm{k\Omega}$:

$$ I = \frac{9}{4700} \approx 1.9\,\mathrm{mA} $$
```
EOF
)"
  ;;
hints)
  keep "$dean"
  keep "$tutor"
  as t1 3 say "$(cat <<'EOF'
Try the `match` yourself first. If you get stuck, open a hint.

```hint
`s.parse::<u16>()` gives a `Result<u16, ParseIntError>`. A `match` on it has two arms.
```

```hint
The `Err` arm returns early: `Err(e) => return Err(e)`. That is all `?` does.
```
EOF
)"
  as t1 2 say "$(cat <<'EOF'
One more, for after the exercise:

````hint
The steps, in order:

1. Match on the result of `parse`.
2. Return the error at once.
3. Keep the value.

```rust
let n = match s.parse::<u16>() {
    Ok(n) => n,
    Err(e) => return Err(e),
};
```
````
EOF
)"
  ;;
shell)
  register "$dean"
  live "$(term t5 opsi-dean idle)"
  as t5 6 say "$(cat <<'EOF'
Set up the project for the AI subject first:

```bash
cd ~/studies/ai
uv init --bare
uv add numpy torch matplotlib pytest
```

Then check that the tests run. Yours should end like this:

```console
$ uv run pytest -q --maxfail=1 tests/test_tensors.py::test_shapes_broadcast_across_the_batch_dimension
.                                                                        [100%]
1 passed in 0.42s
```
EOF
)"
  keep "$dean"
  ;;
exam | exam-blocked)
  OPSI_NOW=$(ago 2600) "$opsi" --vault "$dir" override rust r9.2 3 --note "placed by hand" >/dev/null
  OPSI_NOW=$(ago 2400) "$opsi" --vault "$dir" override rust r9.3 3 --note "built and checked" >/dev/null
  register "$dean"
  examiner
  [ "$scene" = exam-blocked ] && live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner blocked)"
  keep "$dean"
  keep "$exam"
  ;;
exam-long)
  register "$dean"
  echo '{"address":"t2","name":"opsi-examiner","labels":{}}' >"$fake/get-t2"
  exam=$(entry t2 opsi-examiner examiner "" 30)
  register "$dean,$exam"
  live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
  as t2 28 say "One thorough question on error propagation. Read the whole prompt before writing your answer."
  HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 23) "$opsi" --vault "$dir" ask "$(cat <<'EOF'
Consider the configuration loader below. It reads a file line by line, extracts `host` and `port` keys, validates that the port is non-zero and in range, and constructs a `ServerConfig`.

Right now the loader swallows every failure and substitutes `"localhost"` and `8080`, which hides broken configuration files in production.

```rust
use std::fs;
use std::io;
use std::num::ParseIntError;
use std::path::Path;

#[derive(Debug)]
pub enum ConfigError {
    Io(io::Error),
    MissingField(&'static str),
    InvalidPort(ParseIntError),
    ZeroPort,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
}

pub fn load_config(path: &Path) -> Result<ServerConfig, ConfigError> {
    let text = fs::read_to_string(path).map_err(ConfigError::Io)?;
    let mut host: Option<String> = None;
    let mut port: Option<u16> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(value) = line.strip_prefix("host=") {
            host = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("port=") {
            let parsed = value.trim().parse::<u16>().map_err(ConfigError::InvalidPort)?;
            if parsed == 0 {
                return Err(ConfigError::ZeroPort);
            }
            port = Some(parsed);
        }
    }
    let host = host.ok_or(ConfigError::MissingField("host"))?;
    let port = port.ok_or(ConfigError::MissingField("port"))?;
    Ok(ServerConfig { host, port })
}
```

1. Explain what happens when `load_config` receives a file containing `host=127.0.0.1` and `port=notanumber`, tracing each `?` operator in order.
2. Explain what happens if `ConfigError` implements `From<io::Error>` and `From<ParseIntError>`: which `.map_err(...)` calls disappear, and why does `ZeroPort` still need an explicit `return Err(...)`?
3. What would change if the caller is `fn main() -> Result<(), Box<dyn std::error::Error>>` — what extra trait implementations would `ConfigError` need?
EOF
)" >/dev/null
  keep "$dean"
  keep "$exam"
  ;;
exam-math)
  register "$dean"
  echo '{"address":"t2","name":"opsi-examiner","labels":{}}' >"$fake/get-t2"
  exam=$(entry t2 opsi-examiner examiner "" 30)
  register "$dean,$exam"
  live "$(term t5 opsi-dean idle),$(term t2 opsi-examiner idle)"
  as t2 28 say "One question on circuits. No hints, and feedback once at the end."
  HC_TERMINAL_ID=t2 OPSI_NOW=$(ago 23) "$opsi" --vault "$dir" ask "$(cat <<'EOF'
A capacitor $C$ charges through a resistor $R$ from a source $V_0$. Its voltage is

$$
v(t) = V_0 \left(1 - e^{-t/RC}\right)
$$

Show that at $t = RC$ it has reached about $63\%$ of $V_0$, and say what $\lim_{t \to \infty} v(t)$ is.
EOF
)" >/dev/null
  as "" 21 tell t2 'Is e here the number 2.718? And do the $5 parts matter?'
  as t2 20 say "$(cat <<'EOF'
Yes, $e \approx 2.718$, the base of the natural logarithm, so

$$
e^{-1} = \frac{1}{e} \approx 0.368
$$

What the parts cost does not matter here.
EOF
)"
  keep "$dean"
  keep "$exam"
  ;;
results | subjects | graded | beyond)
  register "$dean"
  examiner
  as "" 12 reply "$second" "let n = value.parse::<u16>()?; Ok(n). The caller gets 0 when the line is port=x."
  as t2 11 record rust r9.1 gate fail --question "what ? returns | parse_port" \
    --note "Recall was right. On the problem you said the caller gets 0 for \`port=x\`. \`?\` hands the \`Err\` from \`parse\` straight back, so the caller gets \`Err(ParseIntError)\`; nothing turns into 0."
  as t2 9 say --results "That is all for today's check. Moves and copies is confirmed. Recoverable errors with Result needs another look: \`?\` returns the error to the caller instead of a default. If you think a result is wrong, appeal it and the dean will rule on it."
  as t2 8 ask "Next is the placement check for Go, about 15 minutes. Start it now, or stop for today?"
  keep "$dean"
  if [ "$scene" = graded ] || [ "$scene" = beyond ]; then
    register "$dean"
    live "$(term t5 opsi-dean idle)"
    keep "$exam" 5
    [ "$scene" = beyond ] && "$opsi" --vault "$dir" today --minutes 20 >/dev/null
  else
    keep "$exam"
  fi
  ;;
*)
  keep "$dean"
  keep "$tutor"
  case $scene in
  lab-failed | lab-passed | lab-example)
    HC_TERMINAL_ID=t1 OPSI_NOW=$(ago 4) "$opsi" --vault "$dir" check rust r9.2 >/dev/null 2>&1 || true
    ;;
  lab-held)
    OPSI_NOW=$(ago 3) "$opsi" --vault "$dir" check rust r9.2 >/dev/null 2>&1 || true
    ;;
  esac
  [ "$scene" = blocked ] && live "$(term t5 opsi-dean idle),$(term t1 opsi-tutor-rust blocked)"
  case $scene in
  math)
    as t1 3 say "$(cat <<'EOF'
The quadratic formula gives both roots at once:

$$
x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}
$$

The first $n$ whole numbers add up to

$$ \sum_{i=1}^{n} i = \frac{n(n+1)}{2} $$

A turn by $\theta$ about the $z$ axis:

```math
R_z(\theta) = \begin{pmatrix} \cos\theta & -\sin\theta & 0 \\ \sin\theta & \cos\theta & 0 \\ 0 & 0 & 1 \end{pmatrix}
```

And the chain rule, a step at a time:

$$
\begin{aligned}
\frac{d}{dx} \sin(x^2) &= \cos(x^2) \cdot \frac{d}{dx} x^2 \\
&= \cos(x^2) \cdot 2x \\
&= 2x \cos(x^2) \\
&\approx 2x \quad \text{for small } x
\end{aligned}
$$
EOF
)"
    ;;
  math-prose)
    as t1 3 say "$(cat <<'EOF'
Ohm's law, $V = IR$, ties the three together: with a fixed resistance, doubling the current $I$ doubles the drop, and the same reading carries over to the update $\theta_{t+1} = \theta_t - \eta \nabla L(\theta_t)$ you will meet later.

The kit costs $5 and the cable $10, so $15 in all. Before you build, run `echo $HOME` and check that $PATH holds the toolchain.

This one is mistyped, $\frac{1}{$, and so is the next:

$$
\frac{1}{
$$

A series written out at length:

$$
f(x) = a_0 + a_1 x + a_2 x^2 + a_3 x^3 + a_4 x^4 + a_5 x^5 + a_6 x^6 + a_7 x^7 + a_8 x^8 + a_9 x^9 + a_{10} x^{10} + a_{11} x^{11} + \cdots
$$
EOF
)"
    ;;
  *)
    as t1 2 ask "Let's test that. Write line 3 without \`?\`, as a \`match\` on \`s.parse::<u16>()\`. What goes in each arm?"
    ;;
  esac
  ;;
esac
echo "PATH=$dir/fake-bin:\$PATH"
