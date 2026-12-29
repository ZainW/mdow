// The functions of webgpu.h that wgpu_linux.c calls, over bgpu (native.blood). Everything is told
// to bgpu as numbers. An encoder's work is noted here and told at once when it's submitted.
//
// Only what wgpu_linux.c asks for is here. Anything else is refused with a word on stderr, not guessed.

#define _POSIX_C_SOURCE 200809L
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <webgpu/webgpu.h>
#include <webgpu/wgpu.h>

#define API __attribute__((visibility("default")))

// A program that never opens a window has none of these, though the linker still looks for them.
#pragma weak bgpu_native_open
#pragma weak bgpu_native_close
#pragma weak bgpu_native_surface
#pragma weak bgpu_native_adapters
#pragma weak bgpu_native_adapter
#pragma weak bgpu_native_capabilities
#pragma weak bgpu_native_device
#pragma weak bgpu_native_error
#pragma weak bgpu_native_buffer
#pragma weak bgpu_native_write_buffer
#pragma weak bgpu_native_texture
#pragma weak bgpu_native_view
#pragma weak bgpu_native_texture_size
#pragma weak bgpu_native_write_texture
#pragma weak bgpu_native_sampler
#pragma weak bgpu_native_group_layout
#pragma weak bgpu_native_pipeline_layout
#pragma weak bgpu_native_group
#pragma weak bgpu_native_shader
#pragma weak bgpu_native_pipeline
#pragma weak bgpu_native_configure
#pragma weak bgpu_native_acquire
#pragma weak bgpu_native_submit
#pragma weak bgpu_native_present
#pragma weak bgpu_native_poll
#pragma weak bgpu_native_map
#pragma weak bgpu_native_mapped
#pragma weak bgpu_native_read
#pragma weak bgpu_native_unmap
#pragma weak bgpu_native_drop
uint64_t bgpu_native_open(void);
void     bgpu_native_close(uint64_t card);
bool     bgpu_native_surface(uint64_t card, uint32_t kind, uint64_t display, uint64_t window);
uint32_t bgpu_native_adapters(uint64_t card);
bool     bgpu_native_adapter(uint64_t card);
uint32_t bgpu_native_capabilities(uint64_t card, uint32_t *out, size_t cap);
bool     bgpu_native_device(uint64_t card);
uint32_t bgpu_native_error(uint64_t card, uint8_t *out, size_t cap);
uint32_t bgpu_native_buffer(uint64_t card, uint64_t size, uint64_t usage);
void     bgpu_native_write_buffer(uint64_t card, uint32_t id, uint64_t offset, const uint8_t *data, size_t len);
uint32_t bgpu_native_texture(uint64_t card, uint32_t w, uint32_t h, uint32_t format, uint32_t usage);
uint32_t bgpu_native_view(uint64_t card, uint32_t id, uint32_t format);
uint64_t bgpu_native_texture_size(uint64_t card, uint32_t id);
void     bgpu_native_write_texture(uint64_t card, uint32_t id, uint32_t y, uint32_t w, uint32_t h, uint32_t row, const uint8_t *data, size_t len);
uint32_t bgpu_native_sampler(uint64_t card, bool linear);
uint32_t bgpu_native_group_layout(uint64_t card, const uint32_t *entries, size_t len);
uint32_t bgpu_native_pipeline_layout(uint64_t card, const uint32_t *layouts, size_t len);
uint32_t bgpu_native_group(uint64_t card, uint32_t layout, const uint64_t *entries, size_t len);
uint32_t bgpu_native_shader(uint64_t card, const uint32_t *code, size_t words, const uint8_t *entry, size_t len);
uint32_t bgpu_native_pipeline(uint64_t card, uint32_t layout, uint32_t vs, uint32_t fs, uint32_t format, uint32_t src, uint32_t dst);
void     bgpu_native_configure(uint64_t card, uint32_t w, uint32_t h, uint32_t format, uint32_t seen_as, uint32_t alpha);
uint32_t bgpu_native_acquire(uint64_t card, uint32_t *status);
bool     bgpu_native_submit(uint64_t card, uint32_t view, const double *clear, size_t clear_n, const uint32_t *steps, size_t steps_n, const uint32_t *copy, size_t copy_n);
bool     bgpu_native_present(uint64_t card);
void     bgpu_native_poll(uint64_t card, bool wait);
void     bgpu_native_map(uint64_t card, uint32_t id, uint64_t offset, uint64_t size);
uint32_t bgpu_native_mapped(uint64_t card, uint32_t id);
bool     bgpu_native_read(uint64_t card, uint32_t id, uint64_t offset, uint8_t *out, size_t len);
void     bgpu_native_unmap(uint64_t card, uint32_t id);
void     bgpu_native_drop(uint64_t card, uint32_t id, bool is_frames);

