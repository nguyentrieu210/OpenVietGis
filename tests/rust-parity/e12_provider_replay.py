"""Generate the E12 archived Python oracle and compare its Rust fixture replay."""

import argparse
import base64
import hashlib
import io
import json
import os
import re
import runpy
import struct
import subprocess
import sys
import tarfile
from contextlib import ExitStack, redirect_stdout
from copy import deepcopy
from dataclasses import asdict, dataclass, field, replace
from datetime import datetime
from pathlib import Path
from tempfile import TemporaryDirectory
from types import ModuleType
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit
from uuid import UUID

from PIL import Image
from PIL import __version__ as pillow_version

ARCHIVE = "3d10cf34087548e6461a20d6cef02722c733d0be"
WORKER = "apps/api-rust/src/provider_worker.rs"
MODULES = "apps/api/openvietgis_api"
FIXTURE_FILES = [
    "apps/api/tests/unit/test_external_provider.py",
    "apps/api/tests/unit/test_external_raster_provider.py",
    "apps/api/tests/unit/test_external_cog_provider.py",
]
UNAVAILABLE = {
    "code": "PROVIDER_UNAVAILABLE",
    "message": "external provider response could not be verified",
    "details": {"availability": "unavailable"},
}


@dataclass
class Case:
    family: str
    name: str
    profile: object
    bodies: dict = field(default_factory=dict)
    overrides: dict = field(default_factory=dict)
    env: str | None = None
    viewport: dict | None = None
    object_bytes: bytes | None = None
    etags: tuple[str, ...] = ('"fixture-v1"',)
    must_succeed: bool = False


