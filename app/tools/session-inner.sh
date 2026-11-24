#!/usr/bin/env bash
set -eu
app=$1
run=$2
/usr/lib/at-spi-bus-launcher --launch-immediately >"$run/atspi.log" 2>&1 &
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 sway -c "$app/tools/sway.conf" >"$run/sway.log" 2>&1 &
sway=$!
for _ in $(seq 100); do
  ls "$XDG_RUNTIME_DIR"/wayland-* >/dev/null 2>&1 && break
  sleep 0.1
done
display=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-? | head -1)")
{
  echo "export XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR"
  echo "export XDG_CONFIG_HOME=$XDG_CONFIG_HOME"
  echo "export DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS"
  echo "export WAYLAND_DISPLAY=$display"
  echo "export SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock | head -1)"
} >"$run/env"
wait $sway