// A library's callers enter it once per thread. A program of Blood's own has no need to.
extern int32_t blood_thread_enter(void) __attribute__((weak));
extern void    blood_thread_leave(void) __attribute__((weak));
static pthread_key_t  g_left;
static pthread_once_t g_once = PTHREAD_ONCE_INIT;
static void leave(void *in) { (void)in; if (blood_thread_leave) blood_thread_leave(); }
static void make_key(void) { pthread_key_create(&g_left, leave); }
static void enter(void) {
    static _Thread_local bool is_in;
    if (is_in || !blood_thread_enter) return;
    is_in = true;
    pthread_once(&g_once, make_key);
    (void)blood_thread_enter();
    pthread_setspecific(g_left, &is_in);
}

typedef struct Instance {
    atomic_uint refs;
    uint64_t    card;
    WGPUUncapturedErrorCallbackInfo on_error;
    // The map that was asked for and not told of yet: the renderer has one at a time.
    WGPUBufferMapCallbackInfo on_map;
    uint32_t    mapping;
} Instance;

// Every other object: a number of the card's, or 0 for those a card has only one of.
#define THING_FIELDS atomic_uint refs; Instance *of; uint32_t id
typedef struct { THING_FIELDS; } Thing;

struct WGPUInstanceImpl { Instance i; };
struct WGPUSurfaceImpl { THING_FIELDS; };
struct WGPUAdapterImpl { THING_FIELDS; };
struct WGPUDeviceImpl { THING_FIELDS; };
struct WGPUQueueImpl { THING_FIELDS; };
struct WGPUBufferImpl { THING_FIELDS; uint64_t size; void *mapped; };
struct WGPUTextureImpl { THING_FIELDS; bool is_frame; };
struct WGPUTextureViewImpl { THING_FIELDS; bool is_frame; };
struct WGPUSamplerImpl { THING_FIELDS; };
struct WGPUBindGroupLayoutImpl { THING_FIELDS; };
struct WGPUPipelineLayoutImpl { THING_FIELDS; };
struct WGPUBindGroupImpl { THING_FIELDS; };
struct WGPUShaderModuleImpl { THING_FIELDS; };
struct WGPURenderPipelineImpl { THING_FIELDS; };
#define STEP 6u
struct WGPUCommandEncoderImpl {
    THING_FIELDS;
    double    clear[4];
    uint32_t  copy[5], copies;
    uint32_t *steps;
    size_t    len, cap;
    bool      lost;
};
// Both are the encoder: a pass writes to it, and it's what is submitted.
struct WGPURenderPassEncoderImpl { struct WGPUCommandEncoderImpl e; };
struct WGPUCommandBufferImpl { struct WGPUCommandEncoderImpl e; };

static WGPUStringView view_of_text(const char *s, size_t n) { return (WGPUStringView){ .data = s, .length = n }; }

static void release_instance(Instance *i) {
    if (!i || atomic_fetch_sub_explicit(&i->refs, 1u, memory_order_acq_rel) != 1u) return;
    enter();
    bgpu_native_close(i->card);
    free(i);
}

