#!/usr/bin/env bash
# Photographs the app on a demo vault inside the private session that session.sh started.
#
#   shot.sh SCENE light|dark OUT.png [WIDTH]
#
# SCENE is one of demo-vault.sh's. The app runs debug from target/debug, with the
# vault's stand-in hc first on PATH. The window fills the 800 px high output, WIDTH
# wide (default 1280). The app stays running until the next shot, so it can be driven
# with in.sh, wtype and grim in between; KEEP=1 leaves it running after the shot too.
# Each shot starts with no remembered theme.
set -eu
app=$(cd "$(dirname "$0")/.." && pwd)
scene=$1
theme=$2
out=$3
width=${4:-1280}
run=$app/target/session
vault=$app/target/demo/$scene
opsi=${OPSI:-$app/../target/debug/opsi}
inside() { "$app/tools/in.sh" "$@"; }

[ -f "$run/pid" ] && kill "$(cat "$run/pid")" 2>/dev/null || true
OPSI=$opsi "$app/tools/demo-vault.sh" "$vault" "$scene" >/dev/null
mkdir -p "$(dirname "$out")"
# Each wtype call adds and removes the seat's only keyboard, which loses keys. One
# long-lived call keeps a keyboard on the seat.
if ! [ -f "$run/keeper" ] || ! kill -0 "$(cat "$run/keeper")" 2>/dev/null; then
  "$app/tools/in.sh" wtype -s 86400000 -k F24 &
  echo $! >"$run/keeper"
fi
inside swaymsg -q -- output HEADLESS-1 mode --custom "${width}x800@60Hz"
bin=$run/bin
mkdir -p "$bin"
ln -sf "$opsi" "$bin/opsi"
rm -f "$run/config/opsimath/theme"
PATH="$vault/fake-bin:$bin:$PATH" "$app/tools/in.sh" "$app/target/debug/opsimath" "$vault" >"$run/app.log" 2>&1 &
echo $! >"$run/pid"
sleep "${WAIT:-6}"
if [ "$theme" = dark ]; then
  inside wtype -M ctrl -M shift -k t -m shift -m ctrl
  inside wtype -M ctrl -M shift -k t -m shift -m ctrl
  sleep 0.8
fi
inside grim "$out"
[ "${KEEP:-}" = 1 ] || { kill "$(cat "$run/pid")" 2>/dev/null || true; rm -f "$run/pid"; }
