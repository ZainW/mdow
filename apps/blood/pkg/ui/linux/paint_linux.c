// The frames a window shows before its graphics card is ready, painted on the processor: what
// shaders.wgsl.inc draws, function for function, and blended as the card blends into a plain 8-bit target,
// so that nothing on the screen changes when the card takes over. Included by wgpu_linux.c, which
// sorts and shapes a frame the same way for both.
//
// paint_can says whether a frame is all of what is painted here (plain rectangles with their
// corners, borders and shadows, and glyphs). Any other frame waits for the card: a second renderer
// that guesses would show as a flicker.

#include <pthread.h>

// A colour, premultiplied: linear as an instance brings it, and encoded as sRGB once paint_shown has it.
typedef float PaintInk __attribute__((vector_size(16)));

typedef struct {
    const Draw      *draws;
    uint32_t         draw_n;
    const QuadInst  *quads;
    const GlyphInst *glyphs;
    const ClipRect  *clips;
    uint32_t         clip_n;
    // Coverage, UI_ATLAS_DIM texels square, and glyphs of their own colours, UI_COLOR_ATLAS_DIM.
    const uint8_t   *atlas, *color;
    float            scale;
    // The window's size in points: the shaders map a pixel's centre back through it and `w`/`h`.
    float            vp_w, vp_h;
    // What's behind everything, sRGB.
    uint8_t          backing[3];
    // Pixels as BGRA (0xAARRGGBB words), 'w' to a row.
    uint32_t        *px;
    uint32_t         w, h;
} Paint;

// ---- The target ----------------------------------------------------------------------------------

// Each byte as a card reads it back from what it drew to blend over it, to twelve digits (measured
// on an AMD card: RADV, Strix Halo). Another maker's may be a step of one byte away here and there.
static float          g_paint_back[256];
static pthread_once_t g_paint_once = PTHREAD_ONCE_INIT;

static void paint_init(void) {
    for (int b = 0; b < 256; b++) {
        int e = 0;
        double m = frexp((double)b / 255.0, &e);
        g_paint_back[b] = (float)ldexp(nearbyint(m * 4096.0) / 4096.0, e);
    }
}

#define PAINT_IN static inline __attribute__((always_inline))

PAINT_IN float paint_clamp(float v, float lo, float hi) { return fminf(fmaxf(v, lo), hi); }

// A colour as it leaves a shader: `stepped`, then a half float, rounded toward zero as a card
// (RADV, Strix Halo) hands it on to be blended. None of these is small enough to be a subnormal half.
PAINT_IN PaintInk paint_out(PaintInk c) {
    for (int i = 0; i < 4; i++) {
        float v = (float)(int32_t)(paint_clamp(c[i], 0.0f, 1.0f) * 255.0f + 0.5f) / 255.0f;
        uint32_t b;
        memcpy(&b, &v, sizeof(b));
        b &= ~0x1FFFu;
        memcpy(&v, &b, sizeof(v));
        c[i] = v;
    }
    return c;
}

PAINT_IN uint32_t paint_enc(float v) { return (uint32_t)(paint_clamp(v, 0.0f, 1.0f) * 255.0f + 0.5f); }

PAINT_IN uint32_t paint_solid(PaintInk c) {
    return 0xFF000000u | paint_enc(c[0]) << 16u | paint_enc(c[1]) << 8u | paint_enc(c[2]);
}

// 'c' (from paint_out) over a pixel. The window is opaque from its backing up, so a pixel's own
// alpha is always one.
PAINT_IN uint32_t paint_over(PaintInk c, uint32_t dst) {
    float k = 1.0f - c[3];
    return 0xFF000000u
        | paint_enc(g_paint_back[dst >> 16u & 255u] * k + c[0]) << 16u
        | paint_enc(g_paint_back[dst >> 8u & 255u] * k + c[1]) << 8u
        | paint_enc(g_paint_back[dst & 255u] * k + c[2]);
}

PAINT_IN PaintInk paint_ink(blood_f16x4 v) {
    return (PaintInk){ (float)v[0], (float)v[1], (float)v[2], (float)v[3] };
}

// ---- shaders.wgsl.inc ---------------------------------------------------------------------------

// As cards work them out, in single floats all the way: near a step it's their rounding that counts.
PAINT_IN float paint_pow(float x, float y) { return exp2f(y * log2f(x)); }
PAINT_IN float paint_exp(float x) { return exp2f(x * 1.44269504f); }
PAINT_IN float paint_div(float a, float b) { return a * (1.0f / b); }

PAINT_IN float paint_mix(float a, float b, float t) { return a * (1.0f - t) + b * t; }
PAINT_IN float paint_length(float x, float y) { return sqrtf(x * x + y * y); }
PAINT_IN float paint_smoothstep(float a, float b, float x) {
    float t = paint_clamp(paint_div(x - a, b - a), 0.0f, 1.0f);
    return t * t * (3.0f - 2.0f * t);
}

PAINT_IN float paint_radius(float r) { return r > 0.01f && r < 1e9f ? r : 0.0f; }

