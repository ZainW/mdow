"""The math font Mdow ships, from STIX Two Math 2.13:

    uv run --no-project --with fonttools python media/tools/slim_math.py STIXTwoMath-Regular.otf

`media/tex` draws outlines itself: it skips a glyph's hints and never reads `GPOS`. This leaves those
out and keeps every glyph's number, outline and width, which it checks before it writes.
"""
from pathlib import Path
import sys

from fontTools.pens.recordingPen import RecordingPen
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont

OUT = Path(__file__).resolve().parent.parent / 'assets/STIXTwoMath-Regular.otf'


def drawn(font):
    shapes = font.getGlyphSet()
    order = font.getGlyphOrder()
    number = {name: i for i, name in enumerate(order)}
    out = []
    for name in order:
        pen = RecordingPen()
        shapes[name].draw(pen)
        out.append((pen.value, font['hmtx'][name]))
    return out, {c: number[g] for c, g in font.getBestCmap().items()}, font.reader['MATH']


source = Path(sys.argv[1])
font = TTFont(source)
keep = Options(hinting=False, layout_features=['*'], notdef_outline=True, name_IDs=['*'], name_languages=['*'],
               legacy_cmap=True, symbol_cmap=True, recalc_bounds=False, recalc_timestamp=False, retain_gids=True,
               prune_unicode_ranges=False, prune_codepage_ranges=False)
keep.drop_tables = ['DSIG', 'GPOS']
subset = Subsetter(keep)
subset.populate(glyphs=font.getGlyphOrder())
subset.subset(font)
slim = OUT.with_suffix('.new')
font.save(slim)
assert drawn(TTFont(source)) == drawn(TTFont(slim))
print(source.stat().st_size, 'to', slim.stat().st_size, 'bytes')
slim.replace(OUT)
