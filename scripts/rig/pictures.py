"""Pictures for the CI rig (docs/guides/untouched-platforms.md), with
nothing but Python's own library: read a PNG, a BMP or an X window dump,
write a PNG, and find and compare the window check's picture.

A picture here is `(width, height, rgb)`: `rgb` holds three bytes a
pixel, rows from the top.
"""

import struct
import zlib


def _paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def read_png(data):
    """An 8-bit RGB or RGBA PNG that is not interlaced: what the engine
    and the systems' own screenshot tools write."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG file")
    pos, packed, head = 8, [], None
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        body = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            head = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            packed.append(body)
        elif kind == b"IEND":
            break
    if head is None:
        raise ValueError("a PNG file with no header")
    width, height, depth, colour, _, _, interlace = head
    if depth != 8 or colour not in (2, 6) or interlace:
        raise ValueError(f"a PNG this reader does not know (depth {depth}, colour {colour})")
    bpp = 3 if colour == 2 else 4
    stride = width * bpp
    raw = zlib.decompress(b"".join(packed))
    out = bytearray(height * stride)
    prev = bytes(stride)
    for y in range(height):
        start = y * (stride + 1)
        kind = raw[start]
        line = bytearray(raw[start + 1 : start + 1 + stride])
        if kind == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 255
        elif kind == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 255
        elif kind == 3:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 255
        elif kind == 4:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                corner = prev[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + _paeth(left, prev[i], corner)) & 255
        elif kind != 0:
            raise ValueError(f"a PNG row with filter {kind}")
        out[y * stride : (y + 1) * stride] = line
        prev = line
    if bpp == 3:
        return width, height, bytes(out)
    rgb = bytearray(width * height * 3)
    rgb[0::3], rgb[1::3], rgb[2::3] = out[0::4], out[1::4], out[2::4]
    return width, height, bytes(rgb)


def _packed_rows(data, offset, width, height, stride, bpp, places, top_first):
    """Rows of `bpp` bytes a pixel, with red, green and blue at the byte
    `places` of each pixel, as rgb from the top."""
    rgb = bytearray(width * height * 3)
    r, g, b = places
    for y in range(height):
        row = y if top_first else height - 1 - y
        line = data[offset + row * stride : offset + row * stride + width * bpp]
        if len(line) < width * bpp:
            raise ValueError("a picture file cut short")
        at = y * width * 3
        rgb[at : at + width * 3 : 3] = line[r::bpp]
        rgb[at + 1 : at + width * 3 : 3] = line[g::bpp]
        rgb[at + 2 : at + width * 3 : 3] = line[b::bpp]
    return width, height, bytes(rgb)


def read_bmp(data):
    """A 24 or 32-bit BMP that is not compressed."""
    if data[:2] != b"BM":
        raise ValueError("not a BMP file")
    offset = struct.unpack_from("<I", data, 10)[0]
    width, height = struct.unpack_from("<ii", data, 18)
    bits, packing = struct.unpack_from("<HI", data, 28)
    if bits not in (24, 32) or packing not in (0, 3):
        raise ValueError(f"a BMP this reader does not know ({bits} bits, packing {packing})")
    bpp = bits // 8
    places = (2, 1, 0)
    if packing == 3:
        masks = struct.unpack_from("<III", data, 54)
        places = tuple((m & -m).bit_length() // 8 for m in masks)
    stride = (width * bits + 31) // 32 * 4
    return _packed_rows(data, offset, width, abs(height), stride, bpp, places, height < 0)


def read_xwd(data):
    """An X window dump (`xwd`) of a true colour screen."""
    head = struct.unpack_from(">25I", data, 0)
    size, version, kind = head[0], head[1], head[2]
    width, height = head[4], head[5]
    low_byte_first = head[7] == 0
    bits, stride = head[11], head[12]
    masks = head[14:17]
    colours = head[19]
    if version != 7 or kind != 2 or bits not in (24, 32):
        raise ValueError(f"an X dump this reader does not know (kind {kind}, {bits} bits)")
    bpp = bits // 8
    shifts = [(m & -m).bit_length() - 1 for m in masks]
    places = tuple(s // 8 if low_byte_first else bpp - 1 - s // 8 for s in shifts)
    return _packed_rows(data, size + colours * 12, width, height, stride, bpp, places, True)


def read_picture(path):
    """A picture file, by what its first bytes say it is."""
    with open(path, "rb") as file:
        data = file.read()
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        return read_png(data)
    if data[:2] == b"BM":
        return read_bmp(data)
    return read_xwd(data)


def write_png(path, picture):
    width, height, rgb = picture
    rows = b"".join(b"\0" + rgb[y * width * 3 : (y + 1) * width * 3] for y in range(height))

    def chunk(kind, body):
        return (
            struct.pack(">I", len(body))
            + kind
            + body
            + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)
        )

    with open(path, "wb") as file:
        file.write(b"\x89PNG\r\n\x1a\n")
        file.write(chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)))
        file.write(chunk(b"IDAT", zlib.compress(rows, 6)))
        file.write(chunk(b"IEND", b""))


def pixel(picture, x, y):
    width, _, rgb = picture
    at = (y * width + x) * 3
    return rgb[at], rgb[at + 1], rgb[at + 2]


def near(a, b, tolerance):
    return (
        abs(a[0] - b[0]) <= tolerance
        and abs(a[1] - b[1]) <= tolerance
        and abs(a[2] - b[2]) <= tolerance
    )


# The window check's picture (crates/ember-player/windowcheck): 640 by
# 360, a frame and gaps of one colour no desktop is likely to show, four
# colour blocks above, four slots below. Every edge is on a multiple of
# 20, so the middle of a 20-pixel cell is never on an edge.
SIZE = (640, 360)
CELL = 20
FRAME = (230, 26, 153)
BLOCKS = [(230, 38, 26), (26, 179, 51), (26, 77, 230), (242, 217, 26)]
LIT = (242, 242, 242)
DARK = (31, 31, 36)
COLUMNS = [80, 240, 400, 560]


def looks_like_phase(picture, phase, tolerance=6):
    """Whether a picture drawn off screen is the check's picture with
    slot `phase` lit: `None`, or what is wrong. This holds the pictures
    the others are compared with to the scene itself, so two black
    pictures cannot agree their way to a pass."""
    if picture[:2] != SIZE:
        return f"it is {picture[0]} by {picture[1]}, not {SIZE[0]} by {SIZE[1]}"
    probes = [((5, 5), FRAME), ((635, 355), FRAME), ((160, 300), FRAME)]
    for i, x in enumerate(COLUMNS):
        probes.append(((x, 90), BLOCKS[i]))
        probes.append(((x - 50, 30), BLOCKS[i]))
        probes.append(((x, 270), LIT if i == phase else DARK))
    for (x, y), wanted in probes:
        got = pixel(picture, x, y)
        if not near(got, wanted, tolerance):
            return f"at {x},{y} it is {got}, not {wanted}"
    return None


def same_picture(a, b, tolerance=6, allowed=0.005):
    """Two pictures of one size, pixel by pixel: `None`, or how they
    differ. A few pixels may (the edge of a letter)."""
    if a[:2] != b[:2]:
        return f"sizes differ: {a[0]} by {a[1]} and {b[0]} by {b[1]}"
    ra, rb = a[2], b[2]
    if ra == rb:
        return None
    off = 0
    for i in range(0, len(ra), 3):
        if (
            abs(ra[i] - rb[i]) > tolerance
            or abs(ra[i + 1] - rb[i + 1]) > tolerance
            or abs(ra[i + 2] - rb[i + 2]) > tolerance
        ):
            off += 1
    share = off / (a[0] * a[1])
    if share > allowed:
        return f"{off} pixels differ ({share:.1%}, {allowed:.1%} allowed)"
    return None


def find_window(screen, tolerance=40, step=4):
    """Where the check's picture is on a screenshot: `(x, y, w, h)`, or
    `None`. Found by its frame colour: the rows and columns that hold a
    lot of it span the picture."""
    width, height, rgb = screen
    wr, wg, wb = FRAME
    columns = [0] * len(range(0, width, step))
    rows = [0] * len(range(0, height, step))
    for yi, y in enumerate(range(0, height, step)):
        base = y * width * 3
        end = base + width * 3
        reds = rgb[base:end : 3 * step]
        greens = rgb[base + 1 : end : 3 * step]
        blues = rgb[base + 2 : end : 3 * step]
        for xi in range(len(reds)):
            if (
                abs(reds[xi] - wr) <= tolerance
                and abs(greens[xi] - wg) <= tolerance
                and abs(blues[xi] - wb) <= tolerance
            ):
                columns[xi] += 1
                rows[yi] += 1

    def span(counts):
        most = max(counts) if counts else 0
        # At least 80 pixels of the colour in a row, or it is not there.
        if most * step < 80:
            return None
        full = [i for i, count in enumerate(counts) if count * 2 >= most]
        return full[0] * step, full[-1] * step

    across, down = span(columns), span(rows)
    if across is None or down is None:
        return None
    (x0, x1), (y0, y1) = across, down

    def framed(x, y):
        return 0 <= x < width and 0 <= y < height and near(pixel(screen, x, y), FRAME, tolerance)

    # The sampled edges are up to `step` pixels inside: walk out along
    # the frame, which is that colour all the way round.
    my, mx = min(y0 + 6, y1), min(x0 + 6, x1)
    while framed(x0 - 1, my):
        x0 -= 1
    while framed(x1 + 1, my):
        x1 += 1
    while framed(mx, y0 - 1):
        y0 -= 1
    while framed(mx, y1 + 1):
        y1 += 1
    return x0, y0, x1 - x0 + 1, y1 - y0 + 1


def cells_off(screen, box, expected, tolerance=48):
    """How many of the picture's cells differ between the part `box` of
    a screenshot and the expected picture, each read at its middle, and
    how many cells there are."""
    x0, y0, w, h = box
    across, down = SIZE[0] // CELL, SIZE[1] // CELL
    off = 0
    for cy in range(down):
        for cx in range(across):
            wanted = pixel(expected, cx * CELL + CELL // 2, cy * CELL + CELL // 2)
            sx = min(screen[0] - 1, x0 + int((cx + 0.5) * w / across))
            sy = min(screen[1] - 1, y0 + int((cy + 0.5) * h / down))
            if not near(pixel(screen, sx, sy), wanted, tolerance):
                off += 1
    return off, across * down


def which_phase(screen, expected, allowed=0.04):
    """What a screenshot shows: `("none", why)` when the check's picture
    is not on it, `("garbled", why)` when something with its frame is but
    matches no phase, or `("phase", n)`."""
    box = find_window(screen)
    if box is None:
        return "none", "the frame colour is not on the screen"
    _, _, w, h = box
    if w < SIZE[0] // 2 or abs(w / h - SIZE[0] / SIZE[1]) > 0.06:
        return "garbled", f"the frame colour spans {w} by {h}, not the picture's shape"
    best = None
    for phase, picture in enumerate(expected):
        off, total = cells_off(screen, box, picture)
        if best is None or off < best[1]:
            best = (phase, off, total)
    phase, off, total = best
    if off > allowed * total:
        return "garbled", f"{off} of {total} cells differ from the nearest phase ({phase})"
    return "phase", phase


def _scene(phase):
    """The check's picture, made here: for this file's own test."""
    width, height = SIZE
    rgb = bytearray(bytes(FRAME) * (width * height))

    def box(cx, cy, colour):
        for y in range(cy - 70, cy + 70):
            at = (y * width + cx - 60) * 3
            rgb[at : at + 360] = bytes(colour) * 120

    for i, x in enumerate(COLUMNS):
        box(x, 90, BLOCKS[i])
        box(x, 270, LIT if i == phase else DARK)
    return width, height, bytes(rgb)


def _on_screen(picture, scale, at, size=(1280, 720), back=(40, 60, 90)):
    """A screenshot with `picture` on it, `scale` times as large."""
    width, height = size
    rgb = bytearray(bytes(back) * (width * height))
    pw, ph, _ = picture
    for y in range(ph * scale):
        row = bytearray()
        for x in range(pw):
            row += bytes(pixel(picture, x, y // scale)) * scale
        start = ((at[1] + y) * width + at[0]) * 3
        rgb[start : start + len(row)] = row
    return width, height, bytes(rgb)


def self_test():
    """The comparer against pictures made here: it must name the right
    phase, and must not pass a black, a shuffled or a half-drawn one."""
    import os
    import tempfile

    expected = [_scene(phase) for phase in range(4)]
    for phase, picture in enumerate(expected):
        assert looks_like_phase(picture, phase) is None
        assert looks_like_phase(picture, (phase + 1) % 4) is not None
    for scale, at in ((1, (0, 0)), (1, (333, 77)), (2, (0, 0))):
        for phase in range(4):
            screen = _on_screen(expected[phase], scale, at, (1400, 800))
            assert which_phase(screen, expected) == ("phase", phase), (scale, at, phase)
    black = (1280, 720, bytes(1280 * 720 * 3))
    assert which_phase(black, expected)[0] == "none"
    # Red and blue swapped, as a wrong surface format would show it.
    w, h, rgb = expected[0]
    swapped = bytearray(rgb)
    swapped[0::3], swapped[2::3] = rgb[2::3], rgb[0::3]
    assert which_phase(_on_screen((w, h, bytes(swapped)), 1, (10, 10)), expected)[0] != "phase"
    # The frame alone, nothing drawn inside.
    empty = (w, h, bytes(FRAME) * (w * h))
    assert which_phase(_on_screen(empty, 1, (10, 10)), expected)[0] == "garbled"
    # The bottom half never drawn.
    half = (w, h, rgb[: w * 180 * 3] + bytes(w * 180 * 3))
    assert which_phase(_on_screen(half, 1, (10, 10)), expected)[0] != "phase"
    assert same_picture(expected[0], expected[0]) is None
    assert same_picture(expected[0], expected[1]) is not None

    # The three file kinds, each read back as it was written.
    screen = _on_screen(expected[2], 1, (64, 32), (800, 450))
    sw, sh, srgb = screen
    with tempfile.TemporaryDirectory() as folder:
        png = os.path.join(folder, "a.png")
        write_png(png, screen)
        assert read_picture(png) == screen
        # A 24-bit BMP, rows from the bottom, padded to four bytes.
        stride = (sw * 3 + 3) // 4 * 4
        rows = bytearray()
        for y in reversed(range(sh)):
            line = bytearray(srgb[y * sw * 3 : (y + 1) * sw * 3])
            line[0::3], line[2::3] = line[2::3], line[0::3]
            rows += line + bytes(stride - sw * 3)
        head = b"BM" + struct.pack("<IHHI", 54 + len(rows), 0, 0, 54)
        head += struct.pack("<IiiHHIIiiII", 40, sw, sh, 1, 24, 0, len(rows), 0, 0, 0, 0)
        bmp = os.path.join(folder, "a.bmp")
        with open(bmp, "wb") as file:
            file.write(head + rows)
        assert read_picture(bmp) == screen
        # An X dump as Xvfb's: 32 bits, low byte first, blue green red.
        body = bytearray(sw * sh * 4)
        body[0::4], body[1::4], body[2::4] = srgb[2::3], srgb[1::3], srgb[0::3]
        fields = [104, 7, 2, 24, sw, sh, 0, 0, 32, 0, 32, 32, sw * 4, 4]
        fields += [0xFF0000, 0xFF00, 0xFF, 8, 256, 0, sw, sh, 0, 0, 0]
        xwd = os.path.join(folder, "a.xwd")
        with open(xwd, "wb") as file:
            file.write(struct.pack(">25I", *fields) + b"abc\0" + bytes(body))
        assert read_picture(xwd) == screen
        assert which_phase(read_picture(xwd), expected) == ("phase", 2)
    print("pictures: the comparer tells the phases apart and refuses the broken pictures")


if __name__ == "__main__":
    self_test()
