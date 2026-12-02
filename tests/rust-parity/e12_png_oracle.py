"""Pillow oracle for the native PNG decoder (E12 _verified_png subset).

usage: python -I png_oracle.py <out.json>
Writes [{name, png, rgba | error}] where png/rgba are base64. rgba is Pillow
Image.open(...).convert("RGBA").tobytes() for a 256x256 image, exactly what
provider._verified_png re-encodes. Samples are random (seeded), rows use all
five filter types, and interlaced images are real Adam7 streams.
"""

import base64
import io
import json
import random
import struct
import sys
import zlib

from PIL import Image

SIZE = 256
CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
ADAM7 = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
]


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def pack_row(samples, depth):
    if depth == 16:
        return b"".join(struct.pack(">H", s) for s in samples)
    if depth == 8:
        return bytes(samples)
    out, acc, bits = bytearray(), 0, 0
    for s in samples:
        acc = (acc << depth) | s
        bits += depth
        if bits == 8:
            out.append(acc)
            acc, bits = 0, 0
    if bits:
        out.append(acc << (8 - bits))
    return bytes(out)


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else b if pb <= pc else c


def filter_rows(rows, bpp, start):
    out, prev = bytearray(), bytes(len(rows[0])) if rows else b""
    for i, row in enumerate(rows):
        f = (start + i) % 5
        enc = bytearray()
        for j, x in enumerate(row):
            a = row[j - bpp] if j >= bpp else 0
            b = prev[j]
            c = prev[j - bpp] if j >= bpp else 0
            pred = [0, a, b, (a + b) // 2, paeth(a, b, c)][f]
            enc.append((x - pred) & 255)
        out += bytes([f]) + enc
        prev = row
    return bytes(out)


def encode(depth, color, pixels, interlace, extra=()):
    ch = CHANNELS[color]
    bpp = max(1, ch * depth // 8)

    def rows_of(xs, ys):
        return [pack_row([s for x in xs for s in pixels[y][x]], depth) for y in ys]

    if interlace:
        raw = b""
        for n, (x0, y0, dx, dy) in enumerate(ADAM7):
            xs, ys = range(x0, SIZE, dx), range(y0, SIZE, dy)
            raw += filter_rows(rows_of(xs, ys), bpp, n)
    else:
        raw = filter_rows(rows_of(range(SIZE), range(SIZE)), bpp, 0)
    ihdr = struct.pack(">IIBBBBB", SIZE, SIZE, depth, color, 0, 0, interlace)
    out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr)
    for kind, data in extra:
        out += chunk(kind, data)
    return out + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")


def image(rng, color, depth, top=None):
    top = (1 << depth) - 1 if top is None else top
    return [
        [tuple(rng.randint(0, top) for _ in range(CHANNELS[color])) for _ in range(SIZE)]
        for _ in range(SIZE)
    ]


def cases():
    rng = random.Random(20261202)
    for interlace in (0, 1):
        tag = "adam7" if interlace else "plain"
        for depth in (1, 2, 4, 8, 16):
            px = image(rng, 0, depth)
            yield f"gray{depth}_{tag}", encode(depth, 0, px, interlace)
            key = px[3][5][0]
            yield (
                f"gray{depth}_trns_{tag}",
                encode(depth, 0, px, interlace, [(b"tRNS", struct.pack(">H", key))]),
            )
        for depth in (8, 16):
            for color in (2, 4, 6):
                px = image(rng, color, depth)
                yield f"c{color}_{depth}_{tag}", encode(depth, color, px, interlace)
            px = image(rng, 2, depth)
            key = px[7][9]
            yield (
                f"rgb{depth}_trns_{tag}",
                encode(depth, 2, px, interlace, [(b"tRNS", struct.pack(">HHH", *key))]),
            )
        for depth in (1, 2, 4, 8):
            n = 1 << depth
            px = image(rng, 3, depth)
            pal = bytes(rng.randint(0, 255) for _ in range(3 * n))
            yield f"pal{depth}_{tag}", encode(depth, 3, px, interlace, [(b"PLTE", pal)])
            trns = bytes(rng.randint(0, 255) for _ in range(max(1, n // 2)))
            yield (
                f"pal{depth}_trns_{tag}",
                encode(depth, 3, px, interlace, [(b"PLTE", pal), (b"tRNS", trns)]),
            )
            short = pal[: 3 * max(1, n // 2)]
            yield f"pal{depth}_short_{tag}", encode(depth, 3, px, interlace, [(b"PLTE", short)])
            full_trns = bytes(rng.randint(0, 255) for _ in range(n))
            yield (
                f"pal{depth}_short_trns_{tag}",
                encode(depth, 3, px, interlace, [(b"PLTE", short), (b"tRNS", full_trns)]),
            )
        # Exhaustive/edge tRNS keys for sub-byte and 16-bit gray, and 16-bit RGB
        # keys whose low bytes equal some pixel's high bytes.
        for depth, keys in ((1, (0, 1)), (2, (0, 1, 2, 3)), (4, (0, 1, 15))):
            px = image(rng, 0, depth)
            for key in keys:
                yield (
                    f"gray{depth}_key{key}_{tag}",
                    encode(depth, 0, px, interlace, [(b"tRNS", struct.pack(">H", key))]),
                )
        small = image(rng, 0, 16, top=600)  # values both <= 255 and clipped
        for key in (0, 77, 255, 300, 0x0102, 0x4D4D):
            yield (
                f"gray16_key{key}_{tag}",
                encode(16, 0, small, interlace, [(b"tRNS", struct.pack(">H", key))]),
            )
        px = image(rng, 2, 16)
        hi = tuple(s >> 8 for s in px[11][13])
        for name, key in (("lowmatch", hi), ("exact", px[11][13])):
            yield (
                f"rgb16_key_{name}_{tag}",
                encode(16, 2, px, interlace, [(b"tRNS", struct.pack(">HHH", *key))]),
            )


def main():
    out = []
    for name, raw in cases():
        entry = {"name": name, "png": base64.b64encode(raw).decode()}
        try:
            with Image.open(io.BytesIO(raw), formats=["PNG"]) as img:
                img.load()
                entry["rgba"] = base64.b64encode(img.convert("RGBA").tobytes()).decode()
                entry["mode"] = img.mode
        except Exception as exc:  # noqa: BLE001 - record what the reference rejects
            entry["error"] = type(exc).__name__
        out.append(entry)
    with open(sys.argv[1], "w", encoding="utf-8") as handle:
        json.dump(out, handle)
    print(len(out), "cases;", sum("error" in e for e in out), "rejected by Pillow")


if __name__ == "__main__":
    main()
