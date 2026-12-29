// Owned WGSL shaders for ui on Linux (libs/ui/linux/shaders.wgsl.inc), the port of mac/shaders.metal.inc:
// - Instanced 80-byte QuadInst: continuous squircle corners, crisp 1px borders,
//   Wallace analytical Gaussian box shadows (polynomial erf), rounded clip, Jimenez dither.
// - Instanced 32-byte GlyphInst: FreeType R8 4-subpixel-bin atlas.
// - Instanced 64-byte StrokeInst: quadratic Bezier and circle-arc distance fields, an arc-length
//   window with a feathered tail, dashes, and round caps, so a canvas line is one instance.
// - Instanced 64-byte ImageInst: an uploaded RGBA8 texture stretched over a rect, clipped and tinted.
// The structs below are mac/ui_types.h (derived from libs/ui/gpu_abi.blood) byte for byte, with
// each f16x4 read as two u32 halves and each f16x2 as one u32, since storage buffers here carry no
// f16. Colours arrive linear and premultiplied. They're mixed as the bytes on the screen are, encoded,
// as Rune, Skia and browsers mix them: `shown` encodes one, and the target is a plain 8-bit one.

// A "part" line starts what one pipeline needs besides everything above the first such line:
// wgpu_linux.c hands the card only the parts it draws with.

struct QuadInst {
    rect: vec4<f32>,
    clip: vec4<f32>,
    kind: u32,
    flags: u32,
    radii: vec2<u32>,
    border: vec2<u32>,
    fill: vec2<u32>,
    second_ink: vec2<u32>,
    shadow: vec2<u32>,
}

struct TriInst {
    a: vec2<f32>,
    b: vec2<f32>,
    c: vec2<f32>,
    ink_a: vec2<u32>,
    ink_b: vec2<u32>,
    ink_c: vec2<u32>,
    info: vec4<u32>,
}

struct GlyphInst {
    pos: vec2<f32>,
    color: vec2<u32>,
    size: u32,
    uv_pos: u32,
    uv_size: u32,
    clip_ix: u32,
}

// meta in ui_types.h; meta is a reserved word in WGSL.
struct StrokeInst {
    ctrl: vec4<f32>,
    end_w: vec4<f32>,
    arc: vec2<u32>,
    ink: vec2<u32>,
    info: vec4<u32>,
}

struct ImageInst {
    rect: vec4<f32>,
    clip: vec4<f32>,
    uv: vec4<f32>,
    tint: vec2<u32>,
    image: u32,
    flags: u32,
}

struct FrameUniforms {
    viewport_pt: vec2<f32>,
    scale: f32,
    frame_ix: u32,
}

struct Uniforms {
    frame: FrameUniforms,
    // Points per pixel, worked out once: each card divides its own way, and a pixel on an edge would
    // be in on one and out on another.
    inv_scale: f32,
}

struct ClipRect {
    rect: vec4<f32>,
    radii: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var<storage, read> quads: array<QuadInst>;
@group(0) @binding(2) var<storage, read> glyphs: array<GlyphInst>;
@group(0) @binding(3) var<storage, read> clips: array<ClipRect>;
@group(0) @binding(4) var<storage, read> strokes: array<StrokeInst>;
@group(0) @binding(5) var<storage, read> images: array<ImageInst>;
@group(0) @binding(6) var atlas: texture_2d<f32>;
@group(0) @binding(7) var atlas_samp: sampler;
@group(0) @binding(9) var color_atlas: texture_2d<f32>;
@group(0) @binding(10) var<uniform> target_px: vec2<f32>;
@group(1) @binding(0) var image_tex: texture_2d<f32>;
@group(1) @binding(1) var image_samp: sampler;

fn f16x4(v: vec2<u32>) -> vec4<f32> {
    return vec4<f32>(unpack2x16float(v.x), unpack2x16float(v.y));
}

fn to_ndc(pt: vec2<f32>) -> vec4<f32> {
    let vp = max(u.frame.viewport_pt, vec2<f32>(1.0));
    return vec4<f32>((pt.x / vp.x) * 2.0 - 1.0, 1.0 - (pt.y / vp.y) * 2.0, 0.0, 1.0);
}

// The point at a pixel's centre, recovered from the rasterized fragment position. A varying would
// be off by however far the card moved the corners to its own grid, and rounded its own way: too
// little to see, but enough to dither a pixel or not, and paint_linux.c, which draws the same,
// could follow no card in it. When the target's pixels are not exactly the viewport's points at
// this scale, map through both.
fn frag_pt(pos: vec2<f32>) -> vec2<f32> {
    let s = max(u.frame.scale, 1e-4);
    let vp = max(u.frame.viewport_pt, vec2<f32>(1.0));
    let px = max(target_px, vec2<f32>(1.0));
    return select((pos * vp) / px, pos / s, px == vp * s);
}

// Per-instance scissor clip in points: all-zero is none, and one with no area hides the instance.
// Direct half-open corner bounds [x0, x1) x [y0, y1) for sharp axis-aligned quads,
// avoiding center +/- half_sz rounding drift and 1px overlap or gap seams.
fn sharp_fill_cov(r: vec4<f32>, pt: vec2<f32>) -> f32 {
    let inside = pt.x >= r.x && pt.x < r.x + r.z && pt.y >= r.y && pt.y < r.y + r.w;
    return select(0.0, 1.0, inside);
}

fn clipped(c: vec4<f32>, pt: vec2<f32>) -> bool {
    if (all(c == vec4<f32>(0.0))) { return false; }
    return !(c.z > 0.0) || !(c.w > 0.0) ||
        pt.x < c.x || pt.x >= c.x + c.z || pt.y < c.y || pt.y >= c.y + c.w;
}

// Exact 4-corner CSG intersection clip coverage in [0, 1].
// All-zero rect is unclipped (1.0); max(radii) <= 0.01 keeps the exact AABB fast path (0 or 1).
// Inherited radii are never shrunk to the sub-rect, avoiding bleed on short lines/nested clips
// and eliminating midline discontinuities when r_i > min(w, h) * 0.5.
fn clip_coverage(cr: ClipRect, pt: vec2<f32>, aa: f32) -> f32 {
    let c = cr.rect;
    if (all(c == vec4<f32>(0.0))) { return 1.0; }
    let x0 = c.x;
    let y0 = c.y;
    let x1 = c.x + c.z;
    let y1 = c.y + c.w;
    if (!(c.z > 0.0 && c.w > 0.0 && c.z < 1e9 && c.w < 1e9) ||
        !(pt.x >= x0 && pt.x <= x1 && pt.y >= y0 && pt.y <= y1)) {
        return 0.0;
    }
    let tl = select(0.0, cr.radii.x, cr.radii.x > 0.01 && cr.radii.x < 1e9);
    let tr = select(0.0, cr.radii.y, cr.radii.y > 0.01 && cr.radii.y < 1e9);
    let br = select(0.0, cr.radii.z, cr.radii.z > 0.01 && cr.radii.z < 1e9);
    let bl = select(0.0, cr.radii.w, cr.radii.w > 0.01 && cr.radii.w < 1e9);
    let max_r = max(max(tl, tr), max(br, bl));
    if (max_r <= 0.01) { return select(0.0, 1.0, pt.x < x1 && pt.y < y1); }
    let qbox = vec2<f32>(max(x0 - pt.x, pt.x - x1), max(y0 - pt.y, pt.y - y1));
    var d = length(max(qbox, vec2<f32>(0.0))) + min(max(qbox.x, qbox.y), 0.0);
    if (tl > 0.0 && pt.x < x0 + tl && pt.y < y0 + tl) { d = max(d, length(pt - vec2<f32>(x0 + tl, y0 + tl)) - tl); }
    if (tr > 0.0 && pt.x > x1 - tr && pt.y < y0 + tr) { d = max(d, length(pt - vec2<f32>(x1 - tr, y0 + tr)) - tr); }
    if (br > 0.0 && pt.x > x1 - br && pt.y > y1 - br) { d = max(d, length(pt - vec2<f32>(x1 - br, y1 - br)) - br); }
    if (bl > 0.0 && pt.x < x0 + bl && pt.y > y1 - bl) { d = max(d, length(pt - vec2<f32>(x0 + bl, y1 - bl)) - bl); }
    return clamp(0.5 - d / (2.0 * aa), 0.0, 1.0);
}

// Corner vid of the two triangles (0,0) (1,0) (0,1) and (1,0) (1,1) (0,1) covering a unit square.
fn unit_quad(vid: u32) -> vec2<f32> {
    return vec2<f32>(f32((0x1Au >> vid) & 1u), f32((0x34u >> vid) & 1u));
}

// Jimenez interleaved gradient noise (sub-LSB triangular dither against 8-bit banding).
fn ign_dither(pixel_pos: vec2<f32>) -> f32 {
    let n = fract(52.9829189 * fract(dot(pixel_pos, vec2<f32>(0.06711056, 0.00583715))));
    return (n - 0.5) / 255.0;
}

fn dithered(pixel_pos: vec2<f32>, premul: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(max(premul.rgb + ign_dither(pixel_pos) * premul.a, vec3<f32>(0.0)), premul.a);
}

fn encoded(l: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(l, vec3<f32>(0.0031308)), vec3<f32>(1.0 / 2.4)) - 0.055, l * 12.92, l <= vec3<f32>(0.0031308));
}

