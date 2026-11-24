#!/usr/bin/env bash
# Runs a command inside the private headless session that session.sh started.
app=$(cd "$(dirname "$0")/.." && pwd)
unset DISPLAY HYPRLAND_INSTANCE_SIGNATURE HC_TERMINAL_ID
. "$app/target/session/env"
exec "$@"