static void *made(size_t size, Instance *of, uint32_t id) {
    Thing *t = calloc(1, size);
    if (!t) return NULL;
    atomic_init(&t->refs, 1u);
    atomic_fetch_add_explicit(&of->refs, 1u, memory_order_relaxed);
    t->of = of;
    t->id = id;
    return t;
}
#define MADE(kind, of, id) ((WGPU##kind)made(sizeof(struct WGPU##kind##Impl), (of), (id)))

// Whether it was the last, which its caller then frees.
static bool let_go(Thing *t, bool is_frame) {
    if (!t || atomic_fetch_sub_explicit(&t->refs, 1u, memory_order_acq_rel) != 1u) return false;
    if (t->id) { enter(); bgpu_native_drop(t->of->card, t->id, is_frame); }
    return true;
}
static void end_thing(Thing *t) { Instance *of = t->of; free(t); release_instance(of); }

static void tell_errors(Instance *i) {
    char said[2048];
    uint32_t n = bgpu_native_error(i->card, (uint8_t *)said, sizeof(said));
    if (!n) return;
    if (i->on_error.callback) i->on_error.callback(NULL, WGPUErrorType_Validation, view_of_text(said, n), i->on_error.userdata1, i->on_error.userdata2);
    else fprintf(stderr, "bgpu: %.*s\n", (int)n, said);
}

static void refuse(const char *what) { fprintf(stderr, "bgpu-native: %s isn't here\n", what); }

// ---- Finding a card ----------------------------------------------------------------------------

API WGPUInstance wgpuCreateInstance(const WGPUInstanceDescriptor *d) {
    (void)d;
    if (!bgpu_native_open) return NULL;
    enter();
    struct WGPUInstanceImpl *i = calloc(1, sizeof(*i));
    if (!i) return NULL;
    atomic_init(&i->i.refs, 1u);
    i->i.card = bgpu_native_open();
    if (i->i.card) return i;
    free(i);
    return NULL;
}
API void wgpuInstanceRelease(WGPUInstance i) { release_instance(&i->i); }

API size_t wgpuInstanceEnumerateAdapters(WGPUInstance i, const WGPUInstanceEnumerateAdapterOptions *o, WGPUAdapter *out) {
    (void)o;
    enter();
    if (out) { refuse("a list of adapters"); return 0; }
    return bgpu_native_adapters(i->i.card);
}

API WGPUSurface wgpuInstanceCreateSurface(WGPUInstance i, const WGPUSurfaceDescriptor *d) {
    enter();
    const WGPUChainedStruct *c = d->nextInChain;
    bool ok = false;
    if (c && c->sType == WGPUSType_SurfaceSourceWaylandSurface) {
        const WGPUSurfaceSourceWaylandSurface *s = (const void *)c;
        ok = bgpu_native_surface(i->i.card, 0, (uintptr_t)s->display, (uintptr_t)s->surface);
    } else if (c && c->sType == WGPUSType_SurfaceSourceXCBWindow) {
        const WGPUSurfaceSourceXCBWindow *s = (const void *)c;
        ok = bgpu_native_surface(i->i.card, 1, (uintptr_t)s->connection, s->window);
    } else {
        refuse("such a surface");
    }
    if (ok) return MADE(Surface, &i->i, 0);
    tell_errors(&i->i);
    return NULL;
}

API WGPUFuture wgpuInstanceRequestAdapter(WGPUInstance i, const WGPURequestAdapterOptions *o, WGPURequestAdapterCallbackInfo cb) {
    (void)o;
    enter();
    WGPUAdapter a = bgpu_native_adapter(i->i.card) ? MADE(Adapter, &i->i, 0) : NULL;
    char said[1024];
    uint32_t n = a ? 0 : bgpu_native_error(i->i.card, (uint8_t *)said, sizeof(said));
    cb.callback(a ? WGPURequestAdapterStatus_Success : WGPURequestAdapterStatus_Unavailable, a, view_of_text(said, n), cb.userdata1, cb.userdata2);
    return (WGPUFuture){ 0 };
}

