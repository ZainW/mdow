// HarfBuzz + FreeType + Fontconfig text for ui on Linux (pkg/ui/linux/text_linux.c): TextRuns
// shaped into 32-byte GlyphInst against one R8 2048x2048 atlas in 4 subpixel bins, the same
// instances, clip rects and layout rules metal_mac.m makes with CoreText (single lines centred on
// their rect with an ellipsis when they overflow it, and runs taller than 2.2 lines wrapped at
// 1.0 times the face's line height with no paragraph spacing).
#define _POSIX_C_SOURCE 200809L
#include "ui_linux.h"
#include "../ui_ime.h"
#include "../ui_clips.h"
#include <fribidi/fribidi.h>
#include <stdlib.h>
#include <string.h>

// Keep logical byte offsets for Blood. Bit 7 carries P2/P3 separately from the
// resolved level: a number can start an RTL paragraph at level two.
uint32_t blood_linux_bidi(const uint8_t *s, size_t len, uint8_t *out, size_t cap) {
    if (!len || len > INT32_MAX) return 0;
    if (!cap) {
        for (size_t i = 0; i < len; ++i) {
            if (s[i] < 0xd6) continue;
            uint32_t c = ui_utf8_scalar_at(s, (uint32_t)len, (uint32_t)i);
            if ((c >= 0x590 && c <= 0x8ff) || c == 0x200f || (c >= 0x202a && c <= 0x202e)
                || (c >= 0x2066 && c <= 0x2069) || (c >= 0xfb1d && c <= 0xfdff) || (c >= 0xfe70 && c <= 0xfefc)
                || (c >= 0x10800 && c <= 0x10fff) || (c >= 0x1e800 && c <= 0x1eeff)) return 1;
        }
        return 0;
    }
    if (cap < len) return 0;
    FriBidiChar *chars = malloc(len * sizeof(*chars));
    FriBidiCharType *types = malloc(len * sizeof(*types));
    FriBidiBracketType *pairs = malloc(len * sizeof(*pairs));
    FriBidiLevel *levels = malloc(len * sizeof(*levels));
    size_t at = 0;
    if (chars && types && pairs && levels) {
        while (at < len) {
            const uint8_t *nl = memchr(s + at, '\n', len - at);
            size_t end = nl ? (size_t)(nl - s) + 1 : len;
            int n = fribidi_charset_to_unicode(FRIBIDI_CHAR_SET_UTF8, (const char *)s + at, (int)(end - at), chars);
            if (n <= 0 || (size_t)n > end - at) break;
            fribidi_get_bidi_types(chars, n, types);
            fribidi_get_bracket_types(chars, n, types, pairs);
            FriBidiParType base = FRIBIDI_PAR_ON;
            if (!fribidi_get_par_embedding_levels_ex(types, pairs, n, &base, levels)) break;
            for (int i = 0; i < n && at < end; ++i) {
                uint8_t level = (uint8_t)levels[i] | (FRIBIDI_IS_RTL(base) ? 128 : 0);
                do { out[at++] = level; } while (at < end && (s[at] & 192) == 128);
            }
            if (at != end) break;
        }
    }
    free(chars);
    free(types);
    free(pairs);
    free(levels);
    return at == len;
}
#if UI_LINUX_HAS_TEXT
UI_LINUX_DEP_LIB("harfbuzz");
UI_LINUX_DEP_LIB("fontconfig");
UI_LINUX_DEP_LIB("freetype");
#include <math.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <fontconfig/fontconfig.h>
#include "fc_linux.h"
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MODULE_H
#include FT_OUTLINE_H
#include FT_SIZES_H
#include FT_TRUETYPE_TABLES_H
#include FT_TRUETYPE_TAGS_H
#include <fontconfig/fcfreetype.h>
#include <hb.h>
#include <hb-ft.h>
#include "face_style_linux.h"
#include "hb_linux.h"

#define FONT_CACHE   96u
// The glyph map is open-addressed; GLYPH_BITS sizes it, a power of two.
#define GLYPH_BITS   14u
#define GLYPH_CAP    (1u << GLYPH_BITS)
#define SHAPE_INIT_CAP 4096u
#define PATH_CAP     1024u
// Largest glyph that fits an empty atlas with its 1 px border under shelf + dim + 1 < UI_ATLAS_DIM.
#define GLYPH_MAX_PX        (UI_ATLAS_DIM - 3u)
// Above 128 px, keep one raster per glyph instead of four subpixel bins (matches metal_mac.m).
#define GLYPH_SINGLE_BIN_PX 128u
// Slots from UI_FACE_SLOTS on are system faces found for characters a run's own face lacks.
#define MORE_FACES   64u
#define LANGS        4u           // the CJK_* languages
#define FOUND_BITS   10u
#define RUN_BITS     12u
#define RUN_PROBES   8u
#define RUN_ARENA    (256u * 1024u)

// Where a face slot's glyphs come from: a font file and the face inside it.
typedef struct {
    char path[PATH_CAP];
    int  index;
    bool set;
    UiFaceStyle st;
} FaceFile;

// One face at one pixel size. key is (slot << 20) | (pixel size in 64ths).
typedef struct {
    uint32_t   key;
    UiSizedFace face;
    float      ascent_px;
    float      descent_px;
    float      line_px;
    float      cap_px;
    float      lift;         // how far up a picture of it is drawn, to start on a whole pixel
    // Its own TrueType programs fit its glyphs to the pixel grid; without them they are drawn as designed.
    bool       programs;
    // Its shapes are icons, large enough for Ink.quarters.
    bool       icons;
    // They are run as fit_small says.
    bool       small;
    // The same size for the older interpreter: a size that changes hands runs the face's program again.
    FT_Size    old;
    // Its glyphs stand on whole pixels, as Rune has a small Chinese, Japanese or Korean face's.
    bool       whole_pens;
    uint64_t   last_use;
    bool       used;
    // The slot's style: its features shape with it, and oblique slants its rasters.
    const UiFaceStyle *st;
} SizedFont;

typedef struct {
    uint64_t key;
    uint16_t x, y, w, h;
    int16_t  bx, by;
    bool     used;
    // In the colour atlas.
    bool     color;
} GlyphEntry;

// One shaped glyph: the slot of its face, its id there, its advance and offsets in pixels.
typedef struct {
    uint32_t gid;
    uint32_t cluster;
    float    adv, dx, dy;
    uint32_t slot;
    bool     blank;
} Shaped;

// A run as it was shaped, by its slot, its size and its bytes, which are in the arena with its
// glyphs: Shaped first, then the bytes. gen is the arena's, or 0 for none.
typedef struct {
    uint32_t gen;
    uint32_t hash;
    uint32_t off;
    uint32_t len;
    uint32_t n;
    uint16_t face, size_milli;
    float    width;
    // How its direction was come by (shape), and whether it runs from the right.
    uint8_t  way;
    bool     rtl;
} RunEntry;

// The runs of the frames before. Two arenas take turns: when one is full the older one is emptied,
// and a run found in the older is copied over, so what is on screen stays.
typedef struct {
    RunEntry  slots[1u << RUN_BITS];
    uint8_t  *arena[2];
    uint32_t  used, now, gen[2], last;
} RunCache;

struct UiText {
    UiOpenFaces  files;
    float        scale;
    FaceFile     faces[UI_FACE_SLOTS];
    // The system slots (below UI_FACE_USER) Fontconfig has been asked for. Nothing is asked of it
    // before a run needs it: reading its settings and finding a few faces takes longer than all
    // the rest of a first frame, and an app that brings its own fonts may never need one.
    bool         asked[UI_FACE_USER];
    // What each face registered with `#fallback` covers, once a character has been missed, and the
    // system faces found so far, which are added to and never moved. more_mu guards everything down
    // to found: the measurer asks from other threads.
    FcCharSet   *covers[UI_FACE_SLOTS];
    pthread_mutex_t more_mu;
    FaceFile     more[MORE_FACES];
    FcCharSet   *more_covers[MORE_FACES];
    uint32_t     more_n;
    // Slots of the faces tried in order, regular and bold; the maths and the emoji face.
    uint32_t     usual[2][6], maths, emoji;
    uint32_t     east[LANGS][3];     // the face of each CJK_* language, regular, medium and bold
    bool         east_looked[LANGS];
    bool         looked;
    // A character's system face, by the character and whether it is bold and slanted.
    struct { uint32_t key, slot; } found[1u << FOUND_BITS];
    SizedFont    fonts[FONT_CACHE];
    uint64_t     clock;
    GlyphEntry   glyphs[GLYPH_CAP];
    uint8_t     *atlas;
    uint32_t     shelf_x, shelf_y, shelf_h;
    uint32_t     dirty_y0, dirty_y1;
    // How many times the atlas was emptied: a place in it is one glyph's for as long as this stays.
    uint32_t     atlas_age;
    // Any glyph was ever made.
    bool         drew;
    // Colour glyphs, made on the first: sRGB texels, premultiplied as they are encoded.
    uint8_t     *color_atlas;
    uint32_t     color_x, color_y, color_h;
    bool         color_dirty;
    // Set when a glyph did not fit: the next frame starts the atlas over before it shapes.
    bool         atlas_full;
    hb_buffer_t *buf;
    // srgb_to_lin of every byte.
    float        lin[256];
    RunCache     run_cache;
    // The run shaped last: in the cache, or in shaped.
    const Shaped *line;
    Shaped      *shaped;
    uint32_t     shaped_cap;
};

static float srgb_to_lin(uint8_t c) {
    float s = (float)c / 255.0f;
    return s <= 0.04045f ? s / 12.92f : powf((s + 0.055f) / 1.055f, 2.4f);
}

// The Fontconfig weight of system weight w (0 regular, 1 medium, 2 semibold, 3 bold).
static int fc_weight(uint32_t w) {
    return w == 0 ? FC_WEIGHT_REGULAR : (w == 1 ? FC_WEIGHT_MEDIUM : (w == 2 ? FC_WEIGHT_SEMIBOLD : FC_WEIGHT_BOLD));
}

// The file Fontconfig answers for 'name' (a family, or a PostScript name when 'object' is
// FC_POSTSCRIPT_NAME) at 'weight'. With 'exact', only a face whose own name is 'name' counts:
// Fontconfig always answers something, so a substitute would otherwise pass for the family asked.
// 'italic' asks for the family's italic, leaning the face when it has none. 'cp' other than 0 asks
// for a face with that character; 'covers' takes what the face covers.
static bool fc_find_for(const char *object, const char *name, int weight, bool exact, bool italic, uint32_t cp, FaceFile *out, FcCharSet **covers) {
    FcPattern *pat = FcPatternCreate();
    if (!pat) return false;
    FcPatternAddString(pat, object, (const FcChar8 *)name);
    bool postscript = strcmp(object, FC_POSTSCRIPT_NAME) == 0;
    if (postscript) {
#ifdef FC_VARIABLE
        FcPatternAddBool(pat, FC_VARIABLE, FcFalse);
#endif
    } else {
        if (italic) FcPatternAddInteger(pat, FC_SLANT, FC_SLANT_ITALIC);
        if (cp != 0u) {
            FcCharSet *want = FcCharSetCreate();
            if (want) {
                FcCharSetAddChar(want, cp);
                FcPatternAddCharSet(pat, FC_CHARSET, want);
                FcCharSetDestroy(want);
            }
            FcPatternAddBool(pat, FC_SCALABLE, FcTrue);
            FcPatternAddBool(pat, FC_COLOR, FcFalse);
        }
        FcPatternAddInteger(pat, FC_WEIGHT, weight);
        FcConfigSubstitute(NULL, pat, FcMatchPattern);
    }
    FcDefaultSubstitute(pat);
    FcResult res = FcResultNoMatch;
    FcPattern *m = FcFontMatch(NULL, pat, &res);
    bool ok = false;
    if (m) {
        FcChar8 *file = NULL;
        int index = 0;
        if (FcPatternGetString(m, FC_FILE, 0, &file) == FcResultMatch && file &&
            (!exact || ui_fc_name_matches(m, object, name))) {
            if (FcPatternGetInteger(m, FC_INDEX, 0, &index) != FcResultMatch) index = 0;
            if (index >= 0 && !(postscript && ui_fc_is_variable(m))) {
                snprintf(out->path, sizeof(out->path), "%s", (const char *)file);
                out->index = index;
                out->set = true;
                ok = true;
                int slant = FC_SLANT_ROMAN;
                if (italic && (FcPatternGetInteger(m, FC_SLANT, 0, &slant) != FcResultMatch || slant == FC_SLANT_ROMAN)) out->st.oblique = true;
                FcCharSet *cs = NULL;
                if (covers && FcPatternGetCharSet(m, FC_CHARSET, 0, &cs) == FcResultMatch && cs) *covers = FcCharSetCopy(cs);
            }
        }
        FcPatternDestroy(m);
    }
    FcPatternDestroy(pat);
    return ok;
}

static bool fc_find(const char *object, const char *name, int weight, bool exact, FaceFile *out) {
    return fc_find_for(object, name, weight, exact, false, 0u, out, NULL);
}

static void start_shelves(UiText *t) {
    t->shelf_x = 1; t->shelf_y = 1; t->shelf_h = 0;
    t->color_x = 1; t->color_y = 1; t->color_h = 0;
    t->atlas_full = false;
}

