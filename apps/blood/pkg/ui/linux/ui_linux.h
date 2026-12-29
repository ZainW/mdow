// Linux-specific C interface on top of the shared WindowHost ABI (../ui_host_abi.h):
// optional Wayland/X11/wgpu/HarfBuzz/AT-SPI header probes, ELF .deplibs, blood_linux_* smoke
// entry points, and internal text/GPU/a11y renderer interfaces.
#pragma once
#if !defined(__clang__) && defined(__GNUC__)
#include <stdint.h>
#define blood_f32x4_defined
typedef float blood_f32x4 __attribute__((vector_size(16)));
#define blood_f32x2_defined
typedef float blood_f32x2 __attribute__((vector_size(8)));
#define blood_u32x4_defined
typedef uint32_t blood_u32x4 __attribute__((vector_size(16)));
#ifdef __FLT16_MANT_DIG__
#define blood_f16x4_defined
typedef _Float16 blood_f16x4 __attribute__((vector_size(8)));
#define blood_f16x2_defined
typedef _Float16 blood_f16x2 __attribute__((vector_size(4)));
#else
#define blood_f16x4_defined
typedef uint16_t blood_f16x4 __attribute__((vector_size(8)));
#define blood_f16x2_defined
typedef uint16_t blood_f16x2 __attribute__((vector_size(4)));
#endif
#endif
#include "../ui_host_abi.h"

// Optional desktop headers: headless Linux hosts without -dev packages compile fail-closed stubs
// (NULL / 0 / false with errno = ENOSYS) instead of failing the whole batch at C compile time.
#if defined(__has_include)
#  if !defined(UI_LINUX_HAS_SHELL) && \
      (!defined(UI_LINUX_HAS_WAYLAND_PROTO) || UI_LINUX_HAS_WAYLAND_PROTO) && \
      __has_include(<wayland-client.h>) && __has_include(<wayland-util.h>) && \
      __has_include(<xcb/xcb.h>) && __has_include(<xkbcommon/xkbcommon.h>) && \
      __has_include(<xkbcommon/xkbcommon-keysyms.h>)
#    define UI_LINUX_HAS_SHELL 1
#  endif
#  if !defined(UI_LINUX_HAS_WAYLAND_PROTO) && defined(UI_LINUX_HAS_SHELL) && UI_LINUX_HAS_SHELL && \
      __has_include(<wayland-util.h>)
#    define UI_LINUX_HAS_WAYLAND_PROTO 1
#  endif
#  if !defined(UI_LINUX_HAS_XRANDR) && defined(UI_LINUX_HAS_SHELL) && UI_LINUX_HAS_SHELL && \
      __has_include(<xcb/randr.h>)
#    define UI_LINUX_HAS_XRANDR 1
#  endif
#  if !defined(UI_LINUX_HAS_TEXT_INPUT) && defined(UI_LINUX_HAS_WAYLAND_PROTO) && \
      UI_LINUX_HAS_WAYLAND_PROTO && \
      __has_include("third_party/text-input-unstable-v3-client-protocol.h")
#    define UI_LINUX_HAS_TEXT_INPUT 1
#  endif
#  if defined(UI_LINUX_HAS_WAYLAND_PROTO) && __has_include("third_party/fractional-scale-v1-client-protocol.h") && \
      __has_include("third_party/viewporter-client-protocol.h")
#    define UI_LINUX_HAS_FRACTIONAL_SCALE 1
#  endif
#  if defined(UI_LINUX_HAS_WAYLAND_PROTO) && __has_include("third_party/cursor-shape-v1-client-protocol.h")
#    define UI_LINUX_HAS_CURSOR_SHAPE 1
#  endif
#  if defined(UI_LINUX_HAS_WAYLAND_PROTO) && __has_include("third_party/pointer-gestures-unstable-v1-client-protocol.h")
#    define UI_LINUX_HAS_GESTURES 1
#  endif
#  if !defined(UI_LINUX_HAS_WGPU) && __has_include("../../bgpu-native/include/webgpu/wgpu.h")
#    define UI_LINUX_HAS_WGPU 1
#  endif
#  if !defined(UI_LINUX_HAS_TEXT) && __has_include(<fontconfig/fontconfig.h>) && \
      __has_include(<ft2build.h>) && __has_include(<hb.h>) && __has_include(<hb-ft.h>)
