#!/usr/bin/env python3
"""Compare what `sheet formulas` (Blood) wrote with what `media-ref formulas` (Rust) wrote.

    compare.py RUST_DIR BLOOD_DIR [SHEETS_DIR]

Both directories hold `index.tsv`, `gold.tsv`, and `<line>.<d|i>.svg` / `.png` for each formula of
the corpus. Prints how many formulas parse the same, are the same size and depth, have the same SVG
bytes, and how far their pixels are apart. With SHEETS_DIR, writes side-by-side sheets (Rust, Blood,
where they differ) to look at. Needs nothing but Python.
"""
import os
import struct
import sys
import zlib

PAGE = (250, 248, 245)


def read_png(path):
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", path
    at, idat, w, h = 8, b"", 0, 0
    while at < len(data):
        (n,) = struct.unpack(">I", data[at : at + 4])
        kind = data[at + 4 : at + 8]
        body = data[at + 8 : at + 8 + n]
        if kind == b"IHDR":
            w, h, depth, color = struct.unpack(">IIBB", body[:10])
            assert (depth, color) == (8, 6), (path, depth, color)
        elif kind == b"IDAT":
            idat += body
        at += 12 + n
    raw = zlib.decompress(idat)
    stride = w * 4
    out = bytearray(h * stride)
    prev = bytearray(stride)
    for y in range(h):
        f = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)])
        if f == 1:
            for i in range(4, stride):
                line[i] = (line[i] + line[i - 4]) & 255
        elif f == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 255
        elif f == 3:
            for i in range(stride):
                left = line[i - 4] if i >= 4 else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 255
        elif f == 4:
            for i in range(stride):
                a = line[i - 4] if i >= 4 else 0
                b = prev[i]
                c = prev[i - 4] if i >= 4 else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        out[y * stride : (y + 1) * stride] = line
        prev = line
    return w, h, bytes(out)


def write_png(path, w, h, rgb):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    rows = b"".join(b"\x00" + rgb[y * w * 3 : (y + 1) * w * 3] for y in range(h))
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)))
        f.write(chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))


def table(path, keys):
    rows = {}
    for line in open(path, encoding="utf8"):
        parts = line.rstrip("\n").split("\t")
        rows["\t".join(parts[:keys])] = parts[keys:]
    return rows


def f32(text):
    return struct.unpack("f", struct.pack("f", float(text)))[0]