static void forget_glyphs(UiText *t) {
    memset(t->glyphs, 0, sizeof(t->glyphs));
    // Only the rows that hold something: the rest was never written.
    uint32_t used = t->shelf_y + t->shelf_h + 1u;
    if (used > UI_ATLAS_DIM) used = UI_ATLAS_DIM;
    memset(t->atlas, 0, (size_t)used * UI_ATLAS_DIM);
    t->dirty_y0 = 0; t->dirty_y1 = used;
    if (t->color_atlas) memset(t->color_atlas, 0, (size_t)UI_COLOR_ATLAS_DIM * UI_COLOR_ATLAS_DIM * 4u);
    t->color_dirty = t->color_atlas != NULL;
    start_shelves(t);
    t->atlas_age++;
}

// A run is shaped anew after its faces, their features or the scale change.
static void forget_runs(UiText *t) {
    RunCache *c = &t->run_cache;
    c->gen[0] = 0u;
    c->gen[1] = 0u;
    c->used = 0u;
}

static void drop_font(SizedFont *f) {
    if (f->old) FT_Done_Size(f->old);
    ui_face_drop(&f->face);
    memset(f, 0, sizeof(*f));
}

// Has Fontconfig find a system slot's face, the first time one is asked for.
static void find_system(UiText *t, uint32_t slot) {
    if (slot >= UI_FACE_USER || t->asked[slot]) return;
    t->asked[slot] = true;
    FaceFile found = { .set = false };
    if (slot < 4u) fc_find(FC_FAMILY, "sans-serif", fc_weight(slot), false, &found);
    else if (slot == UI_FACE_LIGHT) fc_find(FC_FAMILY, "sans-serif", FC_WEIGHT_LIGHT, false, &found);
    else if (slot == UI_FACE_MONO || slot == UI_FACE_TABULAR_MONO) fc_find(FC_FAMILY, "monospace", FC_WEIGHT_REGULAR, false, &found);
    if (slot == 0u && !found.set) fprintf(stderr, "ui text: Fontconfig found no sans-serif face\n");
    pthread_mutex_lock(&t->more_mu);
    t->faces[slot] = found;
    pthread_mutex_unlock(&t->more_mu);
}

UiText *ui_text_create(float scale) {
    UiText *t = calloc(1, sizeof(UiText));
    if (!t) return NULL;
    pthread_mutex_init(&t->more_mu, NULL);
    t->atlas = calloc((size_t)UI_ATLAS_DIM * UI_ATLAS_DIM, 1);
    t->buf = hb_buffer_create();
    t->shaped_cap = SHAPE_INIT_CAP;
    t->shaped = calloc(SHAPE_INIT_CAP, sizeof(Shaped));
    if (!t->atlas || !t->shaped || !hb_buffer_allocation_successful(t->buf) || FT_Init_FreeType(&t->files.ft) != 0) {
        ui_text_destroy(t);
        return NULL;
    }
    for (uint32_t i = 0; i < 256u; i++) t->lin[i] = srgb_to_lin((uint8_t)i);
    t->scale = (isfinite(scale) && scale >= 0.25f) ? scale : 1.0f;
    // All of it is zero, as a new texture is: emptying it would only take 4 MB before it's needed.
    start_shelves(t);
    t->dirty_y0 = UI_ATLAS_DIM;
    return t;
}

void ui_text_destroy(UiText *t) {
    if (!t) return;
    for (uint32_t i = 0; i < FONT_CACHE; i++) {
        if (t->fonts[i].used) drop_font(&t->fonts[i]);
    }
    if (t->buf) hb_buffer_destroy(t->buf);
    ui_faces_close(&t->files);
    if (t->files.ft) FT_Done_FreeType(t->files.ft);
    for (uint32_t i = 0; i < UI_FACE_SLOTS; i++) if (t->covers[i]) FcCharSetDestroy(t->covers[i]);
    for (uint32_t i = 0; i < t->more_n; i++) if (t->more_covers[i]) FcCharSetDestroy(t->more_covers[i]);
    pthread_mutex_destroy(&t->more_mu);
    free(t->run_cache.arena[0]);
    free(t->run_cache.arena[1]);
    free(t->color_atlas);
    free(t->atlas);
    free(t->shaped);
    free(t);
}

void ui_text_set_scale(UiText *t, float scale) {
    if (!t || !isfinite(scale) || scale < 0.25f || scale == t->scale) return;
    // Faces are sized in pixels, and glyphs rasterized at the old scale would draw at the wrong size.
    t->scale = scale;
    forget_runs(t);
    for (uint32_t i = 0; i < FONT_CACHE; i++) {
        if (t->fonts[i].used) drop_font(&t->fonts[i]);
    }
    t->atlas_full = t->drew;
}

bool ui_text_begin_frame(UiText *t) {
    if (!t || !t->atlas_full) return false;
    forget_glyphs(t);
    return true;
}

bool ui_text_register_face(UiText *t, uint32_t face, const uint8_t *spec, uint64_t spec_len, uint32_t weight) {
    if (!t || face < UI_FACE_USER || face >= UI_FACE_SLOTS || !spec || spec_len == 0 || spec_len >= PATH_CAP) return false;
    if (memchr(spec, 0, (size_t)spec_len) != NULL) return false;
    char name[PATH_CAP];
    bool oblique = false, italic = false, fallback = false;
    spec_len = ui_face_spec_split(spec, spec_len, &oblique, &italic, &fallback);
    memcpy(name, spec, (size_t)spec_len);
    name[spec_len] = 0;
    FaceFile found = { .set = false };
    if (memchr(name, '/', (size_t)spec_len)) {
        // A spec with a slash is a font file; it counts only when FreeType opens a face in it.
        if (ui_face_opens(&t->files, name)) {
            snprintf(found.path, sizeof(found.path), "%s", name);
            found.set = true;
        }
    } else {
        int w = fc_weight(weight > 3 ? 3 : weight);
        // Fontconfig's generic families name no font of their own: whatever the machine answers
        // for one is the answer. Any other name must be a font that is installed.
        const char *generic = strcasecmp(name, "sans-serif") == 0 ? "sans-serif"
            : strcasecmp(name, "serif") == 0 ? "serif"
            : strcasecmp(name, "monospace") == 0 ? "monospace"
            : strcasecmp(name, "system-ui") == 0 ? "system-ui" : NULL;
        if (generic) fc_find_for(FC_FAMILY, generic, w, false, italic, 0u, &found, NULL);
        else if (!fc_find_for(FC_FAMILY, name, w, true, italic, 0u, &found, NULL)) fc_find(FC_POSTSCRIPT_NAME, name, w, true, &found);
    }
    // Whatever the slot held before, no glyph or sized face made from it is used again.
    for (uint32_t i = 0; i < FONT_CACHE; i++) {
        if (t->fonts[i].used && (t->fonts[i].key >> 20) == face) drop_font(&t->fonts[i]);
    }
    t->atlas_full = true;
    forget_runs(t);
    if (found.set) {
        // The slot's features outlive a rebind to another file.
        UiFaceStyle kept = t->faces[face].st;
        // A variable file is one file for every weight: the slot says which.
        found.st.wght = ui_face_wght(weight);
        found.st.oblique = found.st.oblique || oblique;
        found.st.italic = italic;
        found.st.fallback = fallback;
        found.st.nfeat = kept.nfeat;
        memcpy(found.st.feats, kept.feats, sizeof(kept.feats));
        memcpy(found.st.feats_src, kept.feats_src, sizeof(kept.feats_src));
    }
    pthread_mutex_lock(&t->more_mu);
    if (t->covers[face]) FcCharSetDestroy(t->covers[face]);
    t->covers[face] = NULL;
    t->faces[face] = found;
    pthread_mutex_unlock(&t->more_mu);
    return found.set;
}

bool ui_text_face_features(UiText *t, uint32_t face, const uint8_t *features, uint64_t features_len) {
    if (!t || face < UI_FACE_USER || face >= UI_FACE_SLOTS || (!features && features_len != 0)) return false;
    forget_runs(t);
    // A rejected list leaves the slot's features as they were.
    return ui_face_parse_features(features, features_len, &t->faces[face].st);
}

const UiFaceStyle *ui_text_face_style(const UiText *t, uint32_t face) {
    if (!t || face >= UI_FACE_SLOTS || !t->faces[face].set) return NULL;
    return &t->faces[face].st;
}

// Slot 'slot' at 'size_milli', made on first use and kept in a small LRU; a slot nobody filled
// is the regular sans.
// Whether the face draws with its own programs at 'ppem', as Rune's does (windfoil.rs, FaceKind::Hinted):
// it has a font program, and its `gasp` table, when there is one, asks for grid fitting at that size.
static bool runs_programs(FT_Face face, float ppem) {
    FT_ULong size = 0;
    if (FT_Load_Sfnt_Table(face, TTAG_fpgm, 0, NULL, &size) != 0 || size == 0u) return false;
    uint8_t gasp[4 + 4 * 16];
    size = 0;
    if (FT_Load_Sfnt_Table(face, TTAG_gasp, 0, NULL, &size) != 0 || size < 4u) return true;
    if (size > sizeof(gasp)) size = sizeof(gasp);
    if (FT_Load_Sfnt_Table(face, TTAG_gasp, 0, gasp, &size) != 0) return true;
    uint32_t n = (uint32_t)gasp[2] << 8 | gasp[3], px = (uint32_t)lrintf(ppem);
    for (uint32_t i = 0; i < n && 8u + 4u * i <= size; i++) {
        const uint8_t *r = gasp + 4u + 4u * i;
        if (px <= ((uint32_t)r[0] << 8 | r[1])) return (r[3] & 5u) != 0u;
    }
    return true;
}

// How much of each pixel an outline covers. FreeType cuts a curve into so few lines that a pixel is up
// to a twelfth out, and drawing it larger to be nearer costs more than running the font's programs.
// A cell holds how much more is covered from its pixel on, so a row adds up from its left.
typedef struct {
    float      few[2048], *cells;
    uint32_t   w, h;
    FT_Pos     left, top;
    float      x, y;
    // Lines start and end on quarters of a row, as Skia's do: Rune draws its icons so. Strokes of
    // about a pixel it draws another way, which plain area is nearer to.
    bool       quarters;
} Ink;

static void ink_line(Ink *k, float x1, float y1) {
    float x0 = k->x, y0 = k->y, way = 1.0f;
    k->x = x1; k->y = y1;
    if (k->quarters) { y0 = floorf(y0 * 4.0f + 0.5f) * 0.25f; y1 = floorf(y1 * 4.0f + 0.5f) * 0.25f; }
    if (y0 == y1) return;
    if (y0 > y1) { float s = x0; x0 = x1; x1 = s; s = y0; y0 = y1; y1 = s; way = -1.0f; }
    float slope = (x1 - x0) / (y1 - y0), x = x0;
    for (uint32_t r = (uint32_t)y0; r < k->h && (float)r < y1; r++) {
        float *row = k->cells + (size_t)r * (k->w + 2u);
        float tall = fminf((float)r + 1.0f, y1) - fmaxf((float)r, y0);
        float end = fmaxf(fminf(x + slope * tall, (float)k->w), 0.0f);
        float a = fminf(x, end), b = fmaxf(x, end), d = tall * way;
        uint32_t i = (uint32_t)a, last = (uint32_t)ceilf(b);
        if (last <= i + 1u) {
            float right = d * (0.5f * (a + b) - (float)i);
            row[i] += d - right;
            row[i + 1u] += right;
        } else {
            float per = 1.0f / (b - a), in = 1.0f - (a - (float)i), out = b - (float)last + 1.0f;
            float first = 0.5f * per * in * in, tail = 0.5f * per * out * out;
            row[i] += d * first;
            if (last == i + 2u) {
                row[i + 1u] += d * (1.0f - first - tail);
            } else {
                float next = per * (1.5f - (a - (float)i));
                row[i + 1u] += d * (next - first);
                for (uint32_t c = i + 2u; c + 1u < last; c++) row[c] += d * per;
                row[last - 1u] += d * (1.0f - (next + (float)(last - i - 3u) * per) - tail);
            }
            row[last] += d * tail;
        }
        x = end;
    }
}

static float ink_x(const Ink *k, FT_Pos x) { return (float)(x - k->left * 64) / 64.0f; }
static float ink_y(const Ink *k, FT_Pos y) { return (float)(k->top * 64 - y) / 64.0f; }

static int ink_move(const FT_Vector *to, void *at) {
    Ink *k = at;
    k->x = ink_x(k, to->x); k->y = ink_y(k, to->y);
    return 0;
}

static int ink_to(const FT_Vector *to, void *at) {
    Ink *k = at;
    ink_line(k, ink_x(k, to->x), ink_y(k, to->y));
    return 0;
}

// A curve is cut into lines that stay within a 64th of a pixel of it.
static int ink_conic(const FT_Vector *c, const FT_Vector *to, void *at) {
    Ink *k = at;
    float x0 = k->x, y0 = k->y, x1 = ink_x(k, c->x), y1 = ink_y(k, c->y), x2 = ink_x(k, to->x), y2 = ink_y(k, to->y);
    float bx = x0 - 2.0f * x1 + x2, by = y0 - 2.0f * y1 + y2;
    int n = (int)ceilf(sqrtf(16.0f * sqrtf(bx * bx + by * by)));
    for (int i = 1; i < n; i++) {
        float t = (float)i / (float)n;
        ink_line(k, x0 + t * (2.0f * (x1 - x0) + t * bx), y0 + t * (2.0f * (y1 - y0) + t * by));
    }
    ink_line(k, x2, y2);
    return 0;
}

