#!/usr/bin/env bash
# Builds Mdow written in Blood and installs it for the current user, beside the Rust one: the
# program, its GPU library and its fonts under ~/.local/lib/mdow-blood (or $PREFIX), a command
# `mdow-blood`, a desktop entry and an icon.
#   tools/install.sh
#   PREFIX=/usr/local sudo -E tools/install.sh
#   tools/install.sh --uninstall
set -euo pipefail
cd "$(dirname "$0")/.."

APP_ID="com.zain.mdow-blood"
PREFIX="${PREFIX:-$HOME/.local}"
HOME_DIR="$PREFIX/lib/mdow-blood"
BIN="$PREFIX/bin/mdow-blood"
DESKTOP="$PREFIX/share/applications/$APP_ID.desktop"
ICON="$PREFIX/share/icons/hicolor/scalable/apps/$APP_ID.svg"

refresh() {
  command -v update-desktop-database >/dev/null && update-desktop-database -q "$PREFIX/share/applications" || true
  # Only refresh an icon cache that already exists; a new one in ~/.local would go stale.
  if [[ -f "$PREFIX/share/icons/hicolor/icon-theme.cache" ]] && command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -q -t -f "$PREFIX/share/icons/hicolor" || true
  fi
}

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f -- "$BIN" "$DESKTOP" "$ICON"
  rm -rf -- "${HOME_DIR:?}"
  refresh
  echo "Removed Mdow (Blood) from $PREFIX"
  exit 0
fi

command -v blood >/dev/null || { echo "Install Blood first: https://github.com/anomalyco/blood" >&2; exit 1; }
[[ -f pkg/ui/linux/third_party/wgpu/lib/libwgpu_native.so ]] || tools/setup.sh
echo "Building Mdow (release)…"
blood build mdow.main --release -o bin/mdow-release

install -Dm755 bin/mdow-release "$HOME_DIR/mdow"
install -Dm755 pkg/ui/linux/third_party/wgpu/lib/libwgpu_native.so "$HOME_DIR/lib/libwgpu_native.so"
strip --strip-unneeded "$HOME_DIR/lib/libwgpu_native.so"
rm -rf -- "${HOME_DIR:?}/assets"
cp -r kit/assets "$HOME_DIR/assets"
# The math font, which `media` looks for beside the program.
install -m644 media/assets/STIXTwoMath-Regular.otf media/assets/STIXTwoMath-OFL.txt "$HOME_DIR/assets/"
install -d "$(dirname "$BIN")" "$(dirname "$DESKTOP")"
ln -sf "$HOME_DIR/mdow" "$BIN"
sed "s|@BINDIR@|$PREFIX/bin|g" "packaging/$APP_ID.desktop.in" >"$DESKTOP"
chmod 644 "$DESKTOP"
install -Dm644 packaging/mdow-logo.svg "$ICON"
refresh
echo "Installed $BIN"
case ":$PATH:" in
  *":$PREFIX/bin:"*) ;;
  *) echo "Note: $PREFIX/bin is not on your PATH." ;;
esac
