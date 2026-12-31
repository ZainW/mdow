// Owned WebGPU (Vulkan) renderer for ui on Linux (pkg/ui/linux/wgpu_linux.c): 80-byte
// QuadInst, 64-byte ImageInst, 64-byte StrokeInst and 32-byte GlyphInst as instanced draws through
// shaders.wgsl.inc, in unified banded layer order (base then overlay; within each ascending draw
// band: quads, tris, images, strokes, glyphs), into a Vulkan swapchain or,
// offscreen target it can write out as a PNG. Written against webgpu.h, which pkg/bgpu-native answers.
#define _POSIX_C_SOURCE 200809L
#include "ui_linux.h"
#include "../ui_ime.h"

// Direct single-pass HarfBuzz/FreeType/Fontconfig measurement whenever those headers are in the
// include path (every real desktop Linux build). When -DUI_LINUX_HAS_TEXT=1 is forced without
// those headers (e.g. headerless ui_text_shape mock unit tests), the fallback path below is used.
#if UI_LINUX_HAS_TEXT && defined(__has_include)
#  if __has_include(<fontconfig/fontconfig.h>) && __has_include(<ft2build.h>) && \
      __has_include(<hb.h>) && __has_include(<hb-ft.h>)
#    define UI_LINUX_MEASURE_DIRECT_HB 1
#  endif
#endif
#ifndef UI_LINUX_MEASURE_DIRECT_HB
#  define UI_LINUX_MEASURE_DIRECT_HB 0
#endif

#if UI_LINUX_HAS_WGPU && UI_LINUX_MEASURE_DIRECT_HB
static void ui_measure_note_face(const UiText *t, uint32_t face, bool registered);
static void ui_measure_forget_text(const UiText *t);
static void ui_measure_forget_widths(const UiText *t);
static void ui_measure_open(void);
#endif

#if UI_LINUX_HAS_WGPU
#include <dirent.h>
#include <dlfcn.h>
#include <math.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include "../../bgpu-native/include/webgpu/wgpu.h"

// Made from shaders.wgsl.inc by `blood run shaders.main`: a module to each entry point.
#include "shaders_spirv.h"
#include "../ui_clips.h"

#define INITIAL_QUADS   4096u
#define INITIAL_TRIS    4096u
#define INITIAL_STROKES 4096u
#define MAX_GLYPHS      32768u
#define MAX_CLIPS       16384u
_Static_assert(MAX_CLIPS == UI_CLIP_CAP, "MAX_CLIPS must match ui_clips.h UI_CLIP_CAP");
#define INITIAL_IMAGE_INSTS 1024u
// Image ids are 1..UI_MAX_IMAGES; 0 names none.
#define MAX_IMAGES      UI_MAX_IMAGES
#define MAX_IMAGE_DIM   16384u

// One uploaded image: its texture and the bind group image_fs reads it through. Releasing them
// while a submitted frame still reads them is safe: wgpu keeps a resource alive for its work.
typedef struct {
    WGPUTexture     tex;
    WGPUTextureView view;
    WGPUBindGroup   group;
} Image;

// One step of a frame, in the order it's drawn: 'count' instances of one kind from 'first'.
typedef enum { DRAW_QUADS, DRAW_HOLES, DRAW_TRIS, DRAW_IMAGES, DRAW_STROKES, DRAW_GLYPHS, DRAW_KINDS } DrawKind;
typedef struct {
    DrawKind kind;
    uint32_t first, count;
} Draw;

// The uniform buffer, as in shaders.wgsl.inc.
typedef struct {
    FrameUniforms frame;
    float         inv_scale, pad[3];
} Uniforms;

// What a frame is made of once its layers and bands are sorted and its text is shaped. The arrays
// are the renderer's own, except strokes that came sorted, which are the caller's for the call.
typedef struct {
    uint32_t          quads, tris, images, stroke_n, glyphs, clips;
    const StrokeInst *strokes;
} Frame;

// A copy of the last frame that was shown, so that one just like it needn't be drawn.
typedef struct {
    uint8_t *bytes;
    size_t   cap;
    Frame    frame;
    uint32_t draw_n, atlas_age;
    bool     shown;
} Kept;

typedef struct Warm Warm;

struct UiGpu {
    // NULL once the card is this thread's to use.
    Warm               *warm;
    UiSurface           window;
    // The last frame. If it was painted, the card draws it again when it takes over.
    Frame               last;
    bool                has_painted;
    Kept                kept;
    UiLinuxPostPass     post_next;
    void               *post_ctx;
    WGPUInstance        instance;
    WGPUSurface         surface;
    WGPUAdapter         adapter;
    WGPUDevice          device;
    WGPUQueue           queue;
    WGPUBindGroupLayout frame_bgl;
    WGPUBindGroupLayout image_bgl;
    WGPUPipelineLayout  frame_pl;
    WGPUPipelineLayout  image_pl;
    // By what they draw: 'pipeline' makes one that isn't there.
    WGPURenderPipeline  psos[DRAW_KINDS];
    bool                pso_failed[DRAW_KINDS]; // tried once: a driver that can't make one won't at the next frame
    WGPUBuffer          uni_buf;
    WGPUBuffer          quad_buf;
    WGPUBuffer          glyph_buf;
    WGPUBuffer          clip_buf;
    WGPUBuffer          tri_buf;
    TriInst            *tris;
    WGPUBuffer          target_px_buf;
    WGPUBuffer          stroke_buf;
    WGPUBuffer          image_buf;
    WGPUTexture         atlas_tex;
    WGPUTextureView     atlas_view;
    WGPUTexture         color_tex;
    WGPUTextureView     color_view;
    WGPUSampler         nearest;
    WGPUSampler         linear;
    WGPUBindGroup       frame_bg;
    Image               images[MAX_IMAGES + UI_MAX_EXTERNAL];
    // Headless: the offscreen target every frame draws into and save_png reads.
    WGPUTexture         target_tex;
    WGPUTextureView     target_view;
    WGPUBuffer          readback_buf;
    uint64_t            readback_cap;
    // The swapchain's own format, and the plain 8-bit format the pipelines draw through views of it:
    // the shaders encode their colours, and mix them encoded.
    WGPUTextureFormat   surface_fmt;
    WGPUTextureFormat   view_fmt;
    WGPUCompositeAlphaMode alpha_mode;
    bool                surface_ok;
    bool                surface_configured;
    bool                headless;
    uint32_t            width_pt, height_pt;
    uint32_t            px_w, px_h;
    float               scale;
    uint32_t            frame_ix;
    UiText             *text;
    QuadInst           *quads;
    GlyphInst          *glyphs;
    ClipRect           *clips;
    uint32_t            prev_clip_count;
    StrokeInst         *strokes;
    ImageInst          *imgs;
    uint32_t            icon_run_prefix;
    uint32_t            quad_cap, tri_cap, stroke_cap, image_cap;
    uint32_t            max_dim, max_buffer;
    uint64_t            max_storage;
    WGPUCompositeAlphaMode panel_alpha_mode;
    bool                theme_light;
    Draw               *draws;
    uint32_t            draw_n, draw_cap;
    bool                draws_lost;
    // Offscreen, but over the backing a window has: for comparing with the painter.
    bool                backed;
};

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000uLL + (uint64_t)ts.tv_nsec;
}

static float srgb_to_lin(uint8_t c) {
    float s = (float)c / 255.0f;
    return s <= 0.04045f ? s / 12.92f : powf((s + 0.055f) / 1.055f, 2.4f);
}

// Heap-allocated 2-owner wait states (refs = 2: caller + callback) for AllowSpontaneous callbacks.
// If the caller stops waiting early, it never touches the payload and drops its ref; when the late
// callback finishes and drops the final ref, it releases any unclaimed GPU object and frees state.
typedef struct {
    atomic_uint refs;
    atomic_bool done;
    WGPUAdapter adapter;
} AdapterWait;

static void adapter_wait_release(AdapterWait *w) {
    if (atomic_fetch_sub_explicit(&w->refs, 1u, memory_order_acq_rel) == 1u) {
        if (w->adapter) wgpuAdapterRelease(w->adapter);
        free(w);
    }
}

static void on_adapter(WGPURequestAdapterStatus st, WGPUAdapter a, WGPUStringView msg, void *u1, void *u2) {
    (void)u2;
    AdapterWait *w = (AdapterWait *)u1;
    if (!w) { if (a) wgpuAdapterRelease(a); return; }
    if (st == WGPURequestAdapterStatus_Success) {
        w->adapter = a;
    } else {
        if (a) wgpuAdapterRelease(a);
        fprintf(stderr, "ui wgpu: no adapter (%d): %.*s\n", (int)st, (int)msg.length, msg.data ? msg.data : "");
    }
    atomic_store_explicit(&w->done, true, memory_order_release);
    adapter_wait_release(w);
}

typedef struct {
    atomic_uint refs;
    atomic_bool done;
    WGPUDevice  device;
} DeviceWait;

static void device_wait_release(DeviceWait *w) {
    if (atomic_fetch_sub_explicit(&w->refs, 1u, memory_order_acq_rel) == 1u) {
        if (w->device) wgpuDeviceRelease(w->device);
        free(w);
    }
}

static void on_device(WGPURequestDeviceStatus st, WGPUDevice d, WGPUStringView msg, void *u1, void *u2) {
    (void)u2;
    DeviceWait *w = (DeviceWait *)u1;
    if (!w) { if (d) wgpuDeviceRelease(d); return; }
    if (st == WGPURequestDeviceStatus_Success) {
        w->device = d;
    } else {
        if (d) wgpuDeviceRelease(d);
        fprintf(stderr, "ui wgpu: no device (%d): %.*s\n", (int)st, (int)msg.length, msg.data ? msg.data : "");
    }
    atomic_store_explicit(&w->done, true, memory_order_release);
    device_wait_release(w);
}

static void on_error(WGPUDevice const *d, WGPUErrorType type, WGPUStringView msg, void *u1, void *u2) {
    (void)d; (void)u1; (void)u2;
    fprintf(stderr, "ui wgpu error (%d): %.*s\n", (int)type, (int)msg.length, msg.data ? msg.data : "");
}

typedef struct {
    atomic_uint        refs;
    atomic_bool        done;
    WGPUMapAsyncStatus status;
    // Owned buffer transferred to callback if the caller times out while map is still pending.
    WGPUBuffer         buf;
} MapWait;

static void map_wait_release(MapWait *w) {
    if (atomic_fetch_sub_explicit(&w->refs, 1u, memory_order_acq_rel) == 1u) {
        if (w->buf) {
            if (w->status == WGPUMapAsyncStatus_Success) wgpuBufferUnmap(w->buf);
            wgpuBufferRelease(w->buf);
        }
        free(w);
    }
}

static void on_map(WGPUMapAsyncStatus st, WGPUStringView msg, void *u1, void *u2) {
    (void)msg; (void)u2;
    MapWait *w = (MapWait *)u1;
    if (!w) return;
    w->status = st;
    atomic_store_explicit(&w->done, true, memory_order_release);
    map_wait_release(w);
}

typedef struct { const uint32_t *code; uint32_t words; } Shader;
#define SHADER(name) { spirv_##name, sizeof(spirv_##name) / sizeof(uint32_t) }

static WGPUShaderModule make_module(UiGpu *g, Shader from) {
    WGPUShaderSourceSPIRV spirv = WGPU_SHADER_SOURCE_SPIRV_INIT;
    spirv.code = from.code;
    spirv.codeSize = from.words;
    WGPUShaderModuleDescriptor smd = WGPU_SHADER_MODULE_DESCRIPTOR_INIT;
    smd.nextInChain = &spirv.chain;
    return wgpuDeviceCreateShaderModule(g->device, &smd);
}

// Everything is blended premultiplied source-over, as metal_mac.m does, but a hole ('src' zero),
// which only takes away.
static WGPURenderPipeline make_pso(UiGpu *g, WGPUShaderModule vs, WGPUShaderModule fs, WGPUPipelineLayout pl, WGPUBlendFactor src) {
    if (!vs || !fs) return NULL;
    WGPUBlendComponent over = { .operation = WGPUBlendOperation_Add, .srcFactor = src, .dstFactor = WGPUBlendFactor_OneMinusSrcAlpha };
    WGPUBlendState blend = { .color = over, .alpha = over };
    WGPUColorTargetState target = WGPU_COLOR_TARGET_STATE_INIT;
    target.format = g->view_fmt;
    target.blend = &blend;
    target.writeMask = WGPUColorWriteMask_All;
    WGPUFragmentState frag = WGPU_FRAGMENT_STATE_INIT;
    frag.module = fs;
    frag.targetCount = 1;
    frag.targets = &target;
    WGPURenderPipelineDescriptor desc = WGPU_RENDER_PIPELINE_DESCRIPTOR_INIT;
    desc.layout = pl;
    desc.vertex.module = vs;
    desc.primitive.topology = WGPUPrimitiveTopology_TriangleList;
    desc.primitive.cullMode = WGPUCullMode_None;
    desc.multisample.count = 1;
    desc.multisample.mask = 0xFFFFFFFFu;
    desc.fragment = &frag;
    return wgpuDeviceCreateRenderPipeline(g->device, &desc);
}

// The pipeline that draws 'kind'. What every page needs is made with the card; the rest is here
// when a frame first has some, a millisecond or two each.
static WGPURenderPipeline pipeline(UiGpu *g, DrawKind kind) {
    WGPURenderPipeline *p = &g->psos[kind];
    if (*p || g->pso_failed[kind]) return *p;
    static const struct { Shader vs, fs; } of[DRAW_KINDS] = {
        [DRAW_QUADS] = { SHADER(quad_vs), SHADER(quad_fs) },
        [DRAW_HOLES] = { SHADER(quad_vs), SHADER(vibrancy_fs) },
        [DRAW_TRIS] = { SHADER(tri_vs), SHADER(tri_fs) },
        [DRAW_IMAGES] = { SHADER(image_vs), SHADER(image_fs) },
        [DRAW_STROKES] = { SHADER(stroke_vs), SHADER(stroke_fs) },
        [DRAW_GLYPHS] = { SHADER(glyph_vs), SHADER(glyph_fs) },
    };
    WGPUShaderModule vs = make_module(g, of[kind].vs), fs = make_module(g, of[kind].fs);
    *p = make_pso(g, vs, fs, kind == DRAW_IMAGES ? g->image_pl : g->frame_pl, kind == DRAW_HOLES ? WGPUBlendFactor_Zero : WGPUBlendFactor_One);
    if (vs) wgpuShaderModuleRelease(vs);
    if (fs) wgpuShaderModuleRelease(fs);
    g->pso_failed[kind] = !*p;
    if (!*p) fprintf(stderr, "ui wgpu: could not make pipeline %d\n", (int)kind);
    return *p;
}

static WGPUBuffer make_buffer(UiGpu *g, WGPUBufferUsage usage, uint64_t size) {
    WGPUBufferDescriptor bd = WGPU_BUFFER_DESCRIPTOR_INIT;
    bd.usage = usage | WGPUBufferUsage_CopyDst;
    bd.size = size;
    return wgpuDeviceCreateBuffer(g->device, &bd);
}

static WGPUTextureFormat plain_of(WGPUTextureFormat f) {
    if (f == WGPUTextureFormat_BGRA8UnormSrgb) return WGPUTextureFormat_BGRA8Unorm;
    if (f == WGPUTextureFormat_RGBA8UnormSrgb) return WGPUTextureFormat_RGBA8Unorm;
    return f;
}

// Picks the swapchain format (a plain 8-bit one, or an sRGB one drawn through a plain view of it) and
// an opaque alpha mode, before any pipeline is made for that format.
static void choose_surface_format(UiGpu *g, UiSurfaceKind kind) {
    WGPUSurfaceCapabilities caps = WGPU_SURFACE_CAPABILITIES_INIT;
    if (wgpuSurfaceGetCapabilities(g->surface, g->adapter, &caps) != WGPUStatus_Success) return;
    WGPUTextureFormat pick = WGPUTextureFormat_Undefined;
    for (size_t i = 0; i < caps.formatCount && pick == WGPUTextureFormat_Undefined; i++) {
        if (caps.formats[i] == WGPUTextureFormat_BGRA8Unorm || caps.formats[i] == WGPUTextureFormat_RGBA8Unorm) pick = caps.formats[i];
    }
    for (size_t i = 0; i < caps.formatCount && pick == WGPUTextureFormat_Undefined; i++) {
        if (plain_of(caps.formats[i]) != caps.formats[i]) pick = caps.formats[i];
    }
    if (pick == WGPUTextureFormat_Undefined && caps.formatCount > 0) pick = caps.formats[0];
    if (pick != WGPUTextureFormat_Undefined) {
        g->surface_fmt = pick;
        g->view_fmt = plain_of(pick);
    }
    g->alpha_mode = WGPUCompositeAlphaMode_Auto;
    g->panel_alpha_mode = WGPUCompositeAlphaMode_Auto;
    for (size_t i = 0; i < caps.alphaModeCount; i++) {
        WGPUCompositeAlphaMode mode = caps.alphaModes[i];
        if (mode == WGPUCompositeAlphaMode_Opaque) g->alpha_mode = mode;
        if (mode == WGPUCompositeAlphaMode_Premultiplied) {
            g->panel_alpha_mode = mode;
        } else if (kind == UI_SURFACE_XCB && mode == WGPUCompositeAlphaMode_Inherit &&
                   g->panel_alpha_mode == WGPUCompositeAlphaMode_Auto) {
            g->panel_alpha_mode = mode;
        }
    }
    wgpuSurfaceCapabilitiesFreeMembers(caps);
}

#include "paint_linux.c"

// Like present, set/cancel on the owner thread. No hook survives a successful draw.
bool ui_gpu_post_next(UiGpu *g, UiLinuxPostPass fn, void *ctx) {
    if (!g || !g->headless) return false;
    g->post_next = fn;
    g->post_ctx = fn ? ctx : NULL;
    return true;
}

static uint32_t px_of(uint32_t pt, float scale, uint32_t max_dim) {
    float px = roundf((float)pt * scale);
    return !(px >= 1.0f) ? 1u : (px > (float)max_dim ? max_dim : (uint32_t)px);
}

