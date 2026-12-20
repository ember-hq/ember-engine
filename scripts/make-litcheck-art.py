#!/usr/bin/env python3
"""Writes the art of the lit check (crates/ember-player/litcheck): a stone
dome, as colour and as a normal map (tangent space, green up: ADR-108).
No libraries: a PNG is written by hand. Run it again to remake the files."""
import math, struct, sys, zlib, pathlib

SIZE = 48

def png(path, rows):
    raw = b"".join(b"\x00" + bytes(v for px in row for v in px) for row in rows)
    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    head = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head)
                     + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))

def pixel(x, y):
    """(colour, normal, opaque) of a dome with a groove across it."""
    c = (SIZE - 1) / 2
    dx, dy = (x - c) / (SIZE / 2 - 1), (y - c) / (SIZE / 2 - 1)
    r2 = dx * dx + dy * dy
    if r2 >= 1.0:
        return None
    nz = math.sqrt(1.0 - r2)
    n = [dx, -dy, nz]  # green up: the image's top is +y
    groove = abs(y - c) < 1.5 and abs(dx) < 0.8  # a sunk line, lit from its sides
    if groove:
        n = [dx * 0.3, 0.9 if y < c else -0.9, 0.4]
    length = math.sqrt(sum(v * v for v in n))
    n = [v / length for v in n]
    shade = 150 + int(30 * ((x // 4 + y // 4) % 2))  # chequered, so flat light shows no relief
    return (shade, shade - 8, shade - 20), n, True

colour, normal = [], []
for y in range(SIZE):
    crow, nrow = [], []
    for x in range(SIZE):
        p = pixel(x, y)
        if p is None:
            crow.append((0, 0, 0, 0)); nrow.append((0, 0, 0, 0))
        else:
            col, n, _ = p
            crow.append((*col, 255))
            nrow.append((*[round((v * 0.5 + 0.5) * 255) for v in n], 255))
    colour.append(crow); normal.append(nrow)

out = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "crates/ember-player/litcheck/art")
png(out / "stone.png", colour)
png(out / "stone_n.png", normal)
print("wrote", out / "stone.png", "and", out / "stone_n.png")
