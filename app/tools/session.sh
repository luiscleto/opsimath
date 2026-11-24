#!/usr/bin/env bash
# Starts a private headless sway with its own runtime dir, D-Bus session and AT-SPI bus,
# so the app can run and be photographed without touching the desktop. It writes the
# session's environment to target/session/env and runs until sway exits.
set -eu
app=$(cd "$(dirname "$0")/.." && pwd)
run=$app/target/session
mkdir -p "$run/rt" && chmod 700 "$run/rt"
rm -f "$run/env" "$run/rt"/wayland-*
env -i HOME="$HOME" PATH="$PATH" USER="$USER" LANG="${LANG:-C.UTF-8}" \
  XDG_RUNTIME_DIR="$run/rt" XDG_CONFIG_HOME="$run/config" \
  dbus-run-session -- bash "$app/tools/session-inner.sh" "$app" "$run"