def fixtures(web, raster, cog, pack):
    def encoded(value):
        return pack(value).encode("ascii")

    baseline_png = web.png()
    wms = {"GetCapabilities": web.WMS_XML, "GetMap": baseline_png}
    wfs = {"GetCapabilities": web.WFS_XML, "GetFeature": encoded(web.FEATURES)}

    yield Case("approval", "exact_policy", web.PROFILE, wms, must_succeed=True)
    for label, key, value in (
        ("revoked", "lifecycle", "revoked"),
        ("display_name", "name", "Synthetic display name"),
        ("rights_changed", "license_text", "different rights"),
        ("attribution_changed", "attribution", "different attribution"),
        ("layer_changed", "layer_identifier", "fixtures:other"),
        ("endpoint_changed", "endpoint_url", web.PROFILE.endpoint + "/other"),
        ("crs_changed", "crs_codes", [3857]),
        ("readonly_false", "read_only", False),
        ("allowlist_id_differs", "allowlist_id", str(UUID(int=999))),
        ("organization_differs", "organization_id", str(UUID(int=998))),
    ):
        yield Case(
            "approval", label, web.PROFILE, wms, overrides={"connection": {key: value}}
        )
    for label, key, value in (
        ("allowlist_disabled", "enabled", False),
        ("allowlist_host_changed", "hostname", "other.example.org"),
        ("scheme_disallowed", "allowed_schemes", ["http"]),
        ("port_disallowed", "allowed_ports", [8443]),
        ("secret_named", "secret_ref_name", "SYNTHETIC_ONLY"),
    ):
        yield Case(
            "approval", label, web.PROFILE, wms, overrides={"allowlist": {key: value}}
        )

    good = asdict(web.PROFILE)
    for label, env in (
        ("empty", "[]"),
        ("truncated", "["),
        ("object_instead_of_list", pack(good)),
        ("missing_field", pack([{k: v for k, v in good.items() if k != "crs"}])),
        (
            "duplicate_key",
            pack([good]).replace('"layer":', '"layer":"duplicate","layer":', 1),
        ),
        ("duplicate_entry", pack([good, good])),
    ):
        yield Case("operator_policy", label, web.PROFILE, wms, env=env)
    for label, overrides in (
        ("unknown_entry_key", {"extra": False}),
        ("unknown_crs", {"crs": 9999}),
        ("bool_crs", {"crs": True}),
        ("endpoint_query_marker", {"endpoint": good["endpoint"] + "?"}),
        ("empty_rights", {"license_text": " "}),
        ("bad_bbox_order", {"bbox": [106, 20, 105, 21]}),
        ("invalid_protocol", {"protocol": "fixture-other"}),
        ("unicode_attribution_mismatch", {"attribution": "Dữ liệu kiểm thử"}),
    ):
        yield Case(
            "operator_policy",
            label,
            web.PROFILE,
            wms,
            env=pack([{**good, **overrides}]),
        )

    for family, profile, bodies, version, alternate in (
        ("wms_xml", web.PROFILE, wms, b"1.1.1", b"1.3.0"),
        ("wfs_xml", web.WFS, wfs, b"1.0.0", b"2.0.0"),
    ):
        xml = bodies["GetCapabilities"]
        yield Case(family, "archived_valid", profile, bodies, must_succeed=True)
        for label, body in (
            ("bom", b"\xef\xbb\xbf" + xml),
            ("wrong_version", xml.replace(version, alternate, 1)),
            ("wrong_layer", xml.replace(b"fixtures:parcels", b"fixtures:other")),
            ("wrong_crs", xml.replace(b"EPSG:4326", b"EPSG:3857")),
            ("bbox_too_small", xml.replace(b'maxx="107"', b'maxx="106"')),
            ("malformed", xml[:-9]),
            ("empty", b""),
        ):
            assert body != xml
            yield Case(family, label, profile, {**bodies, "GetCapabilities": body})

    for label, body in (
        ("archived_rgba", baseline_png),
        ("too_wide", web.png((257, 256))),
        ("plain_text", b"fixture plain text"),
        ("truncated", baseline_png[:-3]),
        ("trailing", baseline_png + b"fixture trailing bytes"),
    ):
        yield Case("wms_png", label, web.PROFILE, {**wms, "GetMap": body})
    for mode in ("1", "L", "I;16", "P", "RGB", "LA"):
        output = io.BytesIO()
        image = Image.new(mode, (256, 256), 1)
        if mode == "P":
            image.putpalette([0, 0, 0, 23, 51, 102])
        image.save(output, "PNG")
        yield Case(
            "wms_png", f"mode_{mode}", web.PROFILE, {**wms, "GetMap": output.getvalue()}
        )
    yield Case(
        "wms_png", "missing_fetch", web.PROFILE, {"GetCapabilities": web.WMS_XML}
    )

    for label, counts in (
        ("default", {}),
        ("complete", {"numberMatched": 1}),
        ("partial_total", {"totalFeatures": 4}),
        ("unknown_total", {"totalFeatures": "unknown"}),
        ("both_counts_equal", {"numberMatched": 4, "totalFeatures": 4}),
        ("one_count_unknown", {"numberMatched": "unknown", "totalFeatures": 4}),
        ("zero_matched", {"numberMatched": 0}),
        ("negative_total", {"totalFeatures": -1}),
        ("bool_matched", {"numberMatched": True}),
        ("float_matched", {"numberMatched": 1.0}),
        ("str_total", {"totalFeatures": "1"}),
        ("wide_matched", {"numberMatched": 2**53}),
        ("inconsistent_counts", {"numberMatched": 2, "totalFeatures": 3}),
        ("null_total", {"totalFeatures": None}),
        ("returned_mismatch", {"numberReturned": 2}),
    ):
        yield Case(
            "wfs_geojson",
            label,
            web.WFS,
            {**wfs, "GetFeature": encoded({**web.FEATURES, **counts})},
        )
    for label, coordinates in (
        ("inside", [106.25, 21.125]),
        ("boundary", [105.5, 20.5]),
        ("outside", [106.8, 21.5]),
        ("swapped_axis", [21.125, 106.25]),
        ("boolean_x", [True, 21.125]),
        ("missing_coordinate", [106.25]),
    ):
        feature = deepcopy(web.FEATURES)
        feature["features"][0]["geometry"] = {
            "type": "Point",
            "coordinates": coordinates,
        }
        yield Case(
            "wfs_geojson", label, web.WFS, {**wfs, "GetFeature": encoded(feature)}
        )
    for label, properties in (
        ("unicode", {"description": "Địa chính"}),
        ("nullable", {"present": None, "false": False}),
        ("nested", {"parts": [{"feature": 13}]}),
        ("i64_min", {"small": -(2**63)}),
        ("u64_max", {"wide": 2**64 - 1}),
        ("wider_than_u64", {"wide": 2**64}),
        ("lone_surrogate", {"description": "\ud800"}),
    ):
        feature = deepcopy(web.FEATURES)
        feature["features"][0]["properties"] = properties
        yield Case(
            "wfs_geojson", label, web.WFS, {**wfs, "GetFeature": encoded(feature)}
        )
    baseline_features = encoded(web.FEATURES)
    for label, body in (
        (
            "duplicate_key",
            baseline_features.replace(b'"type":', b'"type":"duplicate","type":', 1),
        ),
        (
            "negative_overflow",
            baseline_features.replace(b'"size":123', b'"size":-1e400'),
        ),
        (
            "feature_limit",
            encoded(
                {
                    **web.FEATURES,
                    "numberReturned": 100,
                    "features": [
                        {**web.FEATURES["features"][0], "id": f"feature-{i}"}
                        for i in range(100)
                    ],
                }
            ),
        ),
        (
            "empty_collection",
            encoded({"type": "FeatureCollection", "features": [], "numberReturned": 0}),
        ),
    ):
        assert body != baseline_features
        yield Case("wfs_geojson", label, web.WFS, {**wfs, "GetFeature": body})

    xyz = {
        "/tilejson.json": encoded(raster.TILE_JSON),
        "/tiles/2/3/1.png": baseline_png,
    }
    yield Case("xyz", "archived_valid", raster.XYZ, xyz, must_succeed=True)
    for label, modifications in (
        ("another_template", {"tiles": ["https://other.example.org/{z}/{x}/{y}"]}),
        ("tms", {"scheme": "tms"}),
        ("zoom_excludes_sample", {"maxzoom": 1}),
        ("bounds_exclude_sample", {"bounds": [-90, -85, 90, 85]}),
        ("rights_mismatch", {"attribution": "unexpected rights"}),
        ("wrong_name", {"name": "another fixture"}),
        ("empty_tiles", {"tiles": []}),
        (
            "second_tile_url",
            {"tiles": [raster.XYZ_TILE.template, raster.XYZ_TILE.template]},
        ),
        ("ignored_member", {"extra": {"source": "synthetic", "nested": [1, True]}}),
    ):
        meta = encoded({**raster.TILE_JSON, **modifications})
        yield Case("xyz", label, raster.XYZ, {**xyz, "/tilejson.json": meta})
    yield Case(
        "xyz", "missing_tile", raster.XYZ, {"/tilejson.json": xyz["/tilejson.json"]}
    )
    yield Case(
        "xyz",
        "bad_dimensions",
        raster.XYZ,
        {**xyz, "/tiles/2/3/1.png": web.png((257, 256))},
    )

    wmts = {"GetCapabilities": raster.WMTS_XML, "GetTile": baseline_png}
    yield Case("wmts", "archived_valid", raster.WMTS, wmts, must_succeed=True)
    for label, before, after in (
        ("wrong_crs", b"EPSG::3857", b"EPSG::4326"),
        ("matrix_width", b"<MatrixWidth>4", b"<MatrixWidth>2"),
        ("scale", str(raster.SCALE).encode(), b"1234"),
        ("tile_outside_limits", b"<MaxTileCol>3", b"<MaxTileCol>2"),
        ("without_kvp", b"<ows:Value>KVP", b"<ows:Value>REST"),
        ("different_image_format", b"image/png", b"image/jpeg"),
        ("unknown_style", b">default<", b">another<"),
        ("version_changed", b'version="1.0.0"', b'version="0.9.0"'),
    ):
        doc = raster.WMTS_XML.replace(before, after)
        assert doc != raster.WMTS_XML
        yield Case("wmts", label, raster.WMTS, {**wmts, "GetCapabilities": doc})
    yield Case(
        "wmts", "missing_tile", raster.WMTS, {"GetCapabilities": raster.WMTS_XML}
    )

    tiff = raster.fixture_tiff()
    for label, payload in (
        ("archived_valid", tiff),
        ("wrong_crs", raster.fixture_tiff(epsg=3857)),
        ("different_compression", raster.fixture_tiff(compression=8)),
        ("invalid_tile_offset", raster.fixture_tiff(bad_offset=True)),
        ("truncated", tiff[:-1]),
        ("trailing_bytes", tiff + b"trailing"),
        ("png_instead_of_tiff", baseline_png),
    ):
        yield Case(
            "geotiff",
            label,
            raster.TIFF,
            {"/sample.tif": payload},
            must_succeed=label == "archived_valid",
        )
    yield Case(
        "geotiff",
        "beyond_georeference",
        replace(raster.TIFF, bbox=(105.5, 20.5, 106.6, 21.5)),
        {"/sample.tif": tiff},
    )

    archive, _ = cog.manual_cog()
    viewport = {"crs": 4326, "bbox": cog.CROP, "width": 128, "height": 128}
    yield Case(
        "cog_preview", "overview", cog.PROFILE, object_bytes=archive, must_succeed=True
    )
    yield Case("cog_preview", "missing_object", cog.PROFILE)
    for label, payload in (
        ("bad_tile_offset", cog.manual_cog(bad_offset=True)[0]),
        ("wrong_crs", cog.manual_cog(wrong_crs=True)[0]),
    ):
        yield Case("cog_preview", label, cog.PROFILE, object_bytes=payload)
    for label, etags in (
        ("weak_first_etag", ('W/"fixture-v1"',)),
        ("changed_etag", ('"fixture-v1"', '"fixture-v2"')),
        ("missing_etag", ("",)),
    ):
        yield Case(
            "cog_viewport",
            label,
            cog.PROFILE,
            viewport=viewport,
            object_bytes=archive,
            etags=etags,
        )
    yield Case(
        "cog_viewport",
        "crop",
        cog.PROFILE,
        viewport=viewport,
        object_bytes=archive,
        must_succeed=True,
    )
    for label, extra in (
        ("wrong_viewport_crs", {"crs": 3857}),
        ("out_of_extent", {"bbox": [104.0, 20.0, 106.0, 21.0]}),
        ("too_wide", {"width": 513}),
        ("zero_height", {"height": 0}),
        ("scaled_crop", {"width": 64, "height": 64}),
        ("many_tiles", {"bbox": cog.BBOX, "width": 512, "height": 512}),
    ):
        yield Case(
            "cog_viewport",
            label,
            cog.PROFILE,
            viewport={**viewport, **extra},
            object_bytes=archive,
        )
    disabled = replace(cog.PROFILE, cog=replace(cog.PROFILE.cog, allow_viewport=False))
    yield Case(
        "cog_viewport",
        "operator_disabled",
        disabled,
        viewport=viewport,
        object_bytes=archive,
    )
    yield Case("cog_viewport", "non_cog", web.PROFILE, wms, viewport=viewport)