PAINT_IN float paint_clip_coverage(const ClipRect *cr, float x, float y, float aa) {
    blood_f32x4 c = cr->rect;
    if (c[0] == 0.0f && c[1] == 0.0f && c[2] == 0.0f && c[3] == 0.0f) return 1.0f;
    float x0 = c[0], y0 = c[1], x1 = c[0] + c[2], y1 = c[1] + c[3];
    if (!(c[2] > 0.0f && c[3] > 0.0f && c[2] < 1e9f && c[3] < 1e9f) || !(x >= x0 && x <= x1 && y >= y0 && y <= y1)) return 0.0f;
    float tl = paint_radius(cr->radii[0]), tr = paint_radius(cr->radii[1]);
    float br = paint_radius(cr->radii[2]), bl = paint_radius(cr->radii[3]);
    if (fmaxf(fmaxf(tl, tr), fmaxf(br, bl)) <= 0.01f) return (x < x1 && y < y1) ? 1.0f : 0.0f;
    float qx = fmaxf(x0 - x, x - x1), qy = fmaxf(y0 - y, y - y1);
    float d = paint_length(fmaxf(qx, 0.0f), fmaxf(qy, 0.0f)) + fminf(fmaxf(qx, qy), 0.0f);
    if (tl > 0.0f && x < x0 + tl && y < y0 + tl) d = fmaxf(d, paint_length(x - (x0 + tl), y - (y0 + tl)) - tl);
    if (tr > 0.0f && x > x1 - tr && y < y0 + tr) d = fmaxf(d, paint_length(x - (x1 - tr), y - (y0 + tr)) - tr);
    if (br > 0.0f && x > x1 - br && y > y1 - br) d = fmaxf(d, paint_length(x - (x1 - br), y - (y1 - br)) - br);
    if (bl > 0.0f && x < x0 + bl && y > y1 - bl) d = fmaxf(d, paint_length(x - (x0 + bl), y - (y1 - bl)) - bl);
    return paint_clamp(0.5f - paint_div(d, 2.0f * aa), 0.0f, 1.0f);
}

PAINT_IN float paint_erf(float x) {
    float a = fabsf(x);
    float r = 1.0f + (0.278393f + (0.230389f + 0.078108f * (a * a)) * a) * a;
    r = r * r;
    float y = 1.0f - 1.0f / (r * r);
    return x < 0.0f ? -y : (x > 0.0f ? y : 0.0f);
}

PAINT_IN float paint_shadow_side(float corner, float hx, float hy, float y) {
    float delta = fminf(hy - corner - fabsf(y), 0.0f);
    return hx - corner + sqrtf(fmaxf(corner * corner - delta * delta, 0.0f));
}

PAINT_IN float paint_shadow_row(float x, float y, float sigma, PaintInk radii, float hx, float hy) {
    float left = paint_shadow_side(y > 0.0f ? radii[3] : radii[0], hx, hy, y);
    float right = paint_shadow_side(y > 0.0f ? radii[2] : radii[1], hx, hy, y);
    float k = 0.70710678f / sigma;
    return (0.5f + 0.5f * paint_erf((x + left) * k)) - (0.5f + 0.5f * paint_erf((x - right) * k));
}

PAINT_IN float paint_shadow_box(float px, float py, float hx, float hy, float sigma, PaintInk radii) {
    float corner = fmaxf(fmaxf(radii[0], radii[1]), fmaxf(radii[2], radii[3]));
    if (fabsf(px) <= hx - 6.0f * sigma && fabsf(py) <= hy - corner - 6.0f * sigma) return 0.99863125f;
    float lo = py - hy, hi = py + hy;
    float start = paint_clamp(-3.0f * sigma, lo, hi);
    float step = (paint_clamp(3.0f * sigma, lo, hi) - start) * 0.25f;
    float sum = 0.0f;
    for (int i = 0; i < 4; i++) {
        float y = start + step * ((float)i + 0.5f);
        sum += paint_shadow_row(px, py - y, sigma, radii, hx, hy) * paint_exp(-(y * y) / (2.0f * sigma * sigma)) * step;
    }
    return sum * (0.39894228f / sigma);
}

PAINT_IN float paint_sdf_rrect(float px, float py, float hx, float hy, float r, bool squircle) {
    float min_half = fminf(hx, hy);
    float rad = fminf(r, min_half);
    float qx = fabsf(px) - (hx - rad), qy = fabsf(py) - (hy - rad);
    float qpx = fmaxf(qx, 0.0f), qpy = fmaxf(qy, 0.0f);
    float outer;
    if (squircle && rad > 1.5f && rad < min_half * 0.95f && qpx > 0.0f && qpy > 0.0f) {
        float ratio = paint_div(rad, fmaxf(min_half, 1e-4f));
        float exp_p = paint_mix(2.7f, 2.0f, paint_smoothstep(0.55f, 0.95f, ratio));
        outer = paint_pow(paint_pow(paint_div(qpx, rad), exp_p) + paint_pow(paint_div(qpy, rad), exp_p), 1.0f / exp_p) * rad;
    } else {
        outer = paint_length(qpx, qpy);
    }
    return outer + fminf(fmaxf(qx, qy), 0.0f) - rad;
}

