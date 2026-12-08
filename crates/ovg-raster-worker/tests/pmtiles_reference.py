"""SPEC 103 FR-006: read the worker's WebP PMTiles archive with the reference reader.

Usage: python pmtiles_reference.py DIR, where DIR is the OVG_PMTILES_EVIDENCE directory that
tests/pmtiles.rs fills: tiles.pmtiles, manifest.json and every tile as Z-X-Y.webp, each one
already decoded by GDAL and matched pixel for pixel to its PNG.
"""

import json
import sys
from pathlib import Path

from pmtiles.reader import MmapSource, Reader, all_tiles
from pmtiles.tile import Compression, TileType

root = Path(sys.argv[1])
expected = json.loads((root / "manifest.json").read_text())
want = {tuple(tile) for tile in expected["tiles"]}
with open(root / "tiles.pmtiles", "rb") as archive:
    reader = Reader(MmapSource(archive))
    header = reader.header()
    assert header["tile_type"] == TileType.WEBP, header
    assert header["tile_compression"] == Compression.NONE, header
    assert header["internal_compression"] == Compression.GZIP, header
    assert header["clustered"], header
    zooms = (header["min_zoom"], header["max_zoom"])
    assert zooms == (expected["minzoom"], expected["maxzoom"]), zooms
    keys = ("min_lon_e7", "min_lat_e7", "max_lon_e7", "max_lat_e7")
    bounds = [header[key] / 1e7 for key in keys]
    assert all(abs(a - b) <= 1e-7 for a, b in zip(bounds, expected["bounds"])), bounds
    assert reader.metadata()["attribution"], "attribution is required by tile readers"
    seen = {zxy: bytes(data) for zxy, data in all_tiles(reader.get_bytes)}
    assert set(seen) == want, sorted(set(seen) ^ want)
    for z, x, y in sorted(want):
        webp = (root / f"{z}-{x}-{y}.webp").read_bytes()
        assert bytes(reader.get(z, x, y)) == webp == seen[(z, x, y)], (z, x, y)
print(f"reference pmtiles reader: {len(want)} WebP tiles match tests/pmtiles.rs")
