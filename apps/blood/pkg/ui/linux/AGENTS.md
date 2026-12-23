# pkg/ui/linux — the Linux host behind `ui.Window` (`pkg/ui/window/shell.blood`).

Wayland (xdg-shell, X11 fallback) or headless shell, a Vulkan renderer written against `webgpu.h`, which `pkg/bgpu-native` answers with `bgpu` (`shaders.wgsl.inc`, the port of
`../mac/shaders.metal.inc`), and HarfBuzz + FreeType + Fontconfig text. It reads `../mac/ui_types.h` (derived from
`../gpu/abi.blood`) and speaks the Mac host's `HostEvent` codes: Ctrl arrives as Cmd (bit 0), Super as the Mac's Ctrl (bit 3).

## The first check
`blood test pkg/ui/linux_shell_tests.blood` (plain and `BLOOD_RT_SCRUB=1`): clang-23 `-std=c23 -Wall -Wextra -Wshadow -Werror`
on the translation units in `linux_c()` (`shell_linux.c` includes the Wayland and X11 backends), then `smoke_linux.c` headless through real Vulkan into a checked PNG. On Linux these need
`libwayland-dev libfreetype-dev libharfbuzz-dev libfontconfig-dev libxkbcommon-dev libxcb1-dev` (plus optional `libxcb-randr0-dev`), wgpu-native v29 in
`/usr/local/{include/webgpu,lib}`; the compile check skips without the pkg-config flags or `webgpu.h`, and the render check skips without the flags or `libwgpu_native.so`. The smoke also needs a Vulkan driver (`mesa-vulkan-drivers` gives lavapipe).

## Traps
- The program has no WGSL compiler. After changing `shaders.wgsl.inc` run `blood run shaders.main`, which writes `shaders_spirv.h`; the test of `pkg/shaders` fails until you do.
- `third_party/` is `wayland-scanner` output (1.22 for xdg-shell and xdg-decoration-unstable-v1; 1.26 for text-input-v3, fractional-scale-v1, viewporter, pointer-gestures-unstable-v1, cursor-shape-v1 and the tablet-v2 code cursor-shape refers to); regenerate, never hand-edit. Those optional protocols are `#include`d by `wayland_linux.c`, not `protocols_linux.c`: tests link the shell with a fixed list of files. There is no AT-SPI here: the app speaks it (`pkg/atspi`).
- WGSL storage carries no f16: each `f16x4` is `vec2<u32>` read by `unpack2x16float`; `meta` is `info` (reserved word).
- App-specific desktop host pieces (icons, SVG, dictionary, media, notifications, tabs, file watching, daemon socket) stay in each app's own host layer.