// Sizes the swapchain (windowed) or the offscreen target (headless) to the window in pixels.
static bool configure_targets(UiGpu *g) {
    uint32_t pw = px_of(g->width_pt, g->scale, g->max_dim), ph = px_of(g->height_pt, g->scale, g->max_dim);
    if (g->headless) {
        if (g->target_tex && g->px_w == pw && g->px_h == ph) return true;
        if (g->target_view) wgpuTextureViewRelease(g->target_view);
        if (g->target_tex) wgpuTextureRelease(g->target_tex);
        WGPUTextureDescriptor td = WGPU_TEXTURE_DESCRIPTOR_INIT;
        td.usage = WGPUTextureUsage_RenderAttachment | WGPUTextureUsage_CopySrc | WGPUTextureUsage_CopyDst | WGPUTextureUsage_TextureBinding;
        td.size = (WGPUExtent3D){ pw, ph, 1 };
        td.format = g->view_fmt;
        g->target_tex = wgpuDeviceCreateTexture(g->device, &td);
        g->target_view = g->target_tex ? wgpuTextureCreateView(g->target_tex, NULL) : NULL;
        g->px_w = pw; g->px_h = ph;
        return g->target_view != NULL;
    }
    if (g->surface_ok && g->px_w == pw && g->px_h == ph) return true;
    WGPUSurfaceConfiguration cfg = WGPU_SURFACE_CONFIGURATION_INIT;
    cfg.device = g->device;
    cfg.format = g->surface_fmt;
    cfg.usage = WGPUTextureUsage_RenderAttachment;
    cfg.width = pw;
    cfg.height = ph;
    cfg.viewFormatCount = g->view_fmt != g->surface_fmt ? 1 : 0;
    cfg.viewFormats = &g->view_fmt;
    cfg.alphaMode = g->alpha_mode;
    cfg.presentMode = WGPUPresentMode_Fifo;
    wgpuSurfaceConfigure(g->surface, &cfg);
    g->px_w = pw; g->px_h = ph;
    g->surface_ok = true;
    g->surface_configured = true;
    return true;
}

static bool make_pipelines(UiGpu *g) {
    // Group 0, every pipeline: uniforms, the six instance and clip buffers, the glyph atlas, target size, colour atlas.
    WGPUBindGroupLayoutEntry fe[11];
    memset(fe, 0, sizeof(fe));
    for (uint32_t b = 0; b < 6; b++) {
        fe[b].binding = b;
        fe[b].visibility = WGPUShaderStage_Vertex | WGPUShaderStage_Fragment;
        fe[b].buffer.type = b == 0 ? WGPUBufferBindingType_Uniform : WGPUBufferBindingType_ReadOnlyStorage;
    }
    fe[6].binding = 6; fe[6].visibility = WGPUShaderStage_Fragment;
    fe[6].texture.sampleType = WGPUTextureSampleType_Float; fe[6].texture.viewDimension = WGPUTextureViewDimension_2D;
    fe[7].binding = 7; fe[7].visibility = WGPUShaderStage_Fragment; fe[7].sampler.type = WGPUSamplerBindingType_Filtering;
    WGPUBindGroupLayoutDescriptor fd = WGPU_BIND_GROUP_LAYOUT_DESCRIPTOR_INIT;
    fe[8] = fe[1]; fe[8].binding = 8;
    fe[9] = fe[6]; fe[9].binding = 9;
    fe[10] = fe[0]; fe[10].binding = 10;
    fd.entryCount = 11; fd.entries = fe;
    g->frame_bgl = wgpuDeviceCreateBindGroupLayout(g->device, &fd);

    // Group 1, images only: the image's texture and a linear sampler.
    WGPUBindGroupLayoutEntry ie[2];
    memset(ie, 0, sizeof(ie));
    ie[0].binding = 0; ie[0].visibility = WGPUShaderStage_Fragment;
    ie[0].texture.sampleType = WGPUTextureSampleType_Float; ie[0].texture.viewDimension = WGPUTextureViewDimension_2D;
    ie[1].binding = 1; ie[1].visibility = WGPUShaderStage_Fragment; ie[1].sampler.type = WGPUSamplerBindingType_Filtering;
    WGPUBindGroupLayoutDescriptor id = WGPU_BIND_GROUP_LAYOUT_DESCRIPTOR_INIT;
    id.entryCount = 2; id.entries = ie;
    g->image_bgl = wgpuDeviceCreateBindGroupLayout(g->device, &id);
    if (!g->frame_bgl || !g->image_bgl) return false;

    WGPUBindGroupLayout both[2] = { g->frame_bgl, g->image_bgl };
    WGPUPipelineLayoutDescriptor pld = WGPU_PIPELINE_LAYOUT_DESCRIPTOR_INIT;
    pld.bindGroupLayoutCount = 1; pld.bindGroupLayouts = both;
    g->frame_pl = wgpuDeviceCreatePipelineLayout(g->device, &pld);
    pld.bindGroupLayoutCount = 2;
    g->image_pl = wgpuDeviceCreatePipelineLayout(g->device, &pld);
    if (!g->frame_pl || !g->image_pl) return false;

    return pipeline(g, DRAW_QUADS) && pipeline(g, DRAW_GLYPHS);
}

static WGPUBindGroup make_frame_group(UiGpu *g) {
    WGPUBindGroupEntry be[11];
    memset(be, 0, sizeof(be));
    WGPUBuffer bufs[6] = { g->uni_buf, g->quad_buf, g->glyph_buf, g->clip_buf, g->stroke_buf, g->image_buf };
    for (uint32_t b = 0; b < 6; b++) {
        be[b].binding = b;
        be[b].buffer = bufs[b];
        be[b].size = wgpuBufferGetSize(bufs[b]);
    }
    be[8].binding = 8; be[8].buffer = g->tri_buf; be[8].size = wgpuBufferGetSize(g->tri_buf);
    be[9].binding = 9; be[9].textureView = g->color_view;
    be[10].binding = 10; be[10].buffer = g->target_px_buf;
    be[10].size = wgpuBufferGetSize(g->target_px_buf);
    be[6].binding = 6; be[6].textureView = g->atlas_view;
    be[7].binding = 7; be[7].sampler = g->nearest;
    WGPUBindGroupDescriptor bgd = WGPU_BIND_GROUP_DESCRIPTOR_INIT;
    bgd.layout = g->frame_bgl; bgd.entryCount = 11; bgd.entries = be;
    return wgpuDeviceCreateBindGroup(g->device, &bgd);
}

static bool make_resources(UiGpu *g) {
    WGPULimits lim = WGPU_LIMITS_INIT;
    if (wgpuDeviceGetLimits(g->device, &lim) != WGPUStatus_Success) return false;
    g->max_storage = lim.maxStorageBufferBindingSize < lim.maxBufferSize ? lim.maxStorageBufferBindingSize : lim.maxBufferSize;
    g->max_buffer = lim.maxBufferSize;
    g->max_dim = lim.maxTextureDimension2D;
    if (g->max_dim < UI_ATLAS_DIM) return false;
    g->quad_cap = INITIAL_QUADS;
    g->tri_cap = INITIAL_TRIS;
    g->stroke_cap = INITIAL_STROKES;
    g->image_cap = INITIAL_IMAGE_INSTS;
    g->uni_buf = make_buffer(g, WGPUBufferUsage_Uniform, sizeof(Uniforms));
    g->quad_buf = make_buffer(g, WGPUBufferUsage_Storage, (uint64_t)g->quad_cap * sizeof(QuadInst));
    g->glyph_buf = make_buffer(g, WGPUBufferUsage_Storage, (uint64_t)MAX_GLYPHS * sizeof(GlyphInst));
    g->clip_buf = make_buffer(g, WGPUBufferUsage_Storage, (uint64_t)MAX_CLIPS * sizeof(ClipRect));
    g->tri_buf = make_buffer(g, WGPUBufferUsage_Storage, (uint64_t)g->tri_cap * sizeof(TriInst));
    g->stroke_buf = make_buffer(g, WGPUBufferUsage_Storage, (uint64_t)g->stroke_cap * sizeof(StrokeInst));
    g->image_buf = make_buffer(g, WGPUBufferUsage_Storage, (uint64_t)g->image_cap * sizeof(ImageInst));
    if (!g->tri_buf || !g->uni_buf || !g->quad_buf || !g->glyph_buf || !g->clip_buf || !g->stroke_buf || !g->image_buf) return false;

    WGPUTextureDescriptor ad = WGPU_TEXTURE_DESCRIPTOR_INIT;
    ad.usage = WGPUTextureUsage_TextureBinding | WGPUTextureUsage_CopyDst;
    ad.size = (WGPUExtent3D){ UI_ATLAS_DIM, UI_ATLAS_DIM, 1 };
    ad.format = WGPUTextureFormat_R8Unorm;
    g->atlas_tex = wgpuDeviceCreateTexture(g->device, &ad);
    g->atlas_view = g->atlas_tex ? wgpuTextureCreateView(g->atlas_tex, NULL) : NULL;

    ad.size = (WGPUExtent3D){ UI_COLOR_ATLAS_DIM, UI_COLOR_ATLAS_DIM, 1 };
    ad.format = WGPUTextureFormat_RGBA8Unorm;
    g->color_tex = wgpuDeviceCreateTexture(g->device, &ad);
    g->color_view = g->color_tex ? wgpuTextureCreateView(g->color_tex, NULL) : NULL;

    WGPUSamplerDescriptor sd = WGPU_SAMPLER_DESCRIPTOR_INIT;
    sd.addressModeU = WGPUAddressMode_ClampToEdge;
    sd.addressModeV = WGPUAddressMode_ClampToEdge;
    sd.magFilter = WGPUFilterMode_Nearest; sd.minFilter = WGPUFilterMode_Nearest;
    g->nearest = wgpuDeviceCreateSampler(g->device, &sd);
    sd.magFilter = WGPUFilterMode_Linear; sd.minFilter = WGPUFilterMode_Linear;
    g->linear = wgpuDeviceCreateSampler(g->device, &sd);
    if (!g->atlas_view || !g->color_view || !g->nearest || !g->linear) return false;

    g->target_px_buf = make_buffer(g, WGPUBufferUsage_Uniform, 2u * sizeof(float));
    if (!g->target_px_buf) return false;
    g->frame_bg = make_frame_group(g);
    return g->frame_bg != NULL;
}

// What a frame is sorted and shaped into.
static bool make_lists(UiGpu *g) {
    if (g->text) ui_text_set_scale(g->text, g->scale);
    else g->text = ui_text_create(g->scale);
    g->quads = calloc(g->quad_cap, sizeof(QuadInst));
    g->glyphs = calloc(MAX_GLYPHS, sizeof(GlyphInst));
    g->clips = calloc(MAX_CLIPS, sizeof(ClipRect));
    g->imgs = calloc(g->image_cap, sizeof(ImageInst));
    return g->text && g->quads && g->glyphs && g->clips && g->imgs;
}

// Doubles a frame's storage buffer until `need` instances fit. False when it cannot.
static bool grow_storage(UiGpu *g, WGPUBuffer *buf, void **cpu, uint32_t *cap, uint64_t need, size_t stride) {
    if (need <= *cap) return true;
    uint64_t limit = g->max_storage / stride;
    if (limit > UINT32_MAX) limit = UINT32_MAX;
    uint64_t next = *cap;
    while (next < need && next < limit) next *= 2u;
    if (next > limit) next = limit;
    if (next <= *cap) return false;
    void *items = calloc((size_t)next, stride);
    if (!items) return false;
    WGPUBuffer grown = make_buffer(g, WGPUBufferUsage_Storage, next * stride);
    if (!grown) { free(items); return false; }
    WGPUBuffer old = *buf;
    *buf = grown;
    WGPUBindGroup group = make_frame_group(g);
    if (!group) { *buf = old; wgpuBufferRelease(grown); free(items); return false; }
    wgpuBindGroupRelease(g->frame_bg);
    g->frame_bg = group;
    wgpuBufferRelease(old);
    free(*cpu);
    *cpu = items;
    *cap = (uint32_t)next;
    return true;
}

static void reserve_frame(UiGpu *g, uint64_t quads, uint64_t tris, uint64_t strokes, uint64_t images) {
    if (!grow_storage(g, &g->quad_buf, (void **)&g->quads, &g->quad_cap, quads, sizeof(QuadInst))) return;
    if (!grow_storage(g, &g->tri_buf, (void **)&g->tris, &g->tri_cap, tris, sizeof(TriInst))) return;
    if (!grow_storage(g, &g->stroke_buf, (void **)&g->strokes, &g->stroke_cap, strokes, sizeof(StrokeInst))) return;
    (void)grow_storage(g, &g->image_buf, (void **)&g->imgs, &g->image_cap, images, sizeof(ImageInst));
}

// NVIDIA's Vulkan driver takes half a second to load and then finds no card, on a machine that has
// it installed but not its kernel module loaded. It can't draw there, so the loader leaves it out,
// unless the user has said which drivers to use.
static bool g_skips_nvidia;
static void skip_dead_drivers(void) {
    if (access("/sys/module/nvidia", F_OK) == 0) return;
    if (getenv("VK_LOADER_DRIVERS_DISABLE") || getenv("VK_LOADER_DRIVERS_SELECT") || getenv("VK_DRIVER_FILES") || getenv("VK_ICD_FILENAMES")) return;
    g_skips_nvidia = setenv("VK_LOADER_DRIVERS_DISABLE", "*nvidia*", 0) == 0;
}

static bool make_instance(UiGpu *g) {
    WGPUInstanceDescriptor idesc = WGPU_INSTANCE_DESCRIPTOR_INIT;
    // Only the backend the adapter below is asked of: loading OpenGL too took over half a second.
    WGPUInstanceExtras only = { .chain = { .sType = (WGPUSType)WGPUSType_InstanceExtras }, .backends = WGPUInstanceBackend_Vulkan };
    idesc.nextInChain = &only.chain;
    g->instance = wgpuCreateInstance(&idesc);
    return g->instance != NULL;
}

static bool make_surface(UiGpu *g) {
    const UiSurface *surf = &g->window;
    WGPUSurfaceDescriptor sd = WGPU_SURFACE_DESCRIPTOR_INIT;
    WGPUSurfaceSourceWaylandSurface wl = WGPU_SURFACE_SOURCE_WAYLAND_SURFACE_INIT;
    WGPUSurfaceSourceXCBWindow xcb = WGPU_SURFACE_SOURCE_XCB_WINDOW_INIT;
    if (surf->kind == UI_SURFACE_WAYLAND && surf->display && surf->wl_surface) {
        wl.display = surf->display;
        wl.surface = surf->wl_surface;
        sd.nextInChain = &wl.chain;
    } else if (surf->kind == UI_SURFACE_XCB && surf->display && surf->xcb_window != 0u) {
        xcb.connection = surf->display;
        xcb.window = surf->xcb_window;
        sd.nextInChain = &xcb.chain;
    } else {
        fprintf(stderr, "ui wgpu: invalid surface descriptor (kind=%d)\n", (int)surf->kind);
        return false;
    }
    g->surface = wgpuInstanceCreateSurface(g->instance, &sd);
    if (!g->surface) fprintf(stderr, "ui wgpu: no surface for the window\n");
    return g->surface != NULL;
}

// The adapter for the window's surface, or, without one, the one a window will most likely want.
static bool find_adapter(UiGpu *g) {
    WGPURequestAdapterOptions aopts = WGPU_REQUEST_ADAPTER_OPTIONS_INIT;
    aopts.backendType = WGPUBackendType_Vulkan;
    aopts.compatibleSurface = g->surface;
    AdapterWait *aw = calloc(1, sizeof(*aw));
    if (!aw) return false;
    atomic_init(&aw->refs, 2u);
    atomic_init(&aw->done, false);
    WGPURequestAdapterCallbackInfo aci = WGPU_REQUEST_ADAPTER_CALLBACK_INFO_INIT;
    aci.mode = WGPUCallbackMode_AllowSpontaneous;
    aci.callback = on_adapter;
    aci.userdata1 = aw;
    wgpuInstanceRequestAdapter(g->instance, &aopts, aci);
    for (int i = 0; i < 1000 && !atomic_load_explicit(&aw->done, memory_order_acquire); i++) {
        wgpuInstanceProcessEvents(g->instance);
        if (i >= 16 && !atomic_load_explicit(&aw->done, memory_order_acquire)) {
            struct timespec ts = { 0, 1000000L };
            nanosleep(&ts, NULL);
        }
    }
    if (atomic_load_explicit(&aw->done, memory_order_acquire)) {
        g->adapter = aw->adapter;
        aw->adapter = NULL;
    }
    adapter_wait_release(aw);
    return g->adapter != NULL;
}

static bool open_device(UiGpu *g) {
    WGPUDeviceDescriptor ddesc = WGPU_DEVICE_DESCRIPTOR_INIT;
    ddesc.uncapturedErrorCallbackInfo.callback = on_error;
    DeviceWait *dw = calloc(1, sizeof(*dw));
    if (!dw) return false;
    atomic_init(&dw->refs, 2u);
    atomic_init(&dw->done, false);
    WGPURequestDeviceCallbackInfo dci = WGPU_REQUEST_DEVICE_CALLBACK_INFO_INIT;
    dci.mode = WGPUCallbackMode_AllowSpontaneous;
    dci.callback = on_device;
    dci.userdata1 = dw;
    wgpuAdapterRequestDevice(g->adapter, &ddesc, dci);
    for (int i = 0; i < 1000 && !atomic_load_explicit(&dw->done, memory_order_acquire); i++) {
        wgpuInstanceProcessEvents(g->instance);
        if (i >= 16 && !atomic_load_explicit(&dw->done, memory_order_acquire)) {
            struct timespec ts = { 0, 1000000L };
            nanosleep(&ts, NULL);
        }
    }
    if (atomic_load_explicit(&dw->done, memory_order_acquire)) {
        g->device = dw->device;
        dw->device = NULL;
    }
    device_wait_release(dw);
    g->queue = g->device ? wgpuDeviceGetQueue(g->device) : NULL;
    return g->queue != NULL;
}

static void drop_image(Image *im) {
    if (im->group) wgpuBindGroupRelease(im->group);
    if (im->view) wgpuTextureViewRelease(im->view);
    if (im->tex) wgpuTextureRelease(im->tex);
    memset(im, 0, sizeof(*im));
}

// Releases everything make_card and make_surface made, once nothing the card was given is running.
static void drop_card(UiGpu *g) {
    // Let every submitted frame finish before its buffers and textures go away.
    if (g->device) wgpuDevicePoll(g->device, true, NULL);
    // The swapchain is the device's and the queue's: unconfigure it before either is released, or
    // wgpu destroys a surface that still points at them.
    if (g->surface && g->surface_configured) wgpuSurfaceUnconfigure(g->surface);
    for (uint32_t i = 0; i < MAX_IMAGES + UI_MAX_EXTERNAL; i++) drop_image(&g->images[i]);
#define DROP(what, kind) do { if (g->what) wgpu##kind##Release(g->what); g->what = NULL; } while (0)
    DROP(tri_buf, Buffer);
    DROP(target_px_buf, Buffer);
    DROP(readback_buf, Buffer);
    g->readback_cap = 0u;
    DROP(target_view, TextureView); DROP(target_tex, Texture);
    DROP(frame_bg, BindGroup);
    DROP(linear, Sampler); DROP(nearest, Sampler);
    DROP(color_view, TextureView); DROP(color_tex, Texture);
    DROP(atlas_view, TextureView); DROP(atlas_tex, Texture);
    DROP(uni_buf, Buffer); DROP(quad_buf, Buffer); DROP(glyph_buf, Buffer);
    DROP(clip_buf, Buffer); DROP(stroke_buf, Buffer); DROP(image_buf, Buffer);
    for (uint32_t k = 0; k < DRAW_KINDS; k++) DROP(psos[k], RenderPipeline);
    DROP(image_pl, PipelineLayout); DROP(frame_pl, PipelineLayout);
    DROP(image_bgl, BindGroupLayout); DROP(frame_bgl, BindGroupLayout);
    DROP(queue, Queue); DROP(device, Device); DROP(adapter, Adapter);
    DROP(surface, Surface); DROP(instance, Instance);
#undef DROP
    g->surface_ok = g->surface_configured = false;
    g->px_w = g->px_h = 0u;
}