// The corner radius for p's quadrant, from (TL, TR, BR, BL).
PAINT_IN float paint_corner(float px, float py, PaintInk r) {
    return fmaxf(px > 0.0f ? (py > 0.0f ? r[2] : r[1]) : (py > 0.0f ? r[3] : r[0]), 0.0f);
}

PAINT_IN float paint_srgb_encode(float l) {
    return l <= 0.0031308f ? l * 12.92f : 1.055f * paint_pow(l, 1.0f / 2.4f) - 0.055f;
}

// A premultiplied linear colour as it's mixed: sRGB, premultiplied.
PAINT_IN PaintInk paint_shown(PaintInk c) {
    if (c[3] <= 0.0f) return (PaintInk){ 0 };
    for (int i = 0; i < 3; i++) c[i] = paint_srgb_encode(paint_clamp(c[i] / c[3], 0.0f, 1.0f)) * c[3];
    return c;
}

// A plain quad in pixels, with what its fragments share worked out once.
typedef struct {
    PaintInk fill, ink, r4, sh_ink, sh_r4;
    float    cx, cy, hx, hy;
    // The border's thickness, and how far the fill is pulled in under it.
    float    bw, tuck;
    float    sh_sigma, sh_y, sh_a;
    bool     squircle, bordered, shadowed;
} PaintQuad;

// plain_quad at the pixel whose centre is (x, y). False where it draws nothing. 'clip_cov' is the
// clip's coverage there.
PAINT_IN bool paint_quad_at(const PaintQuad *q, float x, float y, float clip_cov, PaintInk *out) {
    float px = x - q->cx, py = y - q->cy;
    float d = paint_sdf_rrect(px, py, q->hx, q->hy, paint_corner(px, py, q->r4), q->squircle);
    float cov = paint_clamp(0.5f - d, 0.0f, 1.0f);
    PaintInk col;
    if (q->bordered) {
        float ring = fmaxf(cov - paint_clamp(0.5f - (d + q->bw), 0.0f, 1.0f), 0.0f);
        float under = paint_clamp(0.5f - (d + q->tuck), 0.0f, 1.0f);
        col = q->ink * ring + q->fill * (under * (1.0f - q->ink[3] * ring));
    } else {
        col = q->fill * cov;
    }
    // It falls only around a box that lets light through, as one that fades does.
    float hid = q->fill[3] < 1.0f ? cov : col[3];
    if (q->shadowed && hid < 1.0f) {
        col += q->sh_ink * (paint_shadow_box(px, py - q->sh_y, q->hx, q->hy, q->sh_sigma, q->sh_r4) * q->sh_a * (1.0f - hid));
    }
    col = col * clip_cov;
    if (col[3] <= 0.0005f) return false;
    *out = paint_out(col);
    return true;
}

// ---- Rows ---------------------------------------------------------------------------------------

// Rows y0..y1 of the frame, which one thread paints.
typedef struct {
    const Paint *p;
    uint32_t     y0, y1;
} PaintBand;

PAINT_IN void paint_run_solid(uint32_t *row, uint32_t n, uint32_t c) {
    for (uint32_t i = 0; i < n; i++) row[i] = c;
}

// One colour over a run of pixels, which are mostly alike.
PAINT_IN void paint_run(uint32_t *row, uint32_t n, PaintInk c) {
    if (c[3] >= 1.0f) {
        paint_run_solid(row, n, paint_solid(c));
        return;
    }
    uint32_t was = 0u, now = 0u;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t d = row[i];
        if (d != was || now == 0u) {
            was = d;
            now = paint_over(c, d);
        }
        row[i] = now;
    }
}

// The point at the centre of pixel 'pos' on one axis: frag_pt in the shaders.
PAINT_IN float paint_frag_axis(const Paint *p, bool xaxis, float pos) {
    float s = fmaxf(p->scale, 1e-4f);
    float vp = fmaxf(xaxis ? p->vp_w : p->vp_h, 1.0f);
    float px = fmaxf((float)(xaxis ? p->w : p->h), 1.0f);
    if (px == vp * s) return paint_div(pos, s);
    return paint_div(pos * vp, px);
}

// The pixels whose centres are in [lo, hi] points on one axis, kept inside [*lo_i, *hi_i).
// With 'open_hi' the upper edge excludes a centre exactly on it, as the shader's plain clip does.
PAINT_IN void paint_between(float lo, float hi, const Paint *p, bool xaxis, bool open_hi,
                            int32_t *lo_i, int32_t *hi_i) {
    float s = fmaxf(p->scale, 1e-4f);
    float vp = fmaxf(xaxis ? p->vp_w : p->vp_h, 1.0f);
    float px = fmaxf((float)(xaxis ? p->w : p->h), 1.0f);
    float scale = px == vp * s ? s : paint_div(px, vp);
    float a = ceilf(lo * scale - 0.5f), b = floorf(hi * scale - 0.5f) + 1.0f;
    // A centre that's on the edge, or as good as, is where the shaders find it.
    if (paint_frag_axis(p, xaxis, a - 0.5f) >= lo) a -= 1.0f;
    else if (paint_frag_axis(p, xaxis, a + 0.5f) < lo) a += 1.0f;
    if (open_hi) {
        if (paint_frag_axis(p, xaxis, b - 0.5f) >= hi) b -= 1.0f;
        else if (paint_frag_axis(p, xaxis, b + 0.5f) < hi) b += 1.0f;
    } else {
        if (paint_frag_axis(p, xaxis, b + 0.5f) <= hi) b += 1.0f;
        else if (paint_frag_axis(p, xaxis, b - 0.5f) > hi) b -= 1.0f;
    }
    if (a > (float)*lo_i) *lo_i = a < (float)*hi_i ? (int32_t)a : *hi_i;
    if (b < (float)*hi_i) *hi_i = b > (float)*lo_i ? (int32_t)b : *lo_i;
}

