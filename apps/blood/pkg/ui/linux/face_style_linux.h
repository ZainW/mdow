// What a registered face slot asks of its font file beyond the file itself: a place on a variable
// font's weight axis, a synthetic slant, and OpenType features. Shared by the shaper
// (text_linux.c) and the measurer (wgpu_linux.c), which each open their own FT_Face and must set
// it the same way or widths and glyphs disagree.
#ifndef UI_LINUX_FACE_STYLE_H
#define UI_LINUX_FACE_STYLE_H

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MULTIPLE_MASTERS_H
#include <hb.h>
#include <hb-ft.h>

#define UI_FACE_FEATS 8u
#define UI_FACE_FEATS_CAP 96u
// A slanted face with no italic of its own leans 12 degrees, as FreeType's own oblique does.
#define UI_FACE_OBLIQUE_SHEAR 0x0366A

typedef struct {
    // The `wght` design coordinate, or 0 to leave the file's default.
    uint16_t     wght;
    bool         oblique;
    uint32_t     nfeat;
    hb_feature_t feats[UI_FACE_FEATS];
    // The features as given, kept so a slot rebound to another file keeps them.
    char         feats_src[UI_FACE_FEATS_CAP];
} UiFaceStyle;

// Window.font's weight: 0..3 are regular, medium, semibold and bold (400..700); 10..99 are a
// `wght` coordinate in tens (45 is 450).
static inline uint16_t ui_face_wght(uint32_t weight) {
    if (weight <= 3u) return (uint16_t)(400u + 100u * weight);
    if (weight >= 10u && weight <= 99u) return (uint16_t)(weight * 10u);
    return 0u;
}

// One number for everything in a style that changes an advance or a raster.
static inline uint64_t ui_face_style_key(const UiFaceStyle *st) {
    if (!st) return 0uLL;
    uint64_t hv = 14695981039346656037uLL;
    hv = (hv ^ st->wght) * 1099511628211uLL;
    hv = (hv ^ (st->oblique ? 1u : 0u)) * 1099511628211uLL;
    for (uint32_t i = 0; i < UI_FACE_FEATS_CAP && st->feats_src[i]; i++) {
        hv = (hv ^ (uint8_t)st->feats_src[i]) * 1099511628211uLL;
    }
    return hv;
}

// A spec's `#oblique` ending asks for the synthetic slant; answers the spec's length without it.
static inline uint64_t ui_face_spec_split(const uint8_t *spec, uint64_t len, bool *oblique) {
    static const char tail[] = "#oblique";
    uint64_t n = sizeof(tail) - 1u;
    *oblique = false;
    if (len > n && memcmp(spec + len - n, tail, (size_t)n) == 0) {
        *oblique = true;
        return len - n;
    }
    return len;
}

// Comma-separated features as HarfBuzz reads them ("tnum", "-liga", "ss01=1"). False when one
// does not parse or there are more than a slot holds; an empty list clears.
static inline bool ui_face_parse_features(const uint8_t *s, uint64_t len, UiFaceStyle *st) {
    if (len >= UI_FACE_FEATS_CAP) return false;
    hb_feature_t out[UI_FACE_FEATS];
    uint32_t n = 0;
    uint64_t at = 0;
    while (at < len) {
        uint64_t end = at;
        while (end < len && s[end] != ',') end++;
        uint64_t a = at, b = end;
        while (a < b && s[a] == ' ') a++;
        while (b > a && s[b - 1u] == ' ') b--;
        if (b > a) {
            if (n >= UI_FACE_FEATS || !hb_feature_from_string((const char *)s + a, (int)(b - a), &out[n])) return false;
            n++;
        }
        at = end + 1u;
    }
    memcpy(st->feats, out, sizeof(out[0]) * n);
    st->nfeat = n;
    memset(st->feats_src, 0, sizeof(st->feats_src));
    if (len > 0) memcpy(st->feats_src, s, (size_t)len);
    return true;
}

// Sets a registered slot's variable font for this style at this size: `wght` from the style and
// `opsz` to the point size (as CSS's optical sizing does); every other axis stays where the face
// has it. A static font, and a face with no slot style (a system face, which may be a named
// instance of a variable file), is left alone. Call before the HarfBuzz font is made from the face.
static inline void ui_face_apply_axes(FT_Library lib, FT_Face face, const UiFaceStyle *st, float size_pt) {
    if (!lib || !face || !st || !FT_HAS_MULTIPLE_MASTERS(face)) return;
    FT_MM_Var *mm = NULL;
    if (FT_Get_MM_Var(face, &mm) != 0 || !mm) return;
    FT_Fixed coords[16];
    FT_UInt n = mm->num_axis < 16u ? mm->num_axis : 16u;
    if (FT_Get_Var_Design_Coordinates(face, n, coords) != 0) {
        for (FT_UInt i = 0; i < n; i++) coords[i] = mm->axis[i].def;
    }
    bool moved = false;
    for (FT_UInt i = 0; i < n; i++) {
        const FT_Var_Axis *ax = &mm->axis[i];
        FT_Fixed v = coords[i];
        if (ax->tag == FT_MAKE_TAG('w', 'g', 'h', 't') && st->wght != 0u) {
            v = (FT_Fixed)st->wght << 16;
        } else if (ax->tag == FT_MAKE_TAG('o', 'p', 's', 'z') && isfinite(size_pt) && size_pt > 0.0f) {
            v = (FT_Fixed)lrintf(size_pt * 65536.0f);
        }
        if (v < ax->minimum) v = ax->minimum;
        if (v > ax->maximum) v = ax->maximum;
        if (v != coords[i]) moved = true;
        coords[i] = v;
    }
    if (moved) FT_Set_Var_Design_Coordinates(face, n, coords);
    FT_Done_MM_Var(lib, mm);
}

#endif