static int ink_cubic(const FT_Vector *c, const FT_Vector *d, const FT_Vector *to, void *at) {
    Ink *k = at;
    float x0 = k->x, y0 = k->y, x1 = ink_x(k, c->x), y1 = ink_y(k, c->y), x2 = ink_x(k, d->x), y2 = ink_y(k, d->y), x3 = ink_x(k, to->x), y3 = ink_y(k, to->y);
    float bend = fmaxf(hypotf(x0 - 2.0f * x1 + x2, y0 - 2.0f * y1 + y2), hypotf(x1 - 2.0f * x2 + x3, y1 - 2.0f * y2 + y3));
    int n = (int)ceilf(sqrtf(48.0f * bend));
    for (int i = 1; i < n; i++) {
        float t = (float)i / (float)n, u = 1.0f - t, a = u * u * u, b = 3.0f * u * u * t, e = 3.0f * u * t * t, g = t * t * t;
        ink_line(k, a * x0 + b * x1 + e * x2 + g * x3, a * y0 + b * y1 + e * y2 + g * y3);
    }
    ink_line(k, x3, y3);
    return 0;
}

// False for a glyph too large to keep, or with no memory for it. 'cells' is 'few' or to be freed.
static bool ink_of(FT_Outline *o, Ink *k) {
    static const FT_Outline_Funcs funcs = { ink_move, ink_to, ink_conic, ink_cubic, 0, 0 };
    FT_BBox box;
    FT_Outline_Get_CBox(o, &box);
    k->cells = k->few;
    k->left = box.xMin >> 6; k->top = (box.yMax + 63) >> 6;
    FT_Pos w = ((box.xMax + 63) >> 6) - k->left, h = k->top - (box.yMin >> 6);
    if (o->n_points == 0 || w <= 0 || h <= 0) return true;
    if (w > (FT_Pos)GLYPH_MAX_PX || h > (FT_Pos)GLYPH_MAX_PX) return false;
    size_t n = (size_t)(w + 2) * (size_t)h;
    if (n > sizeof(k->few) / sizeof(k->few[0]) && !(k->cells = calloc(n, sizeof(float)))) { k->cells = k->few; return false; }
    k->w = (uint32_t)w; k->h = (uint32_t)h;
    if (FT_Outline_Decompose(o, &funcs, k) == 0) return true;
    if (k->cells != k->few) free(k->cells);
    return false;
}

// Loads a glyph fitted to the rows of the grid as Rune fits it below 21 pixels: FreeType's version 40
// thickens or thins a stroke to whole pixels there (Liberation's programs ask what draws them), and
// its version 35 doesn't, but moves points sideways too. So the heights are the old one's and the
// rest is the new one's. That's Rune's outline for every glyph of Liberation Sans and Serif and of
// Charter from 11 to 29 pixels; from 21 the two versions agree. False for a glyph with no outline.
static bool fit_small(FT_Library lib, SizedFont *f, FT_UInt gid) {
    FT_Face face = f->face.ft;
    FT_Size mine = face->size;
    FT_UInt old = 35u, now = 40u;
    if (!f->old) {
        if (FT_New_Size(face, &f->old) != 0) { f->old = NULL; return false; }
        FT_Activate_Size(f->old);
        (void)ui_face_set_size(face, f->key & 0xfffffu);
    }
    FT_Activate_Size(f->old);
    bool ok = FT_Property_Set(lib, "truetype", "interpreter-version", &old) == 0
        && FT_Load_Glyph(face, gid, FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_BITMAP) == 0 && face->glyph->format == FT_GLYPH_FORMAT_OUTLINE;
    (void)FT_Property_Set(lib, "truetype", "interpreter-version", &now);
    FT_Activate_Size(mine);
    int n = ok ? (int)face->glyph->outline.n_points : 0;
    FT_Pos few[256], *y = n > 256 ? malloc((size_t)n * sizeof(*y)) : few;
    if (!ok || !y) return false;
    for (int i = 0; i < n; i++) y[i] = face->glyph->outline.points[i].y;
    ok = FT_Load_Glyph(face, gid, FT_LOAD_NO_AUTOHINT | FT_LOAD_NO_BITMAP) == 0 && (int)face->glyph->outline.n_points == n;
    for (int i = 0; ok && i < n; i++) face->glyph->outline.points[i].y = y[i];
    if (y != few) free(y);
    return ok;
}

// Whether the face says it is for Han, kana or Hangul (windfoil.rs, FaceKind::Cjk).
static bool draws_cjk(FT_Face face) {
    const TT_OS2 *os2 = FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
    return os2 && (os2->ulUnicodeRange2 & (1u << 17 | 1u << 24 | 1u << 27)) != 0u;
}

static SizedFont *get_font(UiText *t, uint32_t slot, uint16_t size_milli) {
    // A zero size is the invalid/non-positive sentinel: draw nothing, never clamp up to 6 pt.
    if (!t || size_milli == 0u) return NULL;
    const FaceFile *ff;
    if (slot >= UI_FACE_SLOTS && slot < UI_FACE_SLOTS + MORE_FACES) {
        ff = &t->more[slot - UI_FACE_SLOTS];
    } else {
        find_system(t, slot);
        if (slot >= UI_FACE_SLOTS || !t->faces[slot].set) {
            slot = 0;
            find_system(t, 0);
        }
        ff = &t->faces[slot];
    }
    float pt = (float)size_milli / 64.0f;
    if (pt < 6.0f) pt = 6.0f;
    float q6 = roundf(pt * t->scale * 64.0f);
    uint32_t px_q6 = q6 < 384.0f ? 384u : (q6 > 1048575.0f ? 1048575u : (uint32_t)q6);
    uint32_t key = (slot << 20) | px_q6;
    uint32_t free_ix = FONT_CACHE, cold = FONT_CACHE;
    for (uint32_t i = 0; i < FONT_CACHE; i++) {
        SizedFont *f = &t->fonts[i];
        if (f->used && f->key == key) {
            f->last_use = ++t->clock;
            return f;
        }
        if (!f->used) {
            if (free_ix == FONT_CACHE) free_ix = i;
        } else if (cold == FONT_CACHE || f->last_use < t->fonts[cold].last_use) {
            cold = i;
        }
    }
    // Evicting a sized face leaves the atlas alone: a raster stays keyed by slot, size and glyph,
    // and the face made again for that key is the same face.
    SizedFont *f = &t->fonts[free_ix < FONT_CACHE ? free_ix : cold];
    if (f->used) drop_font(f);
    UiSizedFace made;
    if (!ff->set || !ui_face_sized(&t->files, ff->path, ff->index, px_q6, &ff->st, pt, &made)) return NULL;
    FT_Face face = made.ft;
    f->key = key;
    f->st = &ff->st;
    f->face = made;
    f->ascent_px = (float)face->size->metrics.ascender / 64.0f;
    f->descent_px = -(float)face->size->metrics.descender / 64.0f;
    f->line_px = fmaxf((float)face->size->metrics.height / 64.0f, f->ascent_px + f->descent_px);
    float cap_px = 0.0f;
    const TT_OS2 *os2 = (const TT_OS2 *)FT_Get_Sfnt_Table(face, FT_SFNT_OS2);
    if (os2 && os2->version >= 2u && os2->version != 0xFFFFu && os2->sCapHeight > 0 && face->units_per_EM > 0u) {
        cap_px = (float)FT_MulFix(os2->sCapHeight, face->size->metrics.y_scale) / 64.0f;
    }
    if (!(cap_px > 0.0f)) {
        FT_UInt h_gid = FT_Get_Char_Index(face, 'H');
        if (h_gid != 0u && FT_Load_Glyph(face, h_gid, FT_LOAD_DEFAULT | FT_LOAD_TARGET_LIGHT) == 0) {
            if (face->glyph->metrics.horiBearingY > 0) {
                cap_px = (float)face->glyph->metrics.horiBearingY / 64.0f;
            } else if (face->glyph->metrics.height > 0) {
                cap_px = (float)face->glyph->metrics.height / 64.0f;
            }
        }
    }
    f->cap_px = cap_px > 0.0f ? cap_px : 0.0f;
    f->programs = runs_programs(face, (float)px_q6 / 64.0f);
    // A font of private characters alone is one of icons. Mdow's have strokes of 1.5 on a grid of 24.
    f->icons = os2 && os2->usFirstCharIndex >= 0xE000u && px_q6 > 18u * 64u;
    f->small = f->programs && px_q6 < 21u * 64u;
    f->whole_pens = px_q6 <= 24u * 64u && draws_cjk(face);
    f->last_use = ++t->clock;
    f->used = true;
    return f;
}

static uint8_t lin_to_srgb(float l) {
    float c = l <= 0.0031308f ? l * 12.92f : 1.055f * powf(l, 1.0f / 2.4f) - 0.055f;
    return (uint8_t)lrintf(fminf(fmaxf(c, 0.0f), 1.0f) * 255.0f);
}

// A colour bitmap brought to size 'fix' into the colour atlas, each texel the mean of what it
// covers. Its size and place are cut to whole pixels, as Rune cuts them, and all of it is in them.
// False when the atlas is full.
static bool raster_color(UiText *t, GlyphEntry *e, const FT_GlyphSlot g, float fix) {
    const FT_Bitmap *bm = &g->bitmap;
    uint32_t w = (uint32_t)((float)bm->width * fix), h = (uint32_t)((float)bm->rows * fix);
    if (w == 0u || h == 0u || w > GLYPH_MAX_PX || h > GLYPH_MAX_PX || !bm->buffer || bm->pitch < (int)bm->width * 4) return true;
    float sx = (float)bm->width / (float)w, sy = (float)bm->rows / (float)h;
    if (!t->color_atlas) t->color_atlas = calloc((size_t)UI_COLOR_ATLAS_DIM * UI_COLOR_ATLAS_DIM, 4u);
    if (!t->color_atlas) return true;
    if (t->color_x + w + 1u >= UI_COLOR_ATLAS_DIM) {
        t->color_x = 1u;
        t->color_y += t->color_h + 1u;
        t->color_h = 0u;
    }
    if (t->color_y + h + 1u >= UI_COLOR_ATLAS_DIM) return false;
    for (uint32_t y = 0; y < h; y++) {
        float y0 = (float)y * sy, y1 = fminf((float)(y + 1u) * sy, (float)bm->rows);
        for (uint32_t x = 0; x < w; x++) {
            float x0 = (float)x * sx, x1 = fminf((float)(x + 1u) * sx, (float)bm->width);
            float sum[4] = { 0.0f, 0.0f, 0.0f, 0.0f }, all = 0.0f;
            for (uint32_t r = (uint32_t)y0; r < bm->rows && (float)r < y1; r++) {
                float hy = fminf(y1, (float)r + 1.0f) - fmaxf(y0, (float)r);
                const uint8_t *row = bm->buffer + (size_t)r * (size_t)bm->pitch;
                for (uint32_t c = (uint32_t)x0; c < bm->width && (float)c < x1; c++) {
                    float k = hy * (fminf(x1, (float)c + 1.0f) - fmaxf(x0, (float)c));
                    const uint8_t *px = row + (size_t)c * 4u;
                    all += k;
                    if (px[3] == 0u) continue;
                    // FreeType's texels are blue, green, red and alpha, multiplied as they are encoded.
                    float a = (float)px[3] / 255.0f;
                    for (uint32_t i = 0; i < 3u; i++) {
                        float v = fminf((float)px[2u - i] / (float)px[3], 1.0f);
                        sum[i] += k * a * srgb_to_lin((uint8_t)lrintf(v * 255.0f));
                    }
                    sum[3] += k * a;
                }
            }
            uint8_t *out = t->color_atlas + ((size_t)(t->color_y + y) * UI_COLOR_ATLAS_DIM + t->color_x + x) * 4u;
            float whole = fmaxf(all, 1e-6f);
            for (uint32_t i = 0; i < 3u; i++) out[i] = sum[3] > 0.0f ? (uint8_t)lrintf((float)lin_to_srgb(sum[i] / sum[3]) * fminf(sum[3] / whole, 1.0f)) : 0u;
            out[3] = (uint8_t)lrintf(fminf(sum[3] / whole, 1.0f) * 255.0f);
        }
    }
    e->color = true;
    e->x = (uint16_t)t->color_x; e->y = (uint16_t)t->color_y; e->w = (uint16_t)w; e->h = (uint16_t)h;
    e->bx = (int16_t)((float)g->bitmap_left * fix); e->by = (int16_t)((float)g->bitmap_top * fix);
    t->color_x += w + 1u;
    if (h > t->color_h) t->color_h = h;
    t->color_dirty = true;
    return true;
}

