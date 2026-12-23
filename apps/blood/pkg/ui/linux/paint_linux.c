// The frames a window shows before its graphics card is ready, painted on the processor: what
// shaders.wgsl.inc draws, function for function, and blended as the card blends into an sRGB target,
// so that nothing on the screen changes when the card takes over. Included by wgpu_linux.c, which
// sorts and shapes a frame the same way for both.
//
// paint_can says whether a frame is all of what is painted here (plain rectangles with their
// corners, borders and shadows, and glyphs). Any other frame waits for the card: a second renderer
// that guesses would show as a flicker.

#include <pthread.h>

// A colour, premultiplied and linear, as the shaders write it.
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
    // What's behind everything, sRGB.
    uint8_t          backing[3];
    // Pixels as BGRA (0xAARRGGBB words), 'w' to a row.
    uint32_t        *px;
    uint32_t         w, h;
} Paint;

// ---- The sRGB target ----------------------------------------------------------------------------

// What a card does with a colour it blends into an 8-bit sRGB target isn't the sRGB formula to the
// last digit: colours reach it as half floats, rounded toward zero, and it goes over to each next
// byte at a half float near the exact place. These are the places, as the bits of half floats,
// measured on an AMD card (RADV, Strix Halo); another maker's may be a step of one byte away here
// and there, which nobody sees.
static const uint16_t PAINT_STEPS[255] = {
#include "paint_steps.inc"
};

static struct {
    // Half floats from 0 to 1, by their bits: the byte each is stored as.
    uint8_t enc[0x3C01];
    // Each byte's light, as the card reads it back from what it drew, rounded to a half float, and
    // as it reads it from a texture, rounded to eight digits (measured on the same card).
    float   dec[256], light[256];
} g_paint;
static pthread_once_t g_paint_once = PTHREAD_ONCE_INIT;

static void paint_init(void) {
    uint32_t bits = 0u;
    for (uint32_t b = 1u; b < 256u; b++) {
        for (; bits < PAINT_STEPS[b - 1u]; bits++) g_paint.enc[bits] = (uint8_t)(b - 1u);
    }
    for (; bits <= 0x3C00u; bits++) g_paint.enc[bits] = 255u;
    for (uint32_t b = 0u; b < 256u; b++) {
        double s = (double)b / 255.0;
        // Rounded to eleven digits: none of these is small enough to be a subnormal half.
        double v = s <= 0.04045 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4);
        int e = 0;
        double m = frexp(v, &e);
        g_paint.light[b] = (float)ldexp(nearbyint(m * 256.0) / 256.0, e);
        g_paint.dec[b] = (float)ldexp(nearbyint(m * 2048.0) / 2048.0, e);
    }
}

#define PAINT_IN static inline __attribute__((always_inline))

PAINT_IN uint32_t paint_bits(float v) {
    uint32_t b;
    memcpy(&b, &v, sizeof(b));
    return b;
}

// The byte a channel of light is stored as.
PAINT_IN uint32_t paint_enc(float v) {
    if (!(v > 0.0f)) return 0u;
    if (v >= 1.0f) return 255u;
    // A half float's bits, rounded toward zero. One under 2^-14 is well short of the first step.
    int32_t h = (int32_t)(paint_bits(v) >> 13u) - (112 << 10);
    return h > 0 ? g_paint.enc[h] : 0u;
}

// A colour as it leaves a shader: half floats, rounded toward zero.
PAINT_IN float paint_half(float v) {
    if (!(v > 0.0f)) return 0.0f;
    uint32_t b = paint_bits(v);
    if (v < 6.103515625e-5f) {
        // A subnormal half, a multiple of 2^-24.
        return (float)(int32_t)(v * 16777216.0f) * 5.9604644775390625e-8f;
    }
    b &= ~0x1FFFu;
    float out;
    memcpy(&out, &b, sizeof(out));
    return out;
}

PAINT_IN PaintInk paint_out(PaintInk c) {
    return (PaintInk){ paint_half(c[0]), paint_half(c[1]), paint_half(c[2]), paint_half(c[3]) };
}

PAINT_IN uint32_t paint_solid(PaintInk c) {
    return 0xFF000000u | paint_enc(c[0]) << 16u | paint_enc(c[1]) << 8u | paint_enc(c[2]);
}

// 'c' (from paint_out) over a pixel. The window is opaque from its backing up, so a pixel's own
// alpha is always one.
PAINT_IN uint32_t paint_over(PaintInk c, uint32_t dst) {
    float k = 1.0f - c[3];
    return 0xFF000000u
        | paint_enc(__builtin_fmaf(g_paint.dec[dst >> 16u & 255u], k, c[0])) << 16u
        | paint_enc(__builtin_fmaf(g_paint.dec[dst >> 8u & 255u], k, c[1])) << 8u
        | paint_enc(__builtin_fmaf(g_paint.dec[dst & 255u], k, c[2]));
}

