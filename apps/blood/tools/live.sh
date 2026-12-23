#!/bin/sh
# Runs a script against the real app in a private headless sway: nothing shows on your own desktop,
# and its settings are a scratch folder's. The script finds `$app` (the binary), `$out` (a folder for
# what it saves) and, from sway, `swaymsg`, `grim` and `wtype`.
#   tools/live.sh check.sh [out]
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
script=$(realpath "$1"); out=${2:-$HOME/.cache/mdow-blood-parity/scratch/live}
mkdir -p "$out"; out=$(realpath "$out")
work=$(mktemp -d "${TMPDIR:-/tmp}/mdow-live.XXXXXX"); mkdir -m 700 "$work/run"
export XDG_RUNTIME_DIR="$work/run" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache" XDG_STATE_HOME="$work/state"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME"
unset WAYLAND_DISPLAY DISPLAY SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE DBUS_SESSION_BUS_ADDRESS
printf 'output HEADLESS-1 resolution 2360x1600 scale 2\ndefault_border none\nfocus_on_window_activation focus\n' > "$work/sway.cfg"
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 sway -c "$work/sway.cfg" > "$out/sway.log" 2>&1 &
sway=$!
trap 'kill $sway 2>/dev/null || true; wait $sway 2>/dev/null || true; rm -rf "$work"' EXIT
i=0; while [ $i -lt 40 ] && [ ! -S "$XDG_RUNTIME_DIR/wayland-1" ]; do sleep 0.1; i=$((i + 1)); done
export WAYLAND_DISPLAY=wayland-1 LD_LIBRARY_PATH="$here/bin/lib" app="${MDOW_APP:-$here/bin/mdow}" out
SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock); export SWAYSOCK
cd "$here/parity/docs"; sh -eu "$script"