// The same for pixel coordinates, already in the shader's pixel space.
PAINT_IN void paint_between_px(float lo, float hi, int32_t *x0, int32_t *x1) {
    float a = ceilf(lo - 0.5f), b = floorf(hi - 0.5f) + 1.0f;
    if (a - 0.5f >= lo) a -= 1.0f;
    else if (a + 0.5f < lo) a += 1.0f;
    if (b + 0.5f <= hi) b += 1.0f;
    else if (b - 0.5f > hi) b -= 1.0f;
    if (a > (float)*x0) *x0 = a < (float)*x1 ? (int32_t)a : *x1;
    if (b < (float)*x1) *x1 = b > (float)*x0 ? (int32_t)b : *x0;
}

PAINT_IN bool paint_clip_plain(const ClipRect *c) {
    return fmaxf(fmaxf(paint_radius(c->radii[0]), paint_radius(c->radii[1])), fmaxf(paint_radius(c->radii[2]), paint_radius(c->radii[3]))) <= 0.01f;
}

PAINT_IN bool paint_clip_none(const ClipRect *c) {
    return c->rect[0] == 0.0f && c->rect[1] == 0.0f && c->rect[2] == 0.0f && c->rect[3] == 0.0f;
}

PAINT_IN void paint_quad(const PaintBand *b, const QuadInst *qi) {
    const Paint *p = b->p;
    float scale = p->scale;
    float ppx = paint_div((float)p->w, fmaxf(p->vp_w, 1.0f));
    float ppy = paint_div((float)p->h, fmaxf(p->vp_h, 1.0f));
    PaintInk sh = paint_ink(qi->shadow), edge4 = paint_ink(qi->border);
    // `steady`: what's lost from points to pixels and back.
    float bx0 = nearbyintf(qi->rect[0] * ppx * 64.0f) / 64.0f, by0 = nearbyintf(qi->rect[1] * ppy * 64.0f) / 64.0f;
    float bx1 = nearbyintf((qi->rect[0] + qi->rect[2]) * ppx * 64.0f) / 64.0f, by1 = nearbyintf((qi->rect[1] + qi->rect[3]) * ppy * 64.0f) / 64.0f;
    PaintQuad q = {
        .fill = paint_shown(paint_ink(qi->fill)), .ink = paint_shown(paint_ink(qi->second_ink)),
        .cx = (bx0 + bx1) * 0.5f, .cy = (by0 + by1) * 0.5f, .hx = (bx1 - bx0) * 0.5f, .hy = (by1 - by0) * 0.5f,
        .squircle = (qi->flags & 1u) != 0u,
    };
    float max_rad = 0.0f, half = fminf(q.hx, q.hy);
    for (int i = 0; i < 4; i++) {
        q.r4[i] = fmaxf((float)qi->radii[i], 0.0f) * scale;
        q.sh_r4[i] = fminf(q.r4[i], half);
        max_rad = fmaxf(max_rad, q.r4[i]);
    }
    q.bordered = edge4[0] != 0.0f && q.ink[3] > 0.0f;
    if (q.bordered) {
        q.bw = edge4[0] > 0.0f ? fmaxf(floorf(edge4[0] * scale + 0.015625f), 1.0f) : -edge4[0] * scale;
        q.tuck = max_rad > 0.01f && q.ink[3] > 0.999f ? q.bw * 0.5f : 0.0f;
    }
    q.shadowed = sh[0] > 0.01f && sh[3] > 0.001f;
    if (q.shadowed) {
        q.sh_sigma = fmaxf(sh[0] * 0.5f * scale, 0.5f);
        q.sh_y = sh[1] * scale;
        q.sh_a = sh[3];
        q.sh_ink = paint_shown((PaintInk){ edge4[1], edge4[2], edge4[3], 1.0f });
    }

    // The pixels that can be reached: the quad with its shadow or a feather, inside its clip.
    float pad = q.shadowed ? sh[0] * 2.4f + fabsf(sh[1]) + 2.0f : 1.5f;
    int32_t x0 = 0, x1 = (int32_t)p->w, y0 = (int32_t)b->y0, y1 = (int32_t)b->y1;
    float left = qi->rect[0] - pad, top = qi->rect[1] - pad;
    float right = qi->rect[0] + qi->rect[2] + pad, bottom = qi->rect[1] + qi->rect[3] + pad;
    paint_between(top, bottom, p, false, false, &y0, &y1);
    ClipRect own = { .rect = qi->clip };
    const ClipRect *clip = &own;
    if ((qi->flags & UI_FLAG_CLIP_INDEX) != 0u) {
        uint32_t slot = qi->flags >> 16u;
        if (slot >= p->clip_n) return;
        clip = &p->clips[slot];
    }
    bool clipped = !paint_clip_none(clip), plain = paint_clip_plain(clip);
    if (clipped) {
        if (!(clip->rect[2] > 0.0f && clip->rect[3] > 0.0f)) return;
        paint_between(clip->rect[1], clip->rect[1] + clip->rect[3], p, false, plain, &y0, &y1);
        paint_between(clip->rect[0], clip->rect[0] + clip->rect[2], p, true, plain, &x0, &x1);
    }
    paint_between(left, right, p, true, false, &x0, &x1);
    if (x0 >= x1 || y0 >= y1) return;

    // How far from the clip's sides its corners reach.
    float clip_r = plain ? 0.0f : fmaxf(fmaxf(clip->radii[0], clip->radii[1]), fmaxf(clip->radii[2], clip->radii[3]));
    // Inside the quad by this many pixels there's only its fill: no border, no softened edge.
    float edge = q.bw + 1.5f, aa = 0.5f / fmaxf(scale, 1.0f);
    PaintInk fill = paint_out(q.fill);
    bool fills = q.fill[3] > 0.0005f;
    // Behind a fill that lets it through, the shadow is different at every pixel.
    bool even = !q.shadowed || q.fill[3] >= 1.0f;

    for (int32_t y = y0; y < y1; y++) {
        uint32_t *row = p->px + (size_t)y * p->w;
        float cy = paint_frag_axis(p, false, (float)y + 0.5f);
        float mid_y = (float)y + 0.5f, in_y = q.hy - fabsf(mid_y - q.cy);
        // Where the row is one colour.
        int32_t c0 = x0, c1 = x1;
        PaintInk mid = fill;
        bool draws = fills;
        if (even && in_y >= edge) {
            float in_x = fmaxf(edge, in_y < max_rad + 1.0f ? max_rad + 1.0f : 0.0f);
            paint_between_px(q.cx - q.hx + in_x, q.cx + q.hx - in_x, &c0, &c1);
        } else if (!q.shadowed) {
            // Along the top and bottom, between the corners, only the row matters.
            float in_x = fmaxf(edge, max_rad + 1.0f);
            paint_between_px(q.cx - q.hx + in_x, q.cx + q.hx - in_x, &c0, &c1);
            if (c0 < c1) draws = paint_quad_at(&q, (float)c0 + 0.5f, mid_y, 1.0f, &mid);
        } else {
            c1 = c0;
        }
        if (!plain) {
            float in_clip = fminf(cy - clip->rect[1], clip->rect[1] + clip->rect[3] - cy);
            float inv_s = 1.0f / fmaxf(scale, 1e-4f);
            if (in_clip < 1.5f * inv_s) {
                c1 = c0;
            } else {
                float in_x = fmaxf(1.5f * inv_s, in_clip < clip_r + inv_s ? clip_r + inv_s : 0.0f);
                paint_between(clip->rect[0] + in_x, clip->rect[0] + clip->rect[2] - in_x, p, true, false, &c0, &c1);
            }
        }
        if (c0 >= c1) c0 = c1 = x1;
        for (int32_t x = x0; x < x1; x++) {
            if (x == c0) {
                if (draws) paint_run(row + c0, (uint32_t)(c1 - c0), mid);
                x = c1;
                if (x >= x1) break;
            }
            float cx = paint_frag_axis(p, true, (float)x + 0.5f);
            float cov = plain ? 1.0f : paint_clip_coverage(clip, cx, cy, aa);
            if (cov <= 0.0005f) continue;
            PaintInk c;
            if (paint_quad_at(&q, (float)x + 0.5f, mid_y, cov, &c)) row[x] = c[3] >= 1.0f ? paint_solid(c) : paint_over(c, row[x]);
        }
    }
}