API WGPUFuture wgpuAdapterRequestDevice(WGPUAdapter a, const WGPUDeviceDescriptor *d, WGPURequestDeviceCallbackInfo cb) {
    enter();
    WGPUDevice dev = bgpu_native_device(a->of->card) ? MADE(Device, a->of, 0) : NULL;
    if (dev && d) a->of->on_error = d->uncapturedErrorCallbackInfo;
    char said[1024];
    uint32_t n = dev ? 0 : bgpu_native_error(a->of->card, (uint8_t *)said, sizeof(said));
    cb.callback(dev ? WGPURequestDeviceStatus_Success : WGPURequestDeviceStatus_Error, dev, view_of_text(said, n), cb.userdata1, cb.userdata2);
    return (WGPUFuture){ 0 };
}

API WGPUQueue wgpuDeviceGetQueue(WGPUDevice d) { return MADE(Queue, d->of, 0); }

API WGPUStatus wgpuSurfaceGetCapabilities(WGPUSurface s, WGPUAdapter a, WGPUSurfaceCapabilities *out) {
    (void)a;
    enter();
    uint32_t all[64];
    uint32_t n = bgpu_native_capabilities(s->of->card, all, 64);
    if (n < 2u) return WGPUStatus_Error;
    // One piece of memory for both lists: wgpuSurfaceCapabilitiesFreeMembers frees the first.
    uint32_t formats = all[0], modes = all[1u + formats];
    if (2u + formats + modes > n) return WGPUStatus_Error;
    WGPUTextureFormat *f = calloc(1, formats * sizeof(*f) + modes * sizeof(WGPUCompositeAlphaMode) + 1u);
    if (!f) return WGPUStatus_Error;
    WGPUCompositeAlphaMode *m = (void *)(f + formats);
    for (uint32_t i = 0; i < formats; i++) f[i] = (WGPUTextureFormat)all[1u + i];
    for (uint32_t i = 0; i < modes; i++) m[i] = (WGPUCompositeAlphaMode)all[2u + formats + i];
    out->formats = f; out->formatCount = formats;
    out->alphaModes = m; out->alphaModeCount = modes;
    return WGPUStatus_Success;
}
API void wgpuSurfaceCapabilitiesFreeMembers(WGPUSurfaceCapabilities c) { free((void *)c.formats); }

// ---- What a device makes -----------------------------------------------------------------------

API WGPUBuffer wgpuDeviceCreateBuffer(WGPUDevice d, const WGPUBufferDescriptor *b) {
    enter();
    WGPUBuffer out = MADE(Buffer, d->of, bgpu_native_buffer(d->of->card, b->size, b->usage));
    if (out) out->size = b->size;
    tell_errors(d->of);
    return out;
}
API uint64_t wgpuBufferGetSize(WGPUBuffer b) { return b->size; }

API WGPUTexture wgpuDeviceCreateTexture(WGPUDevice d, const WGPUTextureDescriptor *t) {
    enter();
    if (t->size.depthOrArrayLayers != 1 || t->mipLevelCount > 1 || t->sampleCount > 1 || t->viewFormatCount) { refuse("such a texture"); return NULL; }
    uint32_t id = bgpu_native_texture(d->of->card, t->size.width, t->size.height, t->format, (uint32_t)t->usage);
    tell_errors(d->of);
    return id ? MADE(Texture, d->of, id) : NULL;
}

API uint32_t wgpuTextureGetWidth(WGPUTexture t) {
    if (!t) return 0u;
    return (uint32_t)(bgpu_native_texture_size(t->of->card, t->id) >> 32);
}
API uint32_t wgpuTextureGetHeight(WGPUTexture t) {
    if (!t) return 0u;
    return (uint32_t)bgpu_native_texture_size(t->of->card, t->id);
}

API WGPUTextureView wgpuTextureCreateView(WGPUTexture t, const WGPUTextureViewDescriptor *v) {
    enter();
    uint32_t id = bgpu_native_view(t->of->card, t->id, v ? v->format : 0);
    tell_errors(t->of);
    WGPUTextureView out = id ? MADE(TextureView, t->of, id) : NULL;
    if (out) out->is_frame = t->is_frame;
    return out;
}