#    define UI_LINUX_HAS_TEXT 1
#  endif
#endif
#ifndef UI_LINUX_HAS_SHELL
#  define UI_LINUX_HAS_SHELL 0
#endif
#ifndef UI_LINUX_HAS_WAYLAND_PROTO
#  define UI_LINUX_HAS_WAYLAND_PROTO 0
#endif
#ifndef UI_LINUX_HAS_XRANDR
#  define UI_LINUX_HAS_XRANDR 0
#endif
#ifndef UI_LINUX_HAS_TEXT_INPUT
#  define UI_LINUX_HAS_TEXT_INPUT 0
#endif
#ifndef UI_LINUX_HAS_FRACTIONAL_SCALE
#  define UI_LINUX_HAS_FRACTIONAL_SCALE 0
#endif
#ifndef UI_LINUX_HAS_CURSOR_SHAPE
#  define UI_LINUX_HAS_CURSOR_SHAPE 0
#endif
#ifndef UI_LINUX_HAS_WGPU
#  define UI_LINUX_HAS_WGPU 0
#endif
#ifndef UI_LINUX_HAS_TEXT
#  define UI_LINUX_HAS_TEXT 0
#endif
#if UI_LINUX_HAS_SHELL && !UI_LINUX_HAS_WAYLAND_PROTO
#  error "UI_LINUX_HAS_SHELL=1 requires UI_LINUX_HAS_WAYLAND_PROTO=1"
#endif

// On ELF (Clang or GCC), emit NUL-terminated `.blood.deplibs` records only when the matching
// system headers were present above, so headless links never require desktop -dev libs. Using a
// data section avoids inline asm, keeping external `-fno-gnu-inline-asm` builds working.
#if defined(__ELF__) && (defined(__clang__) || defined(__GNUC__))
#  define UI_LINUX_DEP_CAT_(a, b) a##b
#  define UI_LINUX_DEP_CAT(a, b) UI_LINUX_DEP_CAT_(a, b)
#  define UI_LINUX_DEP_LIB(lib) \
     static const char UI_LINUX_DEP_CAT(ui_linux_deplib_, __LINE__)[] \
       __attribute__((used, section(".blood.deplibs"), aligned(1))) = lib
#else
#  define UI_LINUX_DEP_LIB(lib) extern int ui_linux_deplib_unused(void)
#endif

