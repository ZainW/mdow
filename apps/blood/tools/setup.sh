#!/bin/sh
# Fetches the packages in package.lock, and links wgpu-native v29 (headers and library) into the vendored `ui`, whose Linux renderer needs
# it. Pinned by digest; kept under ~/.local/opt and shared by every worktree.
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
root="${MDOW_WGPU:-$HOME/.local/opt/wgpu-native-29}"
url=https://github.com/gfx-rs/wgpu-native/releases/download/v29.0.1.1/wgpu-linux-x86_64-release.zip
sum=95a4d90c071005a98d03eab348beaa6b07e16eb00d1dcdb9f8348f75eb97ec5a
if [ ! -f "$root/lib/libwgpu_native.so" ]; then
  tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
  curl -fsSLo "$tmp/wgpu.zip" "$url"
  echo "$sum  $tmp/wgpu.zip" | sha256sum -c -
  mkdir -p "$root"; unzip -qo "$tmp/wgpu.zip" -d "$root"
fi
link="$here/pkg/ui/linux/third_party/wgpu"
rm -rf "$link"; mkdir -p "$link"
cp -r "$root/include" "$link/include"; mkdir -p "$link/lib"; cp "$root/lib/libwgpu_native.so" "$link/lib/"
mkdir -p "$here/bin/lib"; cp "$root/lib/libwgpu_native.so" "$here/bin/lib/"
(cd "$here" && blood pkg fetch)