class FixtureError(BaseException):
    """Stop fixture violations instead of letting the driver report a provider 502."""


def pack(value):
    return json.dumps(value, ensure_ascii=True, allow_nan=False, separators=(",", ":"))


def write(path, value):
    path.write_bytes(pack(value).encode("ascii") + b"\n")


def encode(data):
    return base64.b64encode(data).decode("ascii")


def record_context(web, case):
    ids = {}
    context = {}
    for label, record in zip(
        ("connection", "allowlist"), web._records(case.profile), strict=True
    ):
        fields = asdict(record)
        for key, value in fields.items():
            if isinstance(value, UUID):
                fields[key] = ids.setdefault(value, str(UUID(int=len(ids) + 1)))
            elif isinstance(value, datetime):
                fields[key] = "2026-12-02T10:00:00+00:00"
        fields.update(case.overrides.get(label, {}))
        context[label] = fields
    return context


def serde_integer(text):
    value = int(text)
    return value if -(2**63) <= value <= 2**64 - 1 else float(value)


def driver_result(stdout):
    # Model the archived Rust worker's serde_json boundary after exact Python stdout.
    try:
        parsed = json.loads(stdout, parse_int=serde_integer)
        json.dumps(parsed, ensure_ascii=False, allow_nan=False).encode("utf-8")
    except (UnicodeError, OverflowError, ValueError):
        parsed = {"status": 502, "error": UNAVAILABLE}
    if "result" in parsed:
        assert parsed["result"]["availability"] == "available"
        return {"kind": "ok", "status": 200, "body": parsed["result"]}
    assert parsed["status"] in (403, 422, 502)
    return {"kind": "error", "status": parsed["status"], "body": parsed["error"]}


