"""Mdow's icons as a font.

Blood's Linux host draws no vector paths, but it draws text well: antialiased, tinted, any size,
cached in the glyph atlas. So every icon in Mdow's two `icons.rs` files becomes a glyph here,
its strokes turned to outlines, and `kit.icon` draws it as a one-letter run.

    uv run --no-project --with fonttools --with skia-pathops python3 kit/tools/icon_font.py

from `apps/blood`. Writes `kit/assets/mdow-icons.ttf` and `kit/icons.blood`; commit both. Run it
again whenever `icons.rs` changes.
"""

import os
import re
import sys

import pathops
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

HERE = os.path.dirname(os.path.abspath(__file__))
KIT = os.path.dirname(HERE)
SOURCE = os.path.join(KIT, "..", "..", "rune", "src")
SOURCES = [("icons.rs", "kit.icons"), ("companion/icons.rs", "kit.companion.icons")]
# Rune Kit draws its find bar and its picture preview with glyphs of its own (its `tokens/glyphs.rs`), not Mdow's.
KIT_GLYPHS = [
    ("SEARCH", "kit-search", '<path d="M14 14L10.3454 10.3454M6.88889 11.7778C9.58889 11.7778 11.7778 9.58889 11.7778 '
     '6.88889C11.7778 4.18889 9.58889 2 6.88889 2C4.18889 2 2 4.18889 2 6.88889C2 9.58889 4.18889 11.7778 6.88889 '
     '11.7778Z" stroke="currentColor"/>'),
    ("CHEVRON_UP", "kit-chevron-up", '<path d="M11 9.5L8 6.5L5 9.5" stroke="currentColor" stroke-width="1" '
     'stroke-linecap="round" stroke-linejoin="round"/>'),
    ("CHEVRON_DOWN", "kit-chevron-down", '<path d="M5 6.5L8 9.5L11 6.5" stroke="currentColor" stroke-width="1" '
     'stroke-linecap="round" stroke-linejoin="round"/>'),
    ("CLOSE", "kit-close", '<path d="M4.25 11.75L11.75 4.25" stroke="currentColor"/>'
     '<path d="M11.75 11.75L4.25 4.25" stroke="currentColor"/>'),
    # The dash is drawn on a grid of 20 there.
    ("DASH", "kit-dash", '<rect x="4" y="7.6" width="8" height="0.8" fill="currentColor"/>'),
    ("PLUS", "kit-plus", '<path d="M8 3.5V12.5M3.5 8H12.5" stroke="currentColor" stroke-linecap="round"/>'),
]
NAMESPACES = [namespace for _, namespace in SOURCES] + ["kit.glyphs"]
UPM = 2048
FIRST = 0xE000
KAPPA = 0.5522847498307936

ICON = re.compile(r'icon!\(\s*([A-Z0-9_]+),\s*"([^"]+)",\s*(?:([0-9.]+),\s*)?r#"(.*?)"#\s*,?\s*\)', re.S)
ELEMENT = re.compile(r"<(path|circle|rect)\b([^>]*?)/?>")
ATTR = re.compile(r'([a-z-]+)="([^"]*)"')

CAPS = {"butt": pathops.LineCap.BUTT_CAP, "round": pathops.LineCap.ROUND_CAP, "square": pathops.LineCap.SQUARE_CAP}
JOINS = {"miter": pathops.LineJoin.MITER_JOIN, "round": pathops.LineJoin.ROUND_JOIN, "bevel": pathops.LineJoin.BEVEL_JOIN}


def circle(pen, cx, cy, r):
    k = r * KAPPA
    pen.moveTo((cx + r, cy))
    pen.curveTo((cx + r, cy + k), (cx + k, cy + r), (cx, cy + r))
    pen.curveTo((cx - k, cy + r), (cx - r, cy + k), (cx - r, cy))
    pen.curveTo((cx - r, cy - k), (cx - k, cy - r), (cx, cy - r))
    pen.curveTo((cx + k, cy - r), (cx + r, cy - k), (cx + r, cy))
    pen.closePath()


