"""Mrow's icons as a font.

Blood's Linux host draws no vector paths, but it draws text well: antialiased, tinted, any size,
cached in the glyph atlas. So every icon of `apps/desktop/src/ui/icons.rs` becomes one glyph here,
its strokes turned to outlines, and `kit.icon` draws it as a one-letter run.

    uv run --no-project --with fonttools --with skia-pathops python3 kit/tools/icon_font.py

from `apps/blood`. Writes `kit/assets/mrow-icons.ttf` and `kit/icons.blood`; commit both. Run it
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
SOURCE = os.path.join(KIT, "..", "..", "desktop", "src", "ui", "icons.rs")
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


def outline(body):
    """The union of everything the body inks, in the icon's own units, y down."""
    parts = []
    for tag, attrs in ELEMENT.findall(body):
        a = dict(ATTR.findall(attrs))
        for k in a:
            if k not in ("d", "cx", "cy", "r", "x", "y", "width", "height", "rx", "fill", "stroke", "stroke-width",
                         "stroke-linecap", "stroke-linejoin", "stroke-dasharray"):
                sys.exit(f"icon_font: an attribute this script doesn't draw: {k}")
        # SVG fills by default; a body that wants none says fill="none".
        if a.get("fill", "currentColor") != "none":
            filled = shape(tag, a)
            filled.simplify(fix_winding=True)
            parts.append(filled)
        if a.get("stroke", "none") != "none":
            stroked = shape(tag, a)
            dash = [float(x) for x in a["stroke-dasharray"].split()] if "stroke-dasharray" in a else ()
            stroked.stroke(float(a.get("stroke-width", 1)), CAPS[a.get("stroke-linecap", "butt")],
                           JOINS[a.get("stroke-linejoin", "miter")], 4.0, dash)
            # Skia rounds a cap with conics, which a font can't hold.
            stroked.convertConicsToQuads(0.01)
            stroked.simplify(fix_winding=True)
            parts.append(stroked)
    whole = pathops.Path()
    pathops.union(parts, whole.getPen())
    whole.convertConicsToQuads(0.01)
    return whole


def main():
    src = open(SOURCE).read()
    icons = [(m.group(1), m.group(2), float(m.group(3) or 16.0), m.group(4)) for m in ICON.finditer(src)]
    declared = len(re.findall(r"^icon!\(", src, re.M))
    if len(icons) != declared:
        sys.exit(f"icon_font: read {len(icons)} icons of {declared}")

    order = [".notdef"]
    glyphs = {".notdef": TTGlyphPen(None).glyph()}
    cmap = {}
    for i, (name, ident, view, body) in enumerate(icons):
        gname = "mrow." + ident
        pen = TTGlyphPen(None)
        scale = UPM / view
        # SVG's y runs down from the top of the box; a font's runs up from the baseline.
        flip = TransformPen(Cu2QuPen(pen, max_err=0.6, reverse_direction=True), (scale, 0, 0, -scale, 0, UPM))
        outline(body).draw(flip)
        glyphs[gname] = pen.glyph()
        order.append(gname)
        cmap[FIRST + i] = gname

    fb = FontBuilder(UPM, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({g: (UPM, 0) for g in order})
    # The em box is the icon's box: a run as tall as the font size holds the glyph exactly.
    fb.setupHorizontalHeader(ascent=UPM, descent=0, lineGap=0)
    fb.setupOS2(sTypoAscender=UPM, sTypoDescender=0, sTypoLineGap=0, usWinAscent=UPM, usWinDescent=0,
                sxHeight=UPM // 2, sCapHeight=UPM, fsSelection=0x40 | 0x80)
    fb.setupNameTable({"familyName": "Mrow Icons", "styleName": "Regular"})
    fb.setupPost()
    os.makedirs(os.path.join(KIT, "assets"), exist_ok=True)
    fb.save(os.path.join(KIT, "assets", "mrow-icons.ttf"))

    out = [
        "/// Mrow's icons, one glyph each of `assets/mrow-icons.ttf`. Generated by `tools/icon_font.py`",
        "/// from `apps/desktop/src/ui/icons.rs`: don't edit by hand.",
        "namespace kit.icons",
        "",
        f"pub const COUNT: u64 = {len(icons)}",
        "",
    ]
    for i, (name, ident, view, body) in enumerate(icons):
        out.append(f"pub const {name}: kit.Icon = kit.Icon {{ cp: 0x{FIRST + i:04X}u32, view: {view} }}")
    out.append("")
    out.append("/// Every icon in the order of `icons.rs`, for the gallery.")
    out.append(f"pub const ALL: [kit.Icon; {len(icons)}] = [")
    for i in range(0, len(icons), 6):
        out.append("    " + ", ".join(n for n, _, _, _ in icons[i:i + 6]) + ",")
    out.append("]")
    out.append("")
    out.append("/// An icon's name in `icons.rs`, without its `mrow-`.")
    out.append("pub fn name(i: u64) -> str {")
    out.append("    match i {")
    for i, (name, ident, view, body) in enumerate(icons):
        out.append(f'        {i} => "{ident}"')
    out.append('        _ => ""')
    out.append("    }")
    out.append("}")
    open(os.path.join(KIT, "icons.blood"), "w", encoding="utf-8").write("\n".join(out) + "\n")
    print(f"icon_font: {len(icons)} icons")


if __name__ == "__main__":
    main()