API WGPUSampler wgpuDeviceCreateSampler(WGPUDevice d, const WGPUSamplerDescriptor *s) {
    enter();
    return MADE(Sampler, d->of, bgpu_native_sampler(d->of->card, s->magFilter == WGPUFilterMode_Linear));
}

API WGPUBindGroupLayout wgpuDeviceCreateBindGroupLayout(WGPUDevice d, const WGPUBindGroupLayoutDescriptor *l) {
    enter();
    uint32_t e[3 * 16];
    if (l->entryCount > 16) { refuse("so many bindings"); return NULL; }
    for (size_t i = 0; i < l->entryCount; i++) {
        const WGPUBindGroupLayoutEntry *x = &l->entries[i];
        e[i * 3] = x->binding;
        e[i * 3 + 1] = (uint32_t)x->visibility;
        if (x->buffer.type == WGPUBufferBindingType_Uniform) e[i * 3 + 2] = 0;
        else if (x->buffer.type == WGPUBufferBindingType_ReadOnlyStorage) e[i * 3 + 2] = 1;
        else if (x->texture.sampleType == WGPUTextureSampleType_Float) e[i * 3 + 2] = 2;
        else if (x->sampler.type == WGPUSamplerBindingType_Filtering) e[i * 3 + 2] = 3;
        else { refuse("such a binding"); return NULL; }
    }
    uint32_t id = bgpu_native_group_layout(d->of->card, e, l->entryCount * 3);
    tell_errors(d->of);
    return MADE(BindGroupLayout, d->of, id);
}

API WGPUPipelineLayout wgpuDeviceCreatePipelineLayout(WGPUDevice d, const WGPUPipelineLayoutDescriptor *l) {
    enter();
    uint32_t e[4];
    if (l->bindGroupLayoutCount > 4) { refuse("so many groups"); return NULL; }
    for (size_t i = 0; i < l->bindGroupLayoutCount; i++) e[i] = l->bindGroupLayouts[i]->id;
    uint32_t id = bgpu_native_pipeline_layout(d->of->card, e, l->bindGroupLayoutCount);
    tell_errors(d->of);
    return MADE(PipelineLayout, d->of, id);
}

API WGPUBindGroup wgpuDeviceCreateBindGroup(WGPUDevice d, const WGPUBindGroupDescriptor *g) {
    enter();
    uint64_t e[4 * 16];
    if (g->entryCount > 16) { refuse("so many bindings"); return NULL; }
    for (size_t i = 0; i < g->entryCount; i++) {
        const WGPUBindGroupEntry *x = &g->entries[i];
        e[i * 4] = x->binding;
        e[i * 4 + 1] = x->buffer ? x->buffer->id : x->sampler ? x->sampler->id : x->textureView ? x->textureView->id : 0;
        e[i * 4 + 2] = x->offset;
        e[i * 4 + 3] = x->buffer && x->size == WGPU_WHOLE_SIZE ? x->buffer->size - x->offset : x->size;
    }
    uint32_t id = bgpu_native_group(d->of->card, g->layout->id, e, g->entryCount * 4);
    tell_errors(d->of);
    return id ? MADE(BindGroup, d->of, id) : NULL;
}

// The name of a SPIR-V module's entry point, of which there is one.
static WGPUStringView entry_of(const uint32_t *code, size_t words) {
    for (size_t at = 5u; at < words && code[at] >> 16; at += code[at] >> 16) {
        if ((code[at] & 0xFFFFu) != 15u || at + (code[at] >> 16) > words) continue;
        const char *name = (const char *)&code[at + 3u];
        return view_of_text(name, strnlen(name, ((code[at] >> 16) - 3u) * sizeof(*code)));
    }
    return view_of_text(NULL, 0);
}