def rect(pen, x, y, w, h, rx):
    rx = min(rx, w / 2, h / 2)
    if rx <= 0:
        pen.moveTo((x, y))
        pen.lineTo((x + w, y))
        pen.lineTo((x + w, y + h))
        pen.lineTo((x, y + h))
        pen.closePath()
        return
    k = rx * KAPPA
    pen.moveTo((x + rx, y))
    pen.lineTo((x + w - rx, y))
    pen.curveTo((x + w - rx + k, y), (x + w, y + rx - k), (x + w, y + rx))
    pen.lineTo((x + w, y + h - rx))
    pen.curveTo((x + w, y + h - rx + k), (x + w - rx + k, y + h), (x + w - rx, y + h))
    pen.lineTo((x + rx, y + h))
    pen.curveTo((x + rx - k, y + h), (x, y + h - rx + k), (x, y + h - rx))
    pen.lineTo((x, y + rx))
    pen.curveTo((x, y + rx - k), (x + rx - k, y), (x + rx, y))
    pen.closePath()


def shape(tag, a):
    p = pathops.Path()
    pen = p.getPen()
    if tag == "path":
        parse_path(a["d"], pen)
    elif tag == "circle":
        circle(pen, float(a["cx"]), float(a["cy"]), float(a["r"]))
    else:
        rect(pen, float(a["x"]), float(a["y"]), float(a["width"]), float(a["height"]), float(a.get("rx", 0)))
    return p


def outline(elements, stroke_scale=1):
    """The union of everything the body inks, in the icon's own units, y down."""
    parts = []
    for tag, a in elements:
        for k in a:
            if k not in ("d", "cx", "cy", "r", "x", "y", "width", "height", "rx", "fill", "stroke", "stroke-width",
                         "stroke-linecap", "stroke-linejoin", "stroke-dasharray", "opacity"):
                sys.exit(f"icon_font: an attribute this script doesn't draw: {k}")
        # Rune's icon fragments fill by default only if they don't name a stroke.
        if a.get("fill", "none" if "stroke" in a else "currentColor") != "none":
            filled = shape(tag, a)
            filled.simplify(fix_winding=True)
            parts.append(filled)
        if a.get("stroke", "none") != "none":
            stroked = shape(tag, a).transform(stroke_scale, 0, 0, stroke_scale, 0, 0)
            dash = [float(x) for x in a["stroke-dasharray"].split()] if "stroke-dasharray" in a else ()
            stroked.stroke(float(a.get("stroke-width", 1)) * stroke_scale, CAPS[a.get("stroke-linecap", "butt")],
                           JOINS[a.get("stroke-linejoin", "miter")], 4.0, dash)
            # Skia rounds a cap with conics, which a font can't hold.
            stroked.convertConicsToQuads(0.01)
            stroked.simplify(fix_winding=True)
            parts.append(stroked.transform(1 / stroke_scale, 0, 0, 1 / stroke_scale, 0, 0))
    whole = pathops.Path()
    pathops.union(parts, whole.getPen())
    whole.convertConicsToQuads(0.01)
    return whole