static const GlyphEntry *raster(UiText *t, SizedFont *f, uint32_t gid, uint32_t subbin) {
    // slot and size 25 bits | glyph 24 | subpixel bin 2.
    uint64_t key = ((uint64_t)f->key << 26) | ((uint64_t)(gid & 0xFFFFFFu) << 2) | (uint64_t)(subbin & 3u);
    uint32_t home = (uint32_t)((key * 0x9E3779B97F4A7C15uLL) >> (64u - GLYPH_BITS));
    uint32_t ix = GLYPH_CAP;
    for (uint32_t probe = 0; probe < 64u; probe++) {
        uint32_t i = (home + probe) & (GLYPH_CAP - 1u);
        if (!t->glyphs[i].used) { ix = i; break; }
        if (t->glyphs[i].key == key) return &t->glyphs[i];
    }
    // 64 occupied probes is a saturated map, not a missing glyph: start over on the next frame.
    if (ix == GLYPH_CAP) { t->atlas_full = true; return NULL; }
    GlyphEntry *e = &t->glyphs[ix];
    t->drew = true;

    ui_face_use(&f->face);
    FT_Vector delta = { (FT_Pos)(subbin * 16u), (FT_Pos)lrintf(f->lift * 64.0f) };
    FT_Matrix lean = { 0x10000, UI_FACE_OBLIQUE_SHEAR, 0, 0x10000 };
    bool color = FT_HAS_COLOR(f->face.ft);
    FT_Error err = 0;
    if (f->small && !color && fit_small(t->files.ft, f, gid)) {
        if (f->st && f->st->oblique) FT_Outline_Transform(&f->face.ft->glyph->outline, &lean);
        FT_Outline_Translate(&f->face.ft->glyph->outline, delta.x, delta.y);
    } else {
        FT_Set_Transform(f->face.ft, (f->st && f->st->oblique) ? &lean : NULL, &delta);
        err = FT_Load_Glyph(f->face.ft, gid, (f->programs ? FT_LOAD_NO_AUTOHINT : FT_LOAD_NO_HINTING) | (color ? FT_LOAD_COLOR : 0));
    }
    if (!err && color && f->face.ft->glyph->format == FT_GLYPH_FORMAT_BITMAP && f->face.ft->glyph->bitmap.pixel_mode == FT_PIXEL_MODE_BGRA) {
        FT_Set_Transform(f->face.ft, NULL, NULL);
        *e = (GlyphEntry){ .key = key, .used = true };
        if (raster_color(t, e, f->face.ft->glyph, f->face.fix)) return e;
        e->used = false;
        t->atlas_full = true;
        return NULL;
    }
    Ink ink = { .quarters = f->icons };
    if (!err && f->face.ft->glyph->format == FT_GLYPH_FORMAT_OUTLINE) err = ink_of(&f->face.ft->glyph->outline, &ink) ? 0 : 1;
    FT_Set_Transform(f->face.ft, NULL, NULL);
    uint32_t gw = err ? 0u : ink.w, gh = err ? 0u : ink.h;
    if (gw == 0u || gh == 0u) {
        // Nothing to draw (a space, a bitmap): remember that, so it is not loaded again.
        *e = (GlyphEntry){ .key = key, .used = true };
        return e;
    }
    if (t->shelf_x + gw + 1u >= UI_ATLAS_DIM) {
        t->shelf_x = 1u;
        t->shelf_y += t->shelf_h + 1u;
        t->shelf_h = 0u;
    }
    if (t->shelf_y + gh + 1u >= UI_ATLAS_DIM) {
        // Never wipe mid-frame: glyphs this frame already placed name these texels.
        t->atlas_full = true;
        if (ink.cells != ink.few) free(ink.cells);
        return NULL;
    }
    uint32_t ax = t->shelf_x, ay = t->shelf_y;
    for (uint32_t r = 0; r < gh; r++) {
        const float *row = ink.cells + (size_t)r * (gw + 2u);
        uint8_t *to = t->atlas + (size_t)(ay + r) * UI_ATLAS_DIM + ax;
        float sum = 0.0f;
        for (uint32_t c = 0; c < gw; c++) {
            sum += row[c];
            to[c] = (uint8_t)(fminf(fabsf(sum), 1.0f) * 255.0f + 0.5f);
        }
    }
    if (ink.cells != ink.few) free(ink.cells);
    t->shelf_x += gw + 1u;
    if (gh > t->shelf_h) t->shelf_h = gh;
    if (ay < t->dirty_y0) t->dirty_y0 = ay;
    if (ay + gh > t->dirty_y1) t->dirty_y1 = ay + gh;
    *e = (GlyphEntry){
        .key = key,
        .x = (uint16_t)ax, .y = (uint16_t)ay, .w = (uint16_t)gw, .h = (uint16_t)gh,
        .bx = (int16_t)ink.left, .by = (int16_t)ink.top,
        .used = true,
    };
    return e;
}

// Adds a system face, or finds it among those added. Call with more_mu held.
static uint32_t more_face(UiText *t, const FaceFile *ff, FcCharSet *covers) {
    for (uint32_t i = 0; i < t->more_n; i++) {
        if (t->more[i].index == ff->index && t->more[i].st.oblique == ff->st.oblique && strcmp(t->more[i].path, ff->path) == 0) {
            if (covers) FcCharSetDestroy(covers);
            return UI_FACE_SLOTS + i;
        }
    }
    if (t->more_n == MORE_FACES || !covers) {
        if (covers) FcCharSetDestroy(covers);
        return UI_NO_FALLBACK;
    }
    t->more[t->more_n] = *ff;
    t->more_covers[t->more_n] = covers;
    return UI_FACE_SLOTS + t->more_n++;
}

static uint32_t named_face(UiText *t, const char *name, int weight) {
    FaceFile ff = { .set = false };
    FcCharSet *covers = NULL;
    return fc_find_for(FC_FAMILY, name, weight, true, false, 0u, &ff, &covers) ? more_face(t, &ff, covers) : UI_NO_FALLBACK;
}

static bool more_has(const UiText *t, uint32_t slot, uint32_t cp) {
    return slot != UI_NO_FALLBACK && FcCharSetHasChar(t->more_covers[slot - UI_FACE_SLOTS], cp);
}

// The symbol fonts Linux desktops ship, in Rune's order (rune-text-fonts, LINUX_SYMBOL_FAMILIES),
// and its maths and emoji fonts. Call with more_mu held.
static void look_once(UiText *t) {
    if (t->looked) return;
    t->looked = true;
    static const char *const names[6] = {
        "DejaVu Sans", "Noto Sans", "Noto Sans Symbols 2", "Noto Sans Symbols2", "Noto Sans Symbols", "DejaVu Sans Mono",
    };
    for (uint32_t b = 0; b < 2u; b++) {
        for (uint32_t i = 0; i < 6u; i++) t->usual[b][i] = named_face(t, names[i], b ? FC_WEIGHT_BOLD : FC_WEIGHT_REGULAR);
    }
    t->maths = named_face(t, "Noto Sans Math", FC_WEIGHT_REGULAR);
    if (t->maths == UI_NO_FALLBACK) t->maths = named_face(t, "STIX Two Math", FC_WEIGHT_REGULAR);
    t->emoji = named_face(t, "Noto Color Emoji", FC_WEIGHT_REGULAR);
}

static uint32_t utf8_len(uint8_t b) { return b < 0x80u ? 1u : (b < 0xE0u ? 2u : (b < 0xF0u ? 3u : 4u)); }

// The languages that share the Han characters and draw many of them, and their punctuation, apart.
enum { CJK_SC, CJK_JP, CJK_KR, CJK_TC };

// The language 's' is in, as Rune tells it (rune-text-fonts, language::of_text): what the first kana,
// Hangul or Bopomofo in it says, and Simplified Chinese when it has none.
static int language_of(const uint8_t *s, uint32_t len) {
    for (uint32_t i = 0; i < len;) {
        if (s[i] < 0xE1u || s[i] > 0xEFu) { i += utf8_len(s[i]); continue; }
        uint32_t c = ui_utf8_scalar_at(s, len, i);
        if ((c >= 0x3041u && c <= 0x30FFu) || (c >= 0x31F0u && c <= 0x31FFu) || (c >= 0xFF66u && c <= 0xFF9Fu)) return CJK_JP;
        if ((c >= 0x1100u && c <= 0x11FFu) || (c >= 0x3130u && c <= 0x318Fu) || (c >= 0xA960u && c <= 0xA97Fu) || (c >= 0xAC00u && c <= 0xD7FFu)) return CJK_KR;
        if ((c >= 0x3100u && c <= 0x312Fu) || (c >= 0x31A0u && c <= 0x31BFu)) return CJK_TC;
        i += utf8_len(s[i]);
    }
    return CJK_SC;
}

static bool is_cjk(uint32_t c) {
    return (c >= 0x1100u && c <= 0x11FFu) || (c >= 0x2E80u && c <= 0x9FFFu) || (c >= 0xA960u && c <= 0xA97Fu) || (c >= 0xAC00u && c <= 0xD7FFu) ||
           (c >= 0xF900u && c <= 0xFAFFu) || (c >= 0xFF00u && c <= 0xFFEFu) || (c >= 0x20000u && c <= 0x3FFFFu);
}

// The face of language 'lang' in a weight: 0 regular, 1 medium, 2 bold. Call with more_mu held.
static uint32_t east_face(UiText *t, int lang, uint32_t weight) {
    if (!t->east_looked[lang]) {
        t->east_looked[lang] = true;
        static const char *const names[LANGS][3] = {
            { "Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC" }, { "Noto Sans CJK JP", "Noto Sans JP", "Source Han Sans JP" },
            { "Noto Sans CJK KR", "Noto Sans KR", "Source Han Sans KR" }, { "Noto Sans CJK TC", "Noto Sans TC", "Source Han Sans TC" },
        };
        static const int weights[3] = { FC_WEIGHT_REGULAR, FC_WEIGHT_MEDIUM, FC_WEIGHT_BOLD };
        for (uint32_t w = 0; w < 3u; w++) {
            t->east[lang][w] = UI_NO_FALLBACK;
            for (uint32_t i = 0; i < 3u && t->east[lang][w] == UI_NO_FALLBACK; i++) t->east[lang][w] = named_face(t, names[lang][i], weights[w]);
        }
    }
    return t->east[lang][weight];
}

// What a face registered with `#fallback` covers. Call with more_mu held.
static const FcCharSet *covers_of(UiText *t, uint32_t slot) {
    if (t->covers[slot]) return t->covers[slot];
    const FaceFile *ff = &t->faces[slot];
    if (!ff->set || !ff->st.fallback) return NULL;
    // A file in several slots is read once.
    for (uint32_t i = UI_FACE_USER; i < UI_FACE_SLOTS && !t->covers[slot]; i++) {
        if (t->covers[i] && t->faces[i].index == ff->index && strcmp(t->faces[i].path, ff->path) == 0) t->covers[slot] = FcCharSetCopy(t->covers[i]);
    }
    // The measurer asks from other threads, and FreeType's library is one thread's at a time.
    FT_Library lib = NULL;
    FT_Face open = NULL;
    if (!t->covers[slot] && FT_Init_FreeType(&lib) == 0) {
        if (FT_New_Face(lib, ff->path, ff->index, &open) == 0) {
            t->covers[slot] = FcFreeTypeCharSet(open, NULL);
            FT_Done_Face(open);
        }
        FT_Done_FreeType(lib);
    }
    // One that can't be read covers nothing, and isn't tried again.
    if (!t->covers[slot]) t->covers[slot] = FcCharSetCreate();
    return t->covers[slot];
}

// The face that has 'cp' for a run in slot 'face' whose own lacks it: one registered with
// `#fallback`, nearest in weight and slant, then the usual symbol fonts, then what Fontconfig
// answers for the character; a CJK one from the font of its text's language.
// UI_NO_FALLBACK when no font has it. Call with more_mu held.
static uint32_t fallback_for(UiText *t, uint32_t face, uint32_t cp, int lang) {
    const UiFaceStyle *own = face < UI_FACE_SLOTS ? &t->faces[face].st : NULL;
    int wght = own && own->wght ? own->wght : (face <= 3u ? 400 + 100 * (int)face : 400);
    bool lean = own && (own->oblique || own->italic || strstr(t->faces[face].path, "Italic") != NULL);
    uint32_t best = UI_NO_FALLBACK;
    int best_off = 0;
    for (uint32_t i = UI_FACE_USER; i < UI_FACE_SLOTS; i++) {
        const FcCharSet *covers = covers_of(t, i);
        if (!covers || !FcCharSetHasChar(covers, cp)) continue;
        const UiFaceStyle *st = &t->faces[i].st;
        bool leans = st->oblique || st->italic || strstr(t->faces[i].path, "Italic") != NULL;
        int off = abs((int)st->wght - wght) + (leans != lean ? 1000 : 0);
        if (best == UI_NO_FALLBACK || off < best_off) { best = i; best_off = off; }
    }
    if (best != UI_NO_FALLBACK) return best;
    look_once(t);
    uint32_t bold = wght >= 600 ? 1u : 0u;
    uint32_t weight = wght >= 600 ? 2u : (wght >= 500 ? 1u : 0u);
    uint32_t key = (cp << 5) | ((uint32_t)lang << 3) | (lean ? 4u : 0u) | weight;
    uint32_t ix = (key * 0x9E3779B1u) >> (32u - FOUND_BITS);
    if (t->found[ix].key == key) return t->found[ix].slot;
    uint32_t slot = is_cjk(cp) ? east_face(t, lang, weight) : UI_NO_FALLBACK;
    if (!more_has(t, slot, cp)) slot = UI_NO_FALLBACK;
    for (uint32_t i = 0; i < 6u && slot == UI_NO_FALLBACK; i++) if (more_has(t, t->usual[bold][i], cp)) slot = t->usual[bold][i];
    if (slot == UI_NO_FALLBACK) {
        FaceFile ff = { .set = false };
        FcCharSet *covers = NULL;
        if (fc_find_for(FC_FAMILY, "sans-serif", bold ? FC_WEIGHT_BOLD : FC_WEIGHT_REGULAR, false, false, cp, &ff, &covers)) {
            // Fontconfig answers its default face when none has the character.
            if (covers && FcCharSetHasChar(covers, cp)) slot = more_face(t, &ff, covers);
            else if (covers) FcCharSetDestroy(covers);
        }
    }
    if (slot == UI_NO_FALLBACK && more_has(t, t->emoji, cp)) slot = t->emoji;
    else if (lean && slot != UI_NO_FALLBACK) {
        // No italic was asked for: the face is leaned, as Rune leans it.
        FaceFile ff = t->more[slot - UI_FACE_SLOTS];
        ff.st.oblique = true;
        uint32_t leant = more_face(t, &ff, FcCharSetCopy(t->more_covers[slot - UI_FACE_SLOTS]));
        if (leant != UI_NO_FALLBACK) slot = leant;
    }
    t->found[ix].key = key;
    t->found[ix].slot = slot;
    return slot;
}