// A premultiplied linear colour as it's mixed: sRGB, premultiplied.
fn shown(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) { return vec4<f32>(0.0, 0.0, 0.0, c.a); }
    return vec4<f32>(encoded(clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0))) * c.a, c.a);
}

// A colour in whole steps of the target, so that every card stores the same.
fn stepped(c: vec4<f32>) -> vec4<f32> {
    return round(clamp(c, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0) / 255.0;
}

// part: quad
fn erf2(x: vec2<f32>) -> vec2<f32> {
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    r = r * r;
    return sign(x) * (1.0 - 1.0 / (r * r));
}

// How much of a row `y` from the middle of a rounded box a blur of `sigma` leaves at `x`.
fn shadow_row(x: f32, y: f32, sigma: f32, radii: vec4<f32>, half_size: vec2<f32>) -> f32 {
    let corner = select(radii.xy, radii.wz, y > 0.0);
    let delta = min(vec2<f32>(half_size.y) - corner - vec2<f32>(abs(y)), vec2<f32>(0.0));
    let curved = vec2<f32>(half_size.x) - corner + sqrt(max(vec2<f32>(0.0), corner * corner - delta * delta));
    let e = 0.5 + 0.5 * erf2((x + vec2<f32>(-curved.y, curved.x)) * (0.70710678 / sigma));
    return e.y - e.x;
}

// Evan Wallace's rounded box shadow, as Rune draws it: exact across, four samples down. In pixels.
fn shadow_box(p: vec2<f32>, half_size: vec2<f32>, sigma: f32, radii: vec4<f32>) -> f32 {
    let corner = max(max(radii.x, radii.y), max(radii.z, radii.w));
    // What the four samples come to where each row is covered whole.
    if (abs(p.x) <= half_size.x - 6.0 * sigma && abs(p.y) <= half_size.y - corner - 6.0 * sigma) { return 0.99863125; }
    let lo = p.y - half_size.y;
    let hi = p.y + half_size.y;
    let start = clamp(-3.0 * sigma, lo, hi);
    let step = (clamp(3.0 * sigma, lo, hi) - start) * 0.25;
    var sum = 0.0;
    for (var i = 0; i < 4; i = i + 1) {
        let y = start + step * (f32(i) + 0.5);
        sum = sum + shadow_row(p.x, p.y - y, sigma, radii, half_size) * exp(-(y * y) / (2.0 * sigma * sigma)) * step;
    }
    return sum * (0.39894228 / sigma);
}

// Continuous Apple-style squircle SDF: gentle p=2.7 superellipse for cards/panes, blending
// smoothly to a true circular arc (p=2.0) by rad >= 0.95 * min_half so pills/switches stay round.
fn sdf_rrect(p: vec2<f32>, half_size: vec2<f32>, r: f32, squircle: bool) -> f32 {
    let min_half = min(half_size.x, half_size.y);
    let rad = min(r, min_half);
    let q = abs(p) - (half_size - vec2<f32>(rad));
    let qp = max(q, vec2<f32>(0.0));
    var outer: f32;
    if (squircle && rad > 1.5 && rad < min_half * 0.95 && qp.x > 0.0 && qp.y > 0.0) {
        let ratio = rad / max(min_half, 1e-4);
        let exp_p = mix(2.7, 2.0, smoothstep(0.55, 0.95, ratio));
        let n = qp / rad;
        outer = pow(pow(n.x, exp_p) + pow(n.y, exp_p), 1.0 / exp_p) * rad;
    } else {
        outer = length(qp);
    }
    return outer + min(max(q.x, q.y), 0.0) - rad;
}

// Selects the quadrant corner radius for p from (TL, TR, BR, BL) = (x, y, z, w).
fn quad_corner_radius(p: vec2<f32>, r: vec4<f32>) -> f32 {
    let pair = select(r.xw, r.yz, p.x > 0.0);
    return max(select(pair.x, pair.y, p.y > 0.0), 0.0);
}

struct QuadVOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) iid: u32,
    // The fill and the second ink, as `shown` has them.
    @location(1) @interpolate(flat) fill: vec4<f32>,
    @location(2) @interpolate(flat) ink: vec4<f32>,
    // A plain rectangle's left, top, right and bottom, in pixels.
    @location(3) @interpolate(flat) box: vec4<f32>,
}

