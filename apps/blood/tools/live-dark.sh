#!/bin/sh
# tools/live.sh tools/live-dark.sh: a private session without a settings portal.
set -eu
export XDG_CURRENT_DESKTOP=KDE
export HOME="$XDG_DATA_HOME"
sed '/standard_session_servicedirs/d' /usr/share/dbus-1/session.conf > "$out/bus.conf"
export GSETTINGS_BACKEND=memory
for shade in Dark Light; do
    printf '[General]\nColorScheme=Breeze%s\n' "$shade" > "$XDG_CONFIG_HOME/kdeglobals"
    export shade
    dbus-run-session --config-file="$out/bus.conf" -- sh -eu -c '
        "$app" ../more/bidi.md >"$out/$shade.log" 2>&1 &
        pid=$!
        trap "kill $pid 2>/dev/null || true" EXIT
        for n in $(seq 1 100); do
            kill -0 "$pid"
            if swaymsg -t get_tree | grep -q com.zain.mdow-blood; then break; fi
            sleep .1
        done
        sleep .5
        kill -0 "$pid"
        grim "$out/$shade.png"
        kill "$pid"
        wait "$pid" || true
    '
done
for shade in Dark Light; do
    magick "$out/$shade.png" -format "%[fx:mean]\n" info:
done | awk 'NR==1 {dark=$1} NR==2 {light=$1} END {print "Dark:",dark,"Light:",light; exit !(NR==2 && dark > 0 && dark < 0.5 && light > 0.5)}'