API WGPUShaderModule wgpuDeviceCreateShaderModule(WGPUDevice d, const WGPUShaderModuleDescriptor *m) {
    enter();
    if (!m->nextInChain || m->nextInChain->sType != WGPUSType_ShaderSourceSPIRV) { refuse("such a shader"); return NULL; }
    const WGPUShaderSourceSPIRV *s = (const void *)m->nextInChain;
    WGPUStringView entry = entry_of(s->code, s->codeSize);
    uint32_t id = bgpu_native_shader(d->of->card, s->code, s->codeSize, (const uint8_t *)entry.data, entry.length);
    tell_errors(d->of);
    return id ? MADE(ShaderModule, d->of, id) : NULL;
}

API WGPURenderPipeline wgpuDeviceCreateRenderPipeline(WGPUDevice d, const WGPURenderPipelineDescriptor *p) {
    enter();
    const WGPUFragmentState *f = p->fragment;
    const WGPUBlendState *b = f && f->targetCount == 1 ? f->targets[0].blend : NULL;
    if (!b || p->vertex.bufferCount || p->depthStencil || p->primitive.topology != WGPUPrimitiveTopology_TriangleList || memcmp(&b->color, &b->alpha, sizeof(b->color)) != 0) {
        refuse("such a pipeline");
        return NULL;
    }
    uint32_t id = bgpu_native_pipeline(d->of->card, p->layout->id, p->vertex.module->id, f->module->id, f->targets[0].format, b->color.srcFactor, b->color.dstFactor);
    tell_errors(d->of);
    return id ? MADE(RenderPipeline, d->of, id) : NULL;
}

// ---- Letting go --------------------------------------------------------------------------------

#define RELEASE(kind) API void wgpu##kind##Release(WGPU##kind x) { if (let_go((Thing *)x, false)) end_thing((Thing *)x); }
RELEASE(Surface) RELEASE(Adapter) RELEASE(Device) RELEASE(Queue) RELEASE(Sampler) RELEASE(BindGroupLayout)
RELEASE(PipelineLayout) RELEASE(BindGroup) RELEASE(ShaderModule) RELEASE(RenderPipeline)
API void wgpuTextureRelease(WGPUTexture x) { if (x && let_go((Thing *)x, x->is_frame)) end_thing((Thing *)x); }
API void wgpuTextureViewRelease(WGPUTextureView x) { if (x && let_go((Thing *)x, x->is_frame)) end_thing((Thing *)x); }
API void wgpuBufferRelease(WGPUBuffer x) {
    if (!x || !let_go((Thing *)x, false)) return;
    free(x->mapped);
    end_thing((Thing *)x);
}

// ---- Drawing -----------------------------------------------------------------------------------

API void wgpuQueueWriteBuffer(WGPUQueue q, WGPUBuffer b, uint64_t offset, const void *data, size_t len) {
    enter();
    bgpu_native_write_buffer(q->of->card, b->id, offset, data, len);
}

API void wgpuQueueWriteTexture(WGPUQueue q, const WGPUTexelCopyTextureInfo *to, const void *data, size_t len, const WGPUTexelCopyBufferLayout *l, const WGPUExtent3D *size) {
    enter();
    if (to->origin.x || to->origin.z || to->mipLevel || l->offset) { refuse("such a copy"); return; }
    bgpu_native_write_texture(q->of->card, to->texture->id, to->origin.y, size->width, size->height, l->bytesPerRow, data, len);
}

API WGPUCommandEncoder wgpuDeviceCreateCommandEncoder(WGPUDevice d, const WGPUCommandEncoderDescriptor *e) { (void)e; return MADE(CommandEncoder, d->of, 0); }

static void step(struct WGPUCommandEncoderImpl *e, const uint32_t s[STEP]) {
    if (e->len + STEP > e->cap) {
        size_t cap = e->cap ? e->cap * 2 : STEP * 64u;
        uint32_t *more = realloc(e->steps, cap * sizeof(*more));
        if (!more) { e->lost = true; return; }
        e->steps = more;
        e->cap = cap;
    }
    memcpy(e->steps + e->len, s, STEP * sizeof(*s));
    e->len += STEP;
}

