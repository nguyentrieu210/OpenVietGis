#!/usr/bin/env python3
"""E05 candidate Arrow IPC qualification against real, isolated PostGIS.

Run in the existing parity environment (with pyarrow==22.0.0 installed
for the independent decoder) and a Rust API built with
geoarrow-viewport-candidate. Never point this at a live database.

    python tests/rust-parity/e05_arrow.py --candidate /path/to/binary
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import struct
import tempfile
from pathlib import Path

import pyarrow as pa
from e05_render import HANOI, STALE, TILE, WORLD, _pins
from run import (
    SEED,
    baseline,
    configure_python,
    database,
    project_path,
    require,
    rust_client,
    scoped_member,
    session_headers,
    setup_gis_scope,
    verify_database_role,
)

MEDIA = "application/vnd.apache.arrow.stream"
MAX_BYTES = 2 * 1024 * 1024
EOS = b"\xff\xff\xff\xff\x00\x00\x00\x00"


def wkb_coordinates(raw):
    """Independent little-endian 2D OGC WKB decoder for this narrow fixture."""
    offset = 0

    def take(fmt):
        nonlocal offset
        size = struct.calcsize(fmt)
        require(offset + size <= len(raw), "truncated geometry")
        result = struct.unpack_from(fmt, raw, offset)
        offset += size
        return result

    require(take("<B") == (1,), "expected little-endian WKB")
    kind, = take("<I")

    def part(count):
        require(0 < count <= 4096, "geometry position bound")
        return [list(take("<dd")) for _ in range(count)]

    if kind == 1:
        name, coordinates = "Point", part(1)[0]
    elif kind == 2:
        count, = take("<I")
        name, coordinates = "LineString", part(count)
    elif kind == 3:
        rings, = take("<I")
        require(0 < rings <= 1024, "geometry ring bound")
        coordinates = []
        for _ in range(rings):
            count, = take("<I")
            coordinates.append(part(count))
        name = "Polygon"
    else:
        raise AssertionError(f"unsupported fixture WKB type {kind}")
    require(offset == len(raw), "trailing WKB")
    return name, coordinates


def decode(response):
    require(response.status_code == 200, f"Arrow HTTP {response.status_code}")
    require(response.headers.get("content-type") == MEDIA, "Arrow content type")
    require(response.headers.get("cache-control") == "no-store", "protected cache")
    require("accept" in response.headers.get("vary", "").lower().split(", "), "missing Vary")
    require(len(response.content) <= MAX_BYTES, "payload limit")
    require(response.content.endswith(EOS), "missing IPC end marker")
    with pa.ipc.open_stream(response.content) as reader:
        schema = reader.schema
        require(schema.names == ["feature_id", "geometry"], "unexpected Arrow schema")
        require(schema.field(0).type == pa.string(), "feature ID type")
        require(schema.field(1).type == pa.binary(), "WKB type")
        require(not schema.field(0).nullable and not schema.field(1).nullable, "nullable fields")
        extension = schema.field(1).metadata or {}
        require(extension.get(b"ARROW:extension:name") == b"geoarrow.wkb", "GeoArrow extension")
        require(json.loads(extension[b"ARROW:extension:metadata"]) == {"crs": "OGC:CRS84"}, "CRS")
        metadata = schema.metadata or {}
        require(metadata[b"ovg.viewport.version"] == b"1", "wire version")
        context = json.loads(metadata[b"ovg.viewport.context"])
        complete = metadata[b"ovg.viewport.complete"]
        require(complete in (b"true", b"false"), "complete metadata")
        limitation = json.loads(metadata[b"ovg.viewport.limitation"])
        require((complete == b"true") == (limitation is None), "completion consistency")
        batches = list(reader)
        require(len(batches) == 1, "expected one bounded record batch")
        batch = batches[0]
        require(batch.num_rows <= 1000, "row limit")
        items = []
        for row in batch.to_pylist():
            kind, coords = wkb_coordinates(row["geometry"])
            items.append({
                "feature_id": row["feature_id"],
                "geometry": {
                    "type": kind, "coordinates": coords,
                    "coordinate_reference": context["response_crs"],
                },
            })
        return {
            "context": context, "items": items,
            "complete": complete == b"true", "limitation": limitation,
        }


def check(rust, oracle, fixture, member_id, user_id, surveyor):
    owner, outsider = fixture["session_a_token"], fixture["session_b_token"]
    root = project_path(fixture["org_a_id"], fixture["project_a_id"])
    layer = fixture["layers"]["epsg4326_1k"]
    path = f"{root}/layers/{layer['layer_id']}/viewport"
    pins = _pins(layer)
    count = 0

    def success(label, token, params, expected_ids=None):
        nonlocal count
        legacy = rust.get(path, params=params, headers=session_headers(token))
        require(legacy.status_code == 200, f"JSON HTTP {legacy.status_code}")
        require(legacy.headers.get("content-type") == "application/json", "legacy type")
        response = rust.get(path, params=params, headers=session_headers(token, Accept=MEDIA))
        body = decode(response)
        require(body == legacy.json(), "decoded Arrow differs from JSON")
        if expected_ids is not None:
            require([item["feature_id"] for item in body["items"]] == expected_ids, "feature scope")
        print(f"PASS {label}: {len(body['items'])} rows; JSON={len(legacy.content)} Arrow={len(response.content)} bytes", flush=True)
        count += 1

    def denied(label, expected, token, params, target=path):
        nonlocal count
        response = rust.get(target, params=params, headers=session_headers(token, Accept=MEDIA))
        require(response.status_code == expected, f"{label}: HTTP {response.status_code}, expected {expected}")
        require(response.headers.get("content-type") != MEDIA, "denial returned Arrow")
        require(b"poly-000002" not in response.content, "denial leaked feature")
        print(f"PASS {label}: {expected}", flush=True)
        count += 1

    success("owner viewport", owner, pins | HANOI)
    success("owner bounded prefix", owner, pins | WORLD | {"limit": 3})
    success("empty viewport", owner, pins | {"west": 0, "south": 0, "east": 1, "north": 1}, [])
    denied("anonymous", 401, None, pins | HANOI)
    denied("cross tenant", 404, outsider, pins | HANOI)
    denied("stale revision", 409, owner, pins | HANOI | {"content_revision": STALE})
    denied("invalid bbox", 422, owner, pins | HANOI | {"north": 89})
    denied("excess limit", 422, owner, pins | HANOI | {"limit": 1001})
    foreign_layer = fixture["layers"]["tenant_b_1k"]["layer_id"]
    denied("foreign layer", 404, owner, pins | HANOI, f"{root}/layers/{foreign_layer}/viewport")

    z, x, y = TILE
    tile_path = path.removesuffix("/viewport") + f"/tiles/{z}/{x}/{y}.mvt"
    tile = rust.get(tile_path, params=pins, headers=session_headers(owner))
    require(tile.status_code == 200 and tile.headers.get("content-type") == "application/vnd.mapbox-vector-tile", "MVT compatibility")
    print("PASS legacy MVT path", flush=True)
    count += 1

    rule, headers = setup_gis_scope(oracle, fixture, root, layer["layer_id"], member_id, user_id)
    success("GIS scoped feature", surveyor, pins | WORLD, ["poly-000001"])
    response = oracle.delete(f"{root}/access/rules/{rule}", headers=headers)
    require(response.status_code == 204, f"fixture rule revocation HTTP {response.status_code}")
    denied("revoked scope", 404, surveyor, pins | WORLD)
    return count


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    args = parser.parse_args()
    binary = args.candidate.resolve()
    if not binary.is_file() or not os.access(binary, os.X_OK):
        parser.error("build the Arrow-enabled candidate first")
    admin_url = os.environ.get("OVG_PARITY_PG_ADMIN_URL", baseline.DEFAULT_ADMIN_PG_URL)
    with tempfile.TemporaryDirectory(prefix="openvietgis-arrow-parity-") as directory:
        work = Path(directory)
        with database(admin_url) as (owner_url, runtime_url):
            artifacts = work / "artifacts"
            artifacts.mkdir()
            configure_python(owner_url, runtime_url, artifacts)
            baseline.run_alembic_upgrade(owner_url, runtime_url)
            fixture = baseline.seed_benchmark_database(
                owner_url, seed=SEED, scales=["1k"], csrf_secret=baseline.DEFAULT_CSRF_SECRET,
            )
            verify_database_role(runtime_url)
            user_id, member_id, surveyor = scoped_member(owner_url, fixture)
            from fastapi.testclient import TestClient
            from openvietgis_api.adapters.persistence.db import get_engine
            from openvietgis_api.main import app

            try:
                with TestClient(app, raise_server_exceptions=False) as oracle, rust_client(binary, runtime_url, work) as rust:
                    passed = check(rust, oracle, fixture, member_id, user_id, surveyor)
            finally:
                get_engine().dispose()
    with binary.open("rb") as stream:
        print(f"Rust candidate SHA-256 {hashlib.file_digest(stream, 'sha256').hexdigest()}")
    print(f"Arrow HTTP qualification: {passed} passed")


if __name__ == "__main__":
    main()
