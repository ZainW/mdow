// What a registered face slot asks of its font file beyond the file itself: a place on a variable
// font's weight axis, a synthetic slant, and OpenType features. Shared by the shaper
// (text_linux.c) and the measurer (wgpu_linux.c), which each open their own FT_Face and must set
// it the same way or widths and glyphs disagree: ui_face_sized below does it for both.
#ifndef UI_LINUX_FACE_STYLE_H
#define UI_LINUX_FACE_STYLE_H

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MULTIPLE_MASTERS_H
#include FT_SIZES_H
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

// One opened font file. What FreeType finds out about a font to hint it by, which is most of what a
// first glyph costs, belongs to the face it opened, and HarfBuzz's plans to the font made from that.
// So every slot and size of a font without axes shares one. A font with axes is set to one slot's
// style and one size, and has a face of its own for each.
typedef struct {
    char      *path;
    int        index;
    FT_Face    ft;
    hb_font_t *hb;
    uint32_t   users;
} UiOpenFace;

#define UI_OPEN_FACES 64u
typedef struct {
    FT_Library  ft;
    UiOpenFace *open[UI_OPEN_FACES];
} UiOpenFaces;

// An opened file at one size.
typedef struct {
    UiOpenFace *open;
    FT_Face     ft;
    hb_font_t  *hb;
    // Its size where the face is shared, NULL where it's this one's alone.
    FT_Size     size;
    // What the face's glyphs are scaled by: 1, except a colour font's one size of bitmaps.
    float       fix;
} UiSizedFace;

static inline void ui_face_close(UiOpenFace *o) {
    if (!o) return;
    if (o->hb) hb_font_destroy(o->hb);
    if (o->ft) FT_Done_Face(o->ft);
    free(o->path);
    free(o);
}

// The file opened, kept in 'all' when it can be shared. '*own' is set when it isn't, and then it's
// the caller's to close. NULL when FreeType opens no face in it.
static inline UiOpenFace *ui_face_open(UiOpenFaces *all, const char *path, int index, bool *own) {
    *own = false;
    uint32_t at = UI_OPEN_FACES;
    for (uint32_t i = 0; i < UI_OPEN_FACES; i++) {
        UiOpenFace *o = all->open[i];
        if (!o) {
            if (at == UI_OPEN_FACES) at = i;
        } else if (o->index == index && strcmp(o->path, path) == 0) {
            return o;
        }
    }
    for (uint32_t i = 0; at == UI_OPEN_FACES && i < UI_OPEN_FACES; i++) {
        if (all->open[i]->users != 0u) continue;
        ui_face_close(all->open[i]);
        all->open[i] = NULL;
        at = i;
    }
    UiOpenFace *o = calloc(1, sizeof(*o));
    if (!o) return NULL;
    o->index = index;
    o->path = strdup(path);
    if (!o->path || FT_New_Face(all->ft, path, index, &o->ft) != 0) {
        ui_face_close(o);
        return NULL;
    }
    *own = FT_HAS_MULTIPLE_MASTERS(o->ft) || at == UI_OPEN_FACES;
    if (!*own) all->open[at] = o;
    return o;
}

// Whether FreeType opens a face in the file.
static inline bool ui_face_opens(UiOpenFaces *all, const char *path) {
    bool own = false;
    UiOpenFace *o = ui_face_open(all, path, 0, &own);
    if (own) ui_face_close(o);
    return o != NULL;
}

// Has the face at the size this one is, before anything asks it for a glyph, an advance or a shape.
static inline void ui_face_use(const UiSizedFace *f) {
    if (!f->size || f->ft->size == f->size) return;
    FT_Activate_Size(f->size);
    hb_ft_font_changed(f->hb);
}

static inline void ui_face_drop(UiSizedFace *f) {
    if (f->size) {
        FT_Done_Size(f->size);
        f->open->users--;
    } else {
        ui_face_close(f->open);
    }
    memset(f, 0, sizeof(*f));
}

// The file at 'px_q4' quarter pixels in slot style 'st', which is 'size_pt' points.
static inline bool ui_face_sized(UiOpenFaces *all, const char *path, int index, uint32_t px_q4, const UiFaceStyle *st, float size_pt, UiSizedFace *f) {
    bool own = false;
    memset(f, 0, sizeof(*f));
    f->open = ui_face_open(all, path, index, &own);
    if (!f->open) return false;
    f->ft = f->open->ft;
    if (!own) {
        if (FT_New_Size(f->ft, &f->size) != 0) {
            memset(f, 0, sizeof(*f));
            return false;
        }
        f->open->users++;
        FT_Activate_Size(f->size);
    }
    f->fix = ui_face_set_size(f->ft, px_q4);
    if (f->fix > 0.0f) {
        ui_face_apply_axes(all->ft, f->ft, st, size_pt);
        if (f->open->hb) hb_ft_font_changed(f->open->hb);
        else f->open->hb = hb_ft_font_create_referenced(f->ft);
        f->hb = f->open->hb;
    }
    if (f->hb) return true;
    ui_face_drop(f);
    return false;
}

static inline void ui_faces_close(UiOpenFaces *all) {
    for (uint32_t i = 0; i < UI_OPEN_FACES; i++) {
        ui_face_close(all->open[i]);
        all->open[i] = NULL;
    }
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