// Edges come on whole pixels, or between them while they move: `routing/grid.blood` sees to it.
// What's lost on the way from points and back mustn't show as a seam.
fn steady(v: vec2<f32>) -> vec2<f32> { return round(v * 64.0) / 64.0; }

@vertex
fn quad_vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> QuadVOut {
    let q = quads[iid];
    let sh = f16x4(q.shadow);
    // Only a plain rect casts a shadow: a glass quad keeps its rim light in the shadow lanes.
    let pad = select(1.5, sh.x * 2.4 + abs(sh.y) + 2.0, q.kind == 0u && sh.x > 0.01 && sh.w > 0.001);
    let lo = q.rect.xy - vec2<f32>(pad);
    let hi = q.rect.xy + q.rect.zw + vec2<f32>(pad);
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(lo.x, lo.y), vec2<f32>(hi.x, lo.y), vec2<f32>(lo.x, hi.y),
        vec2<f32>(hi.x, lo.y), vec2<f32>(hi.x, hi.y), vec2<f32>(lo.x, hi.y),
    );
    var out: QuadVOut;
    out.pos = to_ndc(corners[vid]);
    out.iid = iid;
    out.fill = shown(f16x4(q.fill));
    out.ink = shown(f16x4(q.second_ink));
    let px_pt = target_px / max(u.frame.viewport_pt, vec2<f32>(1.0));
    out.box = vec4<f32>(steady(q.rect.xy * px_pt), steady((q.rect.xy + q.rect.zw) * px_pt));
    return out;
}

// A plain rectangle with its corners, border and shadow, worked out in pixels as Rune does.
fn plain_quad(q: QuadInst, box: vec4<f32>, px: vec2<f32>, fill: vec4<f32>, ink: vec4<f32>) -> vec4<f32> {
    let half_sz = (box.zw - box.xy) * 0.5;
    let p = px - (box.xy + box.zw) * 0.5;
    let r4 = max(f16x4(q.radii), vec4<f32>(0.0)) * u.frame.scale;
    let rounded = any(r4 > vec4<f32>(0.01));
    let d = sdf_rrect(p, half_sz, quad_corner_radius(p, r4), (q.flags & 1u) != 0u);
    let cov = clamp(0.5 - d, 0.0, 1.0);
    var col: vec4<f32>;
    let bw0 = f16x4(q.border).x;
    if (bw0 != 0.0 && ink.a > 0.0) {
        // The fill runs under the border to the outer edge. An opaque border all round a rounded box
        // pulls the fill in by half its width, so that none shows outside it.
        // A ring round the outside of a box, below zero, is as thick as it says.
        let bw = select(-bw0 * u.frame.scale, max(floor(bw0 * u.frame.scale + 0.015625), 1.0), bw0 > 0.0);
        let ring = max(cov - clamp(0.5 - (d + bw), 0.0, 1.0), 0.0);
        let under = clamp(0.5 - (d + select(0.0, bw * 0.5, rounded && ink.a > 0.999)), 0.0, 1.0);
        col = ink * ring + fill * (under * (1.0 - ink.a * ring));
    } else {
        col = fill * cov;
    }
    let shadow = f16x4(q.shadow);
    // It falls only around a box that lets light through, as one that fades does.
    let hid = select(col.a, cov, fill.a < 1.0);
    if (shadow.x > 0.01 && shadow.w > 0.001 && hid < 1.0) {
        let sigma = max(shadow.x * 0.5 * u.frame.scale, 0.5);
        let sp = p - vec2<f32>(0.0, shadow.y * u.frame.scale);
        let radii = min(r4, vec4<f32>(min(half_sz.x, half_sz.y)));
        let fall = shadow_box(sp, half_sz, sigma, radii) * shadow.w * (1.0 - hid);
        col = col + shown(vec4<f32>(f16x4(q.border).yzw, 1.0)) * fall;
    }
    return col;
}

