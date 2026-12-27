#!/usr/bin/env python3
"""Make a BMFont text file (.fnt) for a pixel font drawn as a grid.

Draw your letters in a PNG, one per cell of a fixed grid, left to right
and top to bottom, on a transparent background. This script measures
each letter (it trims the empty columns and rows of its cell, so the
font is proportional) and writes the `.fnt` beside the picture. Ember
loads the pair with `font: "fonts/my_font.fnt"`.

    python3 scripts/make-pixel-font.py fonts/my_font.png --cell 6x9 \
        --base 7 --chars " ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,!?"

  --cell WxH     the grid's cell size, in pixels
  --base N       the baseline: rows of the cell above it (the letters sit
                 on it; descenders go below)
  --chars TEXT   the characters of the cells, in order (a file with
                 --chars-file); a space's cell can be empty
  --spacing N    pixels between letters (default 1)
  --space N      the advance of a space (default: half the cell width)
  --line N       from one line's top to the next (default: cell height + 1)
  --lower        lowercase letters with no cell of their own draw as
                 their uppercase one
  --name NAME    the face name written in the file (default: the file's)

Only the Python standard library is used: no Pillow needed.
"""

import argparse
import os
import struct
import sys
import zlib


def read_png(path):
    """(width, height, rows of alpha values) of an 8-bit PNG."""
    with open(path, "rb") as f:
        data = f.read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        sys.exit(f"{path}: not a PNG file")
    pos, idat, palette, trns = 8, b"", None, None
    width = height = depth = ctype = interlace = None
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        kind = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
        elif kind == b"PLTE":
            palette = body
        elif kind == b"tRNS":
            trns = body
        elif kind == b"IDAT":
            idat += body
        elif kind == b"IEND":
            break
    if depth != 8 or interlace:
        sys.exit(f"{path}: save it as a non-interlaced 8-bit PNG")
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]
    raw = zlib.decompress(idat)
    stride = width * channels
    rows, prev, i = [], bytearray(stride), 0
    for _ in range(height):
        kind, line = raw[i], bytearray(raw[i + 1 : i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - channels] if x >= channels else 0
            b = prev[x]
            c = prev[x - channels] if x >= channels else 0
            if kind == 1:
                line[x] = (line[x] + a) & 255
            elif kind == 2:
                line[x] = (line[x] + b) & 255
            elif kind == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[x] = (line[x] + pred) & 255
        prev = line
        if ctype == 6:
            alpha = line[3::4]
        elif ctype == 4:
            alpha = line[1::2]
        elif ctype == 3:
            alpha = bytes(trns[v] if trns and v < len(trns) else 255 for v in line)
        else:
            alpha = bytes(255 for _ in range(width))  # no alpha: all ink
        rows.append(alpha)
    return width, height, rows


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("png")
    ap.add_argument("--cell", required=True)
    ap.add_argument("--base", type=int, required=True)
    group = ap.add_mutually_exclusive_group(required=True)
    group.add_argument("--chars")
    group.add_argument("--chars-file")
    ap.add_argument("--spacing", type=int, default=1)
    ap.add_argument("--space", type=int)
    ap.add_argument("--line", type=int)
    ap.add_argument("--lower", action="store_true")
    ap.add_argument("--name")
    ap.add_argument("-o", "--out")
    args = ap.parse_args()

    cw, ch = (int(v) for v in args.cell.lower().split("x"))
    chars = args.chars
    if args.chars_file:
        with open(args.chars_file, encoding="utf-8") as f:
            chars = f.read().rstrip("\n")
    width, height, alpha = read_png(args.png)
    cols = width // cw
    if cols == 0 or (len(chars) + cols - 1) // cols * ch > height:
        sys.exit(f"{args.png}: {len(chars)} cells of {cw}x{ch} do not fit in {width}x{height}")

    glyphs = {}
    for n, c in enumerate(chars):
        cx, cy = (n % cols) * cw, (n // cols) * ch
        ink = [
            (x, y)
            for y in range(ch)
            for x in range(cw)
            if alpha[cy + y][cx + x] > 0
        ]
        if not ink:
            advance = args.space if args.space is not None else max(1, cw // 2)
            glyphs[ord(c)] = (0, 0, 0, 0, 0, args.base, advance)
            continue
        left = min(x for x, _ in ink)
        right = max(x for x, _ in ink)
        top = min(y for _, y in ink)
        bottom = max(y for _, y in ink)
        w, h = right - left + 1, bottom - top + 1
        glyphs[ord(c)] = (cx + left, cy + top, w, h, 0, top, w + args.spacing)
    if ord(" ") not in glyphs:
        advance = args.space if args.space is not None else max(1, cw // 2)
        glyphs[ord(" ")] = (0, 0, 0, 0, 0, args.base, advance)
    if args.lower:
        for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ":
            if ord(c) in glyphs and ord(c.lower()) not in glyphs:
                glyphs[ord(c.lower())] = glyphs[ord(c)]

    page = os.path.basename(args.png)
    name = args.name or os.path.splitext(page)[0]
    line = args.line or ch + 1
    out = args.out or os.path.splitext(args.png)[0] + ".fnt"
    lines = [
        f'info face="{name}" size={ch} bold=0 italic=0 charset="" unicode=1 '
        f"stretchH=100 smooth=0 aa=1 padding=0,0,0,0 spacing={args.spacing},{args.spacing}",
        f"common lineHeight={line} base={args.base} scaleW={width} scaleH={height} "
        "pages=1 packed=0",
        f'page id=0 file="{page}"',
        f"chars count={len(glyphs)}",
    ]
    for code in sorted(glyphs):
        x, y, w, h, xo, yo, adv = glyphs[code]
        lines.append(
            f"char id={code} x={x} y={y} width={w} height={h} "
            f"xoffset={xo} yoffset={yo} xadvance={adv} page=0 chnl=15"
        )
    with open(out, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    print(f"{out}: {len(glyphs)} characters, {cw}x{ch} cells, base {args.base}")


if __name__ == "__main__":
    main()
