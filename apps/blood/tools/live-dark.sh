#!/bin/sh
# tools/live.sh tools/live-dark.sh: a private session without a settings portal.
set -eu
export XDG_CURRENT_DESKTOP=KDE
export system_data=${XDG_DATA_DIRS:-/usr/local/share:/usr/share}
export GSETTINGS_BACKEND=memory
for shade in Dark Light; do
    printf '[General]\nColorScheme=Breeze%s\n' "$shade" > "$XDG_CONFIG_HOME/kdeglobals"
    export shade
    XDG_DATA_DIRS="$XDG_DATA_HOME" dbus-run-session -- sh -eu -c '
        export XDG_DATA_DIRS="$system_data"
        "$app" bidi.md >"$out/$shade.log" 2>&1 &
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