@fragment
fn quad_fs(in: QuadVOut) -> @location(0) vec4<f32> {
    let q = quads[in.iid];
    let pt = frag_pt(in.pos.xy);
    let fill = in.fill;
    let aa = 0.5 * min(u.inv_scale, 1.0);
    var clip_cov = 1.0;
    if ((q.flags & 32u) != 0u) {
        let cslot = q.flags >> 16u;
        if (cslot >= arrayLength(&clips)) { discard; }
        clip_cov = clip_coverage(clips[cslot], pt, aa);
        if (clip_cov <= 0.0005) { discard; }
    } else if (clipped(q.clip, pt)) {
        discard;
    }
    if (q.kind == 0u) {
        let c = plain_quad(q, in.box, in.pos.xy, fill, in.ink) * clip_cov;
        if (c.a <= 0.0005) { discard; }
        return stepped(c);
    }
    let half_sz = q.rect.zw * 0.5;
    let p = pt - (q.rect.xy + half_sz);
    let r4 = f16x4(q.radii);
    let rad = quad_corner_radius(p, r4);
    let max_rad = max(max(r4.x, r4.y), max(r4.z, r4.w));
    let d = sdf_rrect(p, half_sz, rad, (q.flags & 1u) != 0u);
    var fill_cov = clamp(0.5 - d / (2.0 * aa), 0.0, 1.0);
    if (max_rad <= 0.01) {
        // Half open, so an edge on a pixel's centre belongs to one side: a hairline that starts
        // between two pixels is one pixel thick, not two.
        let q0 = p - vec2<f32>(0.002);
        fill_cov = select(0.0, 1.0, all(q0 >= -half_sz) && all(q0 < half_sz));
    }
    // Vibrancy hole (kind 1): drawn by vibrancy_fs; discard zero-cov fallback here.
    if (q.kind == 1u) {
        let vc = fill_cov * clip_cov;
        if (vc <= 0.0005) { discard; }
        return fill * vc;
    }
    // Radial Gaussian glow (kind 4): rect = center/half-extents, fill = peak premul, shadow.x = sigma.
    if (q.kind == 4u) {
        let ur = p / max(half_sz, vec2<f32>(1e-4));
        let d2 = dot(ur, ur);
        if (d2 >= 1.0) { discard; }
        let s0 = f16x4(q.shadow).x;
        let sigma = select(0.45, s0, s0 > 0.01);
        let k = 0.5 / (sigma * sigma);
        let edge = exp(-k);
        let fall = clamp((exp(-k * d2) - edge) / max(1.0 - edge, 1e-5), 0.0, 1.0) * (1.0 - d2);
        let out_col = fill * (fall * clip_cov);
        if (out_col.a <= 0.0005) { discard; }
        return dithered(in.pos.xy, out_col);
    }
    // Glass (kind 2 a surface, kind 3 a pill), lit as mac/shaders.metal.inc lights it. border: rim width,
    // glow spread, glow strength; shadow: rim sheen, corner catch-light, top-down wash.
    if (q.kind == 2u || q.kind == 3u) {
        if (fill_cov <= 0.0005) { discard; }
        let rim = f16x4(q.border);
        let lit = f16x4(q.shadow);
        let rim_ink = in.ink;
        let pill = q.kind == 3u;
        // A C-infinity smooth two-sided outward normal inside the rounded rect (max_rad prevents midline steps on asymmetric radii).
        let k = min(vec2<f32>(max(max_rad * 1.25, 12.0)), max(half_sz * 0.85, vec2<f32>(2.0)));
        let d_pos = max(half_sz - p, vec2<f32>(0.0));
        let d_neg = max(half_sz + p, vec2<f32>(0.0));
        let raw_n = exp(-d_pos / k) - exp(-d_neg / k);
        let n = raw_n / sqrt(dot(raw_n, raw_n) + 0.015);
        let top_light = clamp(-n.y, 0.0, 1.0);
        let bot_bounce = clamp(n.y, 0.0, 1.0);
        let diag_tl = pow(clamp(dot(n, normalize(vec2<f32>(-0.65, -0.76))), 0.0, 1.0), 2.1);
        let diag_br = pow(clamp(dot(n, normalize(vec2<f32>(0.65, 0.76))), 0.0, 1.0), 2.4);
        // The highlight takes the rim's hue at full brightness: white when the rim is neutral.
        var hi = vec3<f32>(1.0);
        if (rim_ink.w > 0.0005) {
            let unpre = clamp(rim_ink.rgb / max(rim_ink.w, 0.0005), vec3<f32>(0.0), vec3<f32>(1.0));
            hi = unpre / max(max(unpre.r, unpre.g), max(unpre.b, 0.001));
        }
        var col = fill * fill_cov;
        if (lit.z > 0.0005) {
            // Cap the e-fold in points so a tall sheet is lit no deeper than a button.
            let wash_span = min(max(q.rect.w, 1.0) / 5.2, 6.0);
            let sheen = exp(-max(pt.y - q.rect.y, 0.0) / wash_span) * lit.z * fill_cov;
            col = vec4<f32>(col.rgb + hi * sheen, clamp(col.a + sheen * 0.4, 0.0, 1.0));
        }
        if (rim.z > 0.0005) {
            let fresnel = exp(-max(-d, 0.0) / (max(rim.y, 1.0) * 0.36)) * fill_cov;
            let dir_w = select(0.72 + 0.28 * top_light + 0.14 * bot_bounce + lit.y * (0.25 * diag_tl + 0.18 * diag_br), 0.45 + 0.65 * top_light, pill);
            let g = fresnel * rim.z * dir_w;
            let gc = vec4<f32>(hi * g, clamp(g * 0.82, 0.0, 0.88));
            col = gc + col * (1.0 - gc.a);
        }
        let ring = clamp(fill_cov - clamp(0.5 - (d + max(rim.x, 0.5)) / (2.0 * aa), 0.0, 1.0), 0.0, 1.0);
        if (ring > 0.0005 && rim_ink.w > 0.0005) {
            let rim_w = select(0.45 + 0.55 * top_light + 0.25 * bot_bounce + lit.x * (0.35 * diag_tl + 0.22 * diag_br), 0.30 + 0.85 * top_light, pill);
            var bc = rim_ink * (ring * rim_w);
            if ((q.flags & 16u) == 0u && rim.w > 0.0005) {
                let prism = rim.w * ring * (0.35 + 0.65 * (diag_tl + diag_br));
                let disp = vec3<f32>(clamp(-n.x, 0.0, 1.0), clamp(abs(n.y), 0.0, 1.0) * 0.5, clamp(n.x, 0.0, 1.0));
                bc = vec4<f32>(bc.rgb + disp * (prism * 0.35), bc.a);
            }
            col = bc + col * (1.0 - clamp(bc.a, 0.0, 1.0));
        }
        col = col * clip_cov;
        if (col.a <= 0.0005) { discard; }
        return dithered(in.pos.xy, col);
    }
    // Rounded 2-stop linear gradient (kind 5): fill -> second_ink, shadow.x > 0.5 vertical,
    // border.x + shadow.y optional inner rim.
    if (q.kind == 5u) {
        if (fill_cov <= 0.0005) { discard; }
        let gsh = f16x4(q.shadow);
        let gb = f16x4(q.border);
        let tx = clamp((pt.x - q.rect.x) / max(q.rect.z, 1.0), 0.0, 1.0);
        let ty = clamp((pt.y - q.rect.y) / max(q.rect.w, 1.0), 0.0, 1.0);
        let t = select(tx, ty, gsh.x > 0.5);
        let grad = mix(fill, in.ink, t);
        var ra = 0.0;
        if (gb.x > 0.01 && gsh.y > 0.001) {
            let ring = clamp(fill_cov - clamp(0.5 - (d + gb.x) / (2.0 * aa), 0.0, 1.0), 0.0, 1.0);
            ra = clamp(gsh.y * ring, 0.0, 1.0);
        }
        let gcol = (vec4<f32>(ra, ra, ra, ra) + grad * max(fill_cov - ra, 0.0)) * clip_cov;
        if (gcol.a <= 0.0005) { discard; }
        return dithered(in.pos.xy, gcol);
    }
    discard;
}