// Unicode's Emoji_Presentation: drawn in colour unless U+FE0E follows.
static bool is_emoji(uint32_t c) {
    static const uint16_t few[][2] = {
        { 0x231A, 0x231B }, { 0x23E9, 0x23EC }, { 0x23F0, 0x23F0 }, { 0x23F3, 0x23F3 }, { 0x25FD, 0x25FE }, { 0x2614, 0x2615 },
        { 0x2648, 0x2653 }, { 0x267F, 0x267F }, { 0x2693, 0x2693 }, { 0x26A1, 0x26A1 }, { 0x26AA, 0x26AB }, { 0x26BD, 0x26BE },
        { 0x26C4, 0x26C5 }, { 0x26CE, 0x26CE }, { 0x26D4, 0x26D4 }, { 0x26EA, 0x26EA }, { 0x26F2, 0x26F3 }, { 0x26F5, 0x26F5 },
        { 0x26FA, 0x26FA }, { 0x26FD, 0x26FD }, { 0x2705, 0x2705 }, { 0x270A, 0x270B }, { 0x2728, 0x2728 }, { 0x274C, 0x274C },
        { 0x274E, 0x274E }, { 0x2753, 0x2755 }, { 0x2757, 0x2757 }, { 0x2795, 0x2797 }, { 0x27B0, 0x27B0 }, { 0x27BF, 0x27BF },
        { 0x2B1B, 0x2B1C }, { 0x2B50, 0x2B50 }, { 0x2B55, 0x2B55 },
    };
    if (c >= 0x1F000u) {
        return c == 0x1F004u || c == 0x1F0CFu || c == 0x1F18Eu || (c >= 0x1F191u && c <= 0x1F19Au) || (c >= 0x1F1E6u && c <= 0x1F202u) ||
               (c >= 0x1F21Au && c <= 0x1F251u) || (c >= 0x1F300u && c <= 0x1F64Fu) || (c >= 0x1F680u && c <= 0x1F6FFu) ||
               (c >= 0x1F7E0u && c <= 0x1F7F0u) || (c >= 0x1F900u && c <= 0x1FAFFu);
    }
    for (uint32_t i = 0; i < sizeof(few) / sizeof(few[0]); i++) if (c >= few[i][0] && c <= few[i][1]) return true;
    return false;
}

// The keyboard's symbols, which come from the interface's font even in code (Rune's Route::Keyboard).
static bool is_key_symbol(uint32_t c) {
    switch (c) {
        case 0x2318: case 0x21E7: case 0x2325: case 0x2303: case 0x23CE: case 0x21A9: case 0x21B5: case 0x232B: case 0x2326:
        case 0x238B: case 0x21E5: case 0x21E4: case 0x21EA: case 0x21DE: case 0x21DF: case 0x2324: case 0x2327: case 0x23CF: return true;
        default: return false;
    }
}

// Letters and operators of formulas, which keep to one maths font (Rune's Route::Math). The
// operators prose uses stay in its own.
static bool is_maths(uint32_t c) {
    if (c >= 0x1D400u && c <= 0x1D7FFu) return true;
    if (c == 0x2102u || (c >= 0x210Au && c <= 0x2113u) || c == 0x2115u || (c >= 0x2119u && c <= 0x211Du) || c == 0x2124u || c == 0x2128u ||
        c == 0x212Cu || c == 0x212Du || (c >= 0x212Fu && c <= 0x2131u) || c == 0x2133u || c == 0x2134u || (c >= 0x2145u && c <= 0x2149u)) return true;
    if (!((c >= 0x2200u && c <= 0x22FFu) || (c >= 0x2308u && c <= 0x230Bu) || (c >= 0x27C0u && c <= 0x27EFu) || (c >= 0x2980u && c <= 0x2AFFu))) return false;
    switch (c) {
        case 0x2202: case 0x2206: case 0x220F: case 0x2211: case 0x2212: case 0x2219: case 0x221A: case 0x221E: case 0x222B: case 0x2248:
        case 0x2260: case 0x2264: case 0x2265: return false;
        default: return true;
    }
}

// Characters that go with the one before them.
static bool is_joined(uint32_t c) {
    return c == 0x200Du || c == 0x20E3u || (c >= 0xFE00u && c <= 0xFE0Fu) || (c >= 0x1F3FBu && c <= 0x1F3FFu) || (c >= 0xE0020u && c <= 0xE007Fu);
}


static bool own_has(hb_font_t *own, uint32_t cp) {
    hb_codepoint_t g = 0;
    return hb_font_get_nominal_glyph(own, cp, &g) && g != 0u;
}

// What a stretch is cut from: its text, and the language that is in once a CJK character asks.
typedef struct { const uint8_t *s; uint32_t len; int lang; } Source;

// The slot character 'cp' of 'from', with 'next' after it (0 at the end), is drawn from.
static uint32_t slot_for(UiText *t, uint32_t face, hb_font_t *own, Source *from, uint32_t cp, uint32_t next) {
    bool emoji = next == 0xFE0Fu || next == 0x20E3u || (next != 0xFE0Eu && cp >= 0x231Au && is_emoji(cp));
    if (cp < 0x80u && !emoji) return face;
    bool key = is_key_symbol(cp), maths = is_maths(cp);
    if (!emoji && !key && !maths && own_has(own, cp)) return face;
    // What draws nothing, and the private use area, aren't looked for.
    if (cp == 0xADu || (cp >= 0x200Bu && cp <= 0x200Fu) || (cp >= 0x2028u && cp <= 0x202Eu) || (cp >= 0x2060u && cp <= 0x206Fu) ||
        cp == 0xFEFFu || (cp >= 0xE000u && cp <= 0xF8FFu)) return face;
    pthread_mutex_lock(&t->more_mu);
    look_once(t);
    uint32_t slot = UI_NO_FALLBACK;
    if (emoji && more_has(t, t->emoji, cp)) slot = t->emoji;
    else if (maths && more_has(t, t->maths, cp)) slot = t->maths;
    else if (key || !own_has(own, cp)) {
        if (is_cjk(cp) && from->lang < 0) from->lang = language_of(from->s, from->len);
        slot = fallback_for(t, face, cp, is_cjk(cp) ? from->lang : CJK_SC);
    }
    pthread_mutex_unlock(&t->more_mu);
    return slot == UI_NO_FALLBACK ? face : slot;
}

UiStretch ui_text_stretch(UiText *t, uint32_t face, hb_font_t *own, const uint8_t *s, uint32_t len, uint32_t at) {
    uint32_t cp = ui_utf8_scalar_at(s, len, at);
    uint32_t i = at + utf8_len(s[at]);
    uint32_t next = i < len ? ui_utf8_scalar_at(s, len, i) : 0u;
    Source from = { .s = s, .len = len, .lang = -1 };
    UiStretch out = { .slot = slot_for(t, face, own, &from, cp, next) };
    while (i < len) {
        // Most text is ASCII in the run's own face.
        while (out.slot == face && i + 1u < len && s[i] < 0x80u && s[i + 1u] < 0x80u) cp = s[i++];
        uint32_t c = ui_utf8_scalar_at(s, len, i);
        uint32_t after = i + utf8_len(s[i]);
        uint32_t then = after < len ? ui_utf8_scalar_at(s, len, after) : 0u;
        bool with = is_joined(c) || cp == 0x200Du;
        if (!with && c >= 0x300u && c <= 0x36Fu) {
            // An accent the face lacks is still its own when the two make a letter the face has.
            hb_codepoint_t both = 0;
            with = out.slot != face || own_has(own, c) || (hb_unicode_compose(hb_unicode_funcs_get_default(), cp, c, &both) && own_has(own, both));
        }
        if (!with && slot_for(t, face, own, &from, c, then) != out.slot) break;
        cp = c;
        i = after;
    }
    out.end = i < len ? i : len;
    return out;
}

uint32_t ui_text_route(const UiText *t, uint32_t slot) {
    if (slot < UI_FACE_SLOTS) return 0u;
    return slot == t->emoji ? UI_ROUTE_EMOJI : (slot == t->maths ? UI_ROUTE_MATHS : 0u);
}

uint32_t ui_text_route_slot(UiText *t, uint32_t route) {
    pthread_mutex_lock(&t->more_mu);
    look_once(t);
    uint32_t slot = route == UI_ROUTE_EMOJI ? t->emoji : t->maths;
    pthread_mutex_unlock(&t->more_mu);
    return slot;
}

const char *ui_text_slot_file(const UiText *t, uint32_t slot, int *index, const UiFaceStyle **st) {
    const FaceFile *ff = slot < UI_FACE_SLOTS ? &t->faces[slot] : &t->more[slot - UI_FACE_SLOTS];
    *index = ff->index;
    *st = &ff->st;
    return ff->path;
}

static void reverse_glyphs(Shaped *g, uint32_t lo, uint32_t hi) {
    while (lo < hi && lo < --hi) {
        Shaped tmp = g[lo];
        g[lo++] = g[hi];
        g[hi] = tmp;
    }
}

// Grows the reusable shaped-glyph scratch buffer to hold at least 'need' glyphs.
static uint32_t ensure_shaped(UiText *t, uint32_t need) {
    if (need <= t->shaped_cap) return t->shaped_cap;
    if ((size_t)need > SIZE_MAX / sizeof(Shaped)) return t->shaped_cap;
    uint32_t next = t->shaped_cap ? t->shaped_cap : SHAPE_INIT_CAP;
    while (next < need) {
        if (next > UINT32_MAX / 2u) { next = need; break; }
        next *= 2u;
    }
    if ((size_t)next > SIZE_MAX / sizeof(Shaped)) next = need;
    Shaped *grown = realloc(t->shaped, (size_t)next * sizeof(Shaped));
    if (!grown) return t->shaped_cap;
    t->shaped = grown;
    t->shaped_cap = next;
    return next;
}

