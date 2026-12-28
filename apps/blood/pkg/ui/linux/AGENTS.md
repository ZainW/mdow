# pkg/ui/linux — the Linux host behind `ui.Window` (`pkg/ui/window/shell.blood`).

Wayland (xdg-shell and optional layer-shell, X11 fallback) or headless shell, a Vulkan renderer written against `webgpu.h`, which `pkg/bgpu-native` answers with `bgpu` (`shaders.wgsl.inc`, the port of
`../mac/shaders.metal.inc`), and HarfBuzz + FreeType + Fontconfig text. It reads `../mac/ui_types.h` (derived from
`../gpu/abi.blood`) and speaks the Mac host's `HostEvent` codes: Ctrl arrives as Cmd (bit 0), Super as the Mac's Ctrl (bit 3).

## The first check
`blood test pkg/ui/linux_shell_tests.blood` (plain and `BLOOD_RT_SCRUB=1`): clang-23 `-std=c23 -Wall -Wextra -Wshadow -Werror`
on the translation units in `linux_c()` (`shell_linux.c` includes the Wayland and X11 backends), then `smoke_linux.c` headless through real Vulkan into a checked PNG. On Linux these need
`libwayland-dev libfreetype-dev libharfbuzz-dev libfribidi-dev libfontconfig-dev libxkbcommon-dev libxcb1-dev` (plus optional `libxcb-randr0-dev`) and the vendored `pkg/bgpu-native` (`bgpu`, not `wgpu-native`); the compile check runs with the pkg-config flags, while the render probes that link `libwgpu_native.so` skip. The smoke also needs a Vulkan driver (`mesa-vulkan-drivers` gives lavapipe).

## Wayland panels and HUDs

`Window.open` uses `zwlr_layer_shell_v1` when advertised: `FloatingPanel` defaults to Top with on-demand focus and `OverlayHud` to Overlay without focus. `PanelFocus.NoKey` and HUDs always disable keyboard input. On protocol versions before v4, on-demand becomes None; exclusive focus requires an explicit request. Standard windows keep xdg-shell. Without layer-shell (e.g. GNOME), panels and HUDs also use xdg-shell: the compositor controls placement and stacking, and layer options have no effect. The existing X11 fallback still applies if Wayland opening fails.

To pin a 32-point bar across the top of the first output, in a scope providing `ui.WindowHost` and `ui.WaylandHost`:

```blood
let bar = ui.Window.open_layer(640.0, 32.0, "Status", .Dark, .FloatingPanel {}, ui.WaylandOptions {
    top: .Some(0), left: .Some(0), right: .Some(0)
    exclusive_zone: 32, keyboard: .None, output: .Some(0)
})
let pinned = bar.uses_layer_shell()
```

Each specified edge anchors with that margin. Opposite anchors let the compositor size that axis; other axes use the window size. Omit `output` for compositor choice. `uses_layer_shell()` checks the live window's role, including after adoption.

Run `blood test pkg/ui/window/wayland_tests.blood` with `DISPLAY` unset and `WAYLAND_DISPLAY` pointing to an isolated compositor. Set `BLOOD_UI_TEST_WAYLAND_ROLE=layer` for Sway or `=xdg` for Weston to exercise real windows. The live test skips by default.

`protocols/` contains unmodified `wayland-scanner` 1.23.1 output from [wlr-protocols](https://github.com/swaywm/wlr-protocols/blob/b010a03648b88d143236de193bddbfea0c08bc84/unstable/wlr-layer-shell-unstable-v1.xml). Regenerate with `client-header` and `private-code` as for xdg-shell. `wayland_linux.c` includes both files inside the optional desktop-header guard so the standalone Linux smoke build and the package link the same protocol.

## Traps
- The program has no WGSL compiler. After changing `shaders.wgsl.inc` run `blood run shaders.main`, which writes `shaders_spirv.h`; the test of `pkg/shaders` fails until you do.
- `third_party/` is `wayland-scanner` output (1.22 for xdg-shell and xdg-decoration-unstable-v1; 1.26 for text-input-v3, fractional-scale-v1, viewporter, pointer-gestures-unstable-v1, cursor-shape-v1 and the tablet-v2 code cursor-shape refers to); regenerate, never hand-edit. Those optional protocols are `#include`d by `wayland_linux.c`, not `protocols_linux.c`: tests link the shell with a fixed list of files. There is no AT-SPI here: the app speaks it (`pkg/atspi`).
- WGSL storage carries no f16: each `f16x4` is `vec2<u32>` read by `unpack2x16float`; `meta` is `info` (reserved word).
- App-specific desktop host pieces (icons, SVG, dictionary, media, notifications, tabs, file watching, daemon socket) stay in each app's own host layer.