static void end_encoder(struct WGPUCommandEncoderImpl *e) {
    if (!e || atomic_fetch_sub_explicit(&e->refs, 1u, memory_order_acq_rel) != 1u) return;
    free(e->steps);
    end_thing((Thing *)e);
}
API void wgpuCommandEncoderRelease(WGPUCommandEncoder e) { end_encoder(e); }
API void wgpuCommandBufferRelease(WGPUCommandBuffer e) { end_encoder(&e->e); }
API void wgpuRenderPassEncoderRelease(WGPURenderPassEncoder p) { end_encoder(&p->e); }

API WGPURenderPassEncoder wgpuCommandEncoderBeginRenderPass(WGPUCommandEncoder e, const WGPURenderPassDescriptor *d) {
    const WGPURenderPassColorAttachment *c = d->colorAttachments;
    if (d->colorAttachmentCount != 1 || d->depthStencilAttachment || c->loadOp != WGPULoadOp_Clear || e->len || e->copies) { refuse("such a pass"); return NULL; }
    memcpy(e->clear, (double[4]){ c->clearValue.r, c->clearValue.g, c->clearValue.b, c->clearValue.a }, sizeof(e->clear));
    step(e, (uint32_t[STEP]){ 3u, c->view->id });
    atomic_fetch_add_explicit(&e->refs, 1u, memory_order_relaxed);
    return (WGPURenderPassEncoder)e;
}
API void wgpuRenderPassEncoderSetPipeline(WGPURenderPassEncoder p, WGPURenderPipeline x) { step(&p->e, (uint32_t[STEP]){ 0u, x->id }); }
API void wgpuRenderPassEncoderSetBindGroup(WGPURenderPassEncoder p, uint32_t at, WGPUBindGroup g, size_t n, const uint32_t *offsets) {
    (void)offsets;
    if (n) { refuse("a group's offsets"); return; }
    step(&p->e, (uint32_t[STEP]){ 1u, at, g ? g->id : 0u });
}
API void wgpuRenderPassEncoderDraw(WGPURenderPassEncoder p, uint32_t vertices, uint32_t instances, uint32_t vertex, uint32_t instance) {
    step(&p->e, (uint32_t[STEP]){ 2u, vertices, instances, vertex, instance });
}
API void wgpuRenderPassEncoderEnd(WGPURenderPassEncoder p) { (void)p; }

API void wgpuCommandEncoderCopyTextureToBuffer(WGPUCommandEncoder e, const WGPUTexelCopyTextureInfo *from, const WGPUTexelCopyBufferInfo *to, const WGPUExtent3D *size) {
    if (e->copies || from->origin.x || from->origin.y || to->layout.offset) { refuse("such a copy"); return; }
    memcpy(e->copy, (uint32_t[5]){ from->texture->id, to->buffer->id, to->layout.bytesPerRow, size->width, size->height }, sizeof(e->copy));
    e->copies = 1;
}

API WGPUCommandBuffer wgpuCommandEncoderFinish(WGPUCommandEncoder e, const WGPUCommandBufferDescriptor *d) {
    (void)d;
    if (e->lost) return NULL;
    atomic_fetch_add_explicit(&e->refs, 1u, memory_order_relaxed);
    return (WGPUCommandBuffer)e;
}

API void wgpuQueueSubmit(WGPUQueue q, size_t n, const WGPUCommandBuffer *all) {
    enter();
    for (size_t i = 0; i < n; i++) {
        const struct WGPUCommandEncoderImpl *e = &all[i]->e;
        size_t pass = e->len ? STEP : 0u;
        bgpu_native_submit(q->of->card, pass ? e->steps[1] : 0u, e->clear, 4, e->steps + pass, e->len - pass, e->copy, e->copies ? 5u : 0u);
    }
    tell_errors(q->of);
}

// ---- The window --------------------------------------------------------------------------------