// What comes before the device: whether there's a card for this window at all. 'sure' when there's a
// driver: without any, asking wgpu for a surface ends the program.
static bool find_card(UiGpu *g, bool sure) {
    if (!sure && wgpuInstanceEnumerateAdapters(g->instance, NULL, NULL) == 0u) {
        fprintf(stderr, "ui wgpu: no Vulkan driver\n");
        return false;
    }
    if (!g->headless && !make_surface(g)) return false;
    if (!find_adapter(g)) return false;
    if (!g->headless) choose_surface_format(g, g->window.kind);
    return true;
}

static bool build_card(UiGpu *g) {
    if (!open_device(g)) return false;
    if (make_pipelines(g) && make_resources(g)) return true;
    fprintf(stderr, "ui wgpu: could not build the renderer\n");
    return false;
}

// ---- A card made ready while its window opens ---------------------------------------------------

// A card being made ready on a thread of its own, from before its window is there until it can draw
// in it. The thread writes the renderer's card fields (instance to alpha_mode, but the images) and
// nothing else of it; the presenting thread leaves those alone until it has joined the thread.
struct Warm {
    pthread_t       thread;
    pthread_mutex_t mu;
    pthread_cond_t  cv;
    // Under 'mu'. The presenting thread's: the renderer's window is there, or there will be none.
    bool            windowed, ended;
    // The thread's: whether a card can draw in the window, which may be known before it's looked
    // for (sure_driver), and in the end whether this one will.
    bool            looked, found, done, ok;
    void          (*ready)(void *ctx);
    void           *ctx;
    // Helps to paint frames until then.
    PaintCrew       crew;
};

// Whether Mesa's Vulkan driver 'name' is where every distribution puts it.
static bool has_driver(const char *name) {
    static const char *const dirs[] = { "/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d" };
    bool found = false;
    for (size_t i = 0; i < 2u && !found; i++) {
        DIR *dir = opendir(dirs[i]);
        if (!dir) continue;
        for (struct dirent *e = readdir(dir); e && !found; e = readdir(dir)) found = strncmp(e->d_name, name, strlen(name)) == 0;
        closedir(dir);
    }
    return found;
}

#if defined(__has_feature)
#if __has_feature(address_sanitizer) || __has_feature(thread_sanitizer) || __has_feature(memory_sanitizer)
#define UI_SANITIZED 1
#endif
#endif

// Loads Mesa's driver before the Vulkan loader does, which then finds it loaded. LLVM comes with it
// and looks up 20,000 symbols, each in all of an app's own libraries first; told to look in its own
// first, it's loaded in two thirds of the work. A malloc that's swapped for another one needs the
// usual order, or one would free what the other gave.
static void load_driver(const char *file) {
#if defined(RTLD_DEEPBIND) && !defined(UI_SANITIZED)
    if (!getenv("LD_PRELOAD") && access("/etc/ld.so.preload", F_OK) != 0) (void)dlopen(file, RTLD_LAZY | RTLD_LOCAL | RTLD_DEEPBIND);
#else
    (void)file;
#endif
}

// The driver of a card that's certain to draw in a window, known without loading it: the kernel runs
// the card with a driver all of whose cards Mesa's Vulkan draws with. NULL when unsure.
static const char *sure_driver(void) {
    static const char *const known[][3] = {
        { "amdgpu", "radeon_icd", "libvulkan_radeon.so" }, { "xe", "intel_icd", "libvulkan_intel.so" },
    };
    static const char *const chosen[] = { "VK_LOADER_DRIVERS_DISABLE", "VK_LOADER_DRIVERS_SELECT", "VK_DRIVER_FILES", "VK_ICD_FILENAMES" };
    // Our own word leaves NVIDIA's out and nothing else.
    for (size_t i = g_skips_nvidia ? 1u : 0u; i < 4u; i++) if (getenv(chosen[i])) return NULL;
    for (int n = 128; n < 132; n++) {
        char path[64], to[256];
        snprintf(path, sizeof(path), "/dev/dri/renderD%d", n);
        if (access(path, R_OK | W_OK) != 0) continue;
        snprintf(path, sizeof(path), "/sys/class/drm/renderD%d/device/driver", n);
        ssize_t len = readlink(path, to, sizeof(to) - 1u);
        if (len <= 0) continue;
        to[len] = 0;
        const char *base = strrchr(to, '/');
        for (size_t k = 0; base && k < 2u; k++) if (strcmp(base + 1, known[k][0]) == 0 && has_driver(known[k][1])) return known[k][2];
    }
    return NULL;
}

static void *warm_main(void *arg) {
    UiGpu *g = arg;
    Warm *w = g->warm;
    paint_crew_start(&w->crew);
    const char *driver = sure_driver();
    if (driver) {
        pthread_mutex_lock(&w->mu);
        w->looked = w->found = true;
        pthread_cond_broadcast(&w->cv);
        pthread_mutex_unlock(&w->mu);
        load_driver(driver);
    }
    bool ok = make_instance(g);
    pthread_mutex_lock(&w->mu);
    while (!w->windowed && !w->ended) pthread_cond_wait(&w->cv, &w->mu);
    ok = ok && !w->ended;
    pthread_mutex_unlock(&w->mu);
    ok = ok && find_card(g, driver != NULL);
    pthread_mutex_lock(&w->mu);
    w->looked = true;
    w->found = ok;
    ok = ok && !w->ended;
    pthread_cond_broadcast(&w->cv);
    pthread_mutex_unlock(&w->mu);
    ok = ok && build_card(g);
    pthread_mutex_lock(&w->mu);
    w->done = true;
    w->ok = ok;
    // Told under the lock: whoever is about to join this thread first takes 'ready' back under it.
    if (w->ready) w->ready(w->ctx);
    pthread_mutex_unlock(&w->mu);
    return NULL;
}

static UiGpu *new_gpu(void) {
    UiGpu *g = calloc(1, sizeof(UiGpu));
    if (!g) return NULL;
    g->surface_fmt = WGPUTextureFormat_BGRA8Unorm;
    g->view_fmt = WGPUTextureFormat_BGRA8Unorm;
    g->scale = 1.0f;
    g->quad_cap = INITIAL_QUADS;
    g->tri_cap = INITIAL_TRIS;
    g->stroke_cap = INITIAL_STROKES;
    g->image_cap = INITIAL_IMAGE_INSTS;
    g->max_dim = MAX_IMAGE_DIM;
    g->max_storage = 134217728ull;
    g->max_buffer = 268435456ull;
    return g;
}

static void free_warm(UiGpu *g) {
    paint_crew_close(&g->warm->crew);
    pthread_cond_destroy(&g->warm->cv);
    pthread_mutex_destroy(&g->warm->mu);
    free(g->warm);
    g->warm = NULL;
}

// The renderer the next window takes. Only the thread that opens windows touches it.
static UiGpu *g_warm;

void ui_gpu_warm(void) {
    if (g_warm) return;
    skip_dead_drivers();
    UiGpu *g = new_gpu();
    if (g) g->warm = calloc(1, sizeof(Warm));
    if (!g || !g->warm) { free(g); return; }
    // FreeType loads HarfBuzz as it opens, and would wait there for the thread to load the drivers.
    g->text = ui_text_create(g->scale);
#if UI_LINUX_MEASURE_DIRECT_HB
    ui_measure_open();
#endif
    pthread_mutex_init(&g->warm->mu, NULL);
    pthread_cond_init(&g->warm->cv, NULL);
    paint_crew_open(&g->warm->crew);
    // Signals stay the program's: this thread, and those it and the driver start, take none.
    sigset_t all, was;
    sigfillset(&all);
    pthread_sigmask(SIG_SETMASK, &all, &was);
    bool started = pthread_create(&g->warm->thread, NULL, warm_main, g) == 0;
    pthread_sigmask(SIG_SETMASK, &was, NULL);
    if (started) { g_warm = g; return; }
    free_warm(g);
    ui_text_destroy(g->text);
    free(g);
}

// Waits for the thread and takes its work. False when it got no card ready.
static bool join_warm(UiGpu *g) {
    Warm *w = g->warm;
    if (!w) return g->device != NULL;
    pthread_mutex_lock(&w->mu);
    w->ready = NULL;
    pthread_mutex_unlock(&w->mu);
    pthread_join(w->thread, NULL);
    bool ok = w->ok;
    free_warm(g);
    return ok;
}

void ui_gpu_cool(void) {
    ui_gpu_destroy(g_warm);
    g_warm = NULL;
}

// Whether a card can draw in the window, as soon as that's known.
static bool card_found(UiGpu *g) {
    Warm *w = g->warm;
    if (!w) return g->device != NULL;
    pthread_mutex_lock(&w->mu);
    while (!w->looked) pthread_cond_wait(&w->cv, &w->mu);
    bool found = w->found;
    pthread_mutex_unlock(&w->mu);
    return found;
}

// Waits until the card is ready and gives it the window.
static bool take_over(UiGpu *g) {
    if (!g->warm) return g->device != NULL;
    if (join_warm(g) && configure_targets(g)) return true;
    drop_card(g);
    return false;
}

UiGpu *ui_gpu_create(const UiSurface *surf, uint32_t width_pt, uint32_t height_pt, float scale) {
    bool headless = !surf || surf->kind == UI_SURFACE_HEADLESS;
    UiGpu *g = headless ? NULL : g_warm;
    if (g) g_warm = NULL;
    else g = new_gpu();
    if (!g) return NULL;
    g->width_pt = width_pt > 0 ? width_pt : 1u;
    g->height_pt = height_pt > 0 ? height_pt : 1u;
    g->scale = (isfinite(scale) && scale >= 0.25f) ? scale : 1.0f;
    g->headless = headless;
    if (surf) g->window = *surf;
    Warm *w = g->warm;
    if (w) {
        pthread_mutex_lock(&w->mu);
        w->windowed = true;
        w->ready = surf->ready;
        w->ctx = surf->ctx;
        pthread_cond_broadcast(&w->cv);
        pthread_mutex_unlock(&w->mu);
    } else {
        skip_dead_drivers();
    }
    bool ok = make_lists(g);
    if (ok && !w) {
        ok = make_instance(g) && find_card(g, false) && build_card(g) && configure_targets(g);
    } else if (ok && !surf->page) {
        ok = take_over(g);
    } else if (ok && access("/sys/module/nvidia", F_OK) == 0) {
        // NVIDIA's older drivers draw in X11's windows and not in Wayland's, so the shell has to know
        // now. Mesa's do both or neither, and then paint_window finds out.
        ok = card_found(g);
    }
    if (ok) return g;
    ui_gpu_destroy(g);
    return NULL;
}

void ui_gpu_enable_transparency(UiGpu *g) {
    if (!g) return;
    if (g->panel_alpha_mode != WGPUCompositeAlphaMode_Auto && g->alpha_mode != g->panel_alpha_mode) {
        g->alpha_mode = g->panel_alpha_mode;
        g->surface_ok = false;
        g->kept.shown = false;
    }
}

void ui_gpu_set_theme(UiGpu *g, bool light) {
    if (!g) return;
    g->theme_light = light;
    g->kept.shown = false;
}

uint32_t ui_gpu_max_dim(const UiGpu *g) {
    return g ? g->max_dim : UI_MAX_IMAGE_DIM;
}

void ui_gpu_retire_swapchain(UiGpu *g) {
    if (g) g->surface_ok = false;
}

void ui_gpu_resize(UiGpu *g, uint32_t width_pt, uint32_t height_pt, float scale) {
    if (!g) return;
    uint32_t next_w = width_pt > 0 ? width_pt : g->width_pt;
    uint32_t next_h = height_pt > 0 ? height_pt : g->height_pt;
    float next_sc = (isfinite(scale) && scale >= 0.25f) ? scale : g->scale;
    bool target_ready = g->warm || (g->headless ? (g->target_view != NULL) : g->surface_ok);
    if (next_w == g->width_pt && next_h == g->height_pt && next_sc == g->scale && target_ready) return;
    g->width_pt = next_w;
    g->height_pt = next_h;
    if (next_sc != g->scale) {
        g->scale = next_sc;
        ui_text_set_scale(g->text, next_sc);
    }
    // What was painted is of the old size: the next frame is whoever's turn it is by then.
    g->has_painted = false;
    g->kept.shown = false;
    if (g->warm) return;
    g->surface_ok = false;
    configure_targets(g);
}

bool ui_gpu_register_face(UiGpu *g, uint32_t face, const uint8_t *spec, uint64_t spec_len, uint32_t weight) {
    if (!g) return false;
    bool ok = ui_text_register_face(g->text, face, spec, spec_len, weight);
#if UI_LINUX_MEASURE_DIRECT_HB
    ui_measure_note_face(g->text, face, ok);
#endif
    return ok;
}

bool ui_gpu_face_features(UiGpu *g, uint32_t face, const uint8_t *features, uint64_t features_len) {
    if (!g || !ui_text_face_features(g->text, face, features, features_len)) return false;
#if UI_LINUX_MEASURE_DIRECT_HB
    // A feature such as tnum changes advances: widths measured before it are stale.
    ui_measure_forget_widths(g->text);
#endif
    return true;
}

// External slots are disjoint from persistent still images, including auto allocation.
static uint32_t image_index(uint32_t id) {
    uint32_t slot = id & ~UI_IMAGE_EXTERNAL;
    if ((id & UI_IMAGE_EXTERNAL) && slot && slot <= UI_MAX_EXTERNAL) return MAX_IMAGES + slot - 1;
    return id && id <= MAX_IMAGES ? id - 1 : UINT32_MAX;
}

uint32_t ui_gpu_upload_image(UiGpu *g, uint32_t image, const uint8_t *rgba, uint64_t len, uint32_t w, uint32_t h) {
    if (!g || !rgba || w == 0 || h == 0 || w > g->max_dim || h > g->max_dim) return 0;
    if ((uint64_t)w * (uint64_t)h * 4u > len) return 0;
    g->kept.shown = false;
    // Pictures are the card's, and a frame with one waits for it anyway.
    if (!take_over(g)) return 0;
    uint32_t slot;
    if (image == 0) {
        slot = MAX_IMAGES;
        for (uint32_t i = 0; i < MAX_IMAGES; i++) {
            if (!g->images[i].tex) { slot = i; break; }
        }
        if (slot == MAX_IMAGES) return 0;
    } else {
        slot = image_index(image);
        if (slot == UINT32_MAX) return 0;
    }
    // A new texture every upload: the one a submitted frame still reads is never written.
    WGPUTextureDescriptor td = WGPU_TEXTURE_DESCRIPTOR_INIT;
    td.usage = WGPUTextureUsage_TextureBinding | WGPUTextureUsage_CopyDst;
    td.size = (WGPUExtent3D){ w, h, 1 };
    td.format = WGPUTextureFormat_RGBA8Unorm;
    Image im = { .tex = wgpuDeviceCreateTexture(g->device, &td) };
    if (!im.tex) return 0;
    WGPUTexelCopyTextureInfo dst = WGPU_TEXEL_COPY_TEXTURE_INFO_INIT;
    dst.texture = im.tex;
    WGPUTexelCopyBufferLayout lay = WGPU_TEXEL_COPY_BUFFER_LAYOUT_INIT;
    lay.bytesPerRow = w * 4u;
    lay.rowsPerImage = h;
    WGPUExtent3D ext = { w, h, 1 };
    wgpuQueueWriteTexture(g->queue, &dst, rgba, (size_t)w * h * 4u, &lay, &ext);
    im.view = wgpuTextureCreateView(im.tex, NULL);
    WGPUBindGroupEntry be[2];
    memset(be, 0, sizeof(be));
    be[0].binding = 0; be[0].textureView = im.view;
    be[1].binding = 1; be[1].sampler = g->linear;
    WGPUBindGroupDescriptor bgd = WGPU_BIND_GROUP_DESCRIPTOR_INIT;
    bgd.layout = g->image_bgl; bgd.entryCount = 2; bgd.entries = be;
    im.group = im.view ? wgpuDeviceCreateBindGroup(g->device, &bgd) : NULL;
    if (!im.group) { drop_image(&im); return 0; }
    drop_image(&g->images[slot]);
    g->images[slot] = im;
    return image ? image : slot + 1;
}

void ui_gpu_release_image(UiGpu *g, uint32_t image) {
    uint32_t slot = image_index(image);
    if (!g || slot == UINT32_MAX) return;
    g->kept.shown = false;
    drop_image(&g->images[slot]);
}

static void add_draw(UiGpu *g, DrawKind kind, uint32_t first, uint32_t count) {
    if (count == 0u) return;
    if (g->draw_n == g->draw_cap) {
        uint32_t cap = g->draw_cap ? g->draw_cap * 2u : 64u;
        Draw *more = realloc(g->draws, (size_t)cap * sizeof(Draw));
        if (!more) { g->draws_lost = true; return; }
        g->draws = more;
        g->draw_cap = cap;
    }
    g->draws[g->draw_n++] = (Draw){ kind, first, count };
}

// Contiguous runs of regular quads vs QUAD_VIBRANCY (kind == 1) hole punches, in exact painter's
// order.
static void add_quads(UiGpu *g, uint32_t first, uint32_t count) {
    uint32_t i = first, end = first + count;
    while (i < end) {
        bool is_vib = g->quads[i].kind == 1u;
        uint32_t j = i + 1;
        while (j < end && (g->quads[j].kind == 1u) == is_vib) j++;
        add_draw(g, is_vib ? DRAW_HOLES : DRAW_QUADS, i, j - i);
        i = j;
    }
}

// Whether strokes[0..sn) can upload directly without partitioning: base before overlay, every clip
// slot valid, no overlay stroke cut off past cap, and non-decreasing draw bands within each layer.
static bool strokes_direct_banded(
    const StrokeInst *strokes, uint32_t sn, uint64_t stroke_count, uint32_t cap, uint32_t fb_cn,
    uint32_t *out_base, uint32_t *out_base_max_band, uint32_t base_mask[UI_BAND_MASK_WORDS],
    uint32_t *out_ov_max_band, uint32_t ov_mask[UI_BAND_MASK_WORDS]
) {
    uint32_t bm[UI_BAND_MASK_WORDS] = { 0 };
    uint32_t om[UI_BAND_MASK_WORDS] = { 0 };
    bool seen_ov = false;
    uint32_t base = 0u, base_max = 0u, ov_max = 0u, prev_b = 0u;
    for (uint32_t i = 0u; i < sn; i++) {
        if (!clip_ok(strokes[i].meta[0], fb_cn)) return false;
        uint32_t b = ui_stroke_band(&strokes[i]);
        if ((strokes[i].meta[2] & UI_STROKE_OVERLAY) != 0u) {
            if (!seen_ov) {
                seen_ov = true;
                prev_b = 0u;
            }
            if (b < prev_b) return false;
            prev_b = b;
            if (b > ov_max) ov_max = b;
            ui_band_mask_set(om, b);
        } else if (seen_ov) {
            return false;
        } else {
            if (b < prev_b) return false;
            prev_b = b;
            if (b > base_max) base_max = b;
            ui_band_mask_set(bm, b);
            base++;
        }
    }
    if (seen_ov && stroke_count > cap) return false;
    memcpy(base_mask, bm, sizeof(bm));
    memcpy(ov_mask, om, sizeof(om));
    *out_base = base;
    *out_base_max_band = base_max;
    *out_ov_max_band = ov_max;
    return true;
}

