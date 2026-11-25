#!/usr/bin/env bash
# Starts a private headless sway with its own runtime dir, D-Bus session and AT-SPI bus,
# so the app can run and be photographed without touching the desktop. It writes the
# session's environment to target/session/env and runs until sway exits.
#
# The runtime dir is a new folder of its own under the user's runtime dir, or /tmp,
# removed when sway exits: sway's socket path must fit in 107 bytes, which a folder under
# a deep checkout does not.
set -eu
app=$(cd "$(dirname "$0")/.." && pwd)
run=$app/target/session
rt=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/opsimath-session.XXXXXX")
# Portals and gvfs may mount folders of their own in it, and a portal may still be
# stopping when sway exits; their folders go first, for a few seconds if need be.
cleanup() {
  for _ in 1 2 3 4 5; do
    for mount in "$rt"/*; do
      if mountpoint -q "$mount"; then fusermount3 -uz "$mount" 2>/dev/null || true; fi
    done
    rm -rf "$rt" 2>/dev/null && [ ! -e "$rt" ] && return
    sleep 1
  done
}
trap cleanup EXIT
mkdir -p "$run"
rm -f "$run/env"
env -i HOME="$HOME" PATH="$PATH" USER="$USER" LANG="${LANG:-C.UTF-8}" \
  XDG_RUNTIME_DIR="$rt" XDG_CONFIG_HOME="$run/config" GVFS_DISABLE_FUSE=1 \
  dbus-run-session -- bash "$app/tools/session-inner.sh" "$app" "$run"
