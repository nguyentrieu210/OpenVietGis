"""Pillow oracle for the native PNG decoder (E12 _verified_png subset).

Run from the repository root:
    uv run --project apps/api --frozen python -I tests/rust-parity/e12_png_oracle.py <out.json>
Writes [{name, png, rgba | error}] where png/rgba are base64. The legacy
provider checks the chunks before Pillow decodes the pixels. Samples are
seeded, use all five row filter types, and include real Adam7 streams.
"""

import base64
import io
import json
import random
import struct
import sys
import zlib

from PIL import Image

from openvietgis_api.domains.external_sources.provider import _check_png_chunks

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


def with_ihdr_byte(raw, index, value):
    """Copy of an encoded PNG with one IHDR data byte replaced and the CRC fixed."""
    data = bytearray(raw)
    data[16 + index] = value
    data[29:33] = struct.pack(">I", zlib.crc32(bytes(data[12:29])))
    return bytes(data)


def rechunk(raw, after_idat=(), split_with=None):
    """Re-emit a PNG with chunks after the IDAT run, or split IDAT around one chunk."""
    pos, parts = 8, []
    while pos < len(raw):
        n = struct.unpack(">I", raw[pos : pos + 4])[0]
        parts.append((raw[pos + 4 : pos + 8], raw[pos + 8 : pos + 8 + n]))
        pos += 12 + n
    out = raw[:8]
    for kind, data in parts:
        if kind == b"IDAT" and split_with:
            half = len(data) // 2
            out += chunk(b"IDAT", data[:half]) + chunk(*split_with) + chunk(b"IDAT", data[half:])
        elif kind == b"IEND":
            out += b"".join(chunk(k, d) for k, d in after_idat) + chunk(kind, data)
        else:
            out += chunk(kind, data)
    return out


