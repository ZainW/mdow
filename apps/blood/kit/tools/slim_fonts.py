"""The fonts in kit/assets/fonts, from Rune's of the same names: python3 -I kit/tools/slim_fonts.py [RUNE_FONTS].

Rune runs a TrueType font's programs where it has a font program (`fpgm`: Charter) and draws the
outlines as designed where it hasn't (Inter, Geist Mono). So the programs of the first stay, and those
of the others (`prep`, `cvt `, `gasp` and each glyph's instructions) are left out. Glyphs are looked up
by number, so their names (`post`) go too, and the licence's text in `name`, which `licenses/` holds.
Outlines, widths, kerning, substitutions and characters stay as they were, which the script checks
before it writes.
"""
from pathlib import Path
import struct
import sys

HERE = Path(__file__).resolve().parent.parent / 'assets/fonts'
RUNE = HERE.parents[3] / 'rune/assets/fonts'
LICENCE = 13


def tables(font):
    count, = struct.unpack_from('>H', font, 4)
    rows = [struct.unpack_from('>4sIII', font, 12 + 16 * i) for i in range(count)]
    return {tag.decode(): font[at:at + size] for tag, _, at, size in rows}


def glyphs(t):
    count, = struct.unpack_from('>H', t['maxp'], 4)
    long, = struct.unpack_from('>h', t['head'], 50)
    at = struct.unpack_from(f'>{count + 1}I', t['loca']) if long else [2 * n for n in struct.unpack_from(f'>{count + 1}H', t['loca'])]
    return [t['glyf'][a:b] for a, b in zip(at, at[1:])]


def outline(glyph):
    """A glyph without its instructions, and the offset where its coordinates would start."""
    if not glyph:
        return b''
    contours, = struct.unpack_from('>h', glyph)
    if contours >= 0:
        at = 10 + 2 * contours
        size, = struct.unpack_from('>H', glyph, at)
        points = 1 + struct.unpack_from('>H', glyph, at - 2)[0] if contours else 0
        end = at + 2 + size
        # Without the padding after it: flags first, then as many bytes as they say.
        left, wide = points, 0
        while left:
            flag = glyph[end]
            end += 1
            times = 1
            if flag & 8:
                times += glyph[end]
                end += 1
            left -= times
            wide += times * ((1 if flag & 2 else 0 if flag & 16 else 2) + (1 if flag & 4 else 0 if flag & 32 else 2))
        return glyph[:at] + b'\0\0' + glyph[at + 2 + size:end + wide]
    out, at, more = bytearray(glyph[:10]), 10, True
    while more:
        flags, part = struct.unpack_from('>HH', glyph, at)
        size = 4 + (4 if flags & 1 else 2) + (2 if flags & 8 else 4 if flags & 64 else 8 if flags & 128 else 0)
        # 0x100: instructions follow.
        out += struct.pack('>HH', flags & ~0x100, part) + glyph[at + 4:at + size]
        at += size
        more = flags & 32
    return bytes(out)


def names(table):
    _, count, strings = struct.unpack_from('>HHH', table)
    rows, text = [], bytearray()
    for i in range(count):
        *key, size, at = struct.unpack_from('>6H', table, 6 + 12 * i)
        if key[3] != LICENCE:
            rows.append(struct.pack('>6H', *key, size, len(text)))
            text += table[strings + at:strings + at + size]
    return struct.pack('>HHH', 0, len(rows), 6 + 12 * len(rows)) + b''.join(rows) + text


def total(data):
    data += b'\0' * (-len(data) % 4)
    return sum(struct.unpack(f'>{len(data) // 4}I', data)) & 0xFFFFFFFF


def slim(font):
    t = tables(font)
    hinted = 'fpgm' in t
    if not hinted:
        for tag in ('prep', 'cvt ', 'gasp'):
            t.pop(tag, None)
    glyf, loca = bytearray(), [0]
    for g in glyphs(t):
        glyf += g if hinted else outline(g)
        glyf += b'\0' * (len(glyf) % 2)
        loca.append(len(glyf))
    long = len(glyf) >= 1 << 17
    t['glyf'] = bytes(glyf)
    t['loca'] = struct.pack(f'>{len(loca)}I', *loca) if long else struct.pack(f'>{len(loca)}H', *(n // 2 for n in loca))
    head = bytearray(t['head'])
    struct.pack_into('>I', head, 8, 0)
    struct.pack_into('>h', head, 50, long)
    t['head'] = bytes(head)
    if not hinted and len(t['maxp']) == 32:
        # maxTwilightPoints to maxSizeOfInstructions: what the programs may use.
        t['maxp'] = t['maxp'][:14] + struct.pack('>7H', 1, 0, 0, 0, 0, 0, 0) + t['maxp'][28:]
    t['post'] = struct.pack('>I', 0x30000) + t['post'][4:32]
    t['name'] = names(t['name'])
    power = len(t).bit_length() - 1
    out = bytearray(font[:4] + struct.pack('>4H', len(t), 16 << power, power, 16 * len(t) - (16 << power)))
    body, start = bytearray(), 12 + 16 * len(t)
    for tag in sorted(t):
        if tag == 'head':
            whole = start + len(body) + 8
        out += struct.pack('>4sIII', tag.encode(), total(t[tag]), start + len(body), len(t[tag]))
        body += t[tag] + b'\0' * (-len(t[tag]) % 4)
    out += body
    struct.pack_into('>I', out, whole, (0xB1B0AFBA - total(bytes(out))) & 0xFFFFFFFF)
    return bytes(out)


def main():
    rune = Path(sys.argv[1]) if len(sys.argv) > 1 else RUNE
    before = after = 0
    for path in sorted(HERE.glob('*.ttf')):
        old = (rune / path.name).read_bytes()
        new = slim(old)
        a, b = tables(old), tables(new)
        assert [outline(g) for g in glyphs(a)] == [outline(g) for g in glyphs(b)]
        assert all(a[tag] == b[tag] for tag in a if tag in ('cmap', 'hmtx', 'hhea', 'GPOS', 'GSUB', 'GDEF', 'OS/2'))
        path.write_bytes(new)
        before, after = before + len(old), after + len(new)
    print(before, 'to', after, 'bytes')


if __name__ == '__main__':
    main()
