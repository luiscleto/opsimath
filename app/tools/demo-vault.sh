#!/usr/bin/env bash
# Builds a vault for trying the app without agents: two subjects, a conversation and a
# stand-in `hc` that serves the live sessions from files, as tests/journey.rs does.
#
#   demo-vault.sh DIR home|lesson|writing
#
# home: no session open, yesterday's resume note, the dean's words from today.
# lesson: an idle tutor whose question waits for the learner.
# writing: the tutor works on the learner's last message.
#
# Run the app with the PATH it prints, so `opsi` finds the stand-in `hc` and starts no
# real session. A session the app starts shows as working until DIR/fake-hc/ls changes.
# A file DIR/fake-hc/refuse-<terminal> makes sends to that terminal fail.
# OPSI is the opsi binary to use (default: opsi on PATH).
set -eu
dir=$1
scene=$2
opsi=${OPSI:-opsi}
rm -rf "$dir"
mkdir -p "$dir/fake-bin" "$dir/fake-hc"
dir=$(cd "$dir" && pwd)
fake=$dir/fake-hc

cat >"$dir/fake-bin/hc" <<EOF
#!/bin/sh
dir='$fake'
case "\$1" in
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
chmod +x "$dir/fake-bin/hc" "$dir/fake-bin/herdr-app"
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
entry() { printf '{"id":"%s","name":"%s","role":"%s"%s,"started":"%s"}' "$1" "$2" "$3" "$4" "$(ago "$5")"; }
live() { printf '{"terminals":[%s]}\n' "$1" >"$fake/ls"; }
term() { printf '{"address":"%s","name":"%s","status":"%s"}' "$1" "$2" "$3"; }

echo '{"terminals":[]}' >"$fake/ls"
"$opsi" init "$dir" --agent claude >/dev/null
printf '\n[learner]\nchannel = true\n' >>"$dir/opsimath.toml"
"$opsi" --vault "$dir" topic new rust >/dev/null
"$opsi" --vault "$dir" topic new go >/dev/null
cat >"$dir/rust/graph.toml" <<'EOF'
title = "Rust"

[[module]]
id = "r9"
title = "Errors"

[[node]]
id = "r9.1"
title = "Recoverable errors with Result"
module = "r9"

[[node]]
id = "r9.2"
title = "Result and the ? operator"
module = "r9"
requires = ["r9.1"]
EOF
cat >"$dir/go/graph.toml" <<'EOF'
title = "Go"

[[module]]
id = "g3"
title = "Errors"

[[node]]
id = "g3.1"
title = "Errors as values"
module = "g3"
EOF
OPSI_NOW=$(ago 3000) "$opsi" --vault "$dir" override rust r9.1 3 --note "placed by hand" >/dev/null

# The lesson ran yesterday on the home scene, and runs now on the others.
back=0
[ "$scene" = home ] && back=1440
dean=$(entry t5 opsi-dean dean "" 40)
tutor=$(entry t1 opsi-tutor-rust tutor ',"topic":"rust","node":"r9.2"' $((back + 25)))
echo '{"address":"t5","name":"opsi-dean","labels":{}}' >"$fake/get-t5"
echo '{"address":"t1","name":"opsi-tutor-rust","labels":{}}' >"$fake/get-t1"
register "$dean,$tutor"
live "$(term t5 opsi-dean idle),$(term t1 opsi-tutor-rust idle)"

[ "$scene" = home ] || as t5 38 say "Your plan for today: the exam on **Recoverable errors with Result**, then **Result and the ? operator**."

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

case $scene in
home)
  printf '%s\n' \
    "Result and the ? operator reached 'can follow along'." \
    "To clear up: you thought \`?\` works in any function, \`main\` included." \
    "The tutor starts next time from \`?\` inside \`main\`." |
    HC_TERMINAL_ID=t1 OPSI_NOW=$(ago $((back + 5))) "$opsi" --vault "$dir" note resume rust >/dev/null
  as t5 30 say "Yesterday's lesson ended with one point to clear up. Today starts with an exam."
  register ""
  live ""
  ;;
writing)
  live "$(term t5 opsi-dean idle),$(term t1 opsi-tutor-rust working)"
  ;;
*)
  as t1 2 ask "Let's test that. Write line 3 without \`?\`, as a \`match\` on \`s.parse::<u16>()\`. What goes in each arm?"
  ;;
esac
echo "PATH=$dir/fake-bin:\$PATH"