// Shapes 'len' bytes into t->shaped, each stretch of them with the face that has it. Answers the
// glyph count and, through width_px, their whole advance.
static uint32_t shape_anew(UiText *t, SizedFont *f, const TextRun *tr, const uint8_t *s, uint32_t len, float *width_px, bool *rtl) {
    // HarfBuzz's UTF-8 entry points take int lengths; a run longer than int can hold is cut there.
    if (len > 0x7FFFFFFFu) len = 0x7FFFFFFFu;
    uint32_t n = 0;
    float w = 0.0f;
    bool resolved = (tr->align & 3u) == 3u;
    uint8_t *levels = NULL;
    if (rtl && !resolved && blood_linux_bidi(s, len, NULL, 0)) {
        levels = malloc(len);
        if (levels && !blood_linux_bidi(s, len, levels, len)) { free(levels); levels = NULL; }
        if (levels) *rtl = levels[0] >= 128;
    }
    uint32_t end = 0;
    bool crowds = !levels && !resolved && ui_has_guarded(s, len);
    UiInkBefore ink = { 0 };
    unsigned max_level = resolved ? 1 : 0;
    for (uint32_t at = 0; at < len;) {
        unsigned level = levels ? levels[at] & 127u : resolved;
        if (level > max_level) max_level = level;
        if (at >= end) {
            end = levels ? at + 1 : len;
            while (end < len && levels[end] == levels[at]) ++end;
        }
        UiStretch part = ui_text_stretch(t, tr->face, f->face.hb, s, end, at);
        SizedFont *with = part.slot == tr->face ? f : get_font(t, part.slot, tr->size_milli);
        if (!with) { with = f; part.slot = tr->face; }
        float cell = 0.0f;
        if (with != f) {
            ui_face_use(&f->face);
            cell = ui_face_cell(f->face.ft, s, len, at);
        }
        ui_face_use(&with->face);
        hb_buffer_clear_contents(t->buf);
        // Keep control bytes in their own clusters so a following combining mark (including in RTL)
        // is never mistaken for the control byte when suppressing tabs, CR, and LF.
        hb_buffer_set_cluster_level(t->buf, HB_BUFFER_CLUSTER_LEVEL_MONOTONE_CHARACTERS);
        hb_buffer_add_utf8(t->buf, (const char *)s, (int)len, at, (int)(part.end - at));
        if (levels || resolved) hb_buffer_set_direction(t->buf, level & 1 ? HB_DIRECTION_RTL : HB_DIRECTION_LTR);
        hb_buffer_guess_segment_properties(t->buf);
        hb_feature_t feats[UI_FACE_FEATS + 2u];
        uint32_t nf = 0u;
        if (with->st) {
            for (uint32_t fi = 0; fi < with->st->nfeat && nf < UI_FACE_FEATS + 2u; fi++) feats[nf++] = with->st->feats[fi];
        }
        // Fixed-width fonts such as Nimbus Mono PS fold "fi" into a single-cell glyph under liga/clig.
        // Disable both for fixed-width faces while keeping rlig, calt, and proportional faces intact.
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
        hb_shape(with->face.hb, t->buf, nf ? feats : NULL, nf);
        unsigned int count = 0;
        const hb_glyph_info_t *info = hb_buffer_get_glyph_infos(t->buf, &count);
        const hb_glyph_position_t *pos = hb_buffer_get_glyph_positions(t->buf, &count);
        if (n + count > t->shaped_cap) {
            uint32_t cap = ensure_shaped(t, n + (uint32_t)count);
            if (n + count > cap) count = cap > n ? cap - n : 0u;
        }
        if (count == 0u && at + (part.end - at) <= len) { at = part.end; continue; }
        float k = with->face.unit;
        uint32_t first = n;
        for (uint32_t i = 0, next = 0; i < count; i++) {
            if (crowds && i == next) {
                uint32_t stop = ui_sign_end(info, count, i, part.end, &next);
                float over = ui_face_apart(&ink, &with->face, (float)(f->key & 0xFFFFFu) / 64.0f, w, s, len, info, pos, i, next, stop);
                if (over > 0.0f) { t->shaped[n - 1u].adv += over; w += over; }
            }
            uint8_t ch = info[i].cluster < len ? s[info[i].cluster] : 0u;
            if (ch == '\t' || ch == '\r' || ch == '\n') {
                // Render tabs as a single blank space and suppress CR/LF so they never draw .notdef.
                float adv = 0.0f;
                if (ch == '\t') {
                    hb_font_t *shb = with->face.hb;
                    hb_font_t *fb_hb = NULL;
                    hb_codepoint_t sg = 0;
                    float kt = k;
                    if (!hb_font_get_nominal_glyph(shb, ' ', &sg)) {
                        SizedFont *sf = get_font(t, 0u, tr->size_milli);
                        if (sf) {
                            fb_hb = sf->face.hb;
                            if (!hb_font_get_nominal_glyph(fb_hb, ' ', &sg)) sg = 0;
                            if (sg != 0) { shb = fb_hb; kt = sf->face.unit; }
                        }
                    }
                    if (sg != 0) adv = (float)hb_font_get_glyph_h_advance(shb, sg) * kt;
                    if (cell > 0.0f) adv = ui_face_celled(adv, cell, ' ');
                }
                t->shaped[n++] = (Shaped){
                    .gid = 0u, .cluster = info[i].cluster, .slot = part.slot,
                    .adv = adv, .dx = 0.0f, .dy = 0.0f, .blank = true,
                };
                w += adv;
                continue;
            }
            float own = (float)pos[i].x_advance * k, adv = cell > 0.0f ? ui_face_celled(own, cell, ui_utf8_scalar_at(s, len, info[i].cluster)) : own;
            t->shaped[n++] = (Shaped){
                .gid = info[i].codepoint, .cluster = info[i].cluster, .slot = part.slot,
                .adv = adv, .dx = (float)pos[i].x_offset * k + (adv - own) * 0.5f, .dy = (float)pos[i].y_offset * k,
            };
            w += adv;
        }
        // Return to logical order before L2 so fallback faces move together.
        if (level & 1) reverse_glyphs(t->shaped, first, n);
        at = part.end;
    }
    if (resolved) reverse_glyphs(t->shaped, 0, n);
    if (levels) {
        for (unsigned k = max_level; k; --k) {
            for (uint32_t i = 0; i < n; ++i) {
                uint32_t start = i;
                while (i < n && (levels[t->shaped[i].cluster] & 127u) >= k) ++i;
                reverse_glyphs(t->shaped, start, i);
            }
        }
        free(levels);
    }
    *width_px = w;
    return n;
}

// Room for a run of 'size' bytes in the arena being filled, or NULL when there is no memory.
static uint8_t *run_room(RunCache *c, uint32_t size, uint32_t *off) {
    if (c->gen[c->now] == 0u || c->used + size > RUN_ARENA) {
        c->now ^= 1u;
        c->used = 0u;
        // The generation wraps after more arenas than a window lives to fill; 0 stays none's.
        if (++c->last == 0u) { memset(c->slots, 0, sizeof(c->slots)); c->last = 1u; }
        c->gen[c->now] = c->last;
        if (!c->arena[c->now]) c->arena[c->now] = malloc(RUN_ARENA);
        if (!c->arena[c->now]) { c->gen[c->now] = 0u; return NULL; }
    }
    *off = c->used;
    c->used += (size + 7u) & ~7u;
    return c->arena[c->now] + *off;
}

static uint32_t run_hash(uint32_t face, uint32_t size_milli, const uint8_t *s, uint32_t len) {
    uint64_t h = (((uint64_t)face << 48) | ((uint64_t)size_milli << 32) | len) * 0x9E3779B97F4A7C15uLL;
    uint32_t i = 0;
    for (; i + 8u <= len; i += 8u) {
        uint64_t w;
        memcpy(&w, s + i, 8u);
        h = (h ^ w) * 0x9E3779B97F4A7C15uLL;
        h ^= h >> 32;
    }
    uint64_t w = 0;
    memcpy(&w, s + i, len - i);
    h = (h ^ w) * 0x9E3779B97F4A7C15uLL;
    return (uint32_t)(h >> 32);
}

// shape_anew, or what it answered for the same run before. The glyphs are at t->line until the next
// call.
static uint32_t shape(UiText *t, SizedFont *f, const TextRun *tr, const uint8_t *s, uint32_t len, float *width_px, bool *rtl) {
    // The same text comes out another way when its direction is given, and when nobody asks for it.
    uint8_t way = (uint8_t)(((tr->align & 3u) == 3u ? 1u : 0u) | (rtl ? 2u : 0u));
    RunCache *c = &t->run_cache;
    uint32_t hash = run_hash(tr->face, tr->size_milli, s, len);
    RunEntry *at = NULL;
    for (uint32_t probe = 0; probe < RUN_PROBES; probe++) {
        RunEntry *e = &c->slots[(hash + probe) & ((1u << RUN_BITS) - 1u)];
        bool live = e->gen != 0u && (e->gen == c->gen[0] || e->gen == c->gen[1]);
        if (!live) { if (!at) at = e; continue; }
        if (e->hash != hash || e->len != len || e->face != tr->face || e->size_milli != tr->size_milli || e->way != way) continue;
        const uint8_t *kept = c->arena[e->gen == c->gen[1]] + e->off;
        uint32_t glyphs = e->n * (uint32_t)sizeof(Shaped);
        if (memcmp(kept + glyphs, s, len) != 0) continue;
        *width_px = e->width;
        if (rtl) *rtl = e->rtl;
        t->line = (const Shaped *)(const void *)kept;
        if (e->gen != c->gen[c->now] && glyphs <= (size_t)t->shaped_cap * sizeof(Shaped)) {
            // Making room may empty the arena it is in.
            memcpy(t->shaped, kept, glyphs);
            t->line = t->shaped;
            uint32_t off = 0;
            uint8_t *room = run_room(c, glyphs + len, &off);
            if (room) {
                memcpy(room, t->shaped, glyphs);
                memcpy(room + glyphs, s, len);
                e->gen = c->gen[c->now];
                e->off = off;
            } else e->gen = 0u;
        }
        return e->n;
    }
    uint32_t n = shape_anew(t, f, tr, s, len, width_px, rtl);
    t->line = t->shaped;
    uint64_t size = (uint64_t)n * sizeof(Shaped) + len;
    // One so long is rare, and would push out the rest.
    if (size > RUN_ARENA / 16u) return n;
    uint32_t off = 0;
    uint8_t *room = run_room(c, (uint32_t)size, &off);
    if (!room) return n;
    if (!at) at = &c->slots[hash & ((1u << RUN_BITS) - 1u)];
    memcpy(room, t->shaped, (size_t)n * sizeof(Shaped));
    memcpy(room + (size_t)n * sizeof(Shaped), s, len);
    *at = (RunEntry){
        .gen = c->gen[c->now], .hash = hash, .off = off, .len = len, .n = n,
        .face = (uint16_t)tr->face, .size_milli = tr->size_milli, .width = *width_px, .way = way, .rtl = rtl && *rtl,
    };
    return n;
}

typedef struct {
    blood_f16x4 color;
    uint32_t    clip_ix;
    GlyphInst  *out;
    uint32_t    n;
    uint32_t    cap;
    // The run's TextRun.shift in pixels and its TextRun.loose: zero for a run at rest.
    float       shift_x, shift_y, loose, zoom, zoom_y;
} Emit;

static void emit_glyph(UiText *t, Emit *em, SizedFont *f, uint32_t gid, float gx, float base_px, float dy) {
    if (em->n >= em->cap || !isfinite(gx) || !isfinite(base_px) || !isfinite(dy)) return;
    // The nearest quarter pixel, of a pen on whole 1/256ths; a letter too large for it to show has whole ones.
    float quarter = floorf((roundf(gx * 256.0f) / 256.0f + 0.125f) * 4.0f);
    if (f->whole_pens || (f->key & 0xFFFFFu) > GLYPH_SINGLE_BIN_PX * 64u) quarter = floorf(quarter * 0.25f + 0.5f) * 4.0f;
    float fl = floorf(quarter * 0.25f);
    uint32_t subbin = (uint32_t)(quarter - fl * 4.0f) & 3u;
    const GlyphEntry *e = raster(t, f, gid, subbin);
    if (!e || e->w == 0 || e->h == 0) return;
    // A colour bitmap has no quarters: it stands on the nearest whole pixel.
    if (e->color) { fl = floorf(gx + 0.5f); subbin = 0u; }
    float inv = 1.0f / (float)(e->color ? UI_COLOR_ATLAS_DIM : UI_ATLAS_DIM);
    GlyphInst *g = &em->out[em->n++];
    // At rest a glyph is the raster of its quarter-pixel bin on a whole pixel, and its baseline is
    // on a whole pixel. A run in motion is that same raster moved by its shift, between pixels
    // (glyph_fs), plus the share of the rest's rounding it has let go of.
    // A line that belongs between two pixels goes down, whatever its sums lost on the way.
    float snap_y = floorf(roundf((base_px - dy) * 64.0f) / 64.0f + 0.5f);
    g->pos = (blood_f32x2){ fl + (float)e->bx, snap_y - (float)e->by };
    if (em->shift_x != 0.0f || em->shift_y != 0.0f || em->loose != 0.0f) {
        g->pos = (blood_f32x2){
            g->pos[0] + em->shift_x + em->loose * (gx - fl - 0.25f * (float)subbin),
            g->pos[1] + em->shift_y + em->loose * (base_px - dy - snap_y),
        };
    }
    if (em->zoom != 1.0f || em->zoom_y != 1.0f) {
        g->pos = (blood_f32x2){ g->pos[0] * em->zoom, g->pos[1] * em->zoom_y };
    }
    g->color = em->color;
    g->size = (blood_f16x2){ (_Float16)(e->w * (em->zoom != 0.0f ? em->zoom : 1.0f)), (_Float16)(e->h * (em->zoom_y != 0.0f ? em->zoom_y : 1.0f)) };
    g->uv_pos = (blood_f16x2){ (_Float16)((float)e->x * inv), (_Float16)((float)e->y * inv) };
    g->uv_size = (blood_f16x2){ (_Float16)((float)e->w * inv), (_Float16)((float)e->h * inv) };
    // Both polarity bits: the glyph is its own colours (glyph_fs).
    g->clip_ix = em->clip_ix | (e->color ? 3u << 30 : 0u);
}

// Shaped glyphs [i0, i1) from pen x_px on the baseline base_px.
static void emit_range(UiText *t, Emit *em, SizedFont *f, const TextRun *tr, uint32_t i0, uint32_t i1, float x_px, float base_px) {
    float pen = x_px;
    for (uint32_t i = i0; i < i1; i++) {
        const Shaped *g = &t->line[i];
        if (!g->blank) {
            SizedFont *with = g->slot == tr->face ? f : get_font(t, g->slot, tr->size_milli);
            if (with) emit_glyph(t, em, with, g->gid, pen + g->dx, base_px, g->dy);
        }
        pen += g->adv;
    }
}

// Matches ui_text_font_metrics and FontMetrics.{line_h,base} (pkg/ui/text/metrics.blood).
static void norm_line_metrics(const SizedFont *f, float *nat_px, float *nat_base) {
    float desc = f->descent_px > 0.0f ? f->descent_px : 0.0f;
    float sum = f->ascent_px + desc;
    float line = f->line_px > sum ? f->line_px : sum;
    *nat_px = line;
    *nat_base = (line + f->ascent_px - desc) * 0.5f;
}

