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
#include "../ui_ime.h"

#define UI_FACE_FEATS 8u
#define UI_FACE_FEATS_CAP 96u
// A slanted face with no italic of its own leans 12 degrees, as FreeType's own oblique does.
#define UI_FACE_OBLIQUE_SHEAR 0x0366A

typedef struct {
    // The `wght` design coordinate, or 0 to leave the file's default.
    uint16_t     wght;
    bool         oblique;
    // The face is an italic, or was asked to be.
    bool         italic;
    // Registered with `#fallback`: draws what a run's own face lacks, before any system face.
    bool         fallback;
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

// `len` without `tail` when the spec ends in it, setting `*has`.
static inline uint64_t ui_face_spec_cut(const uint8_t *spec, uint64_t len, const char *tail, bool *has) {
    uint64_t n = strlen(tail);
    *has = len > n && memcmp(spec + len - n, tail, (size_t)n) == 0;
    return *has ? len - n : len;
}

// What a spec's endings ask for: `#oblique` the synthetic slant, `#italic` an installed family's
// italic (or that slant when it has none), and `#fallback` after either for the face to stand in
// for others. Answers the spec's length without them.
static inline uint64_t ui_face_spec_split(const uint8_t *spec, uint64_t len, bool *oblique, bool *italic, bool *fallback) {
    len = ui_face_spec_cut(spec, len, "#fallback", fallback);
    len = ui_face_spec_cut(spec, len, "#italic", italic);
    return ui_face_spec_cut(spec, len, "#oblique", oblique);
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

// Sets a face to px_q4 quarter pixels and answers what its glyphs are scaled by after: 1, or for
// a font of bitmaps (colour emoji) the size asked over the nearest one it has. 0 when it can't.
static inline float ui_face_set_size(FT_Face face, uint32_t px_q4) {
    if (FT_Set_Char_Size(face, 0, (FT_F26Dot6)(px_q4 * 16u), 72, 72) == 0) return 1.0f;
    float want = (float)px_q4 * 0.25f;
    int best = -1;
    for (int i = 0; i < face->num_fixed_sizes; i++) {
        float ppem = (float)face->available_sizes[i].y_ppem / 64.0f;
        if (!(ppem > 0.0f)) continue;
        float held = best < 0 ? 0.0f : (float)face->available_sizes[best].y_ppem / 64.0f;
        if (best < 0 || (held < want ? ppem > held : (ppem >= want && ppem < held))) best = i;
    }
    if (best < 0 || FT_Select_Size(face, best) != 0) return 0.0f;
    return want / ((float)face->available_sizes[best].y_ppem / 64.0f);
}

static inline bool ui_is_rtl(uint32_t c) { return (c >= 0x0590u && c <= 0x08FFu) || (c >= 0xFB1Du && c <= 0xFDFFu) || (c >= 0xFE70u && c <= 0xFEFCu); }

// A monospaced face's cell in pixels, for a character at 'at' that another face draws: 0 when the
// face isn't monospaced, or the letter joins its neighbours.
static inline float ui_face_cell(FT_Face own, const uint8_t *s, uint32_t len, uint32_t at) {
    if (!FT_IS_FIXED_WIDTH(own) || ui_is_rtl(ui_utf8_scalar_at(s, len, at))) return 0.0f;
    FT_UInt space = FT_Get_Char_Index(own, ' ');
    if (!space || FT_Load_Glyph(own, space, FT_LOAD_NO_HINTING) != 0) return 0.0f;
    return (float)own->glyph->advance.x / 64.0f;
}

// An advance brought to whole cells: two for an ideograph, a syllable or an emoji, which all but
// fill them, and one for any other sign however wide it is.
static inline float ui_face_celled(float adv, float cell, uint32_t cp) {
    if (!(cell > 0.0f) || !(adv > 0.0f)) return adv;
    bool wide = (cp >= 0x1100u && cp <= 0x115Fu) || (cp >= 0x2E80u && cp <= 0xA4CFu) || (cp >= 0xAC00u && cp <= 0xD7A3u) ||
                (cp >= 0xF900u && cp <= 0xFAFFu) || (cp >= 0xFE30u && cp <= 0xFE6Fu) || (cp >= 0xFF00u && cp <= 0xFF60u) || cp >= 0x20000u;
    return wide || adv >= cell * 1.9f ? cell * 2.0f : cell;
}

// Which font a stretch of a run is shaped with.
#define UI_NO_FALLBACK 0xFFFFFFFFu
typedef struct {
    uint32_t end;
    // The run's own face, or a slot ui_text_fallback answered.
    uint32_t slot;
} UiStretch;

// The bytes from 'at' on that one face draws, for a run in slot 'face' set in 'own'
// (text_linux.c): the face's own, or the slot of one that has what it lacks.
typedef struct UiText UiText;
UiStretch ui_text_stretch(UiText *t, uint32_t face, hb_font_t *own, const uint8_t *s, uint32_t len, uint32_t at);
// Emoji and the letters of formulas are drawn from a face of their own whatever the run's has, and
// make room for it in their line. ui_text_route answers which of the two a slot is, or 0.
#define UI_ROUTE_EMOJI 1u
#define UI_ROUTE_MATHS 2u
uint32_t ui_text_route(const UiText *t, uint32_t slot);
uint32_t ui_text_route_slot(UiText *t, uint32_t route);
// The font file and style of a slot ui_text_stretch answered.
const char *ui_text_slot_file(const UiText *t, uint32_t slot, int *index, const UiFaceStyle **st);

#endif
