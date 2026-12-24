#!/usr/bin/env bash
# Builds "Mdow (Blood).app" for Apple silicon into dist/. Run it on a Mac; nothing is uploaded.
#   tools/package-mac.sh             # the bundle
#   tools/package-mac.sh --install   # and a copy of it in ~/Applications (DEST=… to change)
#   SIGN_IDENTITY="Developer ID Application: …"
#                                    # sign for distribution; without it the signature is ad hoc,
#                                    # which runs here and Gatekeeper refuses once downloaded
#
# Its id, name and files are its own, so the Rust app is never touched.
set -euo pipefail

cd "$(dirname "$0")/.."
install=''
case ${1:-} in
  '') ;;
  --install) install=1 ;;
  *) echo "usage: tools/package-mac.sh [--install]" >&2; exit 2 ;;
esac
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "package-mac.sh runs on a Mac with Apple silicon" >&2; exit 1; }
# The shaders are compiled ahead of time: a stale library would be compiled again at every start.
sh pkg/ui/mac/build-metallib.sh --check

app="dist/Mdow (Blood).app"
inside=$app/Contents
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
version=$(sed -n 's/^pub const VERSION: str = "\(.*\)"/\1/p' app/options.blood)
[ -n "$version" ] || { echo "no version in app/options.blood" >&2; exit 1; }

blood build mdow.main --release -o "$work/mdow-blood"
rm -rf "$app"
mkdir -p "$inside"/MacOS "$inside"/Resources
# The SDK it was built with, or macOS runs it in a compatibility mode.
xcrun vtool -set-build-version macos 15.0 "$(xcrun --sdk macosx --show-sdk-version)" -replace -output "$inside/MacOS/mdow-blood" "$work/mdow-blood"
chmod 755 "$inside/MacOS/mdow-blood"
sed -e "s/__VERSION__/$version/" -e "s/__BUILD__/${BUILD:-$version}/" packaging/macos/Info.plist >"$inside/Info.plist"
printf 'APPL????' >"$inside/PkgInfo"
cp packaging/macos/AppIcon.icns "$inside/Resources/"
cp -R kit/assets "$inside/Resources/assets"
# The math font, which `media` looks for beside the others.
cp media/assets/STIXTwoMath-Regular.otf media/assets/STIXTwoMath-OFL.txt "$inside/Resources/assets/"
cp ../../LICENSE "$inside/Resources/LICENSE.txt"

if [ -n "${SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$app"
else
  codesign --force --timestamp=none --sign - "$app"
fi
codesign --verify --strict "$app"

# It starts from an empty environment with only what's packed, and needs nothing outside the system.
said=$(env -i "$inside/MacOS/mdow-blood" --version)
[ "$said" = "mdow $version" ] || { echo "the app says '$said', not 'mdow $version'" >&2; exit 1; }
if otool -L "$inside/MacOS/mdow-blood" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/Library/)'; then echo "it needs a library that isn't the system's" >&2; exit 1; fi
echo "Built $app ($version), $(du -sk "$app" | cut -f1) KB"

if [ -n "$install" ]; then
  dest=${DEST:-$HOME/Applications}
  mkdir -p "$dest"
  # Beside it and then into place, so one that's cut short leaves the old one.
  rm -rf "$dest/.Mdow (Blood).app.new"
  ditto "$app" "$dest/.Mdow (Blood).app.new"
  rm -rf "$dest/Mdow (Blood).app"
  mv "$dest/.Mdow (Blood).app.new" "$dest/Mdow (Blood).app"
  echo "Installed $dest/Mdow (Blood).app. Quit it and open it again if it's running."
fi
