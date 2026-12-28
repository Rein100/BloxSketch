#!/usr/bin/env python3
"""Writes the PNG decoder fixtures (<name>.png) and the pixels Pillow decodes from them (<name>.rgba).

The PNG files are assembled by hand here (struct + zlib) so that every colour type, bit depth,
filter type and Adam7 interlacing is covered, independent of any encoder's habits. The expected
bytes are Pillow's own decode of each file, converted to straight 8-bit RGBA, which makes Pillow
the reference for the Rust decoder (one exception, gray16, is explained in build()). Re-run with: python3 generate_fixtures.py
Requires Pillow (tested with 13.0.0).
"""
import struct
import sys
import zlib
from pathlib import Path

from PIL import Image

OUT = Path(__file__).resolve().parent
W, H = 13, 11
ADAM7 = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}


def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)


def sample_value(x, y, c, depth):
    """Spatially varied, deterministic sample of `depth` bits."""
    v = (x * 37 + y * 91 + c * 53 + ((x * y) % 17) * 11 + (x ^ y) * 5) & 0xFFFF
    return v & ((1 << depth) - 1) if depth < 16 else (v * 257 + c * 1021) & 0xFFFF


def pack_row(samples, depth):
    if depth == 8:
        return bytes(samples)
    if depth == 16:
        return b"".join(struct.pack(">H", s) for s in samples)
    bits = "".join(format(s, "0{}b".format(depth)) for s in samples)
    bits += "0" * (-len(bits) % 8)
    return bytes(int(bits[i:i + 8], 2) for i in range(0, len(bits), 8))


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else (b if pb <= pc else c)


def filter_row(kind, row, prev, bpp):
    out = bytearray()
    for i, value in enumerate(row):
        left = row[i - bpp] if i >= bpp else 0
        up = prev[i]
        up_left = prev[i - bpp] if i >= bpp else 0
        pred = [0, left, up, (left + up) // 2, paeth(left, up, up_left)][kind]
        out.append((value - pred) & 0xFF)
    return bytes([kind]) + bytes(out)


def scanlines(rows, bpp, first_filter):
    out, prev = bytearray(), bytes(len(rows[0])) if rows else b""
    for index, row in enumerate(rows):
        out += filter_row((index + first_filter) % 5, row, prev, bpp)
        prev = row
    return bytes(out)


def build(name, ctype, depth, interlace=False, plte=None, trns=None, first_filter=0):
    channels = CHANNELS[ctype]
    bpp = max(1, channels * depth // 8)

    def pixel(x, y):
        if ctype == 3:
            return [sample_value(x, y, 0, depth) % len(plte)]
        return [sample_value(x, y, c, depth) for c in range(channels)]

    data = bytearray()
    if not interlace:
        rows = [pack_row([s for x in range(W) for s in pixel(x, y)], depth) for y in range(H)]
        data += scanlines(rows, bpp, first_filter)
    else:
        for xs, ys, dx, dy in ADAM7:
            xs_list = list(range(xs, W, dx))
            ys_list = list(range(ys, H, dy))
            if not xs_list or not ys_list:
                continue
            rows = [pack_row([s for x in xs_list for s in pixel(x, y)], depth) for y in ys_list]
            data += scanlines(rows, bpp, first_filter)

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, depth, ctype, 0, 0, 1 if interlace else 0))
    if plte is not None:
        png += chunk(b"PLTE", b"".join(bytes(c) for c in plte))
    if trns is not None:
        png += chunk(b"tRNS", trns)
    png += chunk(b"IDAT", zlib.compress(bytes(data), 9))
    png += chunk(b"IEND", b"")
    (OUT / (name + ".png")).write_bytes(png)

    image = Image.open(OUT / (name + ".png"))
    image.load()
    rgba = image.convert("RGBA").tobytes()
    assert len(rgba) == W * H * 4, (name, image.mode)
    if ctype == 0 and depth == 16:
        # Pillow saturates 16-bit gray (mode I;16) at 255 when converting. For rgb16, rgba16 and graya16
        # Pillow keeps the high byte (v >> 8), so that same documented rule is applied here by hand.
        rgba = b"".join(bytes([v >> 8] * 3 + [255]) for y in range(H) for x in range(W)
                        for v in [sample_value(x, y, 0, 16)])
    (OUT / (name + ".rgba")).write_bytes(rgba)
    print("{:16} mode={:4} size={:5} bytes".format(name, image.mode, len(png)))


def palette(n):
    return [((i * 67 + 20) & 255, (i * 131 + 7) & 255, (i * 29 + 200) & 255) for i in range(n)]


def main():
    build("rgb8", 2, 8, first_filter=0)
    build("rgba8", 6, 8, first_filter=1)
    build("gray8", 0, 8, first_filter=2)
    build("graya8", 4, 8, first_filter=3)
    build("gray1", 0, 1, first_filter=4)
    build("gray2", 0, 2)
    build("gray4", 0, 4, first_filter=1)
    build("palette8_trns", 3, 8, plte=palette(40), trns=bytes([255 - i * 6 for i in range(25)]))
    build("palette4", 3, 4, plte=palette(16), first_filter=2)
    build("palette2", 3, 2, plte=palette(4))
    build("palette1", 3, 1, plte=palette(2), first_filter=3)
    build("rgb16", 2, 16)
    build("rgba16", 6, 16, first_filter=2)
    build("gray16", 0, 16, first_filter=1)
    build("graya16", 4, 16)
    # colour-key transparency: pick sample values that occur in the image
    key8 = sample_value(3, 2, 0, 8)
    build("gray8_trns", 0, 8, trns=struct.pack(">H", key8))
    build("rgb8_trns", 2, 8, trns=struct.pack(">HHH", sample_value(3, 2, 0, 8), sample_value(3, 2, 1, 8), sample_value(3, 2, 2, 8)))
    build("rgb8_adam7", 2, 8, interlace=True)
    build("rgba8_adam7", 6, 8, interlace=True, first_filter=2)
    build("palette4_adam7", 3, 4, interlace=True, plte=palette(16))
    build("gray1_adam7", 0, 1, interlace=True, first_filter=1)
    build("rgb8_filters", 2, 8, first_filter=4)


if __name__ == "__main__":
    sys.exit(main())
