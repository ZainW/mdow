#!/bin/sh
# Draws every scene in parity/scenes.txt with the Rust app, light and dark, as a PNG and an element
# tree: what the port is compared with. Its settings are kept in a scratch folder.
#   tools/refs.sh            every scene
#   tools/refs.sh files      the scenes named
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cache="$HOME/.cache/mdow-blood-parity"
app="${MDOW_RUST:-$cache/rust-target/release/mdow}"
home="$cache/home"; mkdir -p "$home/config" "$home/data" "$home/cache" "$cache/ref/light" "$cache/ref/dark"
export XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" XDG_CACHE_HOME="$home/cache"
cd "$here/parity/docs"
grep -v '^#' "$here/parity/scenes.txt" | while IFS='|' read -r name doc flags; do
  if [ $# -gt 0 ]; then case " $* " in *" $name "*) ;; *) continue ;; esac; fi
  case "$flags" in
    *"--script scroll-"*)
      by=${flags##*scroll-}
      script="$cache/scroll-$by.json"
      # In steps, as a hand would: one jump stops at the height the list has guessed so far.
      awk -v by="$by" 'BEGIN { printf "["; for (i = 0; i * 300 < by; i++) printf "%s{\"t\":%.2f,\"type\":\"wheel\",\"x\":700,\"y\":500,\"dx\":0,\"dy\":-300}", i ? "," : "", 0.2 + i * 0.1; print "]" }' > "$script"
      flags="--script $script --at $(awk -v by="$by" 'BEGIN { print 2 + by / 3000 }')" ;;
  esac
  for theme in light dark; do
    out="$cache/ref/$theme/$name"
    # shellcheck disable=SC2086
    "$app" --snap "$out.png" --tree "$out.json" --theme "$theme" --settle $flags ${doc:+"$doc"} >"$out.log" 2>&1 \
      || echo "failed: $theme/$name: $(tail -1 "$out.log")"
  done
done