// part: hole
// Vibrancy hole punch (kind 1): clears premultiplied RGB and alpha by (1 - fill_cov) under
// its blend (Zero, OneMinusSrcAlpha) so whatever lies behind the surface shows through cleanly.
@fragment
fn vibrancy_fs(in: QuadVOut) -> @location(0) vec4<f32> {
    let q = quads[in.iid];
    let pt = frag_pt(in.pos.xy);
    let aa = 0.5 * min(u.inv_scale, 1.0);
    var clip_cov = 1.0;
    if ((q.flags & 32u) != 0u) {
        let cslot = q.flags >> 16u;
        if (cslot >= arrayLength(&clips)) { discard; }
        clip_cov = clip_coverage(clips[cslot], pt, aa);
        if (clip_cov <= 0.0005) { discard; }
    } else if (clipped(q.clip, pt)) {
        discard;
    }
    let half_sz = q.rect.zw * 0.5;
    let p = pt - (q.rect.xy + half_sz);
    let r4 = f16x4(q.radii);
    let rad = quad_corner_radius(p, r4);
    let max_rad = max(max(r4.x, r4.y), max(r4.z, r4.w));
    let d = sdf_rrect(p, half_sz, rad, (q.flags & 1u) != 0u);
    var fill_cov = clamp(0.5 - d / (2.0 * aa), 0.0, 1.0);
    if (max_rad <= 0.01) {
        fill_cov = sharp_fill_cov(q.rect, pt);
    }
    fill_cov = fill_cov * clip_cov;
    if (fill_cov <= 0.0005) { discard; }
    return vec4<f32>(0.0, 0.0, 0.0, fill_cov);
}

// part: glyph
struct GlyphVOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) clip_ix: u32,
    // The pixel's place in the glyph's bitmap, in texels from its top left.
    @location(3) cell: vec2<f32>,
    // How far right of and below the pixel grid the glyph sits, 0..1 pixels: zero for text at rest.
    @location(4) @interpolate(flat) frac: vec2<f32>,
    @location(5) @interpolate(flat) size: vec2<f32>,
    // What a coverage is raised to.
    @location(6) @interpolate(flat) weight: f32,
}

@vertex
fn glyph_vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> GlyphVOut {
    let g = glyphs[iid];
    let o = unit_quad(vid);
    // Text at rest sits on whole pixels, where px0 is g.pos and frac and grow are zero. A run in
    // motion (TextRun.shift) sits between pixels: its quad stays on the grid, a pixel wider and
    // taller, and glyph_fs moves the coverage by frac inside it.
    let px0 = floor(g.pos);
    let frac = g.pos - px0;
    let grow = ceil(frac);
    let sz = unpack2x16float(g.size);
    let uvs = unpack2x16float(g.uv_size);
    var out: GlyphVOut;
    out.cell = o * sz + o * grow;
    out.pos = to_ndc((px0 + out.cell) * u.inv_scale);
    out.uv = unpack2x16float(g.uv_pos) + o * uvs + o * grow * (uvs / max(sz, vec2<f32>(1.0)));
    out.color = shown(f16x4(g.color));
    // Skia's text gamma on Linux, which Rune draws with (LINUX_GAMMA in coretext_match.rs): light ink
    // takes a little more of its coverage, dark ink a little less.
    let straight = out.color.rgb / max(out.color.a, 1e-6);
    let letter = 1.02 - 0.19 * clamp(dot(straight, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    out.weight = select(letter, 1.0, (g.clip_ix >> 30u) == 1u);
    out.clip_ix = g.clip_ix;
    out.frac = frac;
    out.size = sz;
    return out;
}

@fragment
fn glyph_fs(in: GlyphVOut) -> @location(0) vec4<f32> {
    var coverage_scale = 1.0;
    let pt = frag_pt(in.pos.xy);
    let pol = in.clip_ix >> 30u;
    let slot = in.clip_ix & 0xFFFFu;
    if (slot < arrayLength(&clips)) {
        let cr = clips[slot];
        let cc = clip_coverage(cr, pt, 0.5 * min(u.inv_scale, 1.0));
        if (cc <= 0.0005) { discard; }
        coverage_scale = cc;
        let box = cr.rect;
        let feather = (in.clip_ix >> 16u) & 0x3FFFu;
        if (feather != 0u) {
            let edge = min(pt.y - box.y, box.y + box.w - pt.y);
            coverage_scale = coverage_scale * clamp(edge * (64.0 / f32(feather)), 0.0, 1.0);
        }
    }
    if (pol == 3u) {
        // A glyph of its own colours, already premultiplied, takes only the run's alpha. In motion
        // each pixel takes the nearest texel.
        if (any(in.cell < in.frac) || any(in.cell - in.frac > in.size)) { discard; }
        let step = in.frac / vec2<f32>(textureDimensions(color_atlas));
        return stepped(textureSampleLevel(color_atlas, atlas_samp, in.uv - step, 0.0) * (in.color.a * coverage_scale));
    }
    var cov = textureSampleLevel(atlas, atlas_samp, in.uv, 0.0).r;
    if (in.frac.x > 0.0 || in.frac.y > 0.0) {
        // The glyph is frac of a pixel right of and below this pixel grid, so each pixel takes its
        // own texel and the ones to the left and above, weighted by frac: the bitmap moved by a
        // fraction of a pixel. A texel outside the glyph's own bitmap counts as empty, whatever
        // the atlas holds there.
        let texel = 1.0 / vec2<f32>(textureDimensions(atlas));
        let here = step(in.cell, in.size);
        let back = step(vec2<f32>(1.0), in.cell);
        let c00 = cov * here.x * here.y;
        let c10 = textureSampleLevel(atlas, atlas_samp, in.uv - vec2<f32>(texel.x, 0.0), 0.0).r * back.x * here.y;
        let c01 = textureSampleLevel(atlas, atlas_samp, in.uv - vec2<f32>(0.0, texel.y), 0.0).r * here.x * back.y;
        let c11 = textureSampleLevel(atlas, atlas_samp, in.uv - texel, 0.0).r * back.x * back.y;
        cov = mix(mix(c00, c10, in.frac.x), mix(c01, c11, in.frac.x), in.frac.y);
    }
    if (cov <= 0.002) { discard; }
    return stepped(in.color * pow(cov, in.weight) * coverage_scale);
}

// part: stroke
struct StrokeVOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) pt: vec2<f32>,
    @location(1) @interpolate(flat) iid: u32,
}