API void wgpuSurfaceConfigure(WGPUSurface s, const WGPUSurfaceConfiguration *c) {
    enter();
    if (c->presentMode != WGPUPresentMode_Fifo || c->viewFormatCount > 1) { refuse("such a configuration"); return; }
    bgpu_native_configure(s->of->card, c->width, c->height, c->format, c->viewFormatCount ? c->viewFormats[0] : c->format, c->alphaMode);
    tell_errors(s->of);
}
// The device goes before the surface here, whatever the surface points at.
API void wgpuSurfaceUnconfigure(WGPUSurface s) { (void)s; }

API void wgpuSurfaceGetCurrentTexture(WGPUSurface s, WGPUSurfaceTexture *out) {
    enter();
    uint32_t status = WGPUSurfaceGetCurrentTextureStatus_Error;
    uint32_t id = bgpu_native_acquire(s->of->card, &status);
    out->status = (WGPUSurfaceGetCurrentTextureStatus)status;
    out->texture = id ? MADE(Texture, s->of, id) : NULL;
    if (out->texture) out->texture->is_frame = true;
    tell_errors(s->of);
}

API WGPUStatus wgpuSurfacePresent(WGPUSurface s) {
    enter();
    bool ok = bgpu_native_present(s->of->card);
    tell_errors(s->of);
    return ok ? WGPUStatus_Success : WGPUStatus_Error;
}

// ---- Waiting and reading back ------------------------------------------------------------------

static void tell_map(Instance *i) {
    uint32_t how = i->mapping ? bgpu_native_mapped(i->card, i->mapping) : 0u;
    if (!how) return;
    i->mapping = 0u;
    i->on_map.callback(how == 1u ? WGPUMapAsyncStatus_Success : WGPUMapAsyncStatus_Error, view_of_text(NULL, 0), i->on_map.userdata1, i->on_map.userdata2);
}

API WGPUStatus wgpuDeviceGetLimits(WGPUDevice d, WGPULimits *limits) {
    (void)d;
    if (!limits) return WGPUStatus_Error;
    *limits = (WGPULimits)WGPU_LIMITS_INIT;
    // bgpu's default device limits (vendor/bgpu/bgpu-types/limits/limits.blood).
    limits->maxTextureDimension2D = 8192u;
    limits->maxBufferSize = 268435456ull;
    limits->maxStorageBufferBindingSize = 134217728ull;
    return WGPUStatus_Success;
}

API WGPUBool wgpuDevicePoll(WGPUDevice d, WGPUBool wait, const WGPUSubmissionIndex *at) {
    (void)at;
    enter();
    bgpu_native_poll(d->of->card, wait != 0);
    tell_map(d->of);
    tell_errors(d->of);
    return 1;
}
API void wgpuInstanceProcessEvents(WGPUInstance i) {
    enter();
    bgpu_native_poll(i->i.card, false);
    tell_map(&i->i);
}

API WGPUFuture wgpuBufferMapAsync(WGPUBuffer b, WGPUMapMode mode, size_t offset, size_t size, WGPUBufferMapCallbackInfo cb) {
    enter();
    if (mode != WGPUMapMode_Read || b->of->mapping) refuse("such a mapping");
    b->of->mapping = b->id;
    b->of->on_map = cb;
    bgpu_native_map(b->of->card, b->id, offset, size);
    return (WGPUFuture){ 0 };
}
API const void *wgpuBufferGetConstMappedRange(WGPUBuffer b, size_t offset, size_t size) {
    enter();
    free(b->mapped);
    b->mapped = malloc(size ? size : 1u);
    if (!b->mapped || bgpu_native_read(b->of->card, b->id, offset, b->mapped, size)) return b->mapped;
    free(b->mapped);
    b->mapped = NULL;
    tell_errors(b->of);
    return NULL;
}
API void wgpuBufferUnmap(WGPUBuffer b) {
    enter();
    bgpu_native_unmap(b->of->card, b->id);
    free(b->mapped);
    b->mapped = NULL;
}