static void emit_line(UiText *t, Emit *em, SizedFont *f, const uint8_t *s, uint32_t len, const TextRun *tr) {
    float sc = t->scale;
    float box_x = tr->rect[0] * sc, box_w = tr->rect[2] * sc;
    float tw = 0.0f;
    bool rtl = false;
    uint32_t n = shape(t, f, tr, s, len, &tw, &rtl);
    uint32_t keep = n;
    uint32_t ell = 0;
    if (tw > (tr->rect[2] + 1.0f) * sc && tr->rect[2] > 20.0f) {
        // Too wide: as many glyphs as fit beside an ellipsis, then the ellipsis.
        float ell_adv = 0.0f;
        ui_face_use(&f->face);
        ell = FT_Get_Char_Index(f->face.ft, 0x2026u);
        if (ell && FT_Load_Glyph(f->face.ft, ell, FT_LOAD_NO_HINTING) == 0) ell_adv = ui_face_advance(f->face.ft);
        // Truncate the logical prefix, not the visible end of a nested run.
        if (len <= INT32_MAX && blood_linux_bidi(s, len, NULL, 0)) {
            float *advances = calloc(len, sizeof(*advances));
            if (advances) {
                for (uint32_t i = 0; i < n; ++i) {
                    const Shaped *g = &t->line[i];
                    if (g->cluster < len) advances[g->cluster] += g->adv;
                }
                uint32_t end = 0;
                float used = ell_adv;
                while (end < len && used + advances[end] <= box_w) used += advances[end++];
                free(advances);
                if (end < len) {
                    bool direction = false;
                    n = shape(t, f, tr, s, end, &tw, &direction);
                }
            }
        }
        float w = 0.0f;
        keep = 0;
        while (keep < n) {
            float adv = t->line[rtl ? n - keep - 1 : keep].adv;
            if (w + adv > box_w - ell_adv) break;
            w += adv;
            ++keep;
        }
        tw = w + ell_adv;
    }
    float ox = box_x;
    uint8_t al = tr->align & 0x03u;
    if (al == 1 && tw < box_w) ox += (box_w - tw) * 0.5f;
    else if ((al == 2 || (rtl && !al)) && tw < box_w) {
        // Its right is as far from the box's as its left is, on the pixels both edges are drawn at.
        ox += floorf(floorf((box_x + box_w) * 64.0f + 0.5f) / 64.0f + 0.5f) - floorf(floorf(box_x * 64.0f + 0.5f) / 64.0f + 0.5f) - tw;
    }
    bool untrimmed = false;
    float pitch_pt = ui_run_line_pitch(tr, &untrimmed);
    float nat_px = 0.0f, nat_base = 0.0f;
    if (untrimmed) norm_line_metrics(f, &nat_px, &nat_base);
    float base;
    if ((tr->align & UI_RUN_TRIM_CAP) != 0u && f->cap_px > 0.0f) {
        base = tr->rect[1] * sc + (tr->rect[3] * sc + f->cap_px) * 0.5f;
    } else if (untrimmed && nat_px > 0.0f && isfinite(nat_px)) {
        float pitch_px = pitch_pt * sc;
        float line_y = tr->rect[1] * sc + (tr->rect[3] * sc - pitch_px) * 0.5f
            + ui_line_inset(pitch_px, nat_px, nat_base);
        base = line_y + nat_base;
    } else {
        base = tr->rect[1] * sc + (tr->rect[3] * sc + f->ascent_px - f->descent_px) * 0.5f;
    }
    base += f->lift;
    if (rtl && ell) {
        emit_glyph(t, em, f, ell, ox, base, 0.0f);
        float pen = ox + tw;
        for (uint32_t i = n - keep; i < n; ++i) pen -= t->line[i].adv;
        emit_range(t, em, f, tr, n - keep, n, pen, base);
        return;
    }
    emit_range(t, em, f, tr, 0, keep, ox, base);
    if (ell) {
        float pen = ox;
        for (uint32_t i = 0; i < keep; i++) pen += t->line[i].adv;
        emit_glyph(t, em, f, ell, pen, base, 0.0f);
    }
}

// A run taller than 2.2 lines: each paragraph wrapped greedily at its spaces.
static uint32_t emit_wrapped(UiText *t, Emit *em, SizedFont *f, const uint8_t *s, uint32_t len, const TextRun *tr) {
    float sc = t->scale;
    float box_x = tr->rect[0] * sc, box_w = tr->rect[2] * sc;
    float top = tr->rect[1] * sc;
    float bottom = (tr->rect[1] + tr->rect[3]) * sc;
    double rel_bottom = (double)tr->rect[3] * (double)sc + 0.5;
    bool untrimmed = false;
    float pitch_pt = ui_run_line_pitch(tr, &untrimmed);
    bool explicit_pitch = pitch_pt > 0.0f;
    float pitch = explicit_pitch ? pitch_pt * sc : f->line_px;
    float nat_px = 0.0f, nat_base = 0.0f;
    norm_line_metrics(f, &nat_px, &nat_base);
    float inset = untrimmed ? ui_line_inset(pitch, nat_px, nat_base) : 0.0f;
    float base0 = explicit_pitch
        ? (top + inset + nat_base)
        : (tr->rect[1] * sc + pitch - f->descent_px);
    float base = base0;
    uint32_t line_idx = 0u;
    uint32_t p0 = 0;
    while (p0 <= len) {
        if (line_idx == UINT32_MAX || (em && em->n >= em->cap)) return line_idx;
        uint32_t p1 = p0;
        while (p1 < len && s[p1] != '\n' && s[p1] != '\r') p1++;
        float pw = 0.0f;
        uint32_t n = p1 > p0 ? shape(t, f, tr, s + p0, p1 - p0, &pw, NULL) : 0;
        uint32_t start = 0;
        do {
            if (line_idx == UINT32_MAX || (em && em->n >= em->cap)) return line_idx;
            if (explicit_pitch) {
                double rel_end = untrimmed
                    ? ((double)line_idx + 1.0) * (double)pitch
                    : (double)line_idx * (double)pitch + (double)nat_px;
                if (!(rel_end <= rel_bottom)) return line_idx;
                base = base0 + (float)line_idx * pitch;
            } else if (base + f->descent_px > bottom + 0.5f) {
                return line_idx;
            }
            float w = 0.0f;
            uint32_t i = start, brk = UINT32_MAX;
            while (i < n) {
                float a = t->line[i].adv;
                bool space = s[p0 + t->line[i].cluster] == ' ';
                if (w + a > box_w && i > start) {
                    // HostText.wrap consumes the first space if none in this run fit.
                    if (space && brk != i - 1u) brk = i;
                    break;
                }
                if (space) brk = i;
                w += a;
                i++;
            }
            uint32_t end = i, next = i;
            if (i < n && brk != UINT32_MAX && brk > start) { end = brk; next = brk + 1; }
            if (em) emit_range(t, em, f, tr, start, end, box_x, base);
            if (!explicit_pitch) base += pitch;
            line_idx++;
            start = next;
        } while (start < n);
        if (p1 >= len) break;
        p0 = p1 + ((s[p1] == '\r' && p1 + 1u < len && s[p1 + 1u] == '\n') ? 2u : 1u);
    }
    return line_idx;
}

uint32_t ui_text_shape(
    UiText *t,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    bool overlay,
    GlyphInst *out, uint32_t start, uint32_t cap,
    ClipRect *clips, uint32_t *clip_count, uint32_t clip_cap, uint32_t frame_clips
) {
    return ui_text_shape_band(t, runs, run_count, text_bytes, text_len, overlay,
        out, start, cap, clips, clip_count, clip_cap, frame_clips, -1);
}

static inline bool clip_rect_valid(ClipRect c) {
    return c.rect[2] > 0.0f && c.rect[3] > 0.0f && c.rect[2] < 1e9f && c.rect[3] < 1e9f;
}