static uint32_t shape_layer_glyphs(
    UiText *text, const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len, bool overlay,
    GlyphInst *glyphs, uint32_t start,
    ClipRect *clips, uint32_t *cn, uint32_t fb_cn,
    uint32_t max_band, const uint32_t g_mask[UI_BAND_MASK_WORDS],
    uint32_t *g_first, uint32_t *g_count
) {
    if (max_band == 0u) {
        return ui_text_shape(text, runs, run_count, text_bytes, text_len, overlay,
            glyphs, start, MAX_GLYPHS, clips, cn, MAX_CLIPS, fb_cn);
    }
    memset(g_first, 0, (UI_MAX_DRAW_BAND + 1u) * sizeof(uint32_t));
    memset(g_count, 0, (UI_MAX_DRAW_BAND + 1u) * sizeof(uint32_t));
    uint32_t total = 0u;
    for (uint32_t b = ui_band_mask_next(g_mask, 0u); b <= UI_MAX_DRAW_BAND; b = ui_band_mask_next(g_mask, b + 1u)) {
        uint32_t pos = start + total;
        g_first[b] = pos;
        if (pos >= MAX_GLYPHS) break;
        uint32_t wrote = ui_text_shape_band(text, runs, run_count, text_bytes, text_len, overlay,
            glyphs, pos, MAX_GLYPHS, clips, cn, MAX_CLIPS, fb_cn, (int32_t)b);
        if (wrote > MAX_GLYPHS - pos) wrote = MAX_GLYPHS - pos;
        g_count[b] = wrote;
        total += wrote;
    }
    return total;
}

static void add_layer(
    UiGpu *g,
    uint32_t q_start, uint32_t q_count,
    uint32_t t_start, uint32_t t_count,
    uint32_t i_start, uint32_t i_count,
    const StrokeInst *s_src, uint32_t s_start, uint32_t s_count,
    uint32_t ig_start, uint32_t ig_count,
    uint32_t g_start, uint32_t g_count,
    uint32_t max_band, const uint32_t mask[UI_BAND_MASK_WORDS],
    const uint32_t ig_mask[UI_BAND_MASK_WORDS],
    const uint32_t *ig_first, const uint32_t *ig_count_by_band,
    const uint32_t g_mask[UI_BAND_MASK_WORDS],
    const uint32_t *g_first, const uint32_t *g_count_by_band
) {
    if (max_band == 0u) {
        add_quads(g, q_start, q_count);
        add_draw(g, DRAW_TRIS, t_start, t_count);
        add_draw(g, DRAW_IMAGES, i_start, i_count);
        add_draw(g, DRAW_STROKES, s_start, s_count);
        add_draw(g, DRAW_GLYPHS, ig_start, ig_count);
        add_draw(g, DRAW_GLYPHS, g_start, g_count);
        return;
    }
    uint32_t qi = q_start, qe = q_start + q_count;
    uint32_t ti = t_start, te = t_start + t_count;
    uint32_t ii = i_start, ie = i_start + i_count;
    uint32_t si = s_start, se = s_start + s_count;
    for (uint32_t b = ui_band_mask_next(mask, 0u); b <= UI_MAX_DRAW_BAND; b = ui_band_mask_next(mask, b + 1u)) {
        if (qi < qe) {
            uint32_t q_end = ui_quad_band_end(g->quads, qi, qe, b);
            add_quads(g, qi, q_end - qi);
            qi = q_end;
        }
        if (ti < te) {
            uint32_t t_end = ui_tri_band_end(g->tris, ti, te, b);
            add_draw(g, DRAW_TRIS, ti, t_end - ti);
            ti = t_end;
        }
        if (ii < ie) {
            uint32_t i_end = ui_image_band_end(g->imgs, ii, ie, b);
            add_draw(g, DRAW_IMAGES, ii, i_end - ii);
            ii = i_end;
        }
        if (si < se) {
            uint32_t s_end = ui_stroke_band_end(s_src, si, se, b);
            add_draw(g, DRAW_STROKES, si, s_end - si);
            si = s_end;
        }
        if (ig_first && ui_band_mask_has(ig_mask, b)) add_draw(g, DRAW_GLYPHS, ig_first[b], ig_count_by_band[b]);
        if (ui_band_mask_has(g_mask, b)) add_draw(g, DRAW_GLYPHS, g_first[b], g_count_by_band[b]);
    }
}

// Encodes 'count' image instances from 'first', one draw per run of instances naming the same
// image; an instance whose image is not uploaded draws nothing.
static void encode_images(UiGpu *g, WGPURenderPassEncoder rp, uint32_t first, uint32_t count) {
    WGPURenderPipeline pso = pipeline(g, DRAW_IMAGES);
    if (!pso) return;
    wgpuRenderPassEncoderSetPipeline(rp, pso);
    wgpuRenderPassEncoderSetBindGroup(rp, 0, g->frame_bg, 0, NULL);
    uint32_t i = first, end = first + count;
    while (i < end) {
        uint32_t img = g->imgs[i].image;
        uint32_t j = i + 1;
        while (j < end && g->imgs[j].image == img) j++;
        uint32_t slot = image_index(img);
        if (slot != UINT32_MAX && g->images[slot].group) {
            wgpuRenderPassEncoderSetBindGroup(rp, 1, g->images[slot].group, 0, NULL);
            wgpuRenderPassEncoderDraw(rp, 6, j - i, 0, i);
        }
        i = j;
    }
}

static void encode_draws(UiGpu *g, WGPURenderPassEncoder rp) {
    wgpuRenderPassEncoderSetBindGroup(rp, 0, g->frame_bg, 0, NULL);
    for (uint32_t i = 0; i < g->draw_n; i++) {
        const Draw *d = &g->draws[i];
        if (d->kind == DRAW_IMAGES) { encode_images(g, rp, d->first, d->count); continue; }
        WGPURenderPipeline pso = pipeline(g, d->kind);
        if (!pso) continue;
        wgpuRenderPassEncoderSetPipeline(rp, pso);
        wgpuRenderPassEncoderDraw(rp, 6, d->count, 0, d->first);
    }
}

void ui_gpu_set_icon_run_prefix(UiGpu *g, uint32_t count) {
    if (g) g->icon_run_prefix = count;
}

// The view this frame draws into: the offscreen target, or the swapchain's next texture. Retries
// once after reconfiguring when the swapchain reports Outdated or Lost.
static WGPUTextureView acquire(UiGpu *g, WGPUTexture *frame_tex) {
    *frame_tex = NULL;
    if (g->headless) return g->target_view;
    for (int attempt = 0; attempt < 2; attempt++) {
        WGPUSurfaceTexture st = WGPU_SURFACE_TEXTURE_INIT;
        wgpuSurfaceGetCurrentTexture(g->surface, &st);
        if (st.status == WGPUSurfaceGetCurrentTextureStatus_SuccessOptimal ||
            st.status == WGPUSurfaceGetCurrentTextureStatus_SuccessSuboptimal) {
            if (st.status == WGPUSurfaceGetCurrentTextureStatus_SuccessSuboptimal) g->surface_ok = false;
            if (!st.texture) return NULL;
            *frame_tex = st.texture;
            WGPUTextureViewDescriptor vd = WGPU_TEXTURE_VIEW_DESCRIPTOR_INIT;
            vd.format = g->view_fmt;
            vd.dimension = WGPUTextureViewDimension_2D;
            vd.mipLevelCount = 1;
            vd.arrayLayerCount = 1;
            return wgpuTextureCreateView(st.texture, &vd);
        }
        if (st.texture) wgpuTextureRelease(st.texture);
        if (st.status == WGPUSurfaceGetCurrentTextureStatus_Outdated ||
            st.status == WGPUSurfaceGetCurrentTextureStatus_Lost) {
            g->surface_ok = false;
            if (attempt == 0 && configure_targets(g)) continue;
        }
        return NULL;
    }
    return NULL;
}

static uint64_t present_elapsed_us(bool presented, uint64_t t0, uint64_t t1) {
    if (!presented) return 0uLL;
    uint64_t us = t1 > t0 ? (t1 - t0) / 1000uLL : 0uLL;
    return us > 0uLL ? us : 1uLL;
}

// Sorts a scene's instances into layers and bands and shapes its text: everything about a frame
// that doesn't depend on who draws it.
static bool prepare_frame(
    UiGpu *g, uint32_t ic_prefix,
    const TriInst *tris, uint32_t tri_count,
    const QuadInst *quads, uint32_t quad_count,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    const StrokeInst *strokes, uint32_t stroke_count,
    const ImageInst *images, uint32_t image_count,
    const ClipRect *clips, uint32_t clip_count,
    float sidebar_w_pt, Frame *frame
) {
    bool fresh = ui_text_begin_frame(g->text);
    g->draw_n = 0u;
    g->draws_lost = false;
    bool sidebar = isfinite(sidebar_w_pt) && sidebar_w_pt > 0.0f;
    if (!g->warm && g->device) {
        reserve_frame(g, (quads ? (uint64_t)quad_count : 0u) + (sidebar ? 1u : 0u),
            tris ? tri_count : 0u, strokes ? stroke_count : 0u, images ? image_count : 0u);
    }

    uint32_t base_mask[UI_BAND_MASK_WORDS] = { 0 };
    uint32_t ov_mask[UI_BAND_MASK_WORDS] = { 0 };
    uint32_t base_max_band = 0u, ov_max_band = 0u;
    uint32_t prim_base_mask[UI_BAND_MASK_WORDS], prim_ov_mask[UI_BAND_MASK_WORDS];

    // Quads in two layers, the base window then the modal overlay, behind a sidebar backing where
    // the Mac would show its vibrancy view (band 0).
    uint32_t qn = 0u;
    if (isfinite(sidebar_w_pt) && sidebar_w_pt > 0.0f) {
        QuadInst bg;
        memset(&bg, 0, sizeof(bg));
        bg.rect = (blood_f32x4){ 0.0f, 0.0f, sidebar_w_pt, (float)g->height_pt };
        bg.fill = (blood_f16x4){ (_Float16)srgb_to_lin(24), (_Float16)srgb_to_lin(24), (_Float16)srgb_to_lin(26), (_Float16)1.0f };
        g->quads[qn++] = bg;
        ui_band_mask_set(base_mask, 0u);
    }
    // The frame's own clips take slots 0..fb_cn; the clips ui_text_shape appends for TextRuns
    // follow them, so neither overwrites the other.
    uint32_t fb_cn = clips ? (clip_count < MAX_CLIPS ? clip_count : MAX_CLIPS) : 0u;
    if (fb_cn > 0u) memcpy(g->clips, clips, (size_t)fb_cn * sizeof(ClipRect));

    uint32_t part_base_q = 0u, ov_q = 0u, base_q_max = 0u, ov_q_max = 0u;
    uint32_t q_cap = (g->quad_cap > qn) ? (g->quad_cap - qn) : 0u;
    ui_partition_quads_banded(quads, quad_count, fb_cn, g->quads + qn, q_cap,
        &part_base_q, &base_q_max, prim_base_mask, &ov_q, &ov_q_max, prim_ov_mask);
    uint32_t base_q = qn + part_base_q;
    qn = base_q + ov_q;
    ui_band_mask_or(base_mask, prim_base_mask);
    ui_band_mask_or(ov_mask, prim_ov_mask);
    if (base_q_max > base_max_band) base_max_band = base_q_max;
    if (ov_q_max > ov_max_band) ov_max_band = ov_q_max;

    uint32_t base_i = 0u, ov_i = 0u, base_i_max = 0u, ov_i_max = 0u;
    ui_partition_images_banded(images, image_count, fb_cn, g->imgs, g->image_cap,
        &base_i, &base_i_max, prim_base_mask, &ov_i, &ov_i_max, prim_ov_mask);
    uint32_t in_n = base_i + ov_i;
    ui_band_mask_or(base_mask, prim_base_mask);
    ui_band_mask_or(ov_mask, prim_ov_mask);
    if (base_i_max > base_max_band) base_max_band = base_i_max;
    if (ov_i_max > ov_max_band) ov_max_band = ov_i_max;

    // Partition canvas strokes into base layer and modal overlay (meta[2] & UI_STROKE_OVERLAY).
    // paint_live already emits base strokes before overlay strokes, each naming one of the frame's
    // clips, so when bands are also non-decreasing we upload directly; otherwise fall back to
    // ui_partition_strokes_banded into a lazily allocated split buffer.
    uint32_t sn = strokes ? (stroke_count < g->stroke_cap ? stroke_count : g->stroke_cap) : 0u;
    uint32_t base_s = 0u, ov_s = 0u, base_s_max = 0u, ov_s_max = 0u;
    bool strokes_sorted = true;
    if (sn > 0u) {
        strokes_sorted = strokes_direct_banded(strokes, sn, stroke_count, g->stroke_cap, fb_cn,
            &base_s, &base_s_max, prim_base_mask, &ov_s_max, prim_ov_mask);
        if (strokes_sorted) {
            ov_s = sn - base_s;
            ui_band_mask_or(base_mask, prim_base_mask);
            ui_band_mask_or(ov_mask, prim_ov_mask);
            if (base_s_max > base_max_band) base_max_band = base_s_max;
            if (ov_s_max > ov_max_band) ov_max_band = ov_s_max;
        } else {
            if (!g->strokes) g->strokes = calloc(g->stroke_cap, sizeof(StrokeInst));
            if (g->strokes) {
                ui_partition_strokes_banded(strokes, stroke_count, fb_cn, g->strokes, g->stroke_cap,
                    &base_s, &base_s_max, prim_base_mask, &ov_s, &ov_s_max, prim_ov_mask);
                sn = base_s + ov_s;
                ui_band_mask_or(base_mask, prim_base_mask);
                ui_band_mask_or(ov_mask, prim_ov_mask);
                if (base_s_max > base_max_band) base_max_band = base_s_max;
                if (ov_s_max > ov_max_band) ov_max_band = ov_s_max;
            } else {
                sn = 0u;
                base_s = 0u;
                ov_s = 0u;
            }
        }
    }

    uint32_t tn = 0u, base_t = 0u, ov_t = 0u, base_t_max = 0u, ov_t_max = 0u;
    if (tris && tri_count > 0u) {
        if (!g->tris) g->tris = calloc(g->tri_cap, sizeof(TriInst));
        if (!g->tris) return false;
        ui_partition_tris_banded(tris, tri_count, fb_cn, g->tris, g->tri_cap,
            &base_t, &base_t_max, prim_base_mask, &ov_t, &ov_t_max, prim_ov_mask);
        tn = base_t + ov_t;
        ui_band_mask_or(base_mask, prim_base_mask);
        ui_band_mask_or(ov_mask, prim_ov_mask);
        if (base_t_max > base_max_band) base_max_band = base_t_max;
        if (ov_t_max > ov_max_band) ov_max_band = ov_t_max;
    }

    uint32_t base_ig_mask[UI_BAND_MASK_WORDS] = { 0 };
    uint32_t ov_ig_mask[UI_BAND_MASK_WORDS] = { 0 };
    uint32_t base_g_mask[UI_BAND_MASK_WORDS] = { 0 };
    uint32_t ov_g_mask[UI_BAND_MASK_WORDS] = { 0 };
    if (runs && run_count > 0u && text_bytes) {
        for (uint32_t i = 0u; i < run_count; i++) {
            const TextRun *tr = &runs[i];
            uint32_t b = ui_run_band(tr);
            bool is_ic = i < ic_prefix;
            if ((tr->align & UI_RUN_OVERLAY) != 0u) {
                ui_band_mask_set(is_ic ? ov_ig_mask : ov_g_mask, b);
                if (b > ov_max_band) ov_max_band = b;
            } else {
                ui_band_mask_set(is_ic ? base_ig_mask : base_g_mask, b);
                if (b > base_max_band) base_max_band = b;
            }
        }
        ui_band_mask_or(base_mask, base_ig_mask);
        ui_band_mask_or(base_mask, base_g_mask);
        ui_band_mask_or(ov_mask, ov_ig_mask);
        ui_band_mask_or(ov_mask, ov_g_mask);
    }

    uint32_t base_g_first[UI_MAX_DRAW_BAND + 1u];
    uint32_t base_g_count[UI_MAX_DRAW_BAND + 1u];
    uint32_t ov_g_first[UI_MAX_DRAW_BAND + 1u];
    uint32_t ov_g_count[UI_MAX_DRAW_BAND + 1u];
    // Shape caller TextRuns before lowered icon runs so caller text always keeps MAX_GLYPHS
    // priority; draw_layer emits the icon glyph ranges ahead of caller glyphs in each band.
    const TextRun *caller_runs = runs ? (runs + ic_prefix) : NULL;
    uint32_t caller_rn = run_count - ic_prefix;
    uint32_t base_ig_first[UI_MAX_DRAW_BAND + 1u];
    uint32_t base_ig_count[UI_MAX_DRAW_BAND + 1u];
    uint32_t ov_ig_first[UI_MAX_DRAW_BAND + 1u];
    uint32_t ov_ig_count[UI_MAX_DRAW_BAND + 1u];
    uint32_t cn, base_g, ov_g, base_ig, ov_ig;
    do {
        cn = fb_cn;
        base_g = shape_layer_glyphs(g->text, caller_runs, caller_rn, text_bytes, text_len, false,
            g->glyphs, 0u, g->clips, &cn, fb_cn, base_max_band, base_g_mask,
            base_max_band ? base_g_first : NULL, base_max_band ? base_g_count : NULL);
        ov_g = shape_layer_glyphs(g->text, caller_runs, caller_rn, text_bytes, text_len, true,
            g->glyphs, base_g, g->clips, &cn, fb_cn, ov_max_band, ov_g_mask,
            ov_max_band ? ov_g_first : NULL, ov_max_band ? ov_g_count : NULL);
        base_ig = ov_ig = 0u;
        if (ic_prefix > 0u && runs) {
            base_ig = shape_layer_glyphs(g->text, runs, ic_prefix, text_bytes, text_len, false,
                g->glyphs, base_g + ov_g, g->clips, &cn, fb_cn, base_max_band, base_ig_mask,
                base_max_band ? base_ig_first : NULL, base_max_band ? base_ig_count : NULL);
            ov_ig = shape_layer_glyphs(g->text, runs, ic_prefix, text_bytes, text_len, true,
                g->glyphs, base_g + ov_g + base_ig, g->clips, &cn, fb_cn, ov_max_band, ov_ig_mask,
                ov_max_band ? ov_ig_first : NULL, ov_max_band ? ov_ig_count : NULL);
        }
    } while (!fresh && (fresh = ui_text_begin_frame(g->text)));
    *frame = (Frame){
        .quads = qn, .tris = tn, .images = in_n, .stroke_n = sn, .glyphs = base_g + ov_g + base_ig + ov_ig, .clips = cn,
        .strokes = strokes_sorted ? strokes : g->strokes,
    };
    const StrokeInst *s_src = frame->strokes;
    add_layer(g, 0u, base_q, 0u, base_t, 0u, base_i, s_src, 0u, base_s,
        base_g + ov_g, base_ig, 0u, base_g,
        base_max_band, base_mask, base_ig_mask,
        (ic_prefix && base_max_band) ? base_ig_first : NULL, (ic_prefix && base_max_band) ? base_ig_count : NULL,
        base_g_mask,
        base_max_band ? base_g_first : NULL, base_max_band ? base_g_count : NULL);
    add_layer(g, base_q, ov_q, base_t, ov_t, base_i, ov_i, s_src, base_s, ov_s,
        base_g + ov_g + base_ig, ov_ig, base_g, ov_g,
        ov_max_band, ov_mask, ov_ig_mask,
        (ic_prefix && ov_max_band) ? ov_ig_first : NULL, (ic_prefix && ov_max_band) ? ov_ig_count : NULL,
        ov_g_mask,
        ov_max_band ? ov_g_first : NULL, ov_max_band ? ov_g_count : NULL);
    return !g->draws_lost;
}