// One stroke instance covers its curve's bounding box plus a point of feather; the fragment shader
// keeps only what lies within half_width of the centre line and inside the arc window.
@vertex
fn stroke_vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> StrokeVOut {
    let s = strokes[iid];
    let pad = s.end_w.z + 2.0;
    var lo: vec2<f32>;
    var hi: vec2<f32>;
    if (s.info.w == 2u) {
        let r = s.end_w.x + pad;
        lo = s.ctrl.xy - vec2<f32>(r);
        hi = s.ctrl.xy + vec2<f32>(r);
    } else {
        lo = min(s.ctrl.xy, min(s.ctrl.zw, s.end_w.xy)) - vec2<f32>(pad);
        hi = max(s.ctrl.xy, max(s.ctrl.zw, s.end_w.xy)) + vec2<f32>(pad);
    }
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(lo.x, lo.y), vec2<f32>(hi.x, lo.y), vec2<f32>(lo.x, hi.y),
        vec2<f32>(hi.x, lo.y), vec2<f32>(hi.x, hi.y), vec2<f32>(lo.x, hi.y),
    );
    var out: StrokeVOut;
    out.pt = corners[vid];
    out.pos = to_ndc(out.pt);
    out.iid = iid;
    return out;
}

fn bezier_at(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, t: f32) -> vec2<f32> {
    let m = 1.0 - t;
    return m * m * p0 + 2.0 * m * t * p1 + t * t * p2;
}

// The t on a quadratic Bezier nearest p, by five Newton steps from the midpoint.
fn bezier_t(p: vec2<f32>, p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>) -> f32 {
    var t = 0.5;
    for (var i = 0; i < 5; i = i + 1) {
        let m = 1.0 - t;
        let db = 2.0 * m * (p1 - p0) + 2.0 * t * (p2 - p1);
        t = clamp(t - dot(bezier_at(p0, p1, p2, t) - p, db) / (dot(db, db) + 1e-5), 0.0, 1.0);
    }
    return t;
}

// Antiderivative of sqrt(u^2 + d2) for exact quadratic Bezier arc length (factor of 2 cancels).
fn bezier_speed_int(x: f32, d2: f32, eps: f32) -> f32 {
    let r = sqrt(x * x + d2);
    var lt = 0.0;
    if (d2 > eps) {
        lt = d2 * sign(x) * log(max((abs(x) + r) / sqrt(d2), 1.0));
    }
    return 0.5 * (x * r + lt);
}

// Half-arc-length integral int_0^t |a + x*b| dx where a = p1 - p0, b = p0 - 2*p1 + p2.
fn bezier_arc_len(a: vec2<f32>, b: vec2<f32>, t: f32) -> f32 {
    let c2 = dot(a, a);
    let a2 = dot(b, b);
    if (a2 <= 1e-4 * c2) { return t * length(a + (0.5 * t) * b); }
    let sa = sqrt(a2);
    let u0 = dot(a, b) / sa;
    let u1 = u0 + sa * t;
    let d2 = max(c2 - u0 * u0, 0.0);
    let eps = 1e-10 * max(c2, a2);
    return max((bezier_speed_int(u1, d2, eps) - bezier_speed_int(u0, d2, eps)) / sa, 0.0);
}

// Safeguarded Newton inversion of normalized arc length s_norm in (0, 1) to parameter t.
fn bezier_t_for_s(a: vec2<f32>, b: vec2<f32>, total: f32, s_norm: f32) -> f32 {
    if (s_norm <= 0.0 || s_norm >= 1.0 || total <= 1e-6) { return s_norm; }
    let goal = s_norm * total;
    var lo = 0.0;
    var hi = 1.0;
    var t = s_norm;
    for (var i = 0; i < 6; i = i + 1) {
        let err = bezier_arc_len(a, b, t) - goal;
        if (abs(err) <= 1e-5 * total) { return t; }
        if (err < 0.0) { lo = t; } else { hi = t; }
        let spd = length(a + t * b);
        let mid = 0.5 * (lo + hi);
        let cand = select(mid, t - err / spd, spd > 1e-5);
        t = select(mid, cand, cand > lo && cand < hi);
    }
    return t;
}