// What each coverage of a run's ink comes to, worked out when it's first met: the colour that
// leaves the shader, and the pixel it makes over the last background seen.
typedef struct {
    uint64_t color;
    uint32_t pol;
    bool     used;
    // The ink as `shown` has it, and what a coverage of it is raised to.
    PaintInk shown;
    float    weight;
    uint8_t  known[256];
    PaintInk ink[256];
    uint32_t back;
    uint8_t  met[256];
    uint32_t over[256];
} PaintTone;

#define PAINT_TONES 16u

PAINT_IN PaintTone *paint_tone(PaintTone *tones, uint32_t *next, const GlyphInst *g) {
    uint64_t color;
    memcpy(&color, &g->color, sizeof(color));
    uint32_t pol = g->clip_ix >> 30u;
    for (uint32_t i = 0; i < PAINT_TONES; i++) {
        if (tones[i].used && tones[i].color == color && tones[i].pol == pol) return &tones[i];
    }
    PaintTone *t = &tones[(*next)++ % PAINT_TONES];
    memset(t->known, 0, sizeof(t->known));
    memset(t->met, 0, sizeof(t->met));
    t->used = true;
    t->color = color;
    t->pol = pol;
    t->back = 0u;
    t->shown = paint_shown(paint_ink(g->color));
    float a = fmaxf(t->shown[3], 1e-6f), luma = (t->shown[0] * 0.2126f + t->shown[1] * 0.7152f + t->shown[2] * 0.0722f) / a;
    t->weight = pol == 1u ? 1.0f : 1.02f - 0.19f * paint_clamp(luma, 0.0f, 1.0f);
    return t;
}