uint32_t ui_text_shape_band(
    UiText *t,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    bool overlay,
    GlyphInst *out, uint32_t start, uint32_t cap,
    ClipRect *clips, uint32_t *clip_count, uint32_t clip_cap, uint32_t frame_clips,
    int32_t want_band
) {
    if (!t || !runs || !text_bytes || !out || want_band > (int32_t)UI_MAX_DRAW_BAND) return 0;
    Emit em = { .out = out, .n = start, .cap = cap };
    for (uint32_t i = 0; i < run_count; i++) {
        const TextRun *tr = &runs[i];
        if (((tr->align & UI_RUN_OVERLAY) != 0) != overlay) continue;
        if (want_band >= 0 && ui_run_band(tr) != (uint32_t)want_band) continue;
        // size_milli == 0 encodes a non-positive/NaN/Inf point size: draw zero pixels.
        if (tr->size_milli == 0u) continue;
        if (tr->byte_len == 0 || (uint64_t)tr->byte_off + (uint64_t)tr->byte_len > text_len) continue;
        if (!isfinite(tr->rect[0]) || !isfinite(tr->rect[1]) || !isfinite(tr->rect[2]) || !isfinite(tr->rect[3])) continue;
        if (!(tr->rect[2] > 1.0f) || !(tr->rect[3] > 1.0f) || tr->rgba[3] == 0) continue;

        // A run in motion is drawn TextRun.shift points from its rect.
        float shift_x = isfinite(tr->shift[0]) ? tr->shift[0] : 0.0f;
        float shift_y = isfinite(tr->shift[1]) ? tr->shift[1] : 0.0f;
        em.shift_x = shift_x * t->scale;
        em.shift_y = shift_y * t->scale;
        em.loose = isfinite(tr->loose) ? fminf(fmaxf(tr->loose, 0.0f), 1.0f) : 0.0f;

        bool clip_indexed = (tr->align & UI_RUN_CLIP_INDEX) != 0u;
        bool banded = (tr->align & (UI_RUN_BANDED | UI_RUN_CLIP_INDEX)) == (UI_RUN_BANDED | UI_RUN_CLIP_INDEX);
        ClipRect ref_clip = { { 0.0f, 0.0f, 0.0f, 0.0f }, { 0.0f, 0.0f, 0.0f, 0.0f } };
        bool has_ref = false;
        bool has_clip = false;
        float parent_y = 0.0f, parent_h = 0.0f;
        bool trim_cap = (tr->align & UI_RUN_TRIM_CAP) != 0u;
        bool untrimmed = false;
        float pitch_pt = ui_run_line_pitch(tr, &untrimmed);
        // Untrimmed pitched runs can shift outside tr->rect (including zero-cap_px fonts with
        // UI_RUN_TRIM_CAP), so defer vertical culling until font metrics are loaded.
        bool defer_vclip = untrimmed && pitch_pt > 0.0f;
        // Glyphs are clipped to the run's rect, where it is drawn, cut by its clip when it has one.
        float box_y = tr->rect[1] + shift_y, box_h = tr->rect[3];
        float cx = tr->rect[0] + shift_x, cy = box_y, cw = tr->rect[2], ch = box_h;
        float size_pt = (float)tr->size_milli / 64.0f;
        bool wrapped = !trim_cap && tr->rect[3] > size_pt * 2.2f;
        // A slanted face leans its last glyph past the advance the rect was measured from.
        const UiFaceStyle *lean_st = ui_text_face_style(t, tr->face);
        if (lean_st && lean_st->oblique) cw += size_pt * 0.22f;
        // One line isn't cut at its own top and bottom: letters reach past a line about as tall as they are.
        if (!wrapped) {
            float past = size_pt * 0.5f;
            cy -= past; ch += past * 2.0f;
        }
        if (clip_indexed) {
            uint32_t ref_ix = 0u;
            memcpy(&ref_ix, &tr->clip, sizeof(ref_ix));
            if (!(banded && ref_ix == UI_NO_CLIP)) {
                if (!clips || ref_ix >= frame_clips || ref_ix >= clip_cap) continue;
                ref_clip = clips[ref_ix];
                if (!isfinite(ref_clip.rect[0]) || !isfinite(ref_clip.rect[1]) ||
                    !isfinite(ref_clip.rect[2]) || !isfinite(ref_clip.rect[3])) continue;
                if (ref_clip.rect[0] != 0.0f || ref_clip.rect[1] != 0.0f || ref_clip.rect[2] != 0.0f || ref_clip.rect[3] != 0.0f) {
                    float x0 = fmaxf(cx, ref_clip.rect[0]), y0 = fmaxf(cy, ref_clip.rect[1]);
                    float x1 = fminf(cx + cw, ref_clip.rect[0] + ref_clip.rect[2]), y1 = fminf(cy + ch, ref_clip.rect[1] + ref_clip.rect[3]);
                    cx = x0; cy = y0; cw = fmaxf(0.0f, x1 - x0); ch = fmaxf(0.0f, y1 - y0);
                    has_ref = true;
                    has_clip = true;
                    parent_y = ref_clip.rect[1];
                    parent_h = ref_clip.rect[3];
                }
            }
        } else if (tr->clip[0] != 0.0f || tr->clip[1] != 0.0f || tr->clip[2] != 0.0f || tr->clip[3] != 0.0f) {
            if (!isfinite(tr->clip[0]) || !isfinite(tr->clip[1]) ||
                !isfinite(tr->clip[2]) || !isfinite(tr->clip[3])) continue;
            float x0 = fmaxf(cx, tr->clip[0]), y0 = fmaxf(cy, tr->clip[1]);
            float x1 = fminf(cx + cw, tr->clip[0] + tr->clip[2]), y1 = fminf(cy + ch, tr->clip[1] + tr->clip[3]);
            cx = x0; cy = y0; cw = fmaxf(0.0f, x1 - x0); ch = fmaxf(0.0f, y1 - y0);
            has_clip = true;
            parent_y = tr->clip[1];
            parent_h = tr->clip[3];
        }
        if (!isfinite(cx) || !isfinite(cy) || !isfinite(box_y) || !(cw > 0.5f) ||
            (!defer_vclip && !(ch > 0.5f)) || (has_clip && !(parent_h > 0.5f))) continue;
        // Every text run requires a clip slot; fail closed (drop) when the clip table is full.
        if (!clips || !clip_count || *clip_count >= clip_cap) continue;
        if (defer_vclip && em.n >= em.cap) continue;
        SizedFont *f = get_font(t, tr->face, tr->size_milli);
        if (!f) continue;
        const uint8_t *s = text_bytes + tr->byte_off;
        em.zoom = ui_run_scale(tr);
        em.zoom_y = ui_run_scale_y(tr, em.zoom);
        TextRun natural;
        if (em.zoom != 1.0f || em.zoom_y != 1.0f) {
            natural = ui_natural_run_xy(tr, em.zoom, em.zoom_y);
            tr = &natural;
            em.loose = 1.0f;
            em.shift_x /= em.zoom;
            em.shift_y /= em.zoom_y;
        }
        bool has_fade_rect = clip_indexed
            ? (has_ref && ref_clip.rect[2] > 0.0f && ref_clip.rect[3] > 0.0f)
            : (tr->clip[2] > 0.0f && tr->clip[3] > 0.0f);
        bool has_fade_y = isfinite(tr->fade_y) && tr->fade_y > 0.0f && has_fade_rect;
        bool single_pass_wrap = false, have_span = false;
        float nat_px = 0.0f, pitch_px = 0.0f;
        double top_inset = 0.0, ly0 = 0.0;
        if (defer_vclip) {
            float sc = t->scale;
            if (!isfinite(sc) || !(sc > 0.0f)) continue;
            float nat_base = 0.0f;
            norm_line_metrics(f, &nat_px, &nat_base);
            pitch_px = pitch_pt * sc;
            have_span = nat_px > 0.0f && isfinite(nat_px);
            double ly1 = 0.0;
            if (wrapped) {
                if (!have_span && !(ch > 0.5f)) continue;
                top_inset = (double)(tr->rect[1] * sc) +
                    (double)ui_line_inset(pitch_px, nat_px, nat_base);
                ly0 = top_inset / (double)sc;
                // (double)float * (double)float is exact, so rel_bottom matches emit_wrapped.
                double rel_bottom = (double)tr->rect[3] * (double)sc + 0.5;
                if (isfinite(rel_bottom) && isfinite(pitch_px) && pitch_px > 0.0f) {
                    double ml = floor(rel_bottom / (double)pitch_px);
                    if ((ml + 1.0) * (double)pitch_px <= rel_bottom) ml += 1.0;
                    if (ml * (double)pitch_px > rel_bottom) ml -= 1.0;
                    if (!(ml >= 1.0)) continue;
                    double max_d = fmin(ml, (double)UINT32_MAX);
                    double ply1 = (top_inset + (max_d - 1.0) * (double)pitch_px +
                                   (double)nat_px) / (double)sc;
                    float uby = box_y, ubh = box_h, ucy = 0.0f, uch = 0.0f;
                    bool upper_ok = ui_apply_run_vspan(&uby, &ubh, ly0, ply1, have_span,
                        em.zoom_y, shift_y, has_clip, parent_y, parent_h, &ucy, &uch);
                    if (has_clip && have_span && !upper_ok) continue;
                    // Skip the NULL pre-pass when drawn=1 is already visible and the upper bound
                    // fits < 1e9; ly1 is monotone in drawn, so only bottom-overhang runs pre-count.
                    if (upper_ok && cw < 1e9f && (has_fade_y ? parent_h : uch) < 1e9f) {
                        double d1_ly1 = (top_inset + (double)nat_px) / (double)sc;
                        float dby = box_y, dbh = box_h, dcy = 0.0f, dch = 0.0f;
                        if (ui_apply_run_vspan(&dby, &dbh, ly0, d1_ly1, have_span, em.zoom_y,
                                               shift_y, has_clip, parent_y, parent_h, &dcy, &dch)) {
                            cy = dcy;
                            ch = dch;
                            single_pass_wrap = true;
                        }
                    }
                }
                if (!single_pass_wrap) {
                    uint32_t drawn = emit_wrapped(t, NULL, f, s, tr->byte_len, tr);
                    if (drawn == 0u) continue;
                    ly1 = (top_inset + (double)(drawn - 1u) * (double)pitch_px +
                           (double)nat_px) / (double)sc;
                }
            } else {
                have_span = have_span && !(trim_cap && f->cap_px > 0.0f);
                if (have_span) {
                    float line_y = tr->rect[1] * sc + (tr->rect[3] * sc - pitch_px) * 0.5f
                        + ui_line_inset(pitch_px, nat_px, nat_base);
                    ly0 = (double)line_y / (double)sc;
                    ly1 = ((double)line_y + (double)nat_px) / (double)sc;
                }
            }
            if (!single_pass_wrap &&
                !ui_apply_run_vspan(&box_y, &box_h, ly0, ly1, have_span, em.zoom_y, shift_y,
                                    has_clip, parent_y, parent_h, &cy, &ch)) continue;
        }
        uint32_t slot = *clip_count;
        uint32_t clip_ix = slot;
        if (has_fade_y) {
            uint32_t feather = (uint32_t)lrintf(fminf(255.0f, tr->fade_y) * 64.0f) & 0x3FFFu;
            clip_ix |= feather << 16;
        }
        float clip_y = has_fade_y ? parent_y : cy;
        float clip_h = has_fade_y ? parent_h : ch;
        ClipRect want_clip = has_ref
            ? ui_clip_intersect_aabb(ref_clip, cx, clip_y, cw, clip_h)
            : (ClipRect){
                .rect = { cx, clip_y, cw, clip_h },
                .radii = { 0.0f, 0.0f, 0.0f, 0.0f },
            };
        if (defer_vclip && !clip_rect_valid(want_clip)) continue;
        // 1 for a picture from an icon font, whose coverage is drawn as it is (glyph_vs). Which way
        // round a letter's inks are, that says itself by its colour.
        const uint8_t both = UI_RUN_ON_LIGHT | UI_RUN_ON_DARK;
        uint32_t pol = (tr->align & both) == both ? 1u : 0u;
        em.clip_ix = clip_ix | (pol << 30);
        // A picture hangs from the top of its box, which is on a whole pixel, and not from its
        // baseline, which isn't when its size is no whole number of pixels.
        float side = (float)tr->size_milli / 64.0f * t->scale;
        f->lift = pol ? fmaxf(ceilf(side - 0.015625f) - side, 0.0f) : 0.0f;
        float a = (float)tr->rgba[3] / 255.0f;
        em.color = (blood_f16x4){
            (_Float16)(t->lin[tr->rgba[0]] * a), (_Float16)(t->lin[tr->rgba[1]] * a),
            (_Float16)(t->lin[tr->rgba[2]] * a), (_Float16)a,
        };
        uint32_t g_start = em.n;
        uint32_t drawn = 0u;
        if (wrapped) drawn = emit_wrapped(t, &em, f, s, tr->byte_len, tr);
        else emit_line(t, &em, f, s, tr->byte_len, tr);
        if (defer_vclip && em.n == g_start) continue;
        if (single_pass_wrap && drawn != 1u) {
            double ly1 = drawn > 0u
                ? (top_inset + (double)(drawn - 1u) * (double)pitch_px +
                   (double)nat_px) / (double)t->scale
                : 0.0;
            if (drawn == 0u ||
                !ui_apply_run_vspan(&box_y, &box_h, ly0, ly1, have_span, em.zoom_y, shift_y,
                                    has_clip, parent_y, parent_h, &cy, &ch)) {
                em.n = g_start;
                continue;
            }
            if (!has_fade_y) {
                want_clip = has_ref
                    ? ui_clip_intersect_aabb(ref_clip, cx, cy, cw, ch)
                    : (ClipRect){
                        .rect = { cx, cy, cw, ch },
                        .radii = { 0.0f, 0.0f, 0.0f, 0.0f },
                    };
                if (!clip_rect_valid(want_clip)) { em.n = g_start; continue; }
            }
        }
        clips[slot] = want_clip;
        (*clip_count)++;
    }
    return em.n - start;
}

bool ui_text_take_dirty(UiText *t, uint32_t *y0, uint32_t *y1) {
    if (!t || t->dirty_y1 <= t->dirty_y0) return false;
    *y0 = t->dirty_y0;
    *y1 = t->dirty_y1 > UI_ATLAS_DIM ? UI_ATLAS_DIM : t->dirty_y1;
    t->dirty_y0 = UI_ATLAS_DIM;
    t->dirty_y1 = 0;
    return true;
}

const uint8_t *ui_text_atlas(const UiText *t) {
    return t ? t->atlas : NULL;
}

uint32_t ui_text_atlas_age(const UiText *t) { return t->atlas_age; }
bool ui_text_atlas_spent(const UiText *t) { return t->atlas_full; }

const uint8_t *ui_text_color(const UiText *t) { return t->color_atlas; }

const uint8_t *ui_text_take_color(UiText *t) {
    if (!t || !t->color_dirty) return NULL;
    t->color_dirty = false;
    return t->color_atlas;
}

// Matches ui.engine.size_pt_to_milli in pkg/ui/gpu/abi.blood for finite sizes; invalid/non-finite sizes return 0.
static uint16_t ft_size_milli(float size_pt) {
    if (!(size_pt > 0.0f) || !isfinite(size_pt)) return 0u;
    if (size_pt >= 1023.984375f) return 65535u;
    long long sm = llround((double)size_pt * 64.0);
    if (sm < 1) sm = 1;
    return (uint16_t)sm;
}

bool ui_text_font_metrics(UiText *t, float size_pt, uint32_t face, float out[4]) {
    if (!t || !out) return false;
    uint16_t sm = ft_size_milli(size_pt);
    if (sm == 0u) return false;
    // Clamp out-of-range face slots to 0 so face == UI_FACE_SLOTS never selects a system face found for one character.
    uint32_t slot = face < UI_FACE_SLOTS ? face : 0u;
    SizedFont *f = get_font(t, slot, sm);
    if (!f) return false;
    float sc = (isfinite(t->scale) && t->scale > 0.0f) ? t->scale : 1.0f;
    float asc = f->ascent_px / sc;
    float desc = fmaxf(f->descent_px / sc, 0.0f);
    float line = fmaxf(f->line_px / sc, asc + desc);
    float lead = fmaxf(line - asc - desc, 0.0f);
    float cap = fmaxf(f->cap_px / sc, 0.0f);
    if (!isfinite(asc) || !(asc > 0.0f) || !isfinite(desc) || !isfinite(lead) || !isfinite(cap)) {
        return false;
    }
    out[0] = asc;
    out[1] = desc;
    out[2] = lead;
    out[3] = cap;
    return true;
}

#else
#include <errno.h>

UiText *ui_text_create(float scale) {
    (void)scale;
    errno = ENOSYS;
    return NULL;
}

void ui_text_destroy(UiText *t) {
    (void)t;
}

void ui_text_set_scale(UiText *t, float scale) {
    (void)t; (void)scale;
}

bool ui_text_begin_frame(UiText *t) {
    (void)t;
    return false;
}

bool ui_text_register_face(UiText *t, uint32_t face, const uint8_t *spec, uint64_t spec_len, uint32_t weight) {
    (void)t; (void)face; (void)spec; (void)spec_len; (void)weight;
    errno = ENOSYS;
    return false;
}

bool ui_text_face_features(UiText *t, uint32_t face, const uint8_t *features, uint64_t features_len) {
    (void)t; (void)face; (void)features; (void)features_len;
    return false;
}

uint32_t ui_text_shape(
    UiText *t,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    bool overlay,
    GlyphInst *out, uint32_t start, uint32_t cap,
    ClipRect *clips, uint32_t *clip_count, uint32_t clip_cap, uint32_t frame_clips
) {
    return ui_text_shape_band(t, runs, run_count, text_bytes, text_len, overlay,
        out, start, cap, clips, clip_count, clip_cap, frame_clips, -1);
}

uint32_t ui_text_shape_band(
    UiText *t,
    const TextRun *runs, uint32_t run_count,
    const uint8_t *text_bytes, uint64_t text_len,
    bool overlay,
    GlyphInst *out, uint32_t start, uint32_t cap,
    ClipRect *clips, uint32_t *clip_count, uint32_t clip_cap, uint32_t frame_clips,
    int32_t want_band
) {
    (void)t; (void)runs; (void)run_count; (void)text_bytes; (void)text_len;
    (void)overlay; (void)out; (void)start; (void)cap;
    (void)clips; (void)clip_count; (void)clip_cap; (void)frame_clips; (void)want_band;
    errno = ENOSYS;
    return 0;
}

bool ui_text_take_dirty(UiText *t, uint32_t *y0, uint32_t *y1) {
    (void)t; (void)y0; (void)y1;
    errno = ENOSYS;
    return false;
}

const uint8_t *ui_text_atlas(const UiText *t) {
    (void)t;
    errno = ENOSYS;
    return NULL;
}

uint32_t ui_text_atlas_age(const UiText *t) { (void)t; return 0u; }
bool ui_text_atlas_spent(const UiText *t) { (void)t; return false; }

const uint8_t *ui_text_color(const UiText *t) { (void)t; return NULL; }

const uint8_t *ui_text_take_color(UiText *t) {
    (void)t;
    return NULL;
}

bool ui_text_font_metrics(UiText *t, float size_pt, uint32_t face, float out[4]) {
    (void)t; (void)size_pt; (void)face; (void)out;
    errno = ENOSYS;
    return false;
}
#endif