static uint64_t draw_frame(UiGpu *g, const Frame *frame) {
    uint32_t cn = frame->clips;
    uint32_t upload_cn = cn;
    if (cn < g->prev_clip_count) {
        memset(g->clips + cn, 0, (size_t)(g->prev_clip_count - cn) * sizeof(ClipRect));
        upload_cn = g->prev_clip_count;
    }

    uint64_t t0 = now_ns();
    WGPUTexture frame_tex = NULL;
    WGPUTextureView view = acquire(g, &frame_tex);
    if (!view) {
        if (frame_tex) wgpuTextureRelease(frame_tex);
        return 0;
    }

    WGPUCommandEncoder enc = wgpuDeviceCreateCommandEncoder(g->device, NULL);
    if (!enc) {
        if (!g->headless) { wgpuTextureViewRelease(view); wgpuTextureRelease(frame_tex); }
        return 0;
    }
    float target_px[2] = {
        (float)(frame_tex ? wgpuTextureGetWidth(frame_tex) : g->px_w),
        (float)(frame_tex ? wgpuTextureGetHeight(frame_tex) : g->px_h),
    };
    wgpuQueueWriteBuffer(g->queue, g->target_px_buf, 0, target_px, sizeof(target_px));
    uint32_t dy0 = 0, dy1 = 0;
    if (ui_text_take_dirty(g->text, &dy0, &dy1)) {
        WGPUTexelCopyTextureInfo dst = WGPU_TEXEL_COPY_TEXTURE_INFO_INIT;
        dst.texture = g->atlas_tex;
        dst.origin = (WGPUOrigin3D){ 0, dy0, 0 };
        WGPUTexelCopyBufferLayout lay = WGPU_TEXEL_COPY_BUFFER_LAYOUT_INIT;
        lay.bytesPerRow = UI_ATLAS_DIM;
        lay.rowsPerImage = dy1 - dy0;
        WGPUExtent3D ext = { UI_ATLAS_DIM, dy1 - dy0, 1 };
        wgpuQueueWriteTexture(g->queue, &dst, ui_text_atlas(g->text) + (size_t)dy0 * UI_ATLAS_DIM, (size_t)(dy1 - dy0) * UI_ATLAS_DIM, &lay, &ext);
    }
    const uint8_t *color = ui_text_take_color(g->text);
    if (color) {
        WGPUTexelCopyTextureInfo dst = WGPU_TEXEL_COPY_TEXTURE_INFO_INIT;
        dst.texture = g->color_tex;
        WGPUTexelCopyBufferLayout lay = WGPU_TEXEL_COPY_BUFFER_LAYOUT_INIT;
        lay.bytesPerRow = UI_COLOR_ATLAS_DIM * 4u;
        lay.rowsPerImage = UI_COLOR_ATLAS_DIM;
        WGPUExtent3D ext = { UI_COLOR_ATLAS_DIM, UI_COLOR_ATLAS_DIM, 1 };
        wgpuQueueWriteTexture(g->queue, &dst, color, (size_t)UI_COLOR_ATLAS_DIM * UI_COLOR_ATLAS_DIM * 4u, &lay, &ext);
    }
    Uniforms u = {
        .frame = { .viewport_pt = { (float)g->width_pt, (float)g->height_pt }, .scale = g->scale, .frame_ix = g->frame_ix++ },
        .inv_scale = 1.0f / fmaxf(g->scale, 1e-4f),
    };
    wgpuQueueWriteBuffer(g->queue, g->uni_buf, 0, &u, sizeof(u));
    if (frame->quads) wgpuQueueWriteBuffer(g->queue, g->quad_buf, 0, g->quads, (size_t)frame->quads * sizeof(QuadInst));
    if (frame->tris) wgpuQueueWriteBuffer(g->queue, g->tri_buf, 0, g->tris, (size_t)frame->tris * sizeof(TriInst));
    if (frame->images) wgpuQueueWriteBuffer(g->queue, g->image_buf, 0, g->imgs, (size_t)frame->images * sizeof(ImageInst));
    if (frame->stroke_n) wgpuQueueWriteBuffer(g->queue, g->stroke_buf, 0, frame->strokes, (size_t)frame->stroke_n * sizeof(StrokeInst));
    if (frame->glyphs) wgpuQueueWriteBuffer(g->queue, g->glyph_buf, 0, g->glyphs, (size_t)frame->glyphs * sizeof(GlyphInst));
    if (upload_cn) wgpuQueueWriteBuffer(g->queue, g->clip_buf, 0, g->clips, (size_t)upload_cn * sizeof(ClipRect));
    g->prev_clip_count = cn;

    // A window on screen gets the opaque backing the Mac window keeps behind its content (sRGB 22,
    // 22, 24, or 236 in light theme). An offscreen frame starts clear, as the Mac's does: what
    // read_pixels and a saved PNG hold is what was drawn, with nothing behind it.
    bool transparent = g->alpha_mode == WGPUCompositeAlphaMode_Premultiplied ||
                       g->alpha_mode == WGPUCompositeAlphaMode_Inherit;
    WGPUColor clear_col = (transparent || g->post_next || (g->headless && !g->backed))
        ? (WGPUColor){0}
        : g->theme_light
            ? (WGPUColor){ 236.0 / 255.0, 236.0 / 255.0, 236.0 / 255.0, 1.0 }
            : (WGPUColor){ 22.0 / 255.0, 22.0 / 255.0, 24.0 / 255.0, 1.0 };
    WGPURenderPassColorAttachment ca = WGPU_RENDER_PASS_COLOR_ATTACHMENT_INIT;
    ca.view = view;
    ca.loadOp = WGPULoadOp_Clear;
    ca.storeOp = WGPUStoreOp_Store;
    ca.clearValue = clear_col;
    WGPURenderPassDescriptor rpd = WGPU_RENDER_PASS_DESCRIPTOR_INIT;
    rpd.colorAttachmentCount = 1;
    rpd.colorAttachments = &ca;
    WGPURenderPassEncoder rp = wgpuCommandEncoderBeginRenderPass(enc, &rpd);
    if (!rp) {
        wgpuCommandEncoderRelease(enc);
        if (!g->headless) { wgpuTextureViewRelease(view); wgpuTextureRelease(frame_tex); }
        return 0;
    }
    encode_draws(g, rp);
    wgpuRenderPassEncoderEnd(rp);
    wgpuRenderPassEncoderRelease(rp);
    if (g->post_next) {
        UiLinuxPostPass fn = g->post_next;
        void *ctx = g->post_ctx;
        g->post_next = NULL;
        g->post_ctx = NULL;
        fn(ctx, g->device, enc, g->target_tex, g->px_w, g->px_h);
    }
    WGPUCommandBuffer cb = wgpuCommandEncoderFinish(enc, NULL);
    wgpuCommandEncoderRelease(enc);
    if (!cb) {
        if (!g->headless) { wgpuTextureViewRelease(view); wgpuTextureRelease(frame_tex); }
        return 0;
    }
    wgpuQueueSubmit(g->queue, 1, &cb);
    wgpuCommandBufferRelease(cb);
    bool presented = true;
    if (!g->headless) {
        presented = wgpuSurfacePresent(g->surface) == WGPUStatus_Success;
        if (!presented) g->surface_ok = false;
        wgpuTextureViewRelease(view);
        wgpuTextureRelease(frame_tex);
    }
    uint64_t t1 = now_ns();
    wgpuDevicePoll(g->device, g->headless, NULL);
    return present_elapsed_us(presented, t0, t1);
}

typedef struct { const void *at; size_t len; } Part;
enum { FRAME_PARTS = 7 };

static void frame_parts(const UiGpu *g, const Frame *f, Part out[FRAME_PARTS]) {
    out[0] = (Part){ g->draws, g->draw_n * sizeof(Draw) };
    out[1] = (Part){ g->quads, f->quads * sizeof(QuadInst) };
    out[2] = (Part){ g->glyphs, f->glyphs * sizeof(GlyphInst) };
    out[3] = (Part){ g->clips, f->clips * sizeof(ClipRect) };
    out[4] = (Part){ g->imgs, f->images * sizeof(ImageInst) };
    out[5] = (Part){ f->strokes, f->stroke_n * sizeof(StrokeInst) };
    out[6] = (Part){ g->tris, f->tris * sizeof(TriInst) };
}

// Whether 'f' is what the window already shows. An app draws again whenever something may have
// changed, and often nothing it shows has.
static bool frame_shown(const UiGpu *g, const Frame *f) {
    const Kept *k = &g->kept;
    if (!k->shown || g->post_next || k->draw_n != g->draw_n || k->atlas_age != ui_text_atlas_age(g->text)) return false;
    const Frame *was = &k->frame;
    if (was->quads != f->quads || was->tris != f->tris || was->images != f->images || was->stroke_n != f->stroke_n
        || was->glyphs != f->glyphs || was->clips != f->clips) return false;
    Part parts[FRAME_PARTS];
    frame_parts(g, f, parts);
    const uint8_t *at = k->bytes;
    for (size_t i = 0; i < FRAME_PARTS; at += parts[i++].len) {
        if (parts[i].len && memcmp(at, parts[i].at, parts[i].len) != 0) return false;
    }
    return true;
}

// Leaves the last frame on the screen. The memory an upload went through is freed only when the
// card is asked what it has finished, and no frame drawn after this one may come to ask.
static bool leave_shown(UiGpu *g) {
    if (!g->warm && g->device) wgpuDevicePoll(g->device, false, NULL);
    return g->window.again(g->window.ctx);
}

bool ui_gpu_show_again(UiGpu *g) {
    if (!g || !g->kept.shown || g->post_next) return false;
    if (g->kept.atlas_age != ui_text_atlas_age(g->text) || ui_text_atlas_spent(g->text)) return false;
    return leave_shown(g);
}

static void keep_frame(UiGpu *g, const Frame *f, bool shown) {
    Kept *k = &g->kept;
    k->shown = false;
    if (!shown || !g->window.again) return;
    Part parts[FRAME_PARTS];
    frame_parts(g, f, parts);
    size_t len = 0;
    for (size_t i = 0; i < FRAME_PARTS; i++) len += parts[i].len;
    if (len > k->cap) {
        uint8_t *more = realloc(k->bytes, len);
        if (!more) return;
        k->bytes = more;
        k->cap = len;
    }
    uint8_t *at = k->bytes;
    for (size_t i = 0; i < FRAME_PARTS; at += parts[i++].len) if (parts[i].len) memcpy(at, parts[i].at, parts[i].len);
    k->frame = *f;
    k->draw_n = g->draw_n;
    k->atlas_age = ui_text_atlas_age(g->text);
    k->shown = true;
}

static Paint painting(UiGpu *g, const Frame *frame) {
    return (Paint){
        .draws = g->draws, .draw_n = g->draw_n, .quads = g->quads, .glyphs = g->glyphs,
        .clips = g->clips, .clip_n = frame->clips, .atlas = ui_text_atlas(g->text), .color = ui_text_color(g->text), .scale = g->scale,
        .vp_w = (float)g->width_pt, .vp_h = (float)g->height_pt,
        .backing = { g->theme_light ? 236 : 22, g->theme_light ? 236 : 22, g->theme_light ? 236 : 24 }, .w = px_of(g->width_pt, g->scale, g->max_dim), .h = px_of(g->height_pt, g->scale, g->max_dim),
    };
}

// Paints a frame into a page of the window's own. 0 when it can't: the card has to draw it.
static uint64_t paint_window(UiGpu *g, const Frame *frame) {
    uint64_t t0 = now_ns();
    Paint p = painting(g, frame);
    if (g->post_next || !paint_can(&p)) return 0;
    p.px = g->window.page(g->window.ctx, p.w, p.h);
    if (!p.px) return 0;
    if (!paint_frame(&p, &g->warm->crew)) return 0;
    // Where no card can ever draw this window, it mustn't be on the screen at all.
    if (!card_found(g) || !g->window.show(g->window.ctx)) return 0;
    g->has_painted = true;
    return present_elapsed_us(true, t0, now_ns());
}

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
) {
    if (!g) return 0;
    uint32_t ic_prefix = g->icon_run_prefix;
    g->icon_run_prefix = 0u;
    if (ic_prefix > run_count) ic_prefix = run_count;
    if (!g->warm && (!g->device || !configure_targets(g))) return 0;
    Frame frame;
    if (!prepare_frame(g, ic_prefix, tris, tri_count, quads, quad_count, runs, run_count, text_bytes, text_len,
            strokes, stroke_count, images, image_count, clips, clip_count, sidebar_w_pt, &frame)) {
        g->has_painted = g->kept.shown = false;
        return 0;
    }
    g->last = frame;
    if (frame_shown(g, &frame) && leave_shown(g)) return 1u;
    g->has_painted = false;
    uint64_t us = g->warm ? paint_window(g, &frame) : 0u;
    if (us == 0u) us = !g->warm || take_over(g) ? draw_frame(g, &frame) : 0u;
    keep_frame(g, &frame, us != 0u);
    return us;
}

bool ui_gpu_waits(UiGpu *g) { return g && g->warm; }

// Once the card is ready it takes the window over, with the frame that's on it: the same pixels.
bool ui_gpu_settle(UiGpu *g) {
    if (!g || !g->warm) return g && g->device;
    pthread_mutex_lock(&g->warm->mu);
    bool done = g->warm->done;
    pthread_mutex_unlock(&g->warm->mu);
    if (!done) return true;
    if (!take_over(g)) return false;
    if (g->has_painted && draw_frame(g, &g->last) == 0u) g->kept.shown = false;
    g->has_painted = false;
    return true;
}

// PNG writing without a PNG library: rows filtered Sub (1), wrapped in single-block fixed-Huffman
// deflate (falling back to stored blocks when incompressible), so the bytes need no external zlib.
static uint32_t crc32_of(uint32_t crc, const uint8_t *p, size_t n) {
    uint32_t table[256];
    for (uint32_t i = 0; i < 256; i++) {
        uint32_t c = i;
        for (int k = 0; k < 8; k++) c = (c >> 1) ^ (0xEDB88320u & (0u - (c & 1u)));
        table[i] = c;
    }
    crc = ~crc;
    for (size_t i = 0; i < n; i++) crc = (crc >> 8) ^ table[(crc ^ p[i]) & 255u];
    return ~crc;
}

static void put_be32(uint8_t *p, uint32_t v) {
    p[0] = (uint8_t)(v >> 24); p[1] = (uint8_t)(v >> 16); p[2] = (uint8_t)(v >> 8); p[3] = (uint8_t)v;
}

static bool write_chunk(FILE *fp, const char *type, const uint8_t *data, uint32_t len) {
    uint8_t head[8];
    put_be32(head, len);
    memcpy(head + 4, type, 4);
    uint32_t crc = crc32_of(crc32_of(0, head + 4, 4), data, len);
    uint8_t tail[4];
    put_be32(tail, crc);
    return fwrite(head, 1, 8, fp) == 8 && (len == 0 || fwrite(data, 1, len, fp) == len) && fwrite(tail, 1, 4, fp) == 4;
}

typedef struct {
    uint8_t *out;
    size_t   cap;
    size_t   len;
    uint64_t bits;
    uint32_t nbits;
    bool     full;
} PngBitW;

// At most 32 bits at a time: fewer than 8 are ever left over.
static void png_bw_put(PngBitW *bw, uint32_t val, uint32_t n) {
    if (bw->full) return;
    bw->bits |= (uint64_t)val << bw->nbits;
    bw->nbits += n;
    while (bw->nbits >= 8u) {
        if (bw->len >= bw->cap) { bw->full = true; bw->nbits = 0u; bw->bits = 0u; return; }
        bw->out[bw->len++] = (uint8_t)bw->bits;
        bw->bits >>= 8u;
        bw->nbits -= 8u;
    }
}

// Bits as they go into the stream, and how many.
typedef struct { uint32_t bits, n; } PngBits;

static PngBits png_huff(uint32_t code, uint32_t n) {
    uint32_t rev = 0u;
    for (uint32_t i = 0u; i < n; i++) rev = (rev << 1u) | ((code >> i) & 1u);
    return (PngBits){ rev, n };
}

static PngBits png_sym(uint32_t sym) {
    if (sym <= 143u) return png_huff(0x30u + sym, 8u);
    if (sym <= 255u) return png_huff(0x190u + (sym - 144u), 9u);
    if (sym <= 279u) return png_huff(sym - 256u, 7u);
    return png_huff(0xC0u + (sym - 280u), 8u);
}

static uint32_t adler32_of(const uint8_t *p, size_t n) {
    uint32_t a = 1u, b = 0u;
    size_t i = 0u;
    while (i < n) {
        size_t chunk = n - i;
        if (chunk > 5552u) chunk = 5552u;
        size_t k = 0u;
        for (; k + 32u <= chunk; k += 32u) {
            // In 32 steps the first byte contributes to b 32 times, the last once.
            uint32_t sum = 0u, weighted = 0u;
            for (uint32_t j = 0u; j < 32u; j++) {
                uint32_t v = p[i + k + j];
                sum += v;
                weighted += (32u - j) * v;
            }
            b += 32u * a + weighted;
            a += sum;
        }
        for (; k < chunk; k++) { a += p[i + k]; b += a; }
        a %= 65521u;
        b %= 65521u;
        i += chunk;
    }
    return (b << 16u) | a;
}