def main():
    icons = []
    for path, namespace in SOURCES:
        with open(os.path.join(SOURCE, path), encoding="utf-8") as source:
            src = source.read()
        entries = ICON.findall(src)
        declared = len(re.findall(r"^icon!\(", src, re.M))
        if len(entries) != declared:
            sys.exit(f"icon_font: read {len(entries)} icons of {declared} in {path}")
        for name, ident, view, body in entries:
            icons.append((namespace, name, ident, float(view or 20), body))
    for name, ident, body in KIT_GLYPHS:
        icons.append(("kit.glyphs", name, ident, 16.0, body))

    order = [".notdef"]
    glyphs = {".notdef": TTGlyphPen(None).glyph()}
    cmap = {}
    extra = {}

    def add_glyph(cp, gname, view, elements):
        pen = TTGlyphPen(None)
        scale = UPM / view
        # SVG's y runs down from the top of the box; a font's runs up from the baseline.
        flip = TransformPen(Cu2QuPen(pen, max_err=0.6, reverse_direction=True), (scale, 0, 0, -scale, 0, UPM))
        # At the logo's 20-unit size Skia loses the arrow where its three round caps meet.
        outline(elements, scale if gname == "mdow-logo" else 1).draw(flip)
        glyphs[gname] = pen.glyph()
        order.append(gname)
        cmap[cp] = gname

    for i, (_, _, ident, view, body) in enumerate(icons):
        elements = [(tag, dict(ATTR.findall(attrs))) for tag, attrs in ELEMENT.findall(body)]
        solid = [(tag, a) for tag, a in elements if "opacity" not in a]
        faded = [(tag, a) for tag, a in elements if "opacity" in a]
        if faded:
            if elements != faded + solid or len({a["opacity"] for _, a in faded}) != 1:
                sys.exit(f"icon_font: {ident} has more than one background opacity")
            cp = FIRST + len(icons) + len(extra)
            extra[ident] = (cp, float(faded[0][1]["opacity"]))
            add_glyph(cp, ident + ".back", view, faded)
        add_glyph(FIRST + i, ident, view, solid)

    fb = FontBuilder(UPM, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({g: (UPM, getattr(glyphs[g], "xMin", 0)) for g in order})
    # The em box is the icon's box: a run as tall as the font size holds the glyph exactly.
    fb.setupHorizontalHeader(ascent=UPM, descent=0, lineGap=0)
    fb.setupOS2(version=4, sTypoAscender=UPM, sTypoDescender=0, sTypoLineGap=0, usWinAscent=UPM, usWinDescent=0,
                sxHeight=UPM // 2, sCapHeight=UPM, fsSelection=0x40 | 0x80)
    fb.setupNameTable({"familyName": "Mdow Icons", "styleName": "Regular"})
    fb.setupPost()
    fb.font.recalcTimestamp = False
    fb.font["head"].created = fb.font["head"].modified = 2082844800
    os.makedirs(os.path.join(KIT, "assets"), exist_ok=True)
    fb.save(os.path.join(KIT, "assets", "mdow-icons.ttf"))

    out = [
        "/// Mdow's icon glyphs in `assets/mdow-icons.ttf`. Generated by `tools/icon_font.py`",
        "/// from `apps/rune/src/icons.rs` and `apps/rune/src/companion/icons.rs`: don't edit by hand.",
        "namespace kit.icons",
        "",
        f"pub const COUNT: u64 = {len(icons)}",
        "",
    ]
    out.append("")
    out.append("/// Every set in source order, for the gallery.")
    out.append(f"pub const ALL: [kit.Icon; {len(icons)}] = [")
    for ns, name, _, _, _ in icons:
        out.append(f"    {ns}.{name},")
    out.append("]")
    out.append("")
    out.append("/// An icon's Rune name.")
    out.append("pub fn name(i: u64) -> str {")
    out.append("    match i {")
    for i, (_, _, ident, _, _) in enumerate(icons):
        out.append(f'        {i} => "{ident}"')
    out.append('        _ => ""')
    out.append("    }")
    out.append("}")
    for namespace in NAMESPACES:
        out.extend(["", f"namespace {namespace}", ""])
        for i, (ns, name, ident, view, _) in enumerate(icons):
            if namespace != ns:
                continue
            layer = ""
            if ident in extra:
                cp, opacity = extra[ident]
                layer = f", back: 0x{cp:04X}u32, back_alpha: {opacity}"
            out.append(f"pub const {name}: kit.Icon = kit.Icon {{ cp: 0x{FIRST + i:04X}u32, view: {view}{layer} }}")
    open(os.path.join(KIT, "icons.blood"), "w", encoding="utf-8").write("\n".join(out) + "\n")
    print(f"icon_font: {len(icons)} icons")


if __name__ == "__main__":
    main()