def record_case(driver, web, transport, provider, case):
    context = record_context(web, case)
    policy = pack([asdict(case.profile)]) if case.env is None else case.env
    range_case = {"etags": case.etags}
    if case.object_bytes is not None:
        range_case["object"] = encode(case.object_bytes)
    calls = []
    responses = {}
    range_index = 0

    def fixture_url(url):
        parsed = urlsplit(url)
        if parsed.hostname != web.HOST:
            raise FixtureError(f"unexpected fixture authority {url!r}")
        return parsed

    def fetch(url, expected, limit):
        calls.append([url, expected, limit])
        parsed = fixture_url(url)
        key = parse_qs(parsed.query).get("REQUEST", [parsed.path])[0]
        body = case.bodies.get(key)
        if body is None:
            raise provider.ProviderUnavailable()
        responses[url] = encode(body)
        if len(body) > limit:
            raise provider.ProviderUnavailable()
        return body

    def fetch_range(url, first, last, etag, total, _timeout):
        nonlocal range_index
        fixture_url(url)
        calls.append(["range", url, first, last, etag, total])
        if case.object_bytes is None:
            raise provider.ProviderUnavailable()
        response = provider.RangeResponse(
            case.object_bytes[first : last + 1],
            len(case.object_bytes),
            case.etags[min(range_index, len(case.etags) - 1)],
        )
        range_index += 1
        return response

    stdin = io.StringIO(pack({"context": context, "viewport": case.viewport}))
    stdout = io.StringIO()
    with ExitStack() as stack:
        stack.enter_context(patch.dict(os.environ, {web.PROFILE_ENV: policy}))
        stack.enter_context(patch.object(sys, "stdin", stdin))
        stack.enter_context(patch.object(transport, "fetch_provider_bytes", fetch))
        stack.enter_context(
            patch.object(transport, "fetch_provider_range", fetch_range)
        )
        stack.enter_context(redirect_stdout(stdout))
        runpy.run_path(str(driver), run_name="__main__")
    if not stdout.getvalue():
        raise FixtureError(f"no archived driver output for {case.family}/{case.name}")
    evidence = {**driver_result(stdout.getvalue()), "calls": calls}
    if case.must_succeed and evidence["status"] != 200:
        raise FixtureError(f"{case.family}/{case.name}: {evidence}")
    replay = {
        "name": f"{case.family}/{case.name}",
        "family": case.family,
        "context": context,
        "env": policy,
        "viewport": case.viewport,
        "responses": responses,
        "range": range_case,
    }
    return replay, evidence