def header_and_chunk_cases():
    """Variants that used to be delegated to the Python child (Pillow decides)."""
    rng = random.Random(20261203)
    rgba = image(rng, 6, 8)
    gray = image(rng, 0, 8)
    base = {il: encode(8, 2, image(rng, 2, 8), il) for il in (0, 1)}
    for il, raw in base.items():
        for index, value in ((10, 1), (10, 255), (11, 1), (12, 2), (12, 255), (12, 1 - il)):
            yield f"ihdr{index}_{value}_il{il}", with_ihdr_byte(raw, index, value)
    for kind, lengths in ((b"gAMA", (0, 3, 4)), (b"cHRM", (0, 31, 32)), (b"sRGB", (0, 1)), (b"pHYs", (0, 8, 9))):
        for n in lengths:
            yield f"{kind.decode()}_{n}", encode(8, 6, rgba, 0, [(kind, bytes(n))])
    for n in (0, 1, 2, 3, 5):
        yield f"gray8_trns_len{n}", encode(8, 0, gray, 0, [(b"tRNS", bytes([0, 9, 1, 1, 1][:n]))])
    rgb = image(rng, 2, 8)
    for n in (0, 5, 6, 7, 9):
        yield f"rgb8_trns_len{n}", encode(8, 2, rgb, 0, [(b"tRNS", bytes(range(n)))])
    for color in (4, 6):
        yield f"c{color}_trns_ignored", encode(8, color, image(rng, color, 8), 0, [(b"tRNS", b"\0\5\0\5\0\5")])
    px1 = image(rng, 0, 1)
    for key in (b"\0\0", b"\0\1", b"\0\2", b"\1\0", b"\0\0\0\0"):
        yield f"gray1_trns_{key.hex()}", encode(1, 0, px1, 0, [(b"tRNS", key)])
    idx = [[(x,) for x in range(SIZE)] for _ in range(SIZE)]
    pal = bytes(range(10, 40))
    yield "pal8_no_plte", encode(8, 3, idx, 0, [])
    yield "pal8_no_plte_trns", encode(8, 3, idx, 0, [(b"tRNS", b"\1\2\3")])
    for n in (0, 4, 5, 6, 7):
        yield f"pal8_plte_len{n}", encode(8, 3, idx, 0, [(b"PLTE", pal[:n])])
    small = image(rng, 3, 2)
    a, b = bytes(range(1, 13)), bytes(range(101, 113))
    yield "pal2_plte_twice", encode(2, 3, small, 0, [(b"PLTE", a), (b"PLTE", b)])
    yield "pal2_trns_then_plte", encode(
        2, 3, small, 0, [(b"tRNS", bytes([7, 8])), (b"PLTE", a)]
    )
    yield "pal2_trns_twice", encode(
        2, 3, small, 0, [(b"PLTE", a), (b"tRNS", bytes([0, 255, 255])), (b"tRNS", bytes([7, 8]))]
    )
    yield "gray8_trns_short_then_ok", encode(
        8, 0, gray, 0, [(b"tRNS", bytes([0])), (b"tRNS", bytes([0, 9]))]
    )
    yield "gray8_trns_twice", encode(
        8, 0, gray, 0, [(b"tRNS", bytes([0, 5])), (b"tRNS", bytes([0, 9]))]
    )
    yield "pal2_plte_768", encode(2, 3, image(rng, 3, 2), 0, [(b"PLTE", bytes(range(256)) * 3)])
    # Chunks between and after the IDAT run (Pillow load_end semantics).
    base_rgb = encode(8, 2, rgb, 0, [])
    base_pal = encode(2, 3, small, 0, [(b"PLTE", a)])
    for name, extra in (
        ("text", (b"tEXt", b"k\0v")),
        ("gama", (b"gAMA", bytes(4))),
        ("gama_short", (b"gAMA", bytes(2))),
        ("srgb", (b"sRGB", b"\0")),
        ("phys", (b"pHYs", bytes(9))),
        ("unknown", (b"zzZz", b"x")),
        ("trns_rgb", (b"tRNS", bytes(6))),
    ):
        yield f"after_idat_{name}", rechunk(base_rgb, after_idat=[extra])
        yield f"between_idat_{name}", rechunk(base_rgb, split_with=extra)
    yield "after_idat_plte", rechunk(base_pal, after_idat=[(b"PLTE", b)])
    yield "between_idat_plte", rechunk(base_pal, split_with=(b"PLTE", b))
    yield "after_idat_trns_pal", rechunk(base_pal, after_idat=[(b"tRNS", bytes([7, 8]))])
    # UNVERIFIED (not run): review follow-up cases, Pillow decides each outcome.
    base_gray = encode(8, 0, gray, 0, [])
    base_rgb16 = encode(16, 2, image(rng, 2, 16), 0, [])
    base_nopal = encode(2, 3, small, 0, [])
    for name, base, extra in (
        ("trns_gray", base_gray, (b"tRNS", bytes([0, 9]))),
        ("trns_gray_short", base_gray, (b"tRNS", bytes([9]))),
        ("trns_gray_long", base_gray, (b"tRNS", bytes(4))),
        ("trns_rgb_short", base_rgb, (b"tRNS", bytes(4))),
        ("trns_rgb16", base_rgb16, (b"tRNS", bytes([0, 1, 0, 2, 0, 3]))),
        ("trns_pal_empty", base_pal, (b"tRNS", b"")),
        ("plte_without_prior_palette", base_nopal, (b"PLTE", a)),
        ("plte_short", base_nopal, (b"PLTE", a[:5])),
        ("gama_short", base_gray, (b"gAMA", bytes(2))),
    ):
        yield f"after_idat2_{name}", rechunk(base, after_idat=[extra])
    yield "after_idat_gama_then_short_gama", rechunk(
        base_rgb, after_idat=[(b"gAMA", bytes(4)), (b"gAMA", bytes(2))]
    )
    yield "after_idat_trns_twice_gray", rechunk(
        base_gray, after_idat=[(b"tRNS", bytes([0, 9])), (b"tRNS", bytes([0, 5]))]
    )
    # One IDAT run split twice (three runs separated by ancillary chunks).
    yield "idat_run_split_twice", rechunk(
        rechunk(base_rgb, split_with=(b"tEXt", b"k\0v")), split_with=(b"zzZz", b"x")
    )
    yield "idat_run_split_by_trns_then_after", rechunk(
        base_gray, after_idat=[(b"gAMA", bytes(2))], split_with=(b"tRNS", bytes([0, 9]))
    )


def main():
    out = []
    for name, raw in [*cases(), *header_and_chunk_cases()]:
        entry = {"name": name, "png": base64.b64encode(raw).decode()}
        try:
            _check_png_chunks(raw)
            with Image.open(io.BytesIO(raw), formats=["PNG"]) as img:
                img.load()
                entry["rgba"] = base64.b64encode(img.convert("RGBA").tobytes()).decode()
                entry["mode"] = img.mode
        except Exception as exc:  # noqa: BLE001 - record what the reference rejects
            entry["error"] = type(exc).__name__
        out.append(entry)
    with open(sys.argv[1], "w", encoding="utf-8") as handle:
        json.dump(out, handle)
    print(len(out), "cases;", sum("error" in e for e in out), "rejected by the reference")


if __name__ == "__main__":
    main()