// Single-block RFC 1950/1951 fixed-Huffman LZ77 deflate; keeps zero extra shared-library deps
// (no libz/libpng link entry). Returns 0 if cap is reached or hash allocation fails.
static size_t zlib_deflate_fixed(const uint8_t *src, size_t n, uint8_t *out, size_t cap, uint32_t adler) {
    static const uint16_t lbase[29] = {
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31,
        35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258
    };
    static const uint8_t lext[29] = {
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2,
        3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0
    };
    static const uint16_t dbase[30] = {
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193,
        257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577
    };
    static const uint8_t dext[30] = {
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6,
        7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13
    };
    enum { HASH_BITS = 14, HASH_SIZE = 1 << HASH_BITS, HASH_MASK = HASH_SIZE - 1 };
    if (cap < 10u) return 0u;
    uint32_t *ht = calloc((size_t)HASH_SIZE, sizeof(uint32_t));
    if (!ht) return 0u;
    out[0] = 0x78u;
    out[1] = 0x01u;
    PngBitW bw = { .out = out + 2, .cap = cap - 6u };
    // Every byte's code, every length's with its extra bits, and every distance's without.
    PngBits lit[256], length[259], away[30];
    for (uint32_t s = 0u; s < 256u; s++) lit[s] = png_sym(s);
    for (uint32_t len = 3u, li = 0u; len <= 258u; len++) {
        while (li < 28u && len >= lbase[li + 1u]) li++;
        PngBits c = png_sym(257u + li);
        length[len] = (PngBits){ c.bits | (len - lbase[li]) << c.n, c.n + lext[li] };
    }
    for (uint32_t di = 0u; di < 30u; di++) away[di] = png_huff(di, 5u);
    png_bw_put(&bw, 3u, 3u); // BFINAL=1, BTYPE=01 (fixed Huffman)
    size_t i = 0u;
    while (i < n && !bw.full) {
        size_t best_len = 0u, best_dist = 0u;
        if (i + 3u <= n) {
            uint32_t h = ((uint32_t)src[i] << 16u) | ((uint32_t)src[i + 1u] << 8u) | src[i + 2u];
            h = (h * 0x1E35A7BDu) >> (32u - HASH_BITS);
            uint32_t prev1 = ht[h & HASH_MASK];
            ht[h & HASH_MASK] = (uint32_t)(i + 1u); // 1-based so 0 marks empty; n <= 0x7FFFFFFF
            if (prev1 > 0u) {
                size_t p = (size_t)(prev1 - 1u);
                size_t dist = i - p;
                if (dist >= 1u && dist <= 32768u &&
                    src[p] == src[i] && src[p + 1u] == src[i + 1u] && src[p + 2u] == src[i + 2u]) {
                    size_t lim = n - i;
                    if (lim > 258u) lim = 258u;
                    // Flat areas after the Sub filter usually fill the entire match.
                    size_t ml = lim == 258u && memcmp(src + p, src + i, 258u) == 0 ? 258u : 3u;
                    for (uint64_t a, b; ml + 8u <= lim; ml += 8u) {
                        memcpy(&a, src + p + ml, 8u);
                        memcpy(&b, src + i + ml, 8u);
                        if (a != b) break;
                    }
                    while (ml < lim && src[p + ml] == src[i + ml]) ml++;
                    best_len = ml;
                    best_dist = dist;
                }
            }
        }
        if (best_len >= 3u) {
            png_bw_put(&bw, length[best_len].bits, length[best_len].n);
            // Two codes for each power of two: which one its second bit says.
            uint32_t d = (uint32_t)best_dist - 1u, di = d;
            if (d >= 4u) {
                uint32_t top = 31u - (uint32_t)__builtin_clz(d);
                di = 2u * top + ((d >> (top - 1u)) & 1u);
            }
            png_bw_put(&bw, away[di].bits | ((uint32_t)best_dist - dbase[di]) << 5u, 5u + dext[di]);
            i += best_len;
        } else {
            PngBits c = lit[src[i++]];
            png_bw_put(&bw, c.bits, c.n);
        }
    }
    free(ht);
    png_bw_put(&bw, png_sym(256u).bits, png_sym(256u).n);
    if (bw.nbits > 0u) png_bw_put(&bw, 0u, 8u - bw.nbits);
    if (bw.full) return 0u;
    size_t total = 2u + bw.len;
    put_be32(out + total, adler);
    return total + 4u;
}

static bool write_png(const char *path, const uint8_t *rgba, uint32_t w, uint32_t h) {
    if (!path || !rgba || w == 0u || h == 0u || (size_t)w > (SIZE_MAX - 1u) / 4u) return false;
    size_t bpr = (size_t)w * 4u;
    size_t row = bpr + 1u;
    if ((size_t)h > SIZE_MAX / row) return false;
    size_t raw_len = row * (size_t)h;
    if (raw_len > 0x7FFFFFFFu) return false;
    size_t blocks = (raw_len + 65534u) / 65535u;
    size_t z_cap = 2u + raw_len + blocks * 5u + 4u;
    if (z_cap > 0x7FFFFFFFu) return false;
    uint8_t *raw = malloc(raw_len);
    uint8_t *z = malloc(z_cap);
    if (!raw || !z) { free(raw); free(z); return false; }
    // PNG Sub filter (1): turns flat UI fills and horizontal gradients into zero runs.
    for (uint32_t y = 0u; y < h; y++) {
        uint8_t *dst = raw + (size_t)y * row;
        const uint8_t *src = rgba + (size_t)y * bpr;
        dst[0] = 1u;
        memcpy(dst + 1u, src, 4u);
        for (size_t x = 4u; x < bpr; x++) dst[1u + x] = (uint8_t)(src[x] - src[x - 4u]);
    }
    uint32_t adler = adler32_of(raw, raw_len);
    size_t o = zlib_deflate_fixed(raw, raw_len, z, z_cap, adler);
    if (o == 0u) {
        z[0] = 0x78u;
        z[1] = 0x01u;
        o = 2u;
        size_t left = raw_len, pos = 0u;
        while (left > 0u) {
            uint16_t n = (uint16_t)(left > 65535u ? 65535u : left);
            z[o++] = left <= 65535u ? 1u : 0u;
            uint16_t nn = (uint16_t)~n;
            z[o++] = (uint8_t)n; z[o++] = (uint8_t)(n >> 8u);
            z[o++] = (uint8_t)nn; z[o++] = (uint8_t)(nn >> 8u);
            memcpy(z + o, raw + pos, n);
            o += n;
            pos += n;
            left -= n;
        }
        put_be32(z + o, adler);
        o += 4u;
    }
    free(raw);
    FILE *fp = fopen(path, "wb");
    bool ok = fp != NULL;
    if (ok) {
        static const uint8_t sig[8] = { 0x89, 'P', 'N', 'G', '\r', '\n', 0x1A, '\n' };
        uint8_t ihdr[13];
        put_be32(ihdr, w);
        put_be32(ihdr + 4, h);
        ihdr[8] = 8; ihdr[9] = 6; ihdr[10] = 0; ihdr[11] = 0; ihdr[12] = 0;
        static const uint8_t srgb_intent[1] = { 0 }; // Perceptual sRGB
        ok = fwrite(sig, 1, 8, fp) == 8 && write_chunk(fp, "IHDR", ihdr, 13) &&
             write_chunk(fp, "sRGB", srgb_intent, 1) &&
             write_chunk(fp, "IDAT", z, (uint32_t)o) && write_chunk(fp, "IEND", NULL, 0);
        ok = fclose(fp) == 0 && ok;
    }
    free(z);
    return ok;
}

UiText *ui_gpu_text(UiGpu *g) {
    return g ? g->text : NULL;
}

static void drop_readback_buf(UiGpu *g) {
    if (g->readback_buf) {
        wgpuBufferRelease(g->readback_buf);
        g->readback_buf = NULL;
    }
    g->readback_cap = 0uLL;
}

uint64_t ui_gpu_read_pixels(UiGpu *g, uint8_t *dst, uint64_t dst_cap) {
    if (!g || !g->headless || !g->target_tex || g->px_w == 0 || g->px_h == 0) return 0uLL;
    if (dst_cap == 0uLL) {
        return ((uint64_t)g->px_w << 32) | (uint64_t)g->px_h;
    }
    if (!dst) return 0uLL;
    uint64_t tight_bpr = (uint64_t)g->px_w * 4uLL;
    if ((uint64_t)g->px_h > UINT64_MAX / tight_bpr) return 0uLL;
    uint64_t tight_total = tight_bpr * (uint64_t)g->px_h;
    if (dst_cap < tight_total || tight_total > (uint64_t)SIZE_MAX) return 0uLL;

    uint32_t bpr = ((g->px_w * 4u + 255u) / 256u) * 256u;
    uint64_t stage_total = (uint64_t)bpr * (uint64_t)g->px_h;
    if (stage_total > (uint64_t)SIZE_MAX) return 0uLL;
    if (!g->readback_buf || g->readback_cap < stage_total) {
        drop_readback_buf(g);
        WGPUBufferDescriptor bd = WGPU_BUFFER_DESCRIPTOR_INIT;
        bd.usage = WGPUBufferUsage_CopyDst | WGPUBufferUsage_MapRead;
        bd.size = stage_total;
        g->readback_buf = wgpuDeviceCreateBuffer(g->device, &bd);
        if (!g->readback_buf) return 0uLL;
        g->readback_cap = stage_total;
    }

    WGPUCommandEncoder enc = wgpuDeviceCreateCommandEncoder(g->device, NULL);
    if (!enc) { drop_readback_buf(g); return 0uLL; }
    WGPUTexelCopyTextureInfo src = WGPU_TEXEL_COPY_TEXTURE_INFO_INIT;
    src.texture = g->target_tex;
    WGPUTexelCopyBufferInfo cpy = WGPU_TEXEL_COPY_BUFFER_INFO_INIT;
    cpy.buffer = g->readback_buf;
    cpy.layout.bytesPerRow = bpr;
    cpy.layout.rowsPerImage = g->px_h;
    WGPUExtent3D ext = { g->px_w, g->px_h, 1 };
    wgpuCommandEncoderCopyTextureToBuffer(enc, &src, &cpy, &ext);
    WGPUCommandBuffer cb = wgpuCommandEncoderFinish(enc, NULL);
    wgpuCommandEncoderRelease(enc);
    if (!cb) { drop_readback_buf(g); return 0uLL; }
    wgpuQueueSubmit(g->queue, 1, &cb);
    wgpuCommandBufferRelease(cb);

    MapWait *mw = calloc(1, sizeof(*mw));
    if (!mw) { drop_readback_buf(g); return 0uLL; }
    atomic_init(&mw->refs, 2u);
    atomic_init(&mw->done, false);
    mw->buf = g->readback_buf;
    WGPUBufferMapCallbackInfo mci = WGPU_BUFFER_MAP_CALLBACK_INFO_INIT;
    mci.mode = WGPUCallbackMode_AllowSpontaneous;
    mci.callback = on_map;
    mci.userdata1 = mw;
    wgpuBufferMapAsync(g->readback_buf, WGPUMapMode_Read, 0, (size_t)stage_total, mci);
    wgpuDevicePoll(g->device, true, NULL);
    for (int i = 0; i < 64 && !atomic_load_explicit(&mw->done, memory_order_acquire); i++) {
        wgpuInstanceProcessEvents(g->instance);
        if (!atomic_load_explicit(&mw->done, memory_order_acquire)) {
            wgpuDevicePoll(g->device, true, NULL);
        }
    }
    if (!atomic_load_explicit(&mw->done, memory_order_acquire)) {
        // Timed out with map still pending: detach readback_buf into mw so the late callback
        // unmaps (if mapped) and releases it safely without UAF or poisoning future readbacks.
        g->readback_buf = NULL;
        g->readback_cap = 0uLL;
        map_wait_release(mw);
        return 0uLL;
    }
    WGPUMapAsyncStatus map_st = mw->status;
    mw->buf = NULL; // caller retains ownership of g->readback_buf
    map_wait_release(mw);
    if (map_st != WGPUMapAsyncStatus_Success) {
        drop_readback_buf(g);
        return 0uLL;
    }

    const uint8_t *mapped = wgpuBufferGetConstMappedRange(g->readback_buf, 0, (size_t)stage_total);
    if (!mapped) {
        wgpuBufferUnmap(g->readback_buf);
        drop_readback_buf(g);
        return 0uLL;
    }

    bool bgra = g->view_fmt == WGPUTextureFormat_BGRA8Unorm;
    if (bgra && (uint64_t)bpr == tight_bpr) {
        memcpy(dst, mapped, (size_t)tight_total);
    } else if (bgra) {
        for (uint32_t y = 0; y < g->px_h; y++) {
            memcpy(dst + (size_t)y * (size_t)tight_bpr, mapped + (size_t)y * bpr, (size_t)tight_bpr);
        }
    } else {
        for (uint32_t y = 0; y < g->px_h; y++) {
            const uint8_t *srow = mapped + (size_t)y * bpr;
            uint8_t *drow = dst + (size_t)y * (size_t)tight_bpr;
            for (uint32_t x = 0; x < g->px_w; x++) {
                const uint8_t *sp = srow + (size_t)x * 4u;
                uint8_t *dp = drow + (size_t)x * 4u;
                dp[0] = sp[2]; dp[1] = sp[1]; dp[2] = sp[0]; dp[3] = sp[3];
            }
        }
    }
    wgpuBufferUnmap(g->readback_buf);
    return tight_total;
}

uint64_t ui_gpu_paint_apart(UiGpu *g) {
    uint64_t len = g ? (uint64_t)g->px_w * g->px_h * 4uLL : 0uLL;
    Paint p = len ? painting(g, &g->last) : (Paint){ 0 };
    // The frames drawn from here on stand on the backing the painter paints on.
    if (g) g->backed = true;
    if (!len || !paint_can(&p)) return UINT64_MAX;
    uint8_t *drawn = malloc(len);
    p.px = malloc(len);
    uint64_t off = 0uLL, most = 0uLL;
    bool ok = drawn && p.px && ui_gpu_read_pixels(g, drawn, len) == len && paint_frame(&p, NULL);
    for (uint64_t i = 0; ok && i < len; i += 4u) {
        uint64_t far = 0uLL;
        for (uint64_t k = i; k < i + 3u; k++) {
            uint64_t d = (uint64_t)abs(drawn[k] - ((const uint8_t *)p.px)[k]);
            if (d > far) far = d;
        }
        off += far != 0uLL;
        if (far > most) most = far;
    }
    free(drawn); free(p.px);
    return ok ? most << 32 | off : UINT64_MAX - 1u;
}

static uint8_t straight_u8(uint8_t c, uint8_t a) {
    uint32_t v = ((uint32_t)c * 255u + a / 2u) / a;
    return v > 255u ? 255u : (uint8_t)v;
}

bool ui_gpu_save_png(UiGpu *g, const char *path) {
    if (!g || !g->headless || !g->target_tex || !path || g->px_w == 0 || g->px_h == 0) return false;
    uint64_t tight_bpr = (uint64_t)g->px_w * 4uLL;
    if ((uint64_t)g->px_h > UINT64_MAX / tight_bpr) return false;
    uint64_t total = tight_bpr * (uint64_t)g->px_h;
    if (total > (uint64_t)SIZE_MAX) return false;
    uint8_t *px = malloc((size_t)total);
    if (!px) return false;
    if (ui_gpu_read_pixels(g, px, total) != total) {
        free(px);
        return false;
    }
    // ui_gpu_read_pixels returns tight BGRA texels, premultiplied as they are encoded: divide them back.
    for (size_t i = 0; i < (size_t)total; i += 4u) {
        // Nearly every pixel of a window is opaque, and only has its colours the other way round.
        for (; i + 64u <= (size_t)total; i += 64u) {
            uint8_t *q = px + i, solid = 255u;
            for (uint32_t k = 3u; k < 64u; k += 4u) solid &= q[k];
            if (solid != 255u) break;
            for (uint32_t k = 0u; k < 64u; k += 4u) { uint8_t b = q[k]; q[k] = q[k + 2u]; q[k + 2u] = b; }
        }
        if (i >= (size_t)total) break;
        uint8_t bl = px[i + 0u];
        uint8_t gr = px[i + 1u];
        uint8_t r  = px[i + 2u];
        uint8_t al = px[i + 3u];
        if (al == 0u) {
            px[i + 0u] = 0u; px[i + 1u] = 0u; px[i + 2u] = 0u; px[i + 3u] = 0u;
        } else if (al == 255u) {
            px[i + 0u] = r; px[i + 1u] = gr; px[i + 2u] = bl; px[i + 3u] = 255u;
        } else {
            px[i + 0u] = straight_u8(r, al);
            px[i + 1u] = straight_u8(gr, al);
            px[i + 2u] = straight_u8(bl, al);
            px[i + 3u] = al;
        }
    }
    bool ok = write_png(path, px, g->px_w, g->px_h);
    free(px);
    return ok;
}

void ui_gpu_destroy(UiGpu *g) {
    if (!g) return;
    if (g->warm) {
        pthread_mutex_lock(&g->warm->mu);
        g->warm->ended = true;
        pthread_cond_broadcast(&g->warm->cv);
        pthread_mutex_unlock(&g->warm->mu);
        (void)join_warm(g);
    }
    drop_card(g);
#if UI_LINUX_MEASURE_DIRECT_HB
    ui_measure_forget_text(g->text);
#endif
    ui_text_destroy(g->text);
    free(g->tris); free(g->quads); free(g->glyphs); free(g->clips); free(g->strokes); free(g->imgs); free(g->draws);
    free(g->kept.bytes);
    free(g);
}

#else
#include <errno.h>
#include <stdio.h>

UiGpu *ui_gpu_create(const UiSurface *surf, uint32_t width_pt, uint32_t height_pt, float scale) {
    (void)surf; (void)width_pt; (void)height_pt; (void)scale;
    fprintf(stderr, "ui linux: built without webgpu headers; wgpu renderer unavailable\n");
    errno = ENOSYS;
    return NULL;
}

uint32_t ui_gpu_max_dim(const UiGpu *g) {
    (void)g;
    return UI_MAX_IMAGE_DIM;
}

void ui_gpu_enable_transparency(UiGpu *g) { (void)g; }

void ui_gpu_set_theme(UiGpu *g, bool light) { (void)g; (void)light; }

void ui_gpu_resize(UiGpu *g, uint32_t width_pt, uint32_t height_pt, float scale) {
    (void)g; (void)width_pt; (void)height_pt; (void)scale;
}

void ui_gpu_retire_swapchain(UiGpu *g) { (void)g; }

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
) {
    (void)g; (void)quads; (void)quad_count; (void)runs; (void)run_count;
    (void)tris; (void)tri_count;
    (void)text_bytes; (void)text_len; (void)strokes; (void)stroke_count;
    (void)images; (void)image_count; (void)clips; (void)clip_count; (void)sidebar_w_pt;
    errno = ENOSYS;
    return 0;
}

bool ui_gpu_register_face(UiGpu *g, uint32_t face, const uint8_t *spec, uint64_t spec_len, uint32_t weight) {
    (void)g; (void)face; (void)spec; (void)spec_len; (void)weight;
    errno = ENOSYS;
    return false;
}

bool ui_gpu_face_features(UiGpu *g, uint32_t face, const uint8_t *features, uint64_t features_len) {
    (void)g; (void)face; (void)features; (void)features_len;
    errno = ENOSYS;
    return false;
}

uint32_t ui_gpu_upload_image(UiGpu *g, uint32_t image, const uint8_t *rgba, uint64_t len, uint32_t w, uint32_t h) {
    (void)g; (void)image; (void)rgba; (void)len; (void)w; (void)h;
    errno = ENOSYS;
    return 0;
}

void ui_gpu_release_image(UiGpu *g, uint32_t image) {
    (void)g; (void)image;
}

void ui_gpu_set_icon_run_prefix(UiGpu *g, uint32_t count) {
    (void)g; (void)count;
}