def no_network(event, _arguments):
    if event in {
        "socket.connect",
        "socket.getaddrinfo",
        "socket.gethostbyname",
        "socket.sendto",
    }:
        raise FixtureError(f"network forbidden during E12 fixture generation: {event}")


def generate(repo, out):
    if sys.version_info[:3] != (3, 13, 18) or pillow_version != "13.0.0":
        raise SystemExit(
            "Use CPython 3.13.18 and Pillow 13.0.0 to generate the archived oracle."
        )
    out.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=out) as temporary:
        root = Path(temporary)
        archive = root / "oracle.tar"
        subprocess.run(
            [
                "git",
                "archive",
                "--format=tar",
                "--output",
                str(archive),
                ARCHIVE,
                WORKER,
                MODULES,
                *FIXTURE_FILES,
            ],
            cwd=repo,
            check=True,
        )
        with tarfile.open(archive) as tar:
            tar.extractall(root, filter="data")
        sys.addaudithook(no_network)
        sys.path.insert(0, str(root / "apps/api"))
        from openvietgis_api.adapters.http import (
            external_provider_transport as transport,
        )
        from openvietgis_api.domains.external_sources import provider
        from tests.unit import test_external_cog_provider as cog
        from tests.unit import test_external_provider as web
        from tests.unit import test_external_raster_provider as raster

        for module in (cog, web, raster, transport, provider):
            if not Path(module.__file__).resolve().is_relative_to(root):
                raise FixtureError(
                    f"fixture module was loaded outside the pinned archive: {module.__name__}"
                )

        source = (root / WORKER).read_bytes()
        match = re.search(rb'const DRIVER: &str = r####"(.*?)"####;', source, re.DOTALL)
        if match is None:
            raise ValueError("archived embedded driver was not found")
        binary = match[1]
        driver = root / "driver.py"
        driver.write_bytes(binary)
        if sys.platform == "win32":
            resource = ModuleType("resource")
            resource.RLIMIT_AS = resource.RLIMIT_CPU = 0
            resource.setrlimit = lambda *_: None
            sys.modules["resource"] = resource
        pairs = [
            record_case(driver, web, transport, provider, case)
            for case in fixtures(web, raster, cog, pack)
        ]
        if not pairs:
            raise FixtureError("the E12 oracle generated no replay cases")
        entries = {case["name"]: result for case, result in pairs}
        if len(entries) != len(pairs):
            raise ValueError("duplicate E12 case name")
        write(out / "cases.json", [case for case, _ in pairs])
        write(out / "reference.json", entries)
        sources = {
            "archive": ARCHIVE,
            "driver_sha256": hashlib.sha256(binary).hexdigest(),
            "python": ".".join(map(str, sys.version_info[:3])),
            "pillow": pillow_version,
            "cases": len(entries),
        }
        write(out / "reference-source.json", sources)
        write_png_witnesses(out, entries, sources)
        print(pack(sources))