PAINT_IN PaintInk paint_ink(blood_f16x4 v) {
    return (PaintInk){ (float)v[0], (float)v[1], (float)v[2], (float)v[3] };
}

// ---- shaders.wgsl.inc ---------------------------------------------------------------------------

// As cards work them out, in single floats all the way: near a step it's their rounding that counts.
PAINT_IN float paint_pow(float x, float y) { return exp2f(y * log2f(x)); }
PAINT_IN float paint_exp(float x) { return exp2f(x * 1.44269504f); }
PAINT_IN float paint_div(float a, float b) { return a * (1.0f / b); }

PAINT_IN float paint_clamp(float v, float lo, float hi) { return fminf(fmaxf(v, lo), hi); }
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
    if (fmaxf(fmaxf(tl, tr), fmaxf(br, bl)) <= 0.01f) return 1.0f;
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
    float t = 1.0f / (1.0f + 0.3275911f * a);
    float y = 1.0f - (((((1.061405429f * t - 1.453152027f) * t) + 1.421413741f) * t - 0.284496736f) * t + 0.254829592f) * t * paint_exp(-a * a);
    return x < 0.0f ? -y : (x > 0.0f ? y : 0.0f);
}

PAINT_IN float paint_shadow_box(float px, float py, float hx, float hy, float r, float sigma, bool sharp) {
    float s = fmaxf(sigma * 0.5f, 0.5f);
    float inv_s = 1.0f / (1.41421356f * s);
    float qax = fabsf(px), qay = fabsf(py);
    if (sharp) {
        float gx = 0.5f * (paint_erf((hx - qax) * inv_s) + paint_erf((hx + qax) * inv_s));
        float gy = 0.5f * (paint_erf((hy - qay) * inv_s) + paint_erf((hy + qay) * inv_s));
        return paint_clamp(gx * gy, 0.0f, 1.0f);
    }
    float rad = paint_clamp(r, 0.0f, fminf(hx, hy));
    float qx = qax - (hx - rad), qy = qay - (hy - rad);
    float d = paint_length(fmaxf(qx, 0.0f), fmaxf(qy, 0.0f)) + fminf(fmaxf(qx, qy), 0.0f) - rad;
    float base = 0.5f * (1.0f - paint_erf(d * inv_s));
    float delta = paint_div(3.0f * s * s, 2.0f * fmaxf(rad, 1e-3f));
    float arc = 0.6666667f * base + 0.3333333f * (0.5f * (1.0f - paint_erf((d + delta) * inv_s)));
    float corner_w = 0.0f;
    if (qx > 0.0f && qy > 0.0f) corner_w = 1.0f;
    else if (qy > 0.0f) corner_w = paint_clamp(0.5f + qx * (0.5f / s), 0.0f, 1.0f);
    else if (qx > 0.0f) corner_w = paint_clamp(0.5f + qy * (0.5f / s), 0.0f, 1.0f);
    return paint_clamp(paint_mix(base, arc, corner_w), 0.0f, 1.0f);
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

PAINT_IN float paint_shadow_corner(float px, float py, PaintInk r, float sigma) {
    float s = fmaxf(sigma * 0.5f, 0.5f);
    float tx = paint_smoothstep(-s, s, px), ty = paint_smoothstep(-s, s, py);
    float top = paint_mix(fmaxf(r[0], 0.0f), fmaxf(r[1], 0.0f), tx);
    float bot = paint_mix(fmaxf(r[3], 0.0f), fmaxf(r[2], 0.0f), tx);
    return paint_mix(top, bot, ty);
}

PAINT_IN float paint_fract(float v) { return v - floorf(v); }

// 'x' and 'y' are the pixel's centre, in pixels.
PAINT_IN PaintInk paint_dither(float x, float y, PaintInk c) {
    float n = paint_fract(52.9829189f * paint_fract(__builtin_fmaf(y, 0.00583715f, x * 0.06711056f)));
    float d = paint_div(n - 0.5f, 255.0f);
    float a = fmaxf(c[3], 1e-6f);
    for (int i = 0; i < 3; i++) {
        float slope = paint_clamp(2.27488f * paint_pow(fmaxf(paint_div(c[i], a), 0.0031308f), 7.0f / 12.0f), 1.0f / 12.92f, 1.0f);
        c[i] = fmaxf(__builtin_fmaf(d * slope, c[3], c[i]), 0.0f);
    }
    return c;
}

// A plain quad, with what its fragments share worked out once.
typedef struct {
    const ClipRect *clip;
    PaintInk fill, ink, r4;
    float    cx, cy, hx, hy;
    float    aa, max_rad, bw;
    float    sh_sigma, sh_y, sh_a;
    bool     squircle, bordered, shadowed;
} PaintQuad;

// quad_fs for kind 0 at the pixel whose centre is (x, y) points and (fx, fy) pixels. False where it
// draws nothing. 'clip_cov' is the clip's coverage there.
PAINT_IN bool paint_quad_at(const PaintQuad *q, float x, float y, float fx, float fy, float clip_cov, PaintInk *out) {
    float px = x - q->cx, py = y - q->cy;
    float d = paint_sdf_rrect(px, py, q->hx, q->hy, paint_corner(px, py, q->r4), q->squircle);
    float fill_cov;
    if (q->max_rad <= 0.01f) {
        float q0x = px - 0.002f, q0y = py - 0.002f;
        fill_cov = q0x >= -q->hx && q0y >= -q->hy && q0x < q->hx && q0y < q->hy ? 1.0f : 0.0f;
    } else {
        fill_cov = paint_clamp(0.5f - paint_div(d, 2.0f * q->aa), 0.0f, 1.0f);
    }
    PaintInk col = { 0 };
    if (q->shadowed) {
        float sy = py - q->sh_y;
        col[3] = paint_shadow_box(px, sy, q->hx, q->hy, paint_shadow_corner(px, sy, q->r4, q->sh_sigma), q->sh_sigma, q->max_rad <= 0.01f) * q->sh_a;
    }
    PaintInk bc = { 0 };
    if (q->bordered) {
        float inner = paint_clamp(0.5f - paint_div(d + q->bw, 2.0f * q->aa), 0.0f, 1.0f);
        bc = q->ink * paint_clamp(fill_cov - inner, 0.0f, 1.0f);
    }
    PaintInk quad = bc + q->fill * fmaxf(fill_cov - bc[3], 0.0f);
    col = quad + col * (1.0f - paint_clamp(quad[3], 0.0f, 1.0f));
    col = col * clip_cov;
    if (col[3] <= 0.0005f) return false;
    if (q->shadowed && quad[3] < 1.0f) col = paint_dither(fx, fy, col);
    *out = paint_out(col);
    return true;
}

PAINT_IN float paint_srgb_encode(float l) {
    return l <= 0.0031308f ? l * 12.92f : 1.055f * paint_pow(fmaxf(l, 0.0031308f), 1.0f / 2.4f) - 0.055f;
}
PAINT_IN float paint_srgb_decode(float c) {
    return c <= 0.04045f ? paint_div(c, 12.92f) : paint_pow(paint_div(fmaxf(c + 0.055f, 0.09545f), 1.055f), 2.4f);
}
PAINT_IN float paint_srgb_cov(float a, float ink_lin, float ink_srgb, float bg_srgb) {
    float bg_lin = paint_srgb_decode(bg_srgb);
    float denom = ink_lin - bg_lin;
    if (fabsf(denom) < 0.02f) return a;
    return paint_clamp(paint_div(paint_srgb_decode(paint_mix(bg_srgb, ink_srgb, a)) - bg_lin, denom), 0.0f, 1.0f);
}
PAINT_IN float paint_text_coverage(float cov, float luminance, uint32_t pol) {
    float a = paint_clamp(cov, 0.0f, 1.0f);
    if (a >= 1.0f) return 1.0f;
    float ink_lin = paint_clamp(luminance, 0.0f, 1.0f);
    float ink_srgb = paint_srgb_encode(ink_lin);
    if (pol == 1u) return paint_srgb_cov(a, ink_lin, ink_srgb, 0.94f);
    if (pol == 2u) return paint_srgb_cov(a, ink_lin, ink_srgb, 0.06f);
    float t = paint_smoothstep(0.35f, 0.65f, ink_srgb);
    return paint_mix(paint_srgb_cov(a, ink_lin, ink_srgb, 0.94f), paint_srgb_cov(a, ink_lin, ink_srgb, 0.06f), t);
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

// The point at the centre of pixel 'i' of a row or a column: point_at in the shaders. 'inv' is a
// pixel in points.
PAINT_IN float paint_at(int32_t i, float inv) { return ((float)i + 0.5f) * inv; }

// The pixels whose centres are in [lo, hi] points, kept inside [*x0, *x1).
PAINT_IN void paint_between(float lo, float hi, float scale, int32_t *x0, int32_t *x1) {
    float a = ceilf(lo * scale - 0.5f), b = floorf(hi * scale - 0.5f) + 1.0f, inv = 1.0f / scale;
    // A centre that's on the edge, or as good as, is where the shaders find it.
    if ((a - 0.5f) * inv >= lo) a -= 1.0f;
    else if ((a + 0.5f) * inv < lo) a += 1.0f;
    if ((b + 0.5f) * inv <= hi) b += 1.0f;
    else if ((b - 0.5f) * inv > hi) b -= 1.0f;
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
    float scale = p->scale, inv = 1.0f / scale;
    PaintInk sh = paint_ink(qi->shadow);
    PaintQuad q = {
        .fill = paint_ink(qi->fill), .ink = paint_ink(qi->second_ink), .r4 = paint_ink(qi->radii),
        .hx = qi->rect[2] * 0.5f, .hy = qi->rect[3] * 0.5f,
        .aa = 0.5f / fmaxf(scale, 1.0f), .bw = (float)qi->border[0],
        .sh_sigma = sh[0], .sh_y = sh[1], .sh_a = sh[3],
        .squircle = (qi->flags & 1u) != 0u,
    };
    q.cx = qi->rect[0] + q.hx;
    q.cy = qi->rect[1] + q.hy;
    q.max_rad = fmaxf(fmaxf(q.r4[0], q.r4[1]), fmaxf(q.r4[2], q.r4[3]));
    q.bordered = q.bw > 0.01f && q.ink[3] > 0.001f;
    q.shadowed = q.sh_sigma > 0.01f && q.sh_a > 0.001f;

    // The pixels that can be reached: the quad with its shadow or a feather, inside its clip.
    float pad = q.shadowed ? q.sh_sigma * 2.4f + fabsf(q.sh_y) + 2.0f : 1.5f;
    int32_t x0 = 0, x1 = (int32_t)p->w, y0 = (int32_t)b->y0, y1 = (int32_t)b->y1;
    float left = qi->rect[0] - pad, top = qi->rect[1] - pad;
    float right = qi->rect[0] + qi->rect[2] + pad, bottom = qi->rect[1] + qi->rect[3] + pad;
    paint_between(top, bottom, scale, &y0, &y1);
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
        paint_between(clip->rect[1], clip->rect[1] + clip->rect[3], scale, &y0, &y1);
        paint_between(clip->rect[0], clip->rect[0] + clip->rect[2], scale, &x0, &x1);
    }
    paint_between(left, right, scale, &x0, &x1);
    if (x0 >= x1 || y0 >= y1) return;

    // How far from the clip's sides its corners reach.
    float clip_r = plain ? 0.0f : fmaxf(fmaxf(clip->radii[0], clip->radii[1]), fmaxf(clip->radii[2], clip->radii[3]));
    // Inside the quad by this much there's only its fill: no border, no softened edge.
    float edge = (q.bordered ? q.bw : 0.0f) + 1.5f * inv;
    PaintInk fill = paint_out(q.fill);
    bool fills = q.fill[3] > 0.0005f;
    // Behind a fill that lets it through, the shadow is different at every pixel.
    bool even = !q.shadowed || q.fill[3] >= 1.0f;

    for (int32_t y = y0; y < y1; y++) {
        uint32_t *row = p->px + (size_t)y * p->w;
        float cy = paint_at(y, inv);
        float in_y = q.hy - fabsf(cy - q.cy);
        // Where the row is one colour.
        int32_t c0 = x0, c1 = x1;
        PaintInk mid = fill;
        bool draws = fills;
        if (!even) {
            c1 = c0;
        } else if (q.max_rad <= 0.01f && !q.bordered) {
            // A sharp quad's edge is hard, and the row is all of it or none.
            float qy = cy - q.cy - 0.002f;
            if (!(qy >= -q.hy && qy < q.hy)) {
                if (!q.shadowed) continue;
                c1 = c0;
            } else {
                paint_between(q.cx - q.hx + 1.5f * inv, q.cx + q.hx - 1.5f * inv, scale, &c0, &c1);
            }
        } else if (in_y >= edge) {
            float in_x = fmaxf(edge, in_y < q.max_rad + inv ? q.max_rad + inv : 0.0f);
            paint_between(q.cx - q.hx + in_x, q.cx + q.hx - in_x, scale, &c0, &c1);
        } else if (!q.shadowed) {
            // Along the top and bottom, between the corners, only the row matters.
            float in_x = fmaxf(edge, q.max_rad + inv);
            paint_between(q.cx - q.hx + in_x, q.cx + q.hx - in_x, scale, &c0, &c1);
            if (c0 < c1) draws = paint_quad_at(&q, paint_at(c0, inv), cy, 0.0f, 0.0f, 1.0f, &mid);
        } else {
            c1 = c0;
        }
        if (!plain) {
            float in_clip = fminf(cy - clip->rect[1], clip->rect[1] + clip->rect[3] - cy);
            if (in_clip < 1.5f * inv) {
                c1 = c0;
            } else {
                float in_x = fmaxf(1.5f * inv, in_clip < clip_r + inv ? clip_r + inv : 0.0f);
                paint_between(clip->rect[0] + in_x, clip->rect[0] + clip->rect[2] - in_x, scale, &c0, &c1);
            }
        }
        if (c0 >= c1) c0 = c1 = x1;
        for (int32_t x = x0; x < x1; x++) {
            if (x == c0) {
                if (draws) paint_run(row + c0, (uint32_t)(c1 - c0), mid);
                x = c1;
                if (x >= x1) break;
            }
            float cx = paint_at(x, inv);
            float cov = plain ? 1.0f : paint_clip_coverage(clip, cx, cy, q.aa);
            if (cov <= 0.0005f) continue;
            PaintInk c;
            if (paint_quad_at(&q, cx, cy, (float)x + 0.5f, (float)y + 0.5f, cov, &c)) row[x] = c[3] >= 1.0f ? paint_solid(c) : paint_over(c, row[x]);
        }
    }
}

// What each coverage of a run's ink comes to, worked out when it's first met: the colour that
// leaves the shader, and the pixel it makes over the last background seen.
typedef struct {
    uint64_t color;
    uint32_t pol;
    bool     used;
    PaintInk lin;
    float    luminance;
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
    t->lin = paint_ink(g->color);
    float a = fmaxf(t->lin[3], 1e-6f);
    t->luminance = paint_clamp(t->lin[0] / a * 0.2126f + t->lin[1] / a * 0.7152f + t->lin[2] / a * 0.0722f, 0.0f, 1.0f);
    return t;
}

PAINT_IN PaintInk paint_tone_ink(PaintTone *t, float cov, float scale) {
    PaintInk none = { 0 };
    if (cov <= 0.002f) return none;
    float boosted = paint_text_coverage(cov, t->luminance, t->pol) * scale;
    return boosted <= 0.002f ? none : paint_out(t->lin * boosted);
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
    float inv = 1.0f / fmaxf(p->scale, 1e-4f), aa = 0.5f / fmaxf(p->scale, 1.0f);
    uint32_t slot = g->clip_ix & 0xFFFFu, feather = (g->clip_ix >> 16u) & 0x3FFFu;
    const ClipRect *clip = slot < p->clip_n ? &p->clips[slot] : NULL;
    bool soft = false;
    if (clip) {
        if (!paint_clip_none(clip)) {
            if (!(clip->rect[2] > 0.0f && clip->rect[3] > 0.0f && clip->rect[2] < 1e9f && clip->rect[3] < 1e9f)) return;
            paint_between(clip->rect[0], clip->rect[0] + clip->rect[2], p->scale, &x0, &x1);
            paint_between(clip->rect[1], clip->rect[1] + clip->rect[3], p->scale, &y0, &y1);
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
            float cy = paint_at(y, inv);
            for (int32_t x = x0; x < x1; x++) {
                int32_t i = x - gx, j = y - gy;
                float c = 0.0f;
                PaintInk ink = { 0 };
                if (own) {
                    // It takes only the run's alpha, and the nearest texel when it moves.
                    float u = (float)i + 0.5f - fx, v = (float)j + 0.5f - fy;
                    if (u < 0.0f || v < 0.0f || u > (float)iw || v > (float)ih) continue;
                    const uint8_t *at = p->color + ((size_t)(ty + (int32_t)v) * UI_COLOR_ATLAS_DIM + (size_t)(tx + (int32_t)u)) * 4u;
                    // Colour is kept in finer steps near none than alpha: there can be some without it.
                    if ((at[0] | at[1] | at[2] | at[3]) == 0u) continue;
                    ink = (PaintInk){ g_paint.light[at[0]], g_paint.light[at[1]], g_paint.light[at[2]], (float)at[3] / 255.0f };
                } else {
                    const uint8_t *at = p->atlas + (size_t)(ty + j) * UI_ATLAS_DIM + tx + i;
                    c = moves ? paint_moved(at, i, j, iw, ih, fx, fy) : (float)at[0] / 255.0f;
                    if (c <= 0.002f) continue;
                }
                float cc = 1.0f;
                if (soft) {
                    cc = paint_clip_coverage(clip, paint_at(x, inv), cy, aa);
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