PAINT_IN PaintInk paint_tone_ink(PaintTone *t, float cov, float scale) {
    PaintInk none = { 0 };
    if (cov <= 0.002f) return none;
    return paint_out(t->shown * (paint_pow(cov, t->weight) * scale));
}

// The coverage of a glyph that moves, 'fx' and 'fy' of a pixel right of and below the grid: 'at' is
// the texel of its pixel (i, j), of 'w' by 'h'.
PAINT_IN float paint_moved(const uint8_t *at, int32_t i, int32_t j, int32_t w, int32_t h, float fx, float fy) {
    bool x0 = i < w, x1 = i >= 1, y0 = j < h, y1 = j >= 1;
    float c00 = x0 && y0 ? (float)at[0] / 255.0f : 0.0f, c10 = x1 && y0 ? (float)at[-1] / 255.0f : 0.0f;
    float c01 = x0 && y1 ? (float)at[-(int32_t)UI_ATLAS_DIM] / 255.0f : 0.0f;
    float c11 = x1 && y1 ? (float)at[-(int32_t)UI_ATLAS_DIM - 1] / 255.0f : 0.0f;
    return paint_mix(paint_mix(c00, c10, fx), paint_mix(c01, c11, fx), fy);
}

PAINT_IN void paint_glyph(const PaintBand *b, const GlyphInst *g, PaintTone *tones, uint32_t *next) {
    const Paint *p = b->p;
    int32_t gx = (int32_t)floorf(g->pos[0]), gy = (int32_t)floorf(g->pos[1]);
    float fx = g->pos[0] - floorf(g->pos[0]), fy = g->pos[1] - floorf(g->pos[1]);
    bool own = g->clip_ix >> 30u == 3u, moves = fx > 0.0f || fy > 0.0f;
    int32_t iw = (int32_t)(float)g->size[0], ih = (int32_t)(float)g->size[1];
    int32_t w = iw + (fx > 0.0f), h = ih + (fy > 0.0f);
    int32_t x0 = gx > 0 ? gx : 0, x1 = gx + w < (int32_t)p->w ? gx + w : (int32_t)p->w;
    int32_t y0 = gy > (int32_t)b->y0 ? gy : (int32_t)b->y0, y1 = gy + h < (int32_t)b->y1 ? gy + h : (int32_t)b->y1;
    if (x0 >= x1 || y0 >= y1) return;
    float aa = 0.5f / fmaxf(p->scale, 1.0f);
    uint32_t slot = g->clip_ix & 0xFFFFu, feather = (g->clip_ix >> 16u) & 0x3FFFu;
    const ClipRect *clip = slot < p->clip_n ? &p->clips[slot] : NULL;
    bool soft = false;
    if (clip) {
        if (!paint_clip_none(clip)) {
            if (!(clip->rect[2] > 0.0f && clip->rect[3] > 0.0f && clip->rect[2] < 1e9f && clip->rect[3] < 1e9f)) return;
            bool plain = paint_clip_plain(clip);
            paint_between(clip->rect[0], clip->rect[0] + clip->rect[2], p, true, plain, &x0, &x1);
            paint_between(clip->rect[1], clip->rect[1] + clip->rect[3], p, false, plain, &y0, &y1);
            if (x0 >= x1 || y0 >= y1) return;
        }
        soft = feather != 0u || !paint_clip_plain(clip);
    }
    PaintTone *t = own ? NULL : paint_tone(tones, next, g);
    float dim = (float)(own ? UI_COLOR_ATLAS_DIM : UI_ATLAS_DIM);
    int32_t tx = (int32_t)((float)g->uv_pos[0] * dim + 0.5f), ty = (int32_t)((float)g->uv_pos[1] * dim + 0.5f);
    for (int32_t y = y0; y < y1; y++) {
        uint32_t *row = p->px + (size_t)y * p->w;
        if (soft || moves || own) {
            float cy = paint_frag_axis(p, false, (float)y + 0.5f);
            for (int32_t x = x0; x < x1; x++) {
                int32_t i = x - gx, j = y - gy;
                float c = 0.0f;
                PaintInk ink = { 0 };
                if (own) {
                    // It takes only the run's alpha, and the nearest texel when it moves.
                    float u = (float)i + 0.5f - fx, v = (float)j + 0.5f - fy;
                    if (u < 0.0f || v < 0.0f || u > (float)iw || v > (float)ih) continue;
                    const uint8_t *at = p->color + ((size_t)(ty + (int32_t)v) * UI_COLOR_ATLAS_DIM + (size_t)(tx + (int32_t)u)) * 4u;
                    if (at[3] == 0u) continue;
                    ink = (PaintInk){ (float)at[0], (float)at[1], (float)at[2], (float)at[3] } / 255.0f;
                } else {
                    const uint8_t *at = p->atlas + (size_t)(ty + j) * UI_ATLAS_DIM + tx + i;
                    c = moves ? paint_moved(at, i, j, iw, ih, fx, fy) : (float)at[0] / 255.0f;
                    if (c <= 0.002f) continue;
                }
                float cc = 1.0f;
                if (soft) {
                    cc = paint_clip_coverage(clip, paint_frag_axis(p, true, (float)x + 0.5f), cy, aa);
                    if (cc <= 0.0005f) continue;
                    if (feather != 0u) {
                        float edge = fminf(cy - clip->rect[1], clip->rect[1] + clip->rect[3] - cy);
                        cc = cc * paint_clamp(edge * (64.0f / (float)feather), 0.0f, 1.0f);
                    }
                }
                row[x] = paint_over(own ? paint_out(ink * ((float)g->color[3] * cc)) : paint_tone_ink(t, c, cc), row[x]);
            }
            continue;
        }
        const uint8_t *cov = p->atlas + (size_t)(ty + y - gy) * UI_ATLAS_DIM + tx - gx;
        for (int32_t x = x0; x < x1; x++) {
            uint32_t c = cov[x], d = row[x];
            if (c == 0u) continue;
            if (d != t->back) {
                t->back = d;
                memset(t->met, 0, sizeof(t->met));
            }
            if (!t->met[c]) {
                if (!t->known[c]) {
                    t->known[c] = 1u;
                    t->ink[c] = paint_tone_ink(t, (float)c / 255.0f, 1.0f);
                }
                t->met[c] = 1u;
                t->over[c] = paint_over(t->ink[c], d);
            }
            row[x] = t->over[c];
        }
    }
}