def image_content(encoded):
    with Image.open(
        io.BytesIO(base64.b64decode(encoded, validate=True)), formats=["PNG"]
    ) as image:
        return image.mode, image.size, image.convert("RGBA").tobytes()


def write_png_witnesses(out, entries, sources):
    images = {}
    for name, entry in entries.items():
        if "image_png_base64" not in entry["body"]:
            continue
        mode, (width, height), rgba = image_content(entry["body"]["image_png_base64"])
        images[name] = {
            "mode": mode,
            "width": width,
            "height": height,
            "rgba_sha256": hashlib.sha256(rgba).hexdigest(),
        }
    digests = {}
    for name in ("cases", "reference"):
        with (out / f"{name}.json").open("rb") as capture:
            digests[f"{name}_sha256"] = hashlib.file_digest(capture, "sha256").hexdigest()
    provenance = {"version": 1, "source": sources, "images": images, **digests}
    (out / "provider-replay-v1.json").write_text(
        json.dumps(provenance, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
        newline="\n",
    )


def diff(left, right, path="entry"):
    if type(left) is not type(right):
        return f"{path}: expected {type(left).__name__}, got {type(right).__name__}"
    if isinstance(left, dict):
        if left.keys() != right.keys():
            return f"{path}: different keys {sorted(left.keys() ^ right.keys())}"
        for key in sorted(left):
            if key == "image_png_base64":
                if image_content(left[key]) != image_content(right[key]):
                    return f"{path}.{key}: different decoded PNG mode, size or RGBA"
                continue
            mismatch = diff(left[key], right[key], f"{path}.{key}")
            if mismatch:
                return mismatch
        return None
    if isinstance(left, list):
        if len(left) != len(right):
            return f"{path}: expected {len(left)} items, got {len(right)}"
        for index, (a, b) in enumerate(zip(left, right, strict=True)):
            mismatch = diff(a, b, f"{path}[{index}]")
            if mismatch:
                return mismatch
        return None
    same = (
        struct.pack(">d", left) == struct.pack(">d", right)
        if isinstance(left, float)
        else left == right
    )
    return None if same else f"{path}: expected {left!r}, got {right!r}"


def compare(out, native):
    reference = json.loads((out / "reference.json").read_bytes())
    candidates = json.loads(native.read_bytes())
    if not reference or not candidates:
        raise FixtureError("the E12 comparison requires reference and native results")
    if reference.keys() != candidates.keys():
        raise ValueError(
            f"case sets differ: {sorted(reference.keys() ^ candidates.keys())}"
        )
    groups = {}
    differences = {}
    for name, expected in reference.items():
        group = groups.setdefault(
            name.split("/", 1)[0],
            {
                "cases": 0,
                "reference_successes": 0,
                "identical": 0,
                "images": 0,
                "calls": 0,
            },
        )
        group["cases"] += 1
        group["reference_successes"] += expected["status"] == 200
        group["calls"] += len(expected["calls"])
        mismatch = diff(expected, candidates[name])
        if mismatch:
            differences[name] = mismatch
        else:
            group["identical"] += 1
            group["images"] += "image_png_base64" in expected["body"]
    report = {"groups": groups, "differences": differences}
    write(out / "comparison.json", report)
    print(json.dumps(report, indent=2))
    return int(bool(differences))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    generator = commands.add_parser("generate")
    generator.add_argument("--repo", type=Path, required=True)
    generator.add_argument("--out", type=Path, required=True)
    comparison = commands.add_parser("compare")
    comparison.add_argument("--out", type=Path, required=True)
    comparison.add_argument("--native", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "generate":
        generate(args.repo.resolve(), args.out.resolve())
        return 0
    return compare(args.out.resolve(), args.native.resolve())


if __name__ == "__main__":
    raise SystemExit(main())