def over_page(rgba):
    """Straight-alpha RGBA as it looks on the page: one coverage value per channel."""
    out = bytearray(len(rgba) // 4 * 3)
    for i in range(0, len(rgba), 4):
        a = rgba[i + 3]
        j = i // 4 * 3
        for c in range(3):
            out[j + c] = (rgba[i + c] * a + PAGE[c] * (255 - a) + 127) // 255
    return bytes(out)


def far(a, b):
    """The largest difference between two pictures of one size, and how many pixels differ by more than 32."""
    worst, many = 0, 0
    for i in range(0, len(a), 3):
        d = max(abs(a[i] - b[i]), abs(a[i + 1] - b[i + 1]), abs(a[i + 2] - b[i + 2]))
        if d > worst:
            worst = d
        if d > 32:
            many += 1
    return worst, many


class Sheet:
    def __init__(self, width):
        self.width, self.rows, self.height = width, [], 0

    def add(self, pictures):
        """A row of (w, h, rgb) pictures, left to right."""
        h = max(p[1] for p in pictures) + 6
        self.rows.append((h, pictures))
        self.height += h

    def save(self, path):
        page = bytearray(bytes(PAGE) * (self.width * self.height))
        y = 0
        for h, pictures in self.rows:
            x = 4
            for w, ph, rgb in pictures:
                for row in range(ph):
                    if x + w > self.width:
                        break
                    at = ((y + 3 + row) * self.width + x) * 3
                    page[at : at + w * 3] = rgb[row * w * 3 : (row + 1) * w * 3]
                x += self.width // 3
            y += h
        write_png(path, self.width, self.height, bytes(page))


def main():
    rust, blood = sys.argv[1], sys.argv[2]
    sheets = sys.argv[3] if len(sys.argv) > 3 else None
    gr, gb = table(f"{rust}/gold.tsv", 2), table(f"{blood}/gold.tsv", 2)
    ir, ib = table(f"{rust}/index.tsv", 2), table(f"{blood}/index.tsv", 2)
    parses = [k for k in gr if k.endswith("\tok") or k.endswith("\terr")]
    same_parse = [k for k in parses if gb.get(k) == gr[k]]
    boxes = [k for k in gr if "\tbox" in k]
    same_box = [k for k in boxes if gb.get(k) == gr[k]]
    print(f"parse: {len(same_parse)} of {len(parses)} the same (tree or error, word for word)")
    for k in parses:
        if gb.get(k) != gr[k]:
            print(f"  line {k.split(chr(9))[0]}: rust {gr[k][:1]} blood {gb.get(k, ['missing'])[:1]}")
    print(f"layout: {len(same_box)} of {len(boxes)} boxes the same width, height and depth")
    for k in boxes:
        if gb.get(k) != gr[k]:
            print(f"  {k}: rust {gr[k]} blood {gb.get(k)}")
    same = {"status": 0, "pixels": 0, "points": 0, "depth": 0, "svg": 0, "identical": 0, "close": 0, "apart": 0}
    drawn, failed, worst_all, differing = 0, 0, [], []
    sheet, made, width = None, 0, 1500
    for k in sorted(ir, key=lambda k: (int(k.split("\t")[0]), k)):
        r, b = ir[k], ib.get(k)
        name = k.replace("\t", ".")
        if b is None or r[0] != b[0] or (r[0] != "ok" and r[1:] != b[1:]):
            print(f"  {name}: rust {r} blood {b}")
            continue
        same["status"] += 1
        if r[0] != "ok":
            failed += 1
            continue
        drawn += 1
        same["pixels"] += r[1:3] == b[1:3]
        same["points"] += f32(r[3]) == f32(b[3]) and f32(r[4]) == f32(b[4])
        same["depth"] += r[6] == b[6]
        if r[6] != b[6]:
            print(f"  {name}: depth rust {r[5]} blood {b[5]}")
        same["svg"] += open(f"{rust}/{name}.svg", "rb").read() == open(f"{blood}/{name}.svg", "rb").read()
        if r[1:3] != b[1:3]:
            continue
        w, h, pr = read_png(f"{rust}/{name}.png")
        _, _, pb = read_png(f"{blood}/{name}.png")
        if pr == pb:
            same["identical"] += 1
        cr, cb = over_page(pr), over_page(pb)
        worst, many = far(cr, cb)
        worst_all.append((worst, many, name))
        if worst <= 32:
            same["close"] += 1
        else:
            same["apart"] += 1
            differing.append((name, worst, many))
        if sheets:
            if sheet is None:
                sheet = Sheet(width)
            mark = bytearray(len(cr))
            for i in range(0, len(cr), 3):
                d = max(abs(cr[i] - cb[i]), abs(cr[i + 1] - cb[i + 1]), abs(cr[i + 2] - cb[i + 2]))
                v = 255 - min(255, d * 4)
                mark[i : i + 3] = bytes((255, v, v))
            if w <= width // 3 - 8:
                sheet.add([(w, h, cr), (w, h, cb), (w, h, bytes(mark))])
            if len(sheet.rows) == 40:
                os.makedirs(sheets, exist_ok=True)
                sheet.save(f"{sheets}/sheet-{made:02}.png")
                sheet, made = None, made + 1
    if sheets and sheet is not None and sheet.rows:
        os.makedirs(sheets, exist_ok=True)
        sheet.save(f"{sheets}/sheet-{made:02}.png")
    total = len(ir)
    print(f"drawings: {total} asked for; {same['status']} end the same way ({drawn} drawn, {failed} refused in the same words)")
    print(f"  pixel size the same: {same['pixels']} of {drawn}")
    print(f"  size in points the same: {same['points']} of {drawn}")
    print(f"  depth below the baseline the same, bit for bit: {same['depth']} of {drawn}")
    print(f"  SVG the same, byte for byte: {same['svg']} of {drawn}")
    print(f"  pixels identical: {same['identical']}; within 32 of 255 everywhere: {same['close']}; further apart somewhere: {same['apart']}")
    worst_all.sort(reverse=True)
    print("  furthest apart:", ", ".join(f"{n} ({w}, {m} px)" for w, m, n in worst_all[:8]))


main()