PAINT_IN void paint_band_body(const PaintBand *b) {
    const Paint *p = b->p;
    uint32_t back = 0xFF000000u | (uint32_t)p->backing[0] << 16u | (uint32_t)p->backing[1] << 8u | p->backing[2];
    for (uint32_t y = b->y0; y < b->y1; y++) paint_run_solid(p->px + (size_t)y * p->w, p->w, back);
    PaintTone tones[PAINT_TONES];
    for (uint32_t i = 0; i < PAINT_TONES; i++) tones[i].used = false;
    uint32_t next = 0u;
    for (uint32_t i = 0; i < p->draw_n; i++) {
        const Draw *d = &p->draws[i];
        if (d->kind == DRAW_QUADS) {
            for (uint32_t j = d->first; j < d->first + d->count; j++) paint_quad(b, &p->quads[j]);
        } else {
            for (uint32_t j = d->first; j < d->first + d->count; j++) paint_glyph(b, &p->glyphs[j], tones, &next);
        }
    }
}

#if defined(__x86_64__)
__attribute__((target("avx2,fma,f16c,bmi2"))) static void paint_band_v3(const PaintBand *b) { paint_band_body(b); }
#endif
static void paint_band_any(const PaintBand *b) { paint_band_body(b); }

// ---- Frames -------------------------------------------------------------------------------------

// The most pixels of shadow a frame is painted with: a dialog's over a whole window takes longer
// than the card takes to be ready.
#define PAINT_SHADE 400000.0f

// Whether everything in the frame is painted here as the card draws it, and soon enough.
static bool paint_can(const Paint *p) {
    if (p->scale < 1.0f) return false;
    float shade = 0.0f;
    for (uint32_t i = 0; i < p->draw_n; i++) {
        const Draw *d = &p->draws[i];
        for (uint32_t j = d->first; j < d->first + d->count; j++) {
            if (d->kind == DRAW_QUADS) {
                const QuadInst *q = &p->quads[j];
                if (q->kind != 0u) return false;
                float sigma = (float)q->shadow[0];
                if (sigma <= 0.01f || (float)q->shadow[3] <= 0.001f) continue;
                float pad = sigma * 2.4f, w = q->rect[2] * p->scale, h = q->rect[3] * p->scale;
                float wide = fminf(w + 2.0f * pad * p->scale, (float)p->w), high = fminf(h + 2.0f * pad * p->scale, (float)p->h);
                // Under a fill that hides it a shadow is only worked out around the outside.
                shade += wide * high - ((float)q->fill[3] >= 1.0f ? fminf(w, wide) * fminf(h, high) : 0.0f);
                if (shade > PAINT_SHADE) return false;
            } else if (d->kind == DRAW_GLYPHS) {
                if (p->glyphs[j].clip_ix >> 30u == 3u && !p->color) return false;
            } else {
                return false;
            }
        }
    }
    return true;
}

#define PAINT_ROWS    32u
// A band keeps what it learns of the frame's inks on its stack: 16 of them, 6 KB each.
#define PAINT_STACK   (512u * 1024u)
#ifndef PAINT_THREADS
#define PAINT_THREADS 3u
#endif