UiText *ui_gpu_text(UiGpu *g) {
    (void)g;
    return NULL;
}

bool ui_gpu_save_png(UiGpu *g, const char *path) {
    (void)g; (void)path;
    errno = ENOSYS;
    return false;
}

bool ui_gpu_post_next(UiGpu *g, UiLinuxPostPass fn, void *ctx) {
    (void)g; (void)fn; (void)ctx;
    return false;
}
uint64_t ui_gpu_paint_apart(UiGpu *g) { (void)g; return UINT64_MAX; }
uint64_t ui_gpu_read_pixels(UiGpu *g, uint8_t *dst, uint64_t dst_cap) {
    (void)g; (void)dst; (void)dst_cap;
    errno = ENOSYS;
    return 0uLL;
}

void ui_gpu_destroy(UiGpu *g) {
    (void)g;
}

void ui_gpu_warm(void) {}
bool ui_gpu_show_again(UiGpu *g) { (void)g; return false; }
void ui_gpu_cool(void) {}
bool ui_gpu_waits(UiGpu *g) { (void)g; return false; }
bool ui_gpu_settle(UiGpu *g) { (void)g; return true; }
#endif

#if UI_LINUX_HAS_TEXT
#include <math.h>
#include <string.h>

// Matches ui.engine.size_pt_to_milli (pkg/ui/gpu/abi.blood) for finite sizes and ft_size_milli (text_linux.c); invalid/non-finite sizes return 0.
uint32_t blood_linux_bidi(const uint8_t *s, size_t len, uint8_t *out, size_t cap);

static uint16_t ui_linux_size_milli(float size_pt) {
    if (!(size_pt > 0.0f) || !isfinite(size_pt)) return 0u;
    if (size_pt >= 1023.984375f) return 65535u;
    long long sm = llround((double)size_pt * 64.0);
    if (sm < 1) sm = 1;
    return (uint16_t)sm;
}

// Matches get_font (text_linux.c) sizing in 64ths of a pixel from size_milli.
static uint32_t ui_linux_px_q6(uint16_t size_milli, float sc) {
    float pt = (float)size_milli / 64.0f;
    if (pt < 6.0f) pt = 6.0f;
    float q6 = roundf(pt * sc * 64.0f);
    return q6 < 384.0f ? 384u : (q6 > 1048575.0f ? 1048575u : (uint32_t)q6);
}

static uint64_t ui_measure_fnv1a(const uint8_t *bytes, size_t len) {
    uint64_t hv = 14695981039346656037uLL;
    for (size_t i = 0; i < len; i++) {
        hv = (hv ^ bytes[i]) * 1099511628211uLL;
    }
    return hv == 0uLL ? 1uLL : hv;
}

#define MEASURE_WIDTH_CAP       1024u
#define MEASURE_WIDTH_MAX_BYTES 96u
_Static_assert((MEASURE_WIDTH_CAP & (MEASURE_WIDTH_CAP - 1u)) == 0u, "MEASURE_WIDTH_CAP must be power of two");

typedef struct {
    uint64_t owner_id;
    uint64_t hash;
    float    width_pt;
    uint32_t px_q6;
    uint32_t scale_bits;
    uint16_t size_milli;
    uint8_t  face;
    uint8_t  len;
    bool     used;
    // Set while stored for a registered user face of this window, so invalidation scans widths once.
    const void *owner;
    uint8_t  bytes[MEASURE_WIDTH_MAX_BYTES];
} MeasureWidthEntry;

static uint32_t ui_measure_scale_bits(float sc) {
    uint32_t bits = 0u;
    memcpy(&bits, &sc, sizeof(bits));
    return bits;
}

static uint64_t ui_measure_width_hash(
    uint64_t owner_id, const uint8_t *text, size_t text_len,
    uint32_t px_q6, uint32_t scale_bits, uint16_t size_milli, uint8_t face
) {
    uint64_t wh = ui_measure_fnv1a(text, text_len);
    wh = (wh ^ (uint64_t)text_len) * 1099511628211uLL;
    for (uint32_t b = 0u; b < 8u; b++) {
        wh = (wh ^ ((owner_id >> (b * 8u)) & 0xFFuLL)) * 1099511628211uLL;
    }
    for (uint32_t b = 0u; b < 4u; b++) {
        wh = (wh ^ (((uint64_t)px_q6 >> (b * 8u)) & 0xFFuLL)) * 1099511628211uLL;
    }
    for (uint32_t b = 0u; b < 4u; b++) {
        wh = (wh ^ (((uint64_t)scale_bits >> (b * 8u)) & 0xFFuLL)) * 1099511628211uLL;
    }
    wh = (wh ^ (uint64_t)(size_milli & 0xFFu)) * 1099511628211uLL;
    wh = (wh ^ (uint64_t)(size_milli >> 8u)) * 1099511628211uLL;
    wh = (wh ^ (uint64_t)face) * 1099511628211uLL;
    wh = (wh ^ (wh >> 30)) * 0xbf58476d1ce4e5b9uLL;
    wh = (wh ^ (wh >> 27)) * 0x94d049bb133111ebuLL;
    wh ^= wh >> 31;
    return wh == 0uLL ? 1uLL : wh;
}

static uint32_t ui_measure_width_slot(uint64_t wh) {
    return (uint32_t)(wh ^ (wh >> 32)) & (MEASURE_WIDTH_CAP - 1u);
}

static bool ui_measure_width_matches(
    const MeasureWidthEntry *we, uint64_t owner_id, uint64_t wh,
    uint32_t px_q6, uint32_t scale_bits, uint16_t size_milli, uint8_t face,
    const uint8_t *text, size_t text_len
) {
    if (text_len > MEASURE_WIDTH_MAX_BYTES || (!text && text_len > 0u)) return false;
    return we->used && we->owner_id == owner_id && we->hash == wh &&
           we->px_q6 == px_q6 && we->scale_bits == scale_bits &&
           we->size_milli == size_milli && we->face == face &&
           we->len == (uint8_t)text_len &&
           (text_len == 0u || memcmp(we->bytes, text, text_len) == 0);
}

static void ui_measure_width_store(
    MeasureWidthEntry *we, uint64_t owner_id, uint64_t wh, float width_pt,
    uint32_t px_q6, uint32_t scale_bits, uint16_t size_milli, uint8_t face,
    const uint8_t *text, size_t text_len
) {
    if (text_len > MEASURE_WIDTH_MAX_BYTES || (!text && text_len > 0u)) return;
    we->owner_id = owner_id;
    we->hash = wh;
    we->width_pt = width_pt;
    we->px_q6 = px_q6;
    we->scale_bits = scale_bits;
    we->size_milli = size_milli;
    we->face = face;
    we->len = (uint8_t)text_len;
    if (text_len > 0u) memcpy(we->bytes, text, text_len);
    we->owner = NULL;
    we->used = true;
}

#if UI_LINUX_MEASURE_DIRECT_HB
UI_LINUX_DEP_LIB("harfbuzz");
UI_LINUX_DEP_LIB("fontconfig");
UI_LINUX_DEP_LIB("freetype");
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <strings.h>
#include <fontconfig/fontconfig.h>
#include "fc_linux.h"
#include <ft2build.h>
#include FT_TRUETYPE_TABLES_H
#include FT_FREETYPE_H
#include <hb.h>
#include <hb-ft.h>
#include "face_style_linux.h"
#include "hb_linux.h"

#define MEASURE_PATH_CAP  1024u
#define MEASURE_FONT_CAP  64u
#define MEASURE_REG_CAP   256u

typedef struct {
    char     path[MEASURE_PATH_CAP];
    uint64_t path_hash;
    int      face_ix;
    bool     set;
} MeasureFaceFile;

const UiFaceStyle *ui_text_face_style(const UiText *t, uint32_t face);

typedef struct {
    const UiText   *owner;
    uint64_t        id;
    uint8_t         face;
    bool            used;
    MeasureFaceFile file;
} MeasureRegFace;

typedef struct {
    char       path[MEASURE_PATH_CAP];
    uint64_t   path_hash;
    int        face_ix;
    uint32_t   px_q6;
    // ui_face_style_key of the slot it was made for: one file is many faces once it is variable.
    uint64_t   style_key;
    UiSizedFace face;
    uint64_t   last_use;
    bool       used;
} MeasureSizedFont;

typedef struct {
    bool              inited;
    bool              failed;
    UiOpenFaces       files;
    hb_buffer_t      *buf;
    // Found when a text in one is first measured (find_system in text_linux.c).
    MeasureFaceFile   sys_faces[UI_FACE_USER];
    bool              asked[UI_FACE_USER];
    MeasureRegFace    reg_faces[MEASURE_REG_CAP];
    MeasureSizedFont  fonts[MEASURE_FONT_CAP];
    uint64_t          clock;
    uint64_t          next_reg_id;
    MeasureWidthEntry widths[MEASURE_WIDTH_CAP];
} UiMeasureCtx;

static pthread_mutex_t g_measure_mu = PTHREAD_MUTEX_INITIALIZER;
static UiMeasureCtx    g_measure = { 0 };

static int ui_measure_fc_weight(uint32_t w) {
    if (w == UI_FACE_LIGHT) return FC_WEIGHT_LIGHT;
    return w == 0u ? FC_WEIGHT_REGULAR : (w == 1u ? FC_WEIGHT_MEDIUM : (w == 2u ? FC_WEIGHT_SEMIBOLD : FC_WEIGHT_BOLD));
}

static bool ui_measure_fc_find(const char *name, int weight, bool exact, MeasureFaceFile *out) {
    size_t n = 0u;
    if (!ui_fc_find_family(name, weight, exact,
                           out->path, sizeof(out->path), &out->face_ix, &n)) {
        return false;
    }
    out->path_hash = ui_measure_fnv1a((const uint8_t *)out->path, n);
    out->set = true;
    return true;
}

static bool ui_measure_resolve_spec(const char *name, size_t len, uint32_t weight, MeasureFaceFile *out) {
    memset(out, 0, sizeof(*out));
    if (memchr(name, '/', len) != NULL) {
        if (ui_face_opens(&g_measure.files, name)) {
            if (len < sizeof(out->path)) {
                memcpy(out->path, name, len);
                out->path[len] = '\0';
                out->path_hash = ui_measure_fnv1a((const uint8_t *)out->path, len);
                out->face_ix = 0;
                out->set = true;
                return true;
            }
        }
        return false;
    }
    int fw = ui_measure_fc_weight(weight == UI_FACE_LIGHT ? UI_FACE_LIGHT : (weight > 3u ? 3u : weight));
    size_t n = 0u;
    if (ui_fc_resolve_name(name, fw, out->path, sizeof(out->path), &out->face_ix, &n)) {
        out->path_hash = ui_measure_fnv1a((const uint8_t *)out->path, n);
        out->set = true;
        return true;
    }
    return false;
}

static bool ui_measure_ensure_init_locked(void) {
    if (g_measure.inited) return !g_measure.failed;
    g_measure.inited = true;
    g_measure.buf = hb_buffer_create();
    if (!hb_buffer_allocation_successful(g_measure.buf) || FT_Init_FreeType(&g_measure.files.ft) != 0) {
        if (g_measure.buf) { hb_buffer_destroy(g_measure.buf); g_measure.buf = NULL; }
        g_measure.files.ft = NULL;
        g_measure.failed = true;
        return false;
    }
    return true;
}

#if UI_LINUX_HAS_WGPU
static void ui_measure_open(void) {
    pthread_mutex_lock(&g_measure_mu);
    (void)ui_measure_ensure_init_locked();
    pthread_mutex_unlock(&g_measure_mu);
}
#endif

static const MeasureFaceFile *ui_measure_system_locked(uint32_t slot) {
    MeasureFaceFile *ff = &g_measure.sys_faces[slot];
    if (!g_measure.asked[slot]) {
        g_measure.asked[slot] = true;
        if (slot < 4u || slot == UI_FACE_LIGHT) ui_measure_fc_find("sans-serif", ui_measure_fc_weight(slot), false, ff);
        else if (slot == UI_FACE_MONO || slot == UI_FACE_TABULAR_MONO) ui_measure_fc_find("monospace", FC_WEIGHT_REGULAR, false, ff);
    }
    return ff;
}

static MeasureSizedFont *ui_measure_get_sized_locked(const MeasureFaceFile *ff, uint32_t px_q6, const UiFaceStyle *st, float size_pt) {
    if (!ff || !ff->set) return NULL;
    uint64_t style_key = ui_face_style_key(st);
    uint32_t free_ix = MEASURE_FONT_CAP;
    uint32_t cold = MEASURE_FONT_CAP;
    for (uint32_t i = 0; i < MEASURE_FONT_CAP; i++) {
        MeasureSizedFont *e = &g_measure.fonts[i];
        if (e->used && e->px_q6 == px_q6 && e->face_ix == ff->face_ix && e->style_key == style_key &&
            e->path_hash == ff->path_hash && strcmp(e->path, ff->path) == 0) {
            e->last_use = ++g_measure.clock;
            return e;
        }
        if (!e->used) {
            if (free_ix == MEASURE_FONT_CAP) free_ix = i;
        } else if (cold == MEASURE_FONT_CAP || e->last_use < g_measure.fonts[cold].last_use) {
            cold = i;
        }
    }
    MeasureSizedFont *slot = &g_measure.fonts[free_ix < MEASURE_FONT_CAP ? free_ix : cold];
    if (slot->used) {
        ui_face_drop(&slot->face);
        memset(slot, 0, sizeof(*slot));
    }
    if (!ui_face_sized(&g_measure.files, ff->path, ff->face_ix, px_q6, st, size_pt, &slot->face)) return NULL;
    slot->style_key = style_key;
    memcpy(slot->path, ff->path, sizeof(slot->path));
    slot->path_hash = ff->path_hash;
    slot->face_ix = ff->face_ix;
    slot->px_q6 = px_q6;
    slot->last_use = ++g_measure.clock;
    slot->used = true;
    return slot;
}

static const MeasureRegFace *ui_measure_find_reg_locked(const UiText *t, uint8_t face) {
    for (uint32_t i = 0u; i < MEASURE_REG_CAP; i++) {
        if (g_measure.reg_faces[i].used &&
            g_measure.reg_faces[i].owner == t &&
            g_measure.reg_faces[i].face == face) {
            return &g_measure.reg_faces[i];
        }
    }
    return NULL;
}

#if UI_LINUX_HAS_WGPU
static bool ui_measure_slot_file(const UiText *t, uint32_t slot, MeasureFaceFile *out);

static void ui_measure_clear_widths_for_locked(MeasureWidthEntry *widths, uint64_t owner_id) {
    if (!widths || owner_id == 0uLL) return;
    for (uint32_t i = 0u; i < MEASURE_WIDTH_CAP; i++) {
        if (widths[i].used && widths[i].owner_id == owner_id) {
            widths[i].used = false;
        }
    }
}

static void ui_measure_note_face(const UiText *t, uint32_t face, bool registered) {
    if (!t || face < UI_FACE_USER || face >= UI_FACE_SLOTS) return;
    pthread_mutex_lock(&g_measure_mu);
    uint32_t slot = MEASURE_REG_CAP;
    uint32_t free_ix = MEASURE_REG_CAP;
    for (uint32_t i = 0; i < MEASURE_REG_CAP; i++) {
        if (g_measure.reg_faces[i].used && g_measure.reg_faces[i].owner == t && g_measure.reg_faces[i].face == (uint8_t)face) {
            slot = i;
            break;
        }
        if (!g_measure.reg_faces[i].used && free_ix == MEASURE_REG_CAP) free_ix = i;
    }
    if (slot < MEASURE_REG_CAP) {
        ui_measure_clear_widths_for_locked(g_measure.widths, g_measure.reg_faces[slot].id);
    }
    MeasureFaceFile file;
    if (registered && ui_measure_slot_file(t, face, &file)) {
        if (slot == MEASURE_REG_CAP) slot = free_ix;
        if (slot < MEASURE_REG_CAP) {
            uint64_t id = ++g_measure.next_reg_id;
            if (id == 0uLL) id = ++g_measure.next_reg_id;
            g_measure.reg_faces[slot] = (MeasureRegFace){ .owner = t, .id = id, .face = (uint8_t)face, .used = true, .file = file };
        }
    } else if (slot < MEASURE_REG_CAP) {
        memset(&g_measure.reg_faces[slot], 0, sizeof(g_measure.reg_faces[slot]));
    }
    pthread_mutex_unlock(&g_measure_mu);
}

static void ui_measure_forget_widths(const UiText *t) {
    if (!t) return;
    pthread_mutex_lock(&g_measure_mu);
    for (uint32_t i = 0u; i < MEASURE_WIDTH_CAP; i++) {
        if (g_measure.widths[i].used && g_measure.widths[i].owner == t) {
            g_measure.widths[i].used = false;
            g_measure.widths[i].owner = NULL;
        }
    }
    pthread_mutex_unlock(&g_measure_mu);
}

static void ui_measure_forget_text(const UiText *t) {
    if (!t) return;
    pthread_mutex_lock(&g_measure_mu);
    for (uint32_t i = 0u; i < MEASURE_WIDTH_CAP; i++) {
        if (g_measure.widths[i].used && g_measure.widths[i].owner == t) {
            g_measure.widths[i].used = false;
            g_measure.widths[i].owner = NULL;
        }
    }
    for (uint32_t i = 0; i < MEASURE_REG_CAP; i++) {
        if (g_measure.reg_faces[i].used && g_measure.reg_faces[i].owner == t) {
            memset(&g_measure.reg_faces[i], 0, sizeof(g_measure.reg_faces[i]));
        }
    }
    pthread_mutex_unlock(&g_measure_mu);
}
#endif