@fragment
fn stroke_fs(in: StrokeVOut) -> @location(0) vec4<f32> {
    let s = strokes[in.iid];
    let hw = s.end_w.z;
    let len = s.end_w.w;
    let aa = 0.75 * min(u.inv_scale, 1.0);
    var clip_cov = 1.0;
    let cix = s.info.x;
    let pt = frag_pt(in.pos.xy);
    if (cix != 0xFFFFFFFFu && cix < arrayLength(&clips)) {
        clip_cov = clip_coverage(clips[cix], pt, 0.5 * min(u.inv_scale, 1.0));
        if (clip_cov <= 0.0005) { discard; }
    }
    let p = pt;
    let arc = f16x4(s.arc);
    let s0 = arc.x;
    let s1 = arc.y;
    let feather = arc.z;
    let period = arc.w;
    let dashed = (s.info.z & 16u) != 0u && period > 0.01;
    let is_arc = s.info.w == 2u;
    let a0 = s.ctrl.z;
    let sweep = s.ctrl.w - a0;
    var d: f32;
    var t: f32;
    if (is_arc) {
        // Where p falls along the swept angle, as a fraction of the sweep. Wrapping forward into
        // [0, 2*pi), or back into (-2*pi, 0] when the sweep runs the other way, keeps a sweep past
        // 180 degrees whole. WGSL's float % truncates like C's fmod.
        let v = p - s.ctrl.xy;
        d = abs(length(v) - s.end_w.x);
        var ang = a0;
        if (dot(v, v) >= 1e-12) { ang = atan2(v.y, v.x); }
        var rel = (ang - a0) % 6.2831853;
        if (sweep >= 0.0) {
            if (rel < 0.0) { rel = rel + 6.2831853; }
        } else if (rel > 0.0) {
            rel = rel - 6.2831853;
        }
        t = select(rel / sweep, 0.0, sweep == 0.0);
    } else {
        t = bezier_t(p, s.ctrl.xy, s.ctrl.zw, s.end_w.xy);
        d = length(p - bezier_at(s.ctrl.xy, s.ctrl.zw, s.end_w.xy, t));
    }
    var use_arc_len = false;
    var ba = vec2<f32>(0.0);
    var bb = vec2<f32>(0.0);
    var bez_total = 0.0;
    let t_raw = t;
    if (!is_arc && (s0 > 0.0 || s1 < 1.0 || feather > 0.01 || dashed)) {
        let p0 = s.ctrl.xy;
        let p1 = s.ctrl.zw;
        let p2 = s.end_w.xy;
        ba = p1 - p0;
        bb = p0 - 2.0 * p1 + p2;
        if (dot(bb, bb) > 1e-4 * dot(ba, ba)) {
            bez_total = bezier_arc_len(ba, bb, 1.0);
            if (bez_total > 1e-6) {
                use_arc_len = true;
                if (t_raw <= 0.0) {
                    t = 0.0;
                } else if (t_raw >= 1.0) {
                    t = 1.0;
                } else {
                    t = clamp(bezier_arc_len(ba, bb, t_raw) / bez_total, 0.0, 1.0);
                }
            }
        }
    }
    // A round cap is a disc of the half width at each end of the visible window, so its distance
    // folds in before the window discards anything, and only the ends the window shows get a cap.
    if ((s.info.z & 1u) != 0u) {
        var e0: vec2<f32>;
        var e1: vec2<f32>;
        if (is_arc) {
            let r = s.end_w.x;
            e0 = s.ctrl.xy + r * vec2<f32>(cos(a0 + sweep * s0), sin(a0 + sweep * s0));
            e1 = s.ctrl.xy + r * vec2<f32>(cos(a0 + sweep * s1), sin(a0 + sweep * s1));
        } else {
            let t0 = select(s0, bezier_t_for_s(ba, bb, bez_total, s0), use_arc_len);
            let t1 = select(s1, bezier_t_for_s(ba, bb, bez_total, s1), use_arc_len);
            e0 = bezier_at(s.ctrl.xy, s.ctrl.zw, s.end_w.xy, t0);
            e1 = bezier_at(s.ctrl.xy, s.ctrl.zw, s.end_w.xy, t1);
        }
        let d0 = length(p - e0);
        let d1 = length(p - e1);
        let cap_d = min(d0, d1);
        if (t < s0 || t > s1) {
            if (cap_d > hw + aa) { discard; }
            d = cap_d;
            t = select(s1, s0, d0 <= d1);
        } else {
            d = min(d, cap_d);
        }
    } else {
        if (t < s0 || t > s1) { discard; }
        if (!is_arc) {
            let p0 = s.ctrl.xy;
            let p1 = s.ctrl.zw;
            let p2 = s.end_w.xy;
            if (s0 <= 0.0 && t_raw <= 0.0) {
                var tg0 = p1 - p0;
                if (dot(tg0, tg0) < 1e-8) { tg0 = p2 - p0; }
                if (dot(p - p0, tg0) < 0.0) { discard; }
            }
            if (s1 >= 1.0 && t_raw >= 1.0) {
                var tg1 = p2 - p1;
                if (dot(tg1, tg1) < 1e-8) { tg1 = p2 - p0; }
                if (dot(p - p2, tg1) > 0.0) { discard; }
            }
        }
    }
    // A line thinner than a pixel is drawn a pixel wide, and as much lighter.
    let hw_px = hw * u.frame.scale;
    let cov = clamp(0.5 - (d * u.frame.scale - max(hw_px, 0.5)), 0.0, 1.0) * min(hw_px * 2.0, 1.0) * clip_cov;
    if (cov <= 0.002) { discard; }
    var fade = 1.0;
    if (feather > 0.01) {
        let span = max(len * u.frame.scale, 1e-3);
        fade = clamp((t - s0) * span / feather, 0.0, 1.0);
        fade = fade * fade;
    }
    if (dashed) {
        let duty = f32(s.info.y) / 255.0;
        if (fract(t * len / period) > duty) { discard; }
    }
    let ink = shown(f16x4(s.ink));
    let a = ink.a * cov * fade;
    if (a <= 0.0005) { discard; }
    var out_col = vec4<f32>(ink.rgb * cov * fade, a);
    if (feather > 0.01) {
        out_col = dithered(in.pos.xy, out_col);
    }
    return out_col;
}

// part: image
struct ImageVOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) pt: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) iid: u32,
}

// One image instance is its rect as two triangles, its texture coordinates spread across it.
@vertex
fn image_vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> ImageVOut {
    let m = images[iid];
    let o = unit_quad(vid);
    var out: ImageVOut;
    out.pt = m.rect.xy + o * m.rect.zw;
    out.pos = to_ndc(out.pt);
    out.uv = mix(m.uv.xy, m.uv.zw, o);
    out.iid = iid;
    return out;
}

fn image_texel(t: vec2<i32>, most: vec2<i32>) -> vec4<f32> {
    let e = textureLoad(image_tex, clamp(t, vec2<i32>(0), most), 0);
    return vec4<f32>(e.rgb * e.a, e.a);
}

// A texel of the picture made smaller, `most + 1` texels in all: the mean of the ones it covers, in linear light.
fn image_mean(t: vec2<i32>, most: vec2<i32>, dim: vec2<i32>) -> vec4<f32> {
    let step = vec2<f32>(dim) / vec2<f32>(most + vec2<i32>(1));
    let a = vec2<f32>(clamp(t, vec2<i32>(0), most)) * step;
    let b = a + step;
    let last = min(vec2<i32>(ceil(b - vec2<f32>(0.001))), dim);
    var sum = vec4<f32>(0.0);
    for (var y = i32(a.y); y < last.y; y++) {
        for (var x = i32(a.x); x < last.x; x++) {
            let at = vec2<f32>(f32(x), f32(y));
            let part = min(b, at + vec2<f32>(1.0)) - max(a, at);
            let e = textureLoad(image_tex, vec2<i32>(x, y), 0);
            let l = select(pow((e.rgb + 0.055) / 1.055, vec3<f32>(2.4)), e.rgb / 12.92, e.rgb <= vec3<f32>(0.04045));
            sum += vec4<f32>(l * e.a, e.a) * part.x * part.y;
        }
    }
    if (sum.a <= 0.0) { return vec4<f32>(0.0); }
    let alpha = sum.a / (step.x * step.y);
    return vec4<f32>(encoded(sum.rgb / sum.a) * alpha, alpha);
}