// A frame being painted, which its helpers may outlive: on a busy computer one can wake after the
// last band is taken, and the frame doesn't wait for it.
typedef struct {
    Paint           p;
    uint32_t        bands;
    atomic_uint     next, done, refs;
    pthread_mutex_t mu;
    pthread_cond_t  all;
} PaintJob;

static void paint_let_go(PaintJob *job) {
    if (atomic_fetch_sub_explicit(&job->refs, 1u, memory_order_acq_rel) != 1u) return;
    pthread_cond_destroy(&job->all);
    pthread_mutex_destroy(&job->mu);
    free(job);
}

// Paints bands until none is left to take. The frame's memory is only touched under a band taken.
static void paint_bands(PaintJob *job) {
    void (*band)(const PaintBand *) = paint_band_any;
#if defined(__x86_64__)
    if (__builtin_cpu_supports("avx2") && __builtin_cpu_supports("fma") && __builtin_cpu_supports("f16c") && __builtin_cpu_supports("bmi2")) band = paint_band_v3;
#endif
    const Paint *p = &job->p;
    for (;;) {
        uint32_t i = atomic_fetch_add_explicit(&job->next, 1u, memory_order_relaxed);
        if (i >= job->bands) return;
        uint32_t y = i * PAINT_ROWS;
        PaintBand b = { p, y, y + PAINT_ROWS < p->h ? y + PAINT_ROWS : p->h };
        band(&b);
        if (atomic_fetch_add_explicit(&job->done, 1u, memory_order_acq_rel) + 1u == job->bands) {
            pthread_mutex_lock(&job->mu);
            pthread_cond_signal(&job->all);
            pthread_mutex_unlock(&job->mu);
        }
    }
}

// The threads that help with frames, from before the first until the card draws them. They have to be
// there before the card's driver is loaded: glibc starts no thread while it loads a library, and the
// first frame would wait for all of the driver.
typedef struct {
    pthread_mutex_t mu;
    pthread_cond_t  cv;
    pthread_t       threads[PAINT_THREADS - 1u];
    uint32_t        n;
    // The frame being painted, and how many there were.
    PaintJob       *job;
    uint32_t        frames;
    bool            ended;
} PaintCrew;

static void *paint_help(void *arg) {
    PaintCrew *c = arg;
    uint32_t seen = 0u;
    pthread_mutex_lock(&c->mu);
    for (;;) {
        while (!c->ended && (c->frames == seen || !c->job)) pthread_cond_wait(&c->cv, &c->mu);
        if (c->ended) break;
        seen = c->frames;
        PaintJob *job = c->job;
        atomic_fetch_add_explicit(&job->refs, 1u, memory_order_relaxed);
        pthread_mutex_unlock(&c->mu);
        paint_bands(job);
        paint_let_go(job);
        pthread_mutex_lock(&c->mu);
    }
    pthread_mutex_unlock(&c->mu);
    return NULL;
}

static void paint_crew_open(PaintCrew *c) {
    pthread_mutex_init(&c->mu, NULL);
    pthread_cond_init(&c->cv, NULL);
}

// Starts the threads, with the signals of the thread that calls.
static void paint_crew_start(PaintCrew *c) {
    pthread_attr_t attr;
    if (pthread_attr_init(&attr) != 0) return;
    (void)pthread_attr_setstacksize(&attr, PAINT_STACK);
    while (c->n < PAINT_THREADS - 1u && pthread_create(&c->threads[c->n], &attr, paint_help, c) == 0) c->n++;
    pthread_attr_destroy(&attr);
}

// Once nothing starts them any more, and no frame is being painted.
static void paint_crew_close(PaintCrew *c) {
    pthread_mutex_lock(&c->mu);
    c->ended = true;
    pthread_cond_broadcast(&c->cv);
    pthread_mutex_unlock(&c->mu);
    for (uint32_t i = 0; i < c->n; i++) pthread_join(c->threads[i], NULL);
    pthread_cond_destroy(&c->cv);
    pthread_mutex_destroy(&c->mu);
}

static void paint_give(PaintCrew *c, PaintJob *job) {
    pthread_mutex_lock(&c->mu);
    c->job = job;
    if (job) { c->frames++; pthread_cond_broadcast(&c->cv); }
    pthread_mutex_unlock(&c->mu);
}

// Paints the frame into p->px, with the crew's help if there is one. False when there's no memory for
// it.
static bool paint_frame(const Paint *p, PaintCrew *crew) {
    pthread_once(&g_paint_once, paint_init);
    PaintJob *job = calloc(1, sizeof(PaintJob));
    if (!job) return false;
    job->p = *p;
    job->bands = (p->h + PAINT_ROWS - 1u) / PAINT_ROWS;
    atomic_init(&job->refs, 1u);
    pthread_mutex_init(&job->mu, NULL);
    pthread_cond_init(&job->all, NULL);
    if (crew) paint_give(crew, job);
    paint_bands(job);
    pthread_mutex_lock(&job->mu);
    while (atomic_load_explicit(&job->done, memory_order_acquire) < job->bands) pthread_cond_wait(&job->all, &job->mu);
    pthread_mutex_unlock(&job->mu);
    if (crew) paint_give(crew, NULL);
    paint_let_go(job);
    return true;
}