// What View.font_box asks of the run's face, in pixels. No text starts with a control character, so
// no width is lost to it.
static float ui_measure_metric_px(FT_Face face, uint8_t what) {
    if (!FT_IS_SCALABLE(face)) return 0.0f;
    float em = (float)face->size->metrics.y_scale / 65536.0f / 64.0f;
    const TT_OS2 *os2 = (const TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
    if (os2 && os2->version == 0xFFFFu) os2 = NULL;
    switch (what) {
        case 'a': return (float)face->ascender * em;
        case 'd': return -(float)face->descender * em;
        // How far under the middle of a run's box text_linux.c sets its baseline.
        case 'm': return (float)(face->size->metrics.ascender + face->size->metrics.descender) / 128.0f;
        case 'c': return os2 && os2->version >= 2u ? (float)os2->sCapHeight * em : 0.0f;
        case 'k': return os2 ? (float)os2->yStrikeoutPosition * em : 0.0f;
        case 'K': return os2 ? (float)os2->yStrikeoutSize * em : 0.0f;
        default: return 0.0f;
    }
}

static bool ui_measure_slot_file(const UiText *t, uint32_t slot, MeasureFaceFile *out) {
    const UiFaceStyle *st = NULL;
    const char *path = ui_text_slot_file(t, slot, &out->face_ix, &st);
    size_t n = strlen(path);
    if (n == 0 || n >= sizeof(out->path)) return false;
    memcpy(out->path, path, n + 1u);
    out->path_hash = ui_measure_fnv1a((const uint8_t *)path, n);
    out->set = true;
    return true;
}

// How far a face's lines reach over or under the baseline, from its tables: a font of bitmaps has
// no scaled metrics of its own.
static float ui_measure_line_px(FT_Face face, uint32_t px_q6, bool under) {
    const TT_Header *head = (const TT_Header *)FT_Get_Sfnt_Table(face, FT_SFNT_HEAD);
    const TT_HoriHeader *hhea = (const TT_HoriHeader *)FT_Get_Sfnt_Table(face, FT_SFNT_HHEA);
    if (!head || !hhea || head->Units_Per_EM == 0) return 0.0f;
    return (float)(under ? -hhea->Descender : hhea->Ascender) / (float)head->Units_Per_EM * (float)px_q6 / 64.0f;
}

// Single-pass non-rasterizing HarfBuzz width measurement: never calls ui_text_shape or
// ui_text_begin_frame, so it never writes to or wipes the live glyph atlas.
float ui_text_measure(
    UiText *t, float scale, const uint8_t *text, uint64_t text_len,
    float size_pt, uint32_t weight, const uint8_t *family, uint64_t family_len
) {
    if (!t || !text || text_len == 0 || text_len > 1048576u || !isfinite(size_pt) || !(size_pt > 0.0f)) {
        return 0.0f;
    }
    float sc = (isfinite(scale) && scale >= 0.25f) ? scale : 1.0f;
    uint16_t size_milli = ui_linux_size_milli(size_pt);
    if (size_milli == 0u) return 0.0f;
    uint32_t px_q6 = ui_linux_px_q6(size_milli, sc);
    uint8_t face = (uint8_t)(weight < UI_FACE_SLOTS ? weight : 0u);
    bool custom_family = family != NULL && family_len > 0 && family_len < MEASURE_PATH_CAP &&
                         memchr(family, 0, (size_t)family_len) == NULL;

    uint32_t scale_bits = ui_measure_scale_bits(sc);
    uint64_t owner_id = 0uLL;
    uint64_t wh = 0uLL;
    uint32_t wslot = 0u;
    bool cacheable = !custom_family && text_len <= MEASURE_WIDTH_MAX_BYTES;

    pthread_mutex_lock(&g_measure_mu);
    const MeasureRegFace *reg = (!custom_family && face >= UI_FACE_USER)
        ? ui_measure_find_reg_locked(t, face) : NULL;
    if (cacheable) {
        owner_id = reg ? reg->id : 0uLL;
        wh = ui_measure_width_hash(owner_id, text, (size_t)text_len, px_q6, scale_bits, size_milli, face);
        wslot = ui_measure_width_slot(wh);
        const MeasureWidthEntry *we = &g_measure.widths[wslot];
        if (ui_measure_width_matches(we, owner_id, wh, px_q6, scale_bits, size_milli, face, text, (size_t)text_len)) {
            float cached = we->width_pt;
            pthread_mutex_unlock(&g_measure_mu);
            return cached;
        }
    }
    if (!ui_measure_ensure_init_locked()) {
        pthread_mutex_unlock(&g_measure_mu);
        return 0.0f;
    }

    MeasureFaceFile custom_ff;
    const MeasureFaceFile *ff = NULL;
    if (custom_family) {
        char fname[MEASURE_PATH_CAP];
        memcpy(fname, family, (size_t)family_len);
        fname[family_len] = '\0';
        uint32_t cw = weight == UI_FACE_LIGHT ? UI_FACE_LIGHT : (weight <= 3u ? weight : 0u);
        if (ui_measure_resolve_spec(fname, (size_t)family_len, cw, &custom_ff)) {
            ff = &custom_ff;
        }
    }
    if (!ff) {
        if (face >= UI_FACE_USER) {
            if (custom_family) reg = ui_measure_find_reg_locked(t, face);
            if (reg) ff = &reg->file;
        } else {
            ff = ui_measure_system_locked(face);
        }
        if (!ff || !ff->set) ff = ui_measure_system_locked(0u);
    }

    // A registered slot measures in its own style: its weight, optical size and features.
    const UiFaceStyle *st = (!custom_family && face >= UI_FACE_USER) ? ui_text_face_style(t, face) : NULL;
    float real_pt = (float)size_milli / 64.0f;
    if (real_pt < 6.0f) real_pt = 6.0f;
    MeasureSizedFont *f = ui_measure_get_sized_locked(ff, px_q6, st, real_pt);
    if (!f) {
        pthread_mutex_unlock(&g_measure_mu);
        return 0.0f;
    }
    ui_face_use(&f->face);
    // View.font_box and View.font_routes ask by the byte 1 and a letter.
    uint8_t metric = text_len >= 2 && text[0] == 1u ? text[1] : 0u;
    if (metric != 0u && metric != 'r') {
        float m = 0.0f;
        uint32_t route = metric == 'A' || metric == 'D' ? UI_ROUTE_EMOJI : (metric == 'B' || metric == 'E' ? UI_ROUTE_MATHS : 0u);
        if (metric == 's') m = sc;
        else if (route == 0u) m = ui_measure_metric_px(f->face.ft, metric) / sc;
        else {
            uint32_t slot = ui_text_route_slot(t, route);
            MeasureFaceFile other;
            if (slot != UI_NO_FALLBACK && ui_measure_slot_file(t, slot, &other)) {
                MeasureSizedFont *with = ui_measure_get_sized_locked(&other, px_q6, NULL, real_pt);
                if (with) m = ui_measure_line_px(with->face.ft, px_q6, metric == 'D' || metric == 'E') / sc;
            }
        }
        pthread_mutex_unlock(&g_measure_mu);
        return m;
    }
    if (metric == 'r') { text += 2; text_len -= 2; cacheable = false; }
    uint32_t routes = 0u;
    double w_px = 0.0;
    uint32_t len = (uint32_t)text_len;
    bool crowds = metric != 'r' && ui_has_guarded(text, len) && !blood_linux_bidi(text, len, NULL, 0);
    UiInkBefore ink = { 0 };
    for (uint32_t at = 0; at < len;) {
        // f is asked for again: making another face may have taken its place.
        f = ui_measure_get_sized_locked(ff, px_q6, st, real_pt);
        if (!f) break;
        UiStretch part = ui_text_stretch(t, face, f->face.hb, text, len, at);
        if (metric == 'r') {
            routes |= ui_text_route(t, part.slot);
            at = part.end;
            continue;
        }
        MeasureSizedFont *with = f;
        const UiFaceStyle *with_st = st;
        float own_cell = 0.0f;
        if (part.slot != face) {
            ui_face_use(&f->face);
            own_cell = ui_face_cell(f->face.ft, text, len, at);
            MeasureFaceFile other;
            int ix = 0;
            ui_text_slot_file(t, part.slot, &ix, &with_st);
            ui_measure_slot_file(t, part.slot, &other);
            with = ui_measure_get_sized_locked(&other, px_q6, with_st, real_pt);
            if (!with) {
                with = ui_measure_get_sized_locked(ff, px_q6, st, real_pt);
                with_st = st;
                if (!with) break;
            }
        }
        ui_face_use(&with->face);
        hb_buffer_clear_contents(g_measure.buf);
        hb_buffer_set_cluster_level(g_measure.buf, HB_BUFFER_CLUSTER_LEVEL_MONOTONE_CHARACTERS);
        hb_buffer_add_utf8(g_measure.buf, (const char *)text, (int)len, at, (int)(part.end - at));
        hb_buffer_guess_segment_properties(g_measure.buf);
        hb_feature_t feats[UI_FACE_FEATS + 2u];
        uint32_t nf = 0u;
        if (with_st) {
            for (uint32_t fi = 0u; fi < with_st->nfeat && nf < UI_FACE_FEATS + 2u; fi++) feats[nf++] = with_st->feats[fi];
        }
        if (FT_IS_FIXED_WIDTH(with->face.ft)) {
            static const hb_feature_t k_fixed_width_features[2] = {
                { HB_TAG('l', 'i', 'g', 'a'), 0u, HB_FEATURE_GLOBAL_START, HB_FEATURE_GLOBAL_END },
                { HB_TAG('c', 'l', 'i', 'g'), 0u, HB_FEATURE_GLOBAL_START, HB_FEATURE_GLOBAL_END },
            };
            if (nf + 2u <= UI_FACE_FEATS + 2u) {
                feats[nf++] = k_fixed_width_features[0];
                feats[nf++] = k_fixed_width_features[1];
            }
        }
        hb_shape(with->face.hb, g_measure.buf, nf ? feats : NULL, nf);
        unsigned int count = 0;
        const hb_glyph_info_t *info = hb_buffer_get_glyph_infos(g_measure.buf, &count);
        const hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(g_measure.buf, &count);
        float cell = part.slot == face || with == f ? 0.0f : own_cell;
        for (uint32_t i = 0, next = 0; i < count; i++) {
            uint8_t ch = info[i].cluster < len ? text[info[i].cluster] : 0u;
            if (ch == '\t' || ch == '\r' || ch == '\n') {
                if (ch == '\t') {
                    hb_font_t *shb = with->face.hb;
                    hb_codepoint_t sg = 0;
                    if (!hb_font_get_nominal_glyph(shb, ' ', &sg)) {
                        hb_codepoint_t sb = 0;
                        if (!hb_font_get_nominal_glyph(f->face.hb, ' ', &sb)) sb = 0;
                        if (sb) { shb = f->face.hb; sg = sb; }
                    }
                    if (sg != 0) {
                        float adv = (float)hb_font_get_glyph_h_advance(shb, sg) * (shb == f->face.hb ? f->face.unit : with->face.unit);
                        if (cell > 0.0f) adv = ui_face_celled(adv, cell, ' ');
                        w_px += (double)adv;
                    }
                }
                continue;
            }
            if (crowds && i == next) {
                uint32_t stop = ui_sign_end(info, count, i, part.end, &next);
                w_px += (double)ui_face_apart(&ink, &with->face, (float)px_q6 / 64.0f, (float)w_px, text, len, info, pos, i, next, stop);
            }
            float adv = (float)pos[i].x_advance * with->face.unit;
            w_px += (double)(cell > 0.0f ? ui_face_celled(adv, cell, ui_utf8_scalar_at(text, len, info[i].cluster)) : adv);
        }
        at = part.end;
    }
    if (metric == 'r') {
        pthread_mutex_unlock(&g_measure_mu);
        return (float)routes;
    }
    float out_pt = w_px > 0.0 ? (float)(w_px / (double)sc) : 0.0f;
    if (cacheable) {
        ui_measure_width_store(
            &g_measure.widths[wslot], owner_id, wh, out_pt,
            px_q6, scale_bits, size_milli, face, text, (size_t)text_len
        );
        g_measure.widths[wslot].owner = reg ? (const void *)t : NULL;
    }
    pthread_mutex_unlock(&g_measure_mu);
    return out_pt;
}

#else
// Headerless fallback compiled only when -DUI_LINUX_HAS_TEXT=1 is forced without HarfBuzz/FreeType/
// Fontconfig headers (e.g. mock ui_text_shape outside-judge tests). Real desktop builds always use
// the direct single-pass HarfBuzz measurer above.
typedef struct {
    const UiText *owners[UI_MAX_WINDOWS];
    uint64_t      ids[UI_MAX_WINDOWS];
    uint32_t      next_slot;
    uint64_t      next_id;
} MeasureMockOwners;

static MeasureWidthEntry g_mock_widths[MEASURE_WIDTH_CAP] = { 0 };
static MeasureMockOwners g_mock_owners = { 0 };

static uint64_t ui_measure_mock_owner_id(MeasureMockOwners *tab, const UiText *t) {
    for (uint32_t i = 0u; i < UI_MAX_WINDOWS; i++) {
        if (tab->ids[i] != 0uLL && tab->owners[i] == t) return tab->ids[i];
    }
    uint32_t dst = tab->next_slot % UI_MAX_WINDOWS;
    tab->next_slot = (dst + 1u) % UI_MAX_WINDOWS;
    uint64_t id = ++tab->next_id;
    if (id == 0uLL) id = ++tab->next_id;
    tab->owners[dst] = t;
    tab->ids[dst] = id;
    return id;
}

static uint32_t ui_linux_utf8_scalars(const uint8_t *s, uint64_t len) {
    uint32_t n = 0;
    for (uint64_t i = 0; i < len; i++) {
        if ((s[i] & 0xC0u) != 0x80u) n++;
    }
    return n;
}

static bool ui_linux_measure_visible(
    UiText *t, float sc, uint8_t face, uint16_t size_milli,
    const uint8_t *s, uint32_t len, float *out_pt
) {
    // Clamp size_milli >= 384 (6.0 pt, matching text_linux.c's get_font floor) so box_h = 1.5 * real_pt
    // stays strictly below (size_milli / 64.0) * 2.2 even when caller passes size_pt <= 4.09 pt.
    uint16_t eff_sm = size_milli < 384u ? 384u : size_milli;
    float real_pt = (float)eff_sm / 64.0f;
    double need_w = (double)len * (double)real_pt * 2.0 + 512.0;
    float box_w = need_w > 1048576.0 ? 1048576.0f : (float)need_w;
    float box_h = real_pt * 1.5f;
    float q_pt = 0.25f / sc;
    double sum_lead = 0.0;
    double sum_trail = 0.0;
    for (uint32_t k = 0; k < 4u; k++) {
        TextRun tr;
        memset(&tr, 0, sizeof(tr));
        tr.rect = (blood_f32x4){ (float)k * q_pt, 0.0f, box_w, box_h };
        tr.byte_off = 0u;
        tr.byte_len = len;
        tr.size_milli = eff_sm;
        tr.rgba[3] = 255u;
        tr.face = face;
        tr.align = 0u;
        tr.loose = 1.0f;
        GlyphInst gi;
        memset(&gi, 0, sizeof(gi));
        ClipRect dummy_clip;
        uint32_t dummy_cn = 0u;
        uint32_t wrote = ui_text_shape(t, &tr, 1u, s, len, false, &gi, 0u, 1u, &dummy_clip, &dummy_cn, 1u, 0u);
        if (wrote == 0u && k == 0u) {
            ui_text_begin_frame(t);
            dummy_cn = 0u;
            wrote = ui_text_shape(t, &tr, 1u, s, len, false, &gi, 0u, 1u, &dummy_clip, &dummy_cn, 1u, 0u);
        }
        if (wrote == 0u) return false;
        sum_lead += (double)gi.pos[0];

        tr.align = 2u;
        GlyphInst gi_r;
        memset(&gi_r, 0, sizeof(gi_r));
        dummy_cn = 0u;
        if (ui_text_shape(t, &tr, 1u, s, len, false, &gi_r, 0u, 1u, &dummy_clip, &dummy_cn, 1u, 0u) == 0u) return false;
        sum_trail += (double)gi_r.pos[0];
    }
    double tw_px = (double)box_w * (double)sc - 0.25 * (sum_trail - sum_lead);
    double w_pt = tw_px / (double)sc;
    *out_pt = w_pt > 0.0 ? (float)w_pt : 0.0f;
    return true;
}

float ui_text_measure(
    UiText *t, float scale, const uint8_t *text, uint64_t text_len,
    float size_pt, uint32_t weight, const uint8_t *family, uint64_t family_len
) {
    if (!t || !text || text_len == 0 || text_len > 1048576u || !isfinite(size_pt) || !(size_pt > 0.0f)) {
        return 0.0f;
    }
    float sc = (isfinite(scale) && scale >= 0.25f) ? scale : 1.0f;
    uint16_t size_milli = ui_linux_size_milli(size_pt);
    if (size_milli == 0u) return 0.0f;
    if (size_milli < 384u) size_milli = 384u;
    uint8_t face = (uint8_t)(weight < UI_FACE_SLOTS ? weight : 0u);
    if (family && family_len == 9u && memcmp(family, "monospace", 9u) == 0) {
        face = UI_FACE_MONO;
    }
    uint32_t px_q6 = ui_linux_px_q6(size_milli, sc);
    uint32_t scale_bits = ui_measure_scale_bits(sc);
    uint64_t owner_id = 0uLL;
    uint64_t wh = 0uLL;
    uint32_t wslot = 0u;
    if (text_len <= MEASURE_WIDTH_MAX_BYTES) {
        owner_id = ui_measure_mock_owner_id(&g_mock_owners, t);
        wh = ui_measure_width_hash(owner_id, text, (size_t)text_len, px_q6, scale_bits, size_milli, face);
        wslot = ui_measure_width_slot(wh);
        const MeasureWidthEntry *we = &g_mock_widths[wslot];
        if (ui_measure_width_matches(we, owner_id, wh, px_q6, scale_bits, size_milli, face, text, (size_t)text_len)) {
            return we->width_pt;
        }
    }
    float out_pt = 0.0f;
    if (!ui_linux_measure_visible(t, sc, face, size_milli, text, (uint32_t)text_len, &out_pt)) {
        static const uint8_t ii[2] = { 'I', 'I' };
        float w_ii = 0.0f;
        if (!ui_linux_measure_visible(t, sc, face, size_milli, ii, 2u, &w_ii)) return 0.0f;
        if (text_len <= 256u) {
            uint8_t bracket[260];
            bracket[0] = 'I';
            memcpy(bracket + 1, text, (size_t)text_len);
            bracket[text_len + 1] = 'I';
            float w_br = 0.0f;
            if (!ui_linux_measure_visible(t, sc, face, size_milli, bracket, (uint32_t)text_len + 2u, &w_br)) return 0.0f;
            out_pt = w_br > w_ii ? (w_br - w_ii) : 0.0f;
        } else {
            static const uint8_t isi[3] = { 'I', ' ', 'I' };
            float w_isi = 0.0f;
            if (!ui_linux_measure_visible(t, sc, face, size_milli, isi, 3u, &w_isi) || !(w_isi > w_ii)) return 0.0f;
            out_pt = (w_isi - w_ii) * (float)ui_linux_utf8_scalars(text, text_len);
        }
    }
    if (text_len <= MEASURE_WIDTH_MAX_BYTES) {
        ui_measure_width_store(
            &g_mock_widths[wslot], owner_id, wh, out_pt,
            px_q6, scale_bits, size_milli, face, text, (size_t)text_len
        );
    }
    return out_pt;
}
#endif
#else
#include <errno.h>

float ui_text_measure(
    UiText *t, float scale, const uint8_t *text, uint64_t text_len,
    float size_pt, uint32_t weight, const uint8_t *family, uint64_t family_len
) {
    (void)t; (void)scale; (void)text; (void)text_len;
    (void)size_pt; (void)weight; (void)family; (void)family_len;
    errno = ENOSYS;
    return 0.0f;
}
#endif

uint64_t ui_gpu_render(
    UiGpu *g,
    const QuadInst *quads, uint32_t quad_count,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    const StrokeInst *strokes, uint32_t stroke_count,
    const ImageInst *images, uint32_t image_count,
    const ClipRect *clips, uint32_t clip_count,
    float sidebar_w_pt
) {
    return ui_gpu_render_scene(g, NULL, 0, quads, quad_count, runs, run_count, text_bytes, text_len,
                               strokes, stroke_count, images, image_count, clips, clip_count, sidebar_w_pt);
}