#ifdef __cplusplus
extern "C" {
#endif

// Native Linux C entry points (also called by smoke_linux.c). HostEvent uses the shared wire
// format (UI_KEY_* and UI_MOD_* in ../ui_host_abi.h) across macOS, Linux, and Windows.
uint64_t blood_linux_open(uint64_t w, uint64_t h, const uint8_t *title, uint64_t title_len);
uint64_t blood_linux_open_kind(uint64_t w, uint64_t h, const uint8_t *title, uint64_t title_len, uint64_t kind);
uint64_t blood_linux_set_visible(uint64_t host, uint64_t visible);
uint64_t blood_linux_post_event(uint64_t host, uint64_t kind, uint64_t mods, int64_t a, int64_t b);
uint64_t blood_linux_poll(uint64_t host, uint64_t wait_ms, HostEvent *ev_buf, uint64_t ev_cap);
uint64_t blood_ui_take_drop(uint64_t host, uint8_t *out, uint64_t cap);
void     blood_ui_raise(uint64_t host, const uint8_t *token, uint64_t len);
uint64_t blood_ui_request_activation_token(uint64_t host);
uint64_t blood_ui_take_activation_token(uint64_t host, uint8_t *out, uint64_t cap);
uint64_t blood_ui_set_app_id(const uint8_t *id, uint64_t len);
void     blood_ui_warm_up(void);
uint64_t blood_ui_cardless(void);
uint64_t blood_ui_paint_apart(uint64_t host, uint64_t next_milli);
uint64_t blood_linux_present(
    uint64_t host,
    const QuadInst *quads, uint64_t quad_count,
    const TextRun *runs, uint64_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    const StrokeInst *strokes, uint64_t stroke_count,
    const ImageInst *images, uint64_t image_count,
    const ClipRect *clips, uint64_t clip_count,
    uint64_t flags,
    uint64_t sidebar_w_milli
);
uint64_t blood_linux_close(uint64_t host);
// Wakes a UI thread blocked in blood_ui_poll, blood_ui_poll_live, or blood_ui_wait
// (windowed or headless) without a host handle. Race-free and safe from any thread.
void     blood_linux_wake_ui(void);
uint64_t blood_linux_toggle_fullscreen(uint64_t host);
uint64_t blood_linux_font(uint64_t host, uint64_t face, const uint8_t *spec, uint64_t spec_len, uint64_t weight);
uint64_t blood_linux_image(uint64_t host, uint64_t image, const uint8_t *rgba, uint64_t rgba_len, uint64_t w, uint64_t h);
uint64_t blood_linux_image_release(uint64_t host, uint64_t image);
uint64_t blood_linux_screenshot(uint64_t host, const uint8_t *path, uint64_t path_len);
uint64_t blood_linux_read_pixels(uint64_t host, uint8_t *dst, uint64_t dst_cap);
uint64_t blood_linux_display_at_pointer(uint64_t host, UiDisplayMetrics *out, uint64_t out_cap);
uint64_t blood_linux_window_display(uint64_t host, UiDisplayMetrics *out, uint64_t out_cap);

// TextRun.face slots 0..3 are the system sans at regular, medium, semibold and bold, 4 the system
// monospace, 5 light sans, 6 tabular-digits mono; from UI_FACE_USER on an app registers its own.
#define UI_FACE_MONO         4u
#define UI_FACE_LIGHT        5u
#define UI_FACE_TABULAR_MONO 6u
#define UI_FACE_USER         16u
#define UI_FACE_SLOTS   256u
// TextRun.align: bits 0..1 horizontal align (0..2), bit 2 trim cap, bit 3 banded (clip lane 1
// holds draw band), bits 4..5 backdrop polarity, bit 6 clip-indexed, bit 7 overlay.
#ifndef UI_RUN_ON_LIGHT
#define UI_RUN_ON_LIGHT 0x10u
#endif
#ifndef UI_RUN_ON_DARK
#define UI_RUN_ON_DARK  0x20u
#endif
#define UI_RUN_OVERLAY  0x80u
// QuadInst.flags, ImageInst.flags and StrokeInst.meta[2]: this bit puts the instance on the overlay layer.
#define UI_FLAG_OVERLAY 4u
#define UI_ATLAS_DIM    2048u
// Colour glyphs' own atlas, four bytes a texel.
#define UI_COLOR_ATLAS_DIM 1024u
// The most pixels a side the Linux host asks a GPU for, in an image or a window.
#define UI_MAX_IMAGE_DIM 16384u
#define UI_NO_CLIP      0xFFFFFFFFu

// Text (text_linux.c, for wgpu_linux.c): an R8 2048x2048 glyph atlas in 4 subpixel bins, rasterized
// by FreeType from the faces Fontconfig finds, shaped by HarfBuzz.
typedef struct UiText UiText;
UiText        *ui_text_create(float scale);
void           ui_text_destroy(UiText *t);
// A changed backing scale starts the atlas and every sized face over.
void           ui_text_set_scale(UiText *t, float scale);
// Starts the atlas over, and answers true, when a glyph has not fit or the scale or a face has changed
// since the last call; every glyph shaped before it must be shaped again.
bool           ui_text_begin_frame(UiText *t);
bool           ui_text_register_face(UiText *t, uint32_t face, const uint8_t *spec, uint64_t spec_len, uint32_t weight);
// Comma-separated OpenType features for a registered slot ("tnum", "-liga"); empty clears them.
bool           ui_text_face_features(UiText *t, uint32_t face, const uint8_t *features, uint64_t features_len);
// Shapes the runs of one layer into glyphs from out[start], each glyph clipped by a rect this
// appends to clips; answers how many glyphs it wrote.
uint32_t       ui_text_shape(
    UiText *t,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    bool overlay,
    GlyphInst *out, uint32_t start, uint32_t cap,
    ClipRect *clips, uint32_t *clip_count, uint32_t clip_cap, uint32_t frame_clips
);
// Like ui_text_shape, filtering to runs with ui_run_band(tr) == (uint32_t)want_band when want_band >= 0.
uint32_t       ui_text_shape_band(
    UiText *t,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    bool overlay,
    GlyphInst *out, uint32_t start, uint32_t cap,
    ClipRect *clips, uint32_t *clip_count, uint32_t clip_cap, uint32_t frame_clips,
    int32_t want_band
);
// The atlas rows written since the last call, [*y0, *y1); false when there are none.
bool           ui_text_take_dirty(UiText *t, uint32_t *y0, uint32_t *y1);
const uint8_t *ui_text_atlas(const UiText *t);
uint32_t       ui_text_atlas_age(const UiText *t);
// Whether the next frame starts with an empty atlas.
bool           ui_text_atlas_spent(const UiText *t);
// The colour atlas when a glyph was added to it since the last call, NULL otherwise.
const uint8_t *ui_text_take_color(UiText *t);
// The same whether it was asked for before or not; NULL before the first such glyph.
const uint8_t *ui_text_color(const UiText *t);
float          ui_text_measure(UiText *t, float scale, const uint8_t *text, uint64_t text_len, float size_pt, uint32_t weight, const uint8_t *family, uint64_t family_len);
// out[0..4] = ascent, descent (positive), leading, cap height in points.
bool           ui_text_font_metrics(UiText *t, float size_pt, uint32_t face, float out[4]);

// The surface the renderer presents to: none (headless, an offscreen target), a Wayland
// wl_surface, or an X11 window.
typedef enum { UI_SURFACE_HEADLESS = 0, UI_SURFACE_WAYLAND = 1, UI_SURFACE_XCB = 2 } UiSurfaceKind;
typedef struct {
    UiSurfaceKind kind;
    void         *display;    // struct wl_display * or xcb_connection_t *
    void         *wl_surface; // struct wl_surface *
    uint32_t      xcb_window;
    // For a window that can show frames painted on the processor until its card is ready; all of
    // them or none. 'page' lends pixels (0xAARRGGBB words, 'w' to a row) and 'show' puts them on
    // the screen, both on the presenting thread. 'ready' says, from another, that ui_gpu_settle
    // has something to do.
    uint32_t   *(*page)(void *ctx, uint32_t w, uint32_t h);
    bool        (*show)(void *ctx);
    void        (*ready)(void *ctx);
    // For any window that keeps what it shows: a frame like the last one, without its pixels. False
    // when it shows nothing now.
    bool        (*again)(void *ctx);
    void         *ctx;
} UiSurface;

// GPU (wgpu_linux.c, for shell_linux.c): instanced quads, glyphs, strokes and images through the
// WGSL port of mac/shaders.metal.inc, into a Vulkan swapchain or an offscreen target.
typedef struct UiGpu UiGpu;
// Borrowed for this call only, on the presenting thread. Encode additional
// commands here; the UI host owns submission and the target. Headless only. A hooked draw clears to transparent black.
typedef void (*UiLinuxPostPass)(void *ctx, void *device, void *encoder, void *target,
                                uint32_t width, uint32_t height);
bool ui_gpu_post_next(UiGpu *g, UiLinuxPostPass fn, void *ctx);
uint64_t blood_linux_post_next(uint64_t host, UiLinuxPostPass fn, void *ctx);

// Starts getting a card ready on a thread of its own, for the next window ui_gpu_create is asked
// for: a program calls it as soon as it knows it will open one. ui_gpu_cool ends one that no window
// took. Both on the thread that opens windows.
void     ui_gpu_warm(void);
void     ui_gpu_cool(void);
// Whether frames are painted for now, and the hand-over once they needn't be, for the window's loop
// to call. False when no card will ever draw this window.
bool     ui_gpu_waits(UiGpu *g);
bool     ui_gpu_settle(UiGpu *g);
UiGpu   *ui_gpu_create(const UiSurface *surf, uint32_t width_pt, uint32_t height_pt, float scale);
// The most pixels a side this GPU makes an image or a window; UI_MAX_IMAGE_DIM before there is one.
uint32_t ui_gpu_max_dim(const UiGpu *g);
// Called once after the native backend chooses an alpha-capable window, before first present.
void     ui_gpu_enable_transparency(UiGpu *g);
// Sets the opaque background clear theme (false = dark, true = light), matching macOS content_bg.
void     ui_gpu_set_theme(UiGpu *g, bool light);
void     ui_gpu_resize(UiGpu *g, uint32_t width_pt, uint32_t height_pt, float scale);
// The next frame builds a new swapchain, even at the same size.
void     ui_gpu_retire_swapchain(UiGpu *g);
// Every slice is copied inside the call; answers the encode and submit time in microseconds.
uint64_t ui_gpu_render(
    UiGpu *g,
    const QuadInst *quads, uint32_t quad_count,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    const StrokeInst *strokes, uint32_t stroke_count,
    const ImageInst *images, uint32_t image_count,
    const ClipRect *clips, uint32_t clip_count,
    float sidebar_w_pt
);
// Shows the last frame again without looking at it, for a caller that knows the next one equals it.
// False when it has to be rendered: the window doesn't hold it, or its glyphs are about to go.
bool ui_gpu_show_again(UiGpu *g);

uint64_t ui_gpu_render_scene(
    UiGpu *g,
    const TriInst *tris, uint32_t tri_count,
    const QuadInst *quads, uint32_t quad_count,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    const StrokeInst *strokes, uint32_t stroke_count,
    const ImageInst *images, uint32_t image_count,
    const ClipRect *clips, uint32_t clip_count,
    float sidebar_w_pt
);
// Marks the first 'count' TextRuns passed to the next ui_gpu_render_scene call as lowered
// IconRuns: caller runs still shape first for MAX_GLYPHS priority, while the icon glyphs draw
// before caller glyphs within each layer and draw band. Consumed even on early return.
void     ui_gpu_set_icon_run_prefix(UiGpu *g, uint32_t count);
bool     ui_gpu_register_face(UiGpu *g, uint32_t face, const uint8_t *spec, uint64_t spec_len, uint32_t weight);
bool     ui_gpu_face_features(UiGpu *g, uint32_t face, const uint8_t *features, uint64_t features_len);
uint32_t ui_gpu_upload_image(UiGpu *g, uint32_t image, const uint8_t *rgba, uint64_t len, uint32_t w, uint32_t h);
void     ui_gpu_release_image(UiGpu *g, uint32_t image);
// Headless only: the last frame as an 8-bit straight-alpha sRGB PNG.
UiText  *ui_gpu_text(UiGpu *g);
bool     ui_gpu_save_png(UiGpu *g, const char *path);
uint64_t ui_gpu_read_pixels(UiGpu *g, uint8_t *dst, uint64_t dst_cap);
// Paints the frame a headless card drew last, and compares: how many pixels aren't the same, and above
// bit 32 by how much at most. UINT64_MAX for a frame the painter leaves to the card.
uint64_t ui_gpu_paint_apart(UiGpu *g);
void     ui_gpu_destroy(UiGpu *g);

#ifdef __cplusplus
}
#endif