// The picture at uv, premultiplied, where all of it is `drawn` pixels. Its texels have straight alpha,
// so one tap is right only where all four are opaque: elsewhere each is premultiplied before they are
// mixed, or the colour of a clear one, black, would darken every soft edge.
// One drawn at half its size or less is halved first, as often as still covers it, like Rune's.
fn image_at(uv: vec2<f32>, drawn: vec2<f32>) -> vec4<f32> {
    let dim = vec2<i32>(textureDimensions(image_tex, 0));
    var small = dim;
    for (var n = 0; n < 3; n++) {
        let next = max(small / 2, vec2<i32>(1));
        if (any(vec2<f32>(next) < drawn - vec2<f32>(0.01)) || all(next == small)) { break; }
        small = next;
    }
    let halved = any(small != dim);
    if (!halved) {
        let c = textureSampleLevel(image_tex, image_samp, uv, 0.0);
        if (c.a >= 1.0) { return c; }
    }
    let p = uv * vec2<f32>(small) - vec2<f32>(0.5);
    let t = vec2<i32>(floor(p + vec2<f32>(0.001)));
    let f = max(p - vec2<f32>(t), vec2<f32>(0.0));
    let most = small - vec2<i32>(1);
    if (halved) {
        var sum = vec4<f32>(0.0);
        for (var k = 0; k < 4; k++) {
            let at = vec2<i32>(k & 1, k >> 1u);
            let w = select(1.0 - f.x, f.x, at.x == 1) * select(1.0 - f.y, f.y, at.y == 1);
            if (w > 0.002) { sum += image_mean(t + at, most, dim) * w; }
        }
        return sum;
    }
    let top = mix(image_texel(t, most), image_texel(t + vec2<i32>(1, 0), most), f.x);
    let low = mix(image_texel(t + vec2<i32>(0, 1), most), image_texel(t + vec2<i32>(1, 1), most), f.x);
    return mix(top, low, f.y);
}

// The texels are sRGB and mixed as they are, then tinted.
@fragment
fn image_fs(in: ImageVOut) -> @location(0) vec4<f32> {
    let m = images[in.iid];
    var clip_cov = 1.0;
    let pt = frag_pt(in.pos.xy);
    if ((m.flags & 32u) != 0u) {
        let cslot = m.flags >> 16u;
        if (cslot >= arrayLength(&clips)) { discard; }
        clip_cov = clip_coverage(clips[cslot], pt, 0.5 * min(u.inv_scale, 1.0));
        if (clip_cov <= 0.0005) { discard; }
    } else if (clipped(m.clip, pt)) {
        discard;
    }
    let c = image_at(in.uv, m.rect.zw / max(abs(m.uv.zw - m.uv.xy), vec2<f32>(0.0001)) / u.inv_scale);
    let out_col = c * shown(f16x4(m.tint)) * clip_cov;
    if (out_col.a <= 0.0005) { discard; }
    return out_col;
}

// part: triangle
// Premultiplied corner colors, mixed encoded. An edge is softened over the pixel it crosses, as
// Rune softens a polygon's, but for one marked as shared with the next triangle: there each pixel
// belongs to exactly one of the two, so no seam shows and none is mixed twice.
@group(0) @binding(8) var<storage, read> triangles: array<TriInst>;
struct TriVOut {
    @builtin(position) pos: vec4f,
    @location(0) pt: vec2f,
    @location(1) @interpolate(flat) iid: u32,
}
@vertex
fn tri_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> TriVOut {
    let t = triangles[i];
    let lo = min(t.a, min(t.b, t.c)) - vec2f(1.0);
    let hi = max(t.a, max(t.b, t.c)) + vec2f(1.0);
    let pt = array<vec2f,6>(lo, vec2f(hi.x, lo.y), vec2f(lo.x, hi.y), vec2f(hi.x, lo.y), hi, vec2f(lo.x, hi.y))[v];
    return TriVOut(to_ndc(pt), pt, i);
}
fn cross2(a: vec2f, b: vec2f) -> f32 { return a.x * b.y - a.y * b.x; }
// Whether p is on c's side of a-b, told the same way by both triangles that share the edge.
fn owns(p: vec2f, a: vec2f, b: vec2f, c: vec2f) -> bool {
    let swap = a.x > b.x || (a.x == b.x && a.y > b.y);
    let lo = select(a, b, swap);
    let e = select(b, a, swap) - lo;
    let v = cross2(e, p - lo);
    if (cross2(e, c - lo) > 0.0) { return v >= 0.0; }
    return v < 0.0;
}
// How much of the pixel at p is on c's side of a-b. Past the ends of the edge it cuts hard: a
// concave polygon may go on there.
fn soft(p: vec2f, a: vec2f, b: vec2f, c: vec2f) -> f32 {
    let e = b - a;
    let side = select(-1.0, 1.0, cross2(e, c - a) >= 0.0);
    let d = cross2(e, p - a) / max(length(e), 1e-6) * side * u.frame.scale;
    let t = dot(p - a, e) / max(dot(e, e), 1e-6);
    if (t < 0.0 || t > 1.0) { return select(0.0, 1.0, d >= 0.0); }
    return clamp(d + 0.5, 0.0, 1.0);
}
fn side_cov(p: vec2f, a: vec2f, b: vec2f, c: vec2f, shared_edge: bool) -> f32 {
    if (shared_edge) { return select(0.0, 1.0, owns(p, a, b, c)); }
    return soft(p, a, b, c);
}
@fragment
fn tri_fs(in: TriVOut) -> @location(0) vec4f {
    let t = triangles[in.iid];
    let pt = frag_pt(in.pos.xy);
    let slot = t.info.x & 0xffffu;
    var cov = 1.0;
    if (t.info.x != 0xffffffffu && slot < arrayLength(&clips)) {
        cov = clip_coverage(clips[slot], pt, 0.5 * min(u.inv_scale, 1.0));
    }
    let area = cross2(t.b - t.a, t.c - t.a);
    if (abs(area) < 1e-6) { discard; }
    cov *= side_cov(pt, t.a, t.b, t.c, (t.info.y & 8u) != 0u);
    cov *= side_cov(pt, t.b, t.c, t.a, (t.info.y & 16u) != 0u);
    cov *= side_cov(pt, t.c, t.a, t.b, (t.info.y & 32u) != 0u);
    if (cov <= 0.0005) { discard; }
    let wa = cross2(t.c - t.b, pt - t.b) / area;
    let wc = cross2(t.b - t.a, pt - t.a) / area;
    let w = max(vec3f(wa, 1.0 - wa - wc, wc), vec3f(0.0));
    let ink = (shown(f16x4(t.ink_a)) * w.x + shown(f16x4(t.ink_b)) * w.y + shown(f16x4(t.ink_c)) * w.z) / (w.x + w.y + w.z);
    return ink * cov;
}
