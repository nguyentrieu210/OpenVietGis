"""E10 DXF differential: native Rust CAD child vs the retained Python driver.

usage (venv with apps/api dependencies, incl. ezdxf):
  PYTHONPATH=apps/api python e10_dxf_compat_oracle.py <repo> <openvietgis-api-rust exe>

<repo> must contain the archived pre-retirement source at
3d10cf34087548e6461a20d6cef02722c733d0be. The harness loads the Python driver
and decoder from that revision.

For each generated R2010 drawing, the same requests go to the unmodified
embedded Python DRIVER (from apps/api-rust/src/cad_worker.rs) and to the
native child (`--connector-transfer`, with a nonexistent interpreter so it
can never fall back). Compared: placed inspection, derived draft export,
native delta preview, native-XY draft export and unchanged-bytes export.
A native `requires_format_adapter` result is reported as "deferred", never
as a pass. Exit status is non-zero on any mismatch.
"""

import hashlib
import io
import json
import math
import os
import re
import subprocess
import sys
import tempfile
from copy import deepcopy
from functools import partial
from pathlib import Path
from uuid import UUID

import ezdxf
from openvietgis_api.adapters.cad.dxf_codec import parse_dxf_2d
from openvietgis_api.domains.cad.domain import CadUnit
from openvietgis_api.domains.cad.georeference import fit_web_placement, place_features

ROOT = Path(sys.argv[1])
EXE = Path(sys.argv[2])
SOURCE = (ROOT / "apps/api-rust/src/cad_worker.rs").read_text(encoding="utf-8")
DRIVER = SOURCE.split('const DRIVER: &str = r####"', 1)[1].split('"####;', 1)[0]
DOC = str(UUID(int=1))
NUMBER = r"[-+]?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def encode(doc):
    out = io.StringIO()
    doc.write(out)
    return out.getvalue().encode("utf-8")


def close(a, b, path=""):
    if isinstance(a, bool) or isinstance(b, bool):
        assert a == b, (path, a, b)
    elif isinstance(a, (int, float)) and isinstance(b, (int, float)):
        assert math.isclose(a, b, rel_tol=0.0, abs_tol=2e-8), (path, a, b)
    elif isinstance(a, (list, tuple)):
        assert isinstance(b, (list, tuple)) and len(a) == len(b), (path, a, b)
        for i, (x, y) in enumerate(zip(a, b, strict=True)):
            close(x, y, f"{path}/{i}")
    elif isinstance(a, dict):
        assert isinstance(b, dict) and set(a) == set(b), (path, set(a) ^ set(b))
        for key, value in a.items():
            close(value, b[key], f"{path}/{key}")
    else:
        assert a == b, (path, a, b)


def oracle(req, d):
    path = d / "oracle-request.json"
    path.write_text(json.dumps(req), encoding="utf-8")
    env = dict(os.environ, PYTHONPATH=str(ROOT / "apps/api"))
    p = subprocess.run(
        [sys.executable, "-B", str(d / "driver.py"), str(path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        env=env,
        timeout=60,
        check=False,  # failures are reported from stdout/stderr below
    )
    try:
        return json.loads(p.stdout.splitlines()[-1])
    except Exception as exc:
        raise RuntimeError(
            f"reference driver exited {p.returncode} without a JSON result: {p.stderr}{p.stdout}"
        ) from exc


def native(req, original, candidate, d):
    (d / "request.json").write_text(json.dumps(req), encoding="utf-8")
    (d / "upload").write_bytes(original)
    if candidate is not None:
        (d / "candidate").write_bytes(candidate)
    for path in (d / "result", d / "draft.dxf"):
        if path.exists():
            path.unlink()
    env = dict(os.environ, OPENVIETGIS_CAD_PYTHON=str(d / "not-python.exe"))
    p = subprocess.run(
        [str(EXE), "--connector-transfer", str(d)],
        capture_output=True,
        env=env,
        timeout=60,
        check=False,
    )
    assert p.returncode == 0, p.stderr
    meta = json.loads(p.stdout)
    if not meta["ok"]:
        return meta
    return json.loads((d / "result").read_bytes())


def wkts(a, b):
    assert len(a) == len(b)
    for x, y in zip(a, b, strict=True):
        assert re.sub(NUMBER, "@", x) == re.sub(NUMBER, "@", y), (x, y)
        close(
            [float(n) for n in re.findall(NUMBER, x)],
            [float(n) for n in re.findall(NUMBER, y)],
        )


def geometry_list(payload, unit):
    family, features, _, _ = parse_dxf_2d(payload, units=CadUnit(unit))
    return family, [f["geometry"] for f in features]


def fit(req):
    g = req["georef"]
    controls = tuple((tuple(a), tuple(b)) for a, b in g["controls"])
    web = (
        None
        if g["web_controls"] is None
        else tuple((tuple(a), tuple(b)) for a, b in g["web_controls"])
    )
    return fit_web_placement(
        document_id=UUID(req["document_id"]),
        version=req["version"],
        crs_code=g["crs_code"],
        units=CadUnit(g["units"]),
        controls=controls,
        web_controls=web,
        tolerance_m=g["tolerance_m"],
        max_scale_deviation=g["max_scale_deviation"],
    )


# Records the Python reference reports but never maps to geometry.
def block_with_attribs(doc, msp, s):
    blk = doc.blocks.new("MARK")
    blk.add_circle((0, 0), 1)
    blk.add_attdef("TAG", (0, 0))
    ref = msp.add_blockref("MARK", (30 / s, 30 / s), dxfattribs={"layer": "Blocks"})
    ref.add_attrib("TAG", "A-01", (30 / s, 30 / s))


def paper_space(doc):
    layout = doc.layout("Layout1")
    layout.add_line((5, 5), (6, 6), dxfattribs={"layer": "Sheet"})
    layout.add_text("Sheet", dxfattribs={"layer": "Sheet"})
    layout.add_polyline2d([(0, 0), (1, 0), (1, 1)], dxfattribs={"layer": "Sheet"})
    layout.add_viewport(
        center=(5, 5), size=(2, 2), view_center_point=(0, 0), view_height=10
    )


EXTRAS = {
    "none": lambda doc, msp, s: None,
    "polyline2d": lambda doc, msp, s: msp.add_polyline2d(
        [(0, 0), (5 / s, 0), (5 / s, 5 / s)], dxfattribs={"layer": "Legacy"}
    ),
    "polyline3d": lambda doc, msp, s: msp.add_polyline3d(
        [(0, 0, 1), (5 / s, 0, 2), (5 / s, 5 / s, 3)], dxfattribs={"layer": "Legacy"}
    ),
    "insert": lambda doc, msp, s: (
        doc.blocks.new("PLAIN").add_line((0, 0), (1, 1)),
        msp.add_blockref("PLAIN", (30 / s, 30 / s)),
    ),
    "insert_attribs": block_with_attribs,
    "xline_ray": lambda doc, msp, s: (
        msp.add_xline((0, 0), (1, 0)),
        msp.add_ray((0, 0), (0, 1)),
    ),
    "mesh_solid": lambda doc, msp, s: (
        msp.add_solid([(0, 0), (1, 0), (0, 1)]),
        msp.add_trace([(0, 0), (1, 0), (0, 1)]),
        msp.add_mesh(),
    ),
    "attdef": lambda doc, msp, s: msp.add_attdef("FREE", (1, 1)),
    "helix": lambda doc, msp, s: msp.new_entity("HELIX", {"layer": "Helices"}),
    # UNVERIFIED (not run): VERTEX/SEQEND outside a POLYLINE are ordinary
    # identity-only rows in ezdxf's model space.
    "orphan_vertex_seqend": lambda doc, msp, s: (
        msp.new_entity("VERTEX", {"layer": "Orphan", "location": (1, 2, 0)}),
        msp.new_entity("SEQEND", {"layer": "Orphan"}),
    ),
    # Annotation kinds the reference lists as unsupported rows.
    "image": lambda doc, msp, s: msp.add_image(
        doc.add_image_def("a.png", (100, 100)), (0, 0), (1, 1)
    ),
    "wipeout": lambda doc, msp, s: msp.add_wipeout([(0, 0), (1, 0), (1, 1)]),
    "leader": lambda doc, msp, s: msp.add_leader([(0, 0), (1, 1), (2, 1)]),
    "mline": lambda doc, msp, s: msp.add_mline([(0, 0), (1, 1), (2, 0)]),
    # Paper-space records in ENTITIES (owner = *Paper_Space) must be skipped by
    # the native decoder exactly as doc.modelspace() skips them.
    "paper_space": lambda doc, msp, s: paper_space(doc),
    # Previously allowed kinds whose repeated group codes are now checked only
    # for identity fields (handle, layer, space, owner).
    "hatch": lambda doc, msp, s: msp.add_hatch(color=1).paths.add_polyline_path(
        [(0, 0), (1, 0), (1, 1)], is_closed=True
    ),
    "spline": lambda doc, msp, s: msp.add_spline([(0, 0), (1, 1), (2, 0), (3, 1)]),
    "text": lambda doc, msp, s: (
        msp.add_text("Lô 12"),
        msp.add_mtext("ghi chú\\Pdòng 2"),
    ),
    "ellipse": lambda doc, msp, s: msp.add_ellipse(
        (0, 0), major_axis=(2, 0), ratio=0.5
    ),
    "dimension": lambda doc, msp, s: msp.add_linear_dim(
        base=(0, 2), p1=(0, 0), p2=(3, 0)
    ).render(),
    "face": lambda doc, msp, s: msp.add_3dface([(0, 0, 0), (1, 0, 0), (1, 1, 0)]),
    # UNVERIFIED (not run): model, annotation and underlay records the reference
    # lists as unsupported rows (ezdxf 1.4.5 probes loaded each without error).
    # (ezdxf exports a modeler entity only when it has SAT data.)
    "model_kinds": lambda doc, msp, s: [
        setattr(e, "sat", ["400 0 1 0", "foo bar"])
        for e in (
            msp.new_entity(k, {"layer": "Model"})
            for k in ("3DSOLID", "REGION", "BODY", "SURFACE", "PLANESURFACE", "EXTRUDEDSURFACE")
        )
    ],
    "misc_kinds": lambda doc, msp, s: [
        msp.new_entity(k, {"layer": "Misc"})
        for k in ("TOLERANCE", "LIGHT", "SHAPE", "OLE2FRAME", "ACAD_PROXY_ENTITY",
                  "ARC_DIMENSION", "LARGE_RADIAL_DIMENSION", "MPOLYGON")
    ],
    "annotated_insert": lambda doc, msp, s: (
        doc.blocks.new("TAGGED").add_point((0, 0)),
        msp.add_blockref("TAGGED", (5, 5)).set_xdata("OVG_TEST", [(1000, "x")]),
    ),
}


def decorate(kind, entity):
    """Annotations ezdxf preserves but that never change 2D geometry."""
    if kind == "xdata":
        entity.set_xdata("OVG_TEST", [(1000, "survey"), (1040, 1.5), (1010, (1, 2, 0))])
    elif kind == "xdict":
        entity.new_extension_dict()
    elif kind == "reactors":
        entity.set_reactors(["1F"])


# Native-XY vertex-count changes: (before, after, closed flag, input format).
# A repeated first/last vertex without the closed flag is the explicit
# closure representation; per-vertex widths ("xyse") must keep deferring.
POLYLINES = {
    "PolygonGrow": (
        [(10, 20), (40, 20), (40, 60)],
        [(12, 24), (40, 20), (55, 40), (40, 60)],
        True,
        "xy",
    ),
    "PolylineShrink": (
        [(10, 20), (25, 30), (40, 20), (40, 60)],
        [(10, 20), (40, 20), (40, 61)],
        False,
        "xy",
    ),
    "PolygonRepeatedGrow": (
        [(10, 20), (40, 20), (40, 60), (10, 20)],
        [(10, 20), (40, 20), (50, 45), (40, 60), (10, 20)],
        False,
        "xy",
    ),
    "PolylineWidths": (
        [
            (10, 20, 0.5, 0.5),
            (25, 30, 0.5, 0.5),
            (40, 20, 0.5, 0.5),
            (40, 60, 0.5, 0.5),
        ],
        [(10, 20), (40, 20), (40, 61)],
        False,
        "xyse",
    ),
}


def add_underlays(fmt, doc, model, scale):
    definition = doc.add_underlay_def(f"reference.{fmt}", fmt)
    ref = model.add_underlay(
        definition, (1 / scale, 2 / scale), (2, 3, 1), 25, {"layer": "Overlay"}
    )
    ref.set_boundary_path([(1, 2), (3, 2), (3, 3), (1, 3)])
    doc.layout("Layout1").add_underlay(definition, (7, 8), 0.5, 0, {"layer": "Sheet"})
    model.add_line((50 / scale, 60 / scale), (55 / scale, 65 / scale), dxfattribs={"layer": "Survey"})


def case(unit, kind, crs, rotated, extra, deco, *, version="R2010"):
    scale = {"meter": 1.0, "centimeter": 0.01, "millimeter": 0.001}[unit]
    doc = ezdxf.new(version)
    doc.units = {"meter": 6, "centimeter": 5, "millimeter": 4}[unit]
    m = doc.modelspace()
    if kind == "Point":
        entity = m.add_point((10 / scale, 20 / scale), dxfattribs={"layer": "Survey"})
        m.add_point((40 / scale, 60 / scale), dxfattribs={"layer": "Survey"})
    elif kind == "LineString":
        entity = m.add_line(
            (10 / scale, 20 / scale),
            (40 / scale, 60 / scale),
            dxfattribs={"layer": "Survey"},
        )
    elif kind in POLYLINES:
        before, _, closed, fmt = POLYLINES[kind]
        entity = m.add_lwpolyline(
            [
                tuple(v / scale if i < 2 else v for i, v in enumerate(pt))
                for pt in before
            ],
            format=fmt,
            close=closed,
            dxfattribs={"layer": "Survey"},
        )
    else:
        entity = m.add_lwpolyline(
            [
                (10 / scale, 20 / scale),
                (40 / scale, 20 / scale),
                (40 / scale, 60 / scale),
            ],
            close=True,
            dxfattribs={"layer": "Survey"},
        )
    decorate(deco, entity)
    add_extra = EXTRAS[extra] if isinstance(extra, str) else extra
    add_extra(doc, m, scale)
    original = encode(doc)
    if kind == "Point":
        entity.dxf.location = (12 / scale, 24 / scale, 0)
    elif kind == "LineString":
        entity.dxf.start = (12 / scale, 24 / scale, 0)
    elif kind in POLYLINES:
        after = POLYLINES[kind][1]
        entity.set_points([(x / scale, y / scale) for x, y in after], format="xy")
    else:
        entity.set_points(
            [
                (12 / scale, 24 / scale),
                (40 / scale, 20 / scale),
                (40 / scale, 60 / scale),
            ],
            format="xy",
        )
    candidate = encode(doc)
    local = [(0.0, 0.0), (100.0, 0.0), (0.0, 100.0), (100.0, 100.0)]
    # Profile: True/False = 90/0 degrees on an exact grid; a tuple is
    # (degrees, scale factor, control noise metres, residual tolerance).
    degrees, stretch, noise, tolerance = (
        rotated
        if isinstance(rotated, tuple)
        else (90 if rotated else 0, 1.0, 0.0, 0.000001)
    )
    angle = math.radians(degrees)
    jitter = [
        (0.0, 0.0),
        (noise, -noise / 2),
        (-noise / 3, noise),
        (noise / 5, noise / 7),
    ]

    def controls(tx, ty):
        return [
            [
                (x / scale, y / scale),
                (
                    tx + stretch * (math.cos(angle) * x - math.sin(angle) * y) + jx,
                    ty + stretch * (math.sin(angle) * x + math.cos(angle) * y) + jy,
                ),
            ]
            for (x, y), (jx, jy) in zip(local, jitter, strict=True)
        ]

    web = controls(12000000.0, 1200000.0)
    ref = controls(500000.0, 1190000.0) if crs == 5899 else web
    req = {
        "units": unit,
        "crs_code": crs,
        "curve_tolerance_m": None,
        "document_id": DOC,
        "version": 1,
        "georef": {
            "crs_code": crs,
            "units": unit,
            "controls": ref,
            "web_controls": web if crs == 5899 else None,
            "tolerance_m": tolerance,
            "max_scale_deviation": 0.01,
        },
    }
    return req, original, candidate


def run(unit, kind, crs, rotated, extra, deco, *, version="R2010"):
    req, original, candidate = case(unit, kind, crs, rotated, extra, deco, version=version)
    with tempfile.TemporaryDirectory(prefix="ovg-cad-oracle-") as td:
        d = Path(td)
        (d / "driver.py").write_text(DRIVER, encoding="utf-8")
        (d / "original.dxf").write_bytes(original)
        (d / "candidate-input.dxf").write_bytes(candidate)
        plain = {k: v for k, v in req.items() if k != "georef"}
        o = oracle(
            dict(plain, action="parse_dxf", payload_path=str(d / "original.dxf")), d
        )
        n = native(dict(plain, action="inspect_cad"), original, None, d)
        if n.get("requires_format_adapter"):
            return "deferred"
        if same_outcome(o, n, "inspect"):
            return "pass (inspection refused identically)"
        assert n["ok"], ("native inspect", n)
        for key in (
            "family",
            "crs_code",
            "sha256",
            "inspection_fingerprint",
            "schema_rev",
            "loss_report",
            "entity_summary",
        ):
            close(o[key], n[key], "inspect/" + key)
        wkts(o["wkts"], n["wkts"])
        close(o["features"], n["features"], "inspect/features")

        o = oracle(
            dict(req, action="parse_dxf", payload_path=str(d / "original.dxf")), d
        )
        n = native(dict(req, action="inspect_placed_cad"), original, None, d)
        if n.get("requires_format_adapter"):
            return "deferred (placement receipt profile)"
        assert o["ok"] and n["ok"] and not n.get("requires_format_adapter"), (
            "placed",
            o,
            n,
        )
        for key in (
            "family",
            "crs_code",
            "sha256",
            "schema_rev",
            "has_placement",
            "inspection_fingerprint",
            "loss_report",
            "entity_summary",
        ):
            close(o[key], n[key], "placed/" + key)
        wkts(o["wkts"], n["wkts"])

        fitted = fit(req)
        _, features, _, _ = parse_dxf_2d(original, units=CadUnit(unit))
        place_features(features, fitted)
        features = [
            {"feature_id": f["feature_id"], "geometry": f["geometry"]} for f in features
        ]
        draft = {
            "document_id": DOC,
            "version": 1,
            "document_sha256": sha(original),
            "conversion_id": str(UUID(int=2)),
            "source_id": str(UUID(int=3)),
            "layer_id": str(UUID(int=4)),
            "content_revision": "a" * 64,
            "schema_revision": "b" * 64,
            "layer_name": "Survey",
            "entity_summary": o["entity_summary"],
            "features": features,
            "profile": "derived-local-dxf-v1",
        }
        od = oracle(
            dict(
                draft,
                action="export_georef_draft",
                original_path=str(d / "original.dxf"),
                output_path=str(d / "oracle-draft.dxf"),
            ),
            d,
        )
        nd = native(dict(draft, action="export_placed_cad"), original, None, d)
        assert od["ok"] and nd["ok"] and not nd.get("requires_format_adapter"), (
            "draft",
            od,
            nd,
        )
        close(od["preview"], nd["preview"], "draft/preview")
        # Receipts hash float results: they must be identical, not close.
        assert od["preview_fingerprint"] == nd["preview_fingerprint"], (
            "draft receipt",
            od,
            nd,
        )
        payload = (d / "draft.dxf").read_bytes()
        assert nd["payload_sha256"] == sha(payload)
        close(
            geometry_list((d / "oracle-draft.dxf").read_bytes(), unit),
            geometry_list(payload, unit),
        )

        delta = {
            "document_id": DOC,
            "version": 1,
            "entity_summary": o["entity_summary"],
            "original_sha": sha(original),
            "candidate_sha": sha(candidate),
            "imported_content_revision": "a" * 64,
            "current_content_revision": "a" * 64,
            "imported_schema_revision": "b" * 64,
            "current_schema_revision": "b" * 64,
        }
        odelta = oracle(
            dict(
                delta,
                action="preview_native_import",
                original_path=str(d / "original.dxf"),
                candidate_path=str(d / "candidate-input.dxf"),
            ),
            d,
        )
        ndelta = native(
            dict(delta, action="preview_native_cad"), original, candidate, d
        )
        if not same_outcome(odelta, ndelta, "delta"):
            close(odelta, ndelta, "delta")

        _, target, _, _ = parse_dxf_2d(candidate, units=CadUnit(unit))
        place_features(target, fitted)
        target = [
            {"feature_id": f["feature_id"], "geometry": f["geometry"]} for f in target
        ]
        native_req = dict(draft, profile="native-xy-dxf-v1", features=target)
        on = oracle(
            dict(
                native_req,
                action="export_georef_draft",
                original_path=str(d / "original.dxf"),
                output_path=str(d / "oracle-native.dxf"),
            ),
            d,
        )
        nn = native(dict(native_req, action="export_placed_cad"), original, None, d)
        if nn.get("requires_format_adapter"):
            return "deferred (native-xy profile)"
        if same_outcome(on, nn, "native-xy"):
            return (
                "pass (delta/native-xy refused identically)"
                if not odelta["ok"]
                else "pass"
            )
        close(on["preview"], nn["preview"], "native-xy/preview")
        # Receipts hash float results: they must be identical, not close.
        assert on["preview_fingerprint"] == nn["preview_fingerprint"], (
            "native-xy receipt",
            on,
            nn,
        )
        npayload = (d / "draft.dxf").read_bytes()
        assert nn["payload_sha256"] == sha(npayload)
        close(
            geometry_list((d / "oracle-native.dxf").read_bytes(), unit),
            geometry_list(npayload, unit),
        )
        unchanged = native(
            dict(draft, profile="native-xy-dxf-v1", action="export_placed_cad"),
            original,
            None,
            d,
        )
        assert unchanged["preview"]["changed_handles"] == []
        assert (d / "draft.dxf").read_bytes() == original
        return "pass (delta refused identically)" if not odelta["ok"] else "pass"


def line_coordinates(payload, handle, codes):
    """Remove only the listed coordinate groups from one canonical LINE."""
    lines = payload.splitlines(keepends=True)
    tags = list(zip(lines[::2], lines[1::2], strict=True))
    start = next(
        i for i, (code, value) in enumerate(tags[:-1])
        if code.strip() == b"0" and value == b"LINE\n"
        and tags[i + 1][0].strip() == b"5"
        and tags[i + 1][1].strip() == handle.encode("ascii")
    )
    end = next(i for i in range(start + 1, len(tags)) if tags[i][0].strip() == b"0")
    coordinate_codes = {str(code).encode("ascii") for code in codes}
    kept = [(code, value) for code, value in tags[start:end] if code.strip() not in coordinate_codes]
    result = b"".join(code + value for code, value in tags[:start] + kept + tags[end:])
    return result, end - start - len(kept)


def run_missing_line_draft(version, missing, edited, *, extended=False, present_z=True, misplaced_owner=False):
    doc = ezdxf.new(version)
    doc.units = 6  # metre
    doc.layers.new("Control", dxfattribs={"color": 3})
    props = {"layer": "Control", "color": 2, "lineweight": 25}
    line = doc.modelspace().add_line((2, 3), (5, 8), dxfattribs=props)
    other = doc.modelspace().add_line((10, 20), (12, 24), dxfattribs=props)
    if extended:
        doc.appids.new("OVG_FIXTURE")
        line.set_xdata("OVG_FIXTURE", [(1000, "opaque annotation")])
    handle = line.dxf.handle
    original, removed = line_coordinates(encode(doc), handle, (10 + missing, 20 + missing, 30 + missing))
    assert removed == 3
    if not present_z:
        original, removed_z = line_coordinates(original, handle, (30 + 1 - missing,))
        assert removed_z == 1
    if misplaced_owner:
        base = f"  0\nLINE\n  5\n{handle}\n".encode("ascii")
        owner = f"330\n{line.dxf.owner}\n".encode("ascii")
        marker = b"100\nAcDbEntity\n"
        assert original.count(base + owner + marker) == 1
        original = original.replace(base + owner + marker, base + marker + owner, 1)
    before = ezdxf.read(io.StringIO(original.decode("utf-8")))
    assert tuple((before.entitydb[handle].dxf.start, before.entitydb[handle].dxf.end)[missing]) == (0, 0, 0)

    req, _, _ = case("meter", "LineString", 3857, False, "none", "plain")
    _, features, _, _ = parse_dxf_2d(original, units=CadUnit.METER)
    place_features(features, fit(req))
    features = [{"feature_id": f["feature_id"], "geometry": f["geometry"]} for f in features]
    target = deepcopy(features)
    target[0]["geometry"]["coordinates"][edited][0] += 1.5

    with tempfile.TemporaryDirectory(prefix="ovg-cad-missing-line-draft-") as td:
        d = Path(td)
        (d / "driver.py").write_text(DRIVER, encoding="utf-8")
        (d / "original.dxf").write_bytes(original)
        inspected = oracle(dict(req, action="parse_dxf", payload_path=str(d / "original.dxf")), d)
        assert inspected["ok"], inspected
        native_inspection = native(dict(req, action="inspect_placed_cad"), original, None, d)
        assert native_inspection["ok"], native_inspection
        close(native_inspection["entity_summary"], inspected["entity_summary"], "placed LINE identity")
        draft = {
            "document_id": DOC,
            "version": 1,
            "document_sha256": sha(original),
            "conversion_id": str(UUID(int=2)),
            "source_id": str(UUID(int=3)),
            "layer_id": str(UUID(int=4)),
            "content_revision": "a" * 64,
            "schema_revision": "b" * 64,
            "layer_name": "Control",
            "entity_summary": inspected["entity_summary"],
            "features": target,
            "profile": "native-xy-dxf-v1",
        }
        expected = oracle(
            dict(
                draft, action="export_georef_draft",
                original_path=str(d / "original.dxf"), output_path=str(d / "oracle-draft.dxf"),
            ),
            d,
        )
        assert expected["ok"] and expected["preview"]["changed_handles"] == [handle], expected
        expected_bytes = (d / "oracle-draft.dxf").read_bytes()
        assert expected["payload_sha256"] == sha(expected_bytes)
        actual = native(dict(draft, action="export_placed_cad"), original, None, d)
        if extended or misplaced_owner:
            assert actual == {"requires_format_adapter": True}, actual
            return "pass (noncanonical LINE stays with the adapter)"
        assert not actual.get("requires_format_adapter"), ("changed LINE deferred", actual)
        assert actual["ok"], actual
        assert actual["preview"] == expected["preview"], (actual, expected)
        assert actual["preview_fingerprint"] == expected["preview_fingerprint"], (actual, expected)
        payload = (d / "draft.dxf").read_bytes()
        assert actual["payload_sha256"] == sha(payload)
        assert line_coordinates(payload, handle, (10 + missing, 20 + missing))[1] == 2
        all_codes = (10, 20, 30, 11, 21, 31)
        assert line_coordinates(payload, handle, all_codes)[0] == line_coordinates(original, handle, all_codes)[0]
        close(geometry_list(expected_bytes, "meter"), geometry_list(payload, "meter"), "reopened geometry")
        reopened = ezdxf.read(io.StringIO(payload.decode("utf-8")))
        assert [entity.dxf.handle for entity in reopened.modelspace()] == [handle, other.dxf.handle]
        for entity in reopened.modelspace():
            assert entity.dxftype() == "LINE"
            assert all(entity.dxf.get(key) == value for key, value in props.items())
            assert entity.dxf.start.z == entity.dxf.end.z == 0
        assert reopened.entitydb[other.dxf.handle].dxf.start == other.dxf.start
        assert reopened.entitydb[other.dxf.handle].dxf.end == other.dxf.end

        unchanged = native(dict(draft, features=features, action="export_placed_cad"), original, None, d)
        assert unchanged["preview"]["changed_handles"] == [], unchanged
        assert (d / "draft.dxf").read_bytes() == original
        return "pass"


def same_outcome(o, n, label):
    """True when both refused with the same status/code/message.

    The retained child adds an empty `details` object that native errors omit;
    callers see the same status, code and message.
    """
    assert not n.get("requires_format_adapter"), (label, "deferred", n)
    if o["ok"]:
        assert n["ok"], (label, o, n)
        return False
    assert not n["ok"], (label, o, n)
    for key in ("status", "code", "message"):
        assert o.get(key) == n.get(key), (label, key, o, n)
    assert o.get("details") in (None, {}) and n.get("details") in (None, {}), (
        label,
        o,
        n,
    )
    return True


# UNVERIFIED (not run): hand-written ENTITIES text compared against the reference
# decoder (inspection only). Each case documents the ezdxf 1.4.5 rule it pins;
# a native deferral is reported as "deferred", never as a pass.
OWNER = ezdxf.new("R2010").modelspace().layout_key


def raw_text(entities, mutate=None, *, version="R2010"):
    doc = ezdxf.new(version)
    doc.units = 6
    text = encode(doc).decode("utf-8")
    head = "  0\nSECTION\n  2\nENTITIES\n"
    start = text.index(head) + len(head)
    end = text.index("  0\nENDSEC", start)
    text = text[:start] + entities + text[end:]
    return (mutate(text) if mutate else text).encode("utf-8")


def line(handle="", ent="8\nL\n", sub="", base="", owner=True):
    h = f"5\n{handle}\n" if handle else ""
    o = f"330\n{OWNER}\n" if owner else ""
    return (
        f"0\nLINE\n{h}{base}{o}100\nAcDbEntity\n{ent}100\nAcDbLine\n{sub}"
        "10\n0\n20\n0\n11\n1\n21\n1\n"
    )


def point(handle, ent="8\nP\n", sub="", base="", owner=True):
    o = f"330\n{OWNER}\n" if owner else ""
    return (
        f"0\nPOINT\n5\n{handle}\n{base}{o}100\nAcDbEntity\n{ent}100\nAcDbPoint\n{sub}"
        "10\n0\n20\n0\n"
    )


def seed(value):
    return lambda t: re.sub(r"(\$HANDSEED\n  5\n)[0-9A-F]+", lambda m: m.group(1) + value, t)


def without_blocks(text):
    return re.sub(r"  0\nSECTION\n  2\nBLOCKS\n.*?  0\nENDSEC\n", "", text, flags=re.S)


def in_blocks(extra):
    return lambda t: t.replace("  0\nENDBLK", extra + "  0\nENDBLK", 1)


CIRCLE = (
    f"0\nCIRCLE\n5\nB1\n330\n{OWNER}\n100\nAcDbEntity\n8\nC\n100\nAcDbCircle\n"
    "10\n0\n20\n0\n40\n5\n"
)
RING = (
    f"0\nLWPOLYLINE\n5\nB2\n330\n{OWNER}\n100\nAcDbEntity\n8\nP\n100\nAcDbPolyline\n"
    "90\n4\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n10\n0\n20\n10\n"
)
POLYLINE_OPEN = (
    f"0\nPOLYLINE\n5\nE3\n330\n{OWNER}\n100\nAcDbEntity\n8\nP\n66\n1\n"
    f"0\nVERTEX\n5\nE4\n330\n{OWNER}\n100\nAcDbEntity\n8\nP\n10\n1\n20\n2\n"
)
CUT = (
    f"0\nLINE\n5\nE1\n330\n{OWNER}\n100\nAcDbEntity\n8\nX\n1001\nAPP\n1000\nv\n"
    "100\nAcDbLine\n10\n5\n20\n6\n11\n7\n21\n8\n"
)
RAW = {
    # Defect 2: exclusion is keyed by handle (dxf_codec.py excluded_handles).
    "dup-handle-curve-exclusion": dict(entities=CIRCLE + RING + line("B1"), tol=0.01),
    # Coordinates hidden by XDATA or an embedded object leave LINE at its defaults.
    "line-cut-by-xdata": dict(entities=CUT),
    "line-cut-by-embedded-object": dict(
        entities=CUT.replace("1001\nAPP\n1000\nv\n", "101\nEmbedded Object\n")
    ),
    "line-start-default": dict(entities=line("A0").replace("10\n0\n20\n0\n", "")),
    "line-end-default": dict(
        entities=line("A0").replace("10\n0\n20\n0\n11\n1\n21\n1\n", "10\n2\n20\n3\n")
    ),
    "line-paper-space-cut-by-xdata": dict(
        entities=CUT.replace(f"330\n{OWNER}\n", "").replace("8\nX\n", "8\nX\n67\n1\n")
        + line("A0")
    ),
    # S1: the linker message names the offending record.
    "linker-wrong-child-line": dict(entities=line("A0") + POLYLINE_OPEN + line("A1")),
    "linker-wrong-child-insert": dict(
        entities=line("A0")
        + f"0\nINSERT\n5\nE5\n330\n{OWNER}\n100\nAcDbEntity\n8\nI\n100\nAcDbBlockReference\n"
        "66\n1\n2\nB\n10\n0\n20\n0\n" + line("A1")
    ),
    "linker-broken-compound-in-blocks": dict(
        entities=line("A0"),
        mutate=in_blocks(
            "  0\nPOLYLINE\n  5\nFF1\n100\nAcDbEntity\n  8\n0\n 66\n     1\n"
        ),
    ),
    # S2: BLOCKS handles are bound after ENTITIES and never consume the seed;
    # with and without a BLOCKS section.
    "handleless-with-blocks-seed-1": dict(
        entities=line() + line(), mutate=seed("1")
    ),
    "handleless-with-blocks-seed-on-block-handle": dict(
        entities=line() + line(), mutate=seed("18")
    ),
    "handleless-without-blocks": dict(
        entities=line() + line(), mutate=lambda t: seed("1")(without_blocks(t))
    ),
    "invalid-handle-in-blocks": dict(
        entities=line("A0"),
        mutate=in_blocks("  0\nLINE\n  5\nZZ\n100\nAcDbEntity\n  8\n0\n"),
    ),
    # S3: simple loaders take the last 8/67 over every subclass.
    "last-layer-across-subclasses-line": dict(entities=line("A0") + line("A1", "8\nA\n", "8\nB\n")),
    "last-layer-base-class-point": dict(
        entities=line("A0") + point("A1", "", "", "8\nZ\n"), tol=None
    ),
    "paperspace-flag-across-subclasses": dict(
        entities=line("A0")
        + line("A1", "8\nA\n67\n0\n", "67\n1\n", owner=False)
        + line("A2", "8\nA\n67\n1\n", "67\n0\n", owner=False)
        + line("A3", "8\nA\n", "", "67\n1\n", owner=False)
    ),
    "repeated-layer-lwpolyline": dict(
        entities=line("A0")
        + f"0\nLWPOLYLINE\n5\nA2\n330\n{OWNER}\n100\nAcDbEntity\n8\nA\n100\nAcDbPolyline\n"
        "8\nB\n90\n2\n10\n0\n20\n0\n10\n1\n20\n1\n"
    ),
    "recovered-layer-lwpolyline": dict(
        entities=line("A0")
        + f"0\nLWPOLYLINE\n5\nA2\n330\n{OWNER}\n100\nAcDbEntity\n100\nAcDbPolyline\n"
        "8\nB\n8\nC\n90\n2\n10\n0\n20\n0\n10\n1\n20\n1\n"
    ),
    # S4: unregistered entity names.
    "unknown-entity-name": dict(entities=line("A0") + "0\nFOO\n5\nF1\n100\nAcDbEntity\n8\nX\n"),
    # S6: comments are dropped; only a raw EOF stops reading.
    "comments": dict(
        entities=line("A0"),
        mutate=lambda t: t.replace("  0\nLINE", "999\nhello\n  0\nLINE", 1).replace(
            "$ACADVER\n  1\n", "$ACADVER\n999\nc\n  1\n", 1
        ),
    ),
    "eof-with-carriage-return-then-section": dict(
        entities=line("A0"),
        mutate=lambda t: t[: t.rindex("0\nEOF")] + "0\nEOF\r\n  0\nSECTION\n",
    ),
    # Order of errors: an earlier entity error beats the 10 001st-entity limit.
    "entity-limit-after-earlier-error": dict(
        entities=line("A0", sub="").replace("11\n1\n21\n1\n", "11\n0\n21\n0\n")
        + line() * 10001
    ),
    "entity-limit": dict(entities=line() * 10001),
    # UNVERIFIED (not run). A CRLF file (what AutoCAD writes) keeps the CR in
    # every value, so no section name matches and ezdxf loads an empty R12
    # document: the reference answers CAD_VERSION_UNSUPPORTED (336/336 probed,
    # also with a bad handle or a broken compound). An LF file whose header lacks
    # $ACADVER is a different failure (INVALID_DXF in the reference): it defers.
    "crlf-file": dict(entities=line("A0"), mutate=lambda t: t.replace("\n", "\r\n")),
    "crlf-file-bad-handle": dict(
        entities=line("ZZ"), mutate=lambda t: t.replace("\n", "\r\n")
    ),
    "crlf-file-broken-compound": dict(
        entities=line("A0") + POLYLINE_OPEN + line("A1"),
        mutate=lambda t: t.replace("\n", "\r\n"),
    ),
    "no-acadver": dict(
        entities=line("A0"),
        mutate=lambda t: re.sub(r"  9\n\$ACADVER\n  1\n[^\n]*\n", "", t, count=1),
    ),
    # ezdxf's tag compiler rejects a bad number anywhere; the native reader defers.
    "bad-number-in-line": dict(entities=line("A0", sub="40\nabc\n")),
    "bad-number-in-line-after-comment": dict(
        entities=line("A0", sub="999\ncomment\n40\nabc\n")
    ),
    "float-in-int-code": dict(entities=line("A0", sub="70\n1.5\n")),
    "float-in-int-code-header-units": dict(
        entities=line("A0"),
        mutate=lambda text: text.replace("$INSUNITS\n 70\n6\n", "$INSUNITS\n 70\n6.99\n"),
    ),
    "float-in-int-code-model-space": dict(
        entities=line("A0", ent="8\nL\n67\n0.9\n", owner=False)
    ),
    "float-in-int-code-paper-space": dict(
        entities=line("A0", ent="8\nP\n67\n1.9\n", owner=False) + line("A1")
    ),
    "float-in-int-code-insert-flag": dict(
        entities=(
            f"0\nINSERT\n5\nE5\n330\n{OWNER}\n100\nAcDbEntity\n8\nI\n100\nAcDbBlockReference\n"
            "66\n0.9\n2\nB\n10\n0\n20\n0\n" + line("A1")
        )
    ),
    "point-without-y": dict(entities=line("A0", sub="10\n1\n40\n2\n")),
    "point-without-y-after-comment": dict(
        entities=line("A0", sub="10\n1\n999\ncomment\n40\n2\n")
    ),
    # UNVERIFIED (not run). Bytes that are not UTF-8 (ANSI_1258 and other code
    # pages): the reference answers INVALID_DXF with CPython's decode message.
    "non-utf8-invalid-start": dict(
        entities=line("A0"), bytes=lambda b: b.replace(b"8\nL\n", b"8\nL\xff\n", 1)
    ),
    "non-utf8-invalid-continuation": dict(
        entities=line("A0"), bytes=lambda b: b.replace(b"8\nL\n", b"8\nL\xe1\x80A\n", 1)
    ),
    "non-utf8-cp1258-name": dict(
        entities=line("A0"), bytes=lambda b: b.replace(b"8\nL\n", b"8\n\xd0\xe0\n", 1)
    ),
    "non-utf8-truncated-tail": dict(
        entities=line("A0"), bytes=lambda b: b + b"\xc3"
    ),
    # TOLERANCE recovers a misplaced layer when AcDbEntity has none.
    "misplaced-layer-tolerance": dict(
        entities=line("A0")
        + f"0\nTOLERANCE\n5\nF1\n330\n{OWNER}\n100\nAcDbEntity\n100\nAcDbFcf\n8\nS\n"
    ),
    "repeated-layer-tolerance": dict(
        entities=line("A0")
        + f"0\nTOLERANCE\n5\nF1\n330\n{OWNER}\n100\nAcDbEntity\n8\nA\n100\nAcDbFcf\n8\nS\n"
    ),
}


CANONICAL_CLASS = (
    "0\nCLASS\n1\nOVG_CUSTOM\n2\nAcDbOvgCustom\n3\nOpenVietGIS\n"
    "90\n0\n91\n0\n280\n0\n281\n1\n"
)


def append_to_section(section, record):
    def append(text):
        header = f"  0\nSECTION\n  2\n{section}\n"
        endsec = text.index("  0\nENDSEC", text.index(header) + len(header))
        return text[:endsec] + record + text[endsec:]

    return append


PAPER_OWNER = ezdxf.new("R2010").layout("Layout1").layout_key
GRAPHIC_CLASS = "0\nCLASS\n5\nF1\n100\nAcDbEntity\n8\nX\n"
CLASS_CASES = {
    "class-in-entities": dict(entities=line("A0") + GRAPHIC_CLASS),
    "class-no-graphic-tags": dict(entities=line("A0") + CANONICAL_CLASS, version="R2013"),
    "class-before-graphics": dict(entities=CANONICAL_CLASS + line("A0"), version="R2018"),
    "class-paper-flag": dict(entities=line("A0") + GRAPHIC_CLASS + "67\n1\n"),
    "class-paper-owner": dict(
        entities=line("A0")
        + GRAPHIC_CLASS.replace("100\n", f"330\n{PAPER_OWNER}\n100\n")
        + "67\n1\n410\nLayout1\n"
    ),
    "class-ignored-handle": dict(entities=line("A0") + GRAPHIC_CLASS.replace("F1", "ZZ")),
    "class-binding-before-mapping": dict(entities=CANONICAL_CLASS + line("ZZ")),
    "class-block-binding-before-mapping": dict(
        entities=line("A0") + CANONICAL_CLASS, mutate=in_blocks(line("ZZ"))
    ),
    "class-object-binding-before-mapping": dict(
        entities=line("A0") + CANONICAL_CLASS,
        mutate=append_to_section("OBJECTS", "0\nDICTIONARY\n5\nZZ\n100\nAcDbDictionary\n"),
    ),
    "class-compound-link-before-mapping": dict(entities=line("A0") + POLYLINE_OPEN + CANONICAL_CLASS),
    "class-block-structure-before-entity-structure": dict(
        entities=line("A0") + POLYLINE_OPEN + CANONICAL_CLASS,
        mutate=in_blocks(POLYLINE_OPEN + line("A1")),
    ),
    "class-earlier-geometry-error": dict(
        entities=line("A0").replace("11\n1\n21\n1", "11\n0\n21\n0") + CANONICAL_CLASS
    ),
    "class-unit-before-mapping": dict(entities=line("A0") + CANONICAL_CLASS, units="centimeter"),
    "class-version-before-mapping": dict(
        entities=line("A0") + CANONICAL_CLASS,
        mutate=lambda t: t.replace("AC1024\n", "AC1015\n", 1),
    ),
    "class-entity-limit-before-mapping": dict(entities=line() * 10000 + CANONICAL_CLASS),
    "class-mapping-before-entity-limit": dict(entities=CANONICAL_CLASS + line() * 10000),
    "class-structure-before-mapping": dict(
        entities=line("A0") + CANONICAL_CLASS, mutate=lambda t: t.replace("  0\nENDSEC\n", "", 1)
    ),
    "class-in-classes": dict(
        entities=line("A0"), mutate=append_to_section("CLASSES", CANONICAL_CLASS)
    ),
    "class-in-model-block": dict(
        entities=line("A0"), mutate=in_blocks(CANONICAL_CLASS), must_defer=True
    ),
    # The block row is mapped first, so its error precedes the CLASS row.
    "class-with-populated-model-block": dict(
        entities=line("A0") + CANONICAL_CLASS,
        mutate=in_blocks(line("A1").replace("11\n1\n21\n1", "11\n0\n21\n0")),
    ),
    "class-with-nondictionary-root": dict(
        entities=line("A0") + CANONICAL_CLASS,
        mutate=lambda t: t.replace("  0\nDICTIONARY\n", "  0\nXRECORD\n", 1),
        must_defer=True,
    ),
    "class-in-tables": dict(
        entities=line("A0"), mutate=append_to_section("TABLES", CANONICAL_CLASS), must_defer=True
    ),
    "class-in-objects": dict(
        entities=line("A0"),
        mutate=append_to_section("OBJECTS", CANONICAL_CLASS + "5\nZZ\n"),
        must_defer=True,
    ),
}


UNDERLAY = f"0\nPDFUNDERLAY\n5\nF1\n330\n{OWNER}\n100\nAcDbEntity\n8\nOverlay\n"
UNDERLAY_REF = "100\nAcDbUnderlayReference\n"
UNDERLAY_ALTERNATE_REF = "100\nAcDbWrongReference\n340\nDEADBEEF\n10\n7\n20\n8\n"
PAPER_UNDERLAY = UNDERLAY.replace(f"330\n{OWNER}\n", f"330\n{PAPER_OWNER}\n") + "67\n1\n"
UNDERLAY_CASES = {
    "underlay-missing-definition": dict(entities=line("A0") + UNDERLAY + UNDERLAY_REF),
    "underlay-dangling-definition": dict(entities=line("A0") + UNDERLAY + UNDERLAY_REF + "340\nDEADBEEF\n"),
    "underlay-nonhex-definition": dict(entities=line("A0") + UNDERLAY + UNDERLAY_REF + "340\nZZ\n"),
    "underlay-graphic-as-definition": dict(entities=line("A0") + UNDERLAY + UNDERLAY_REF + "340\nA0\n"),
    "underlay-model-missing-subclass": dict(entities=line("A0") + UNDERLAY),
    "underlay-paper-missing-subclass": dict(entities=line("A0") + PAPER_UNDERLAY),
    "underlay-paper-unknown-subclass": dict(
        entities=line("A0") + PAPER_UNDERLAY + "100\nAcDbWrongReference\n",
    ),
    "underlay-missing-subclass-without-handle": dict(
        entities=line("A0") + UNDERLAY.replace("5\nF1\n", "")
    ),
    "underlay-missing-subclass-invalid-own-handle": dict(
        entities=line("A0") + UNDERLAY.replace("5\nF1\n", "5\nZZ\n")
    ),
    "underlay-missing-subclass-before-later-binding": dict(entities=UNDERLAY + line("ZZ")),
    "underlay-earlier-binding-before-missing-subclass": dict(entities=line("ZZ") + UNDERLAY),
    "underlay-missing-subclass-before-link-check": dict(
        entities=line("A0") + POLYLINE_OPEN + UNDERLAY
    ),
    "underlay-tag-compiler-before-missing-subclass": dict(
        entities=line("A0") + UNDERLAY + "41\nBAD\n"
    ),
    "underlay-missing-subclass-before-block-binding": dict(
        entities=line("A0") + UNDERLAY, mutate=in_blocks(line("ZZ"))
    ),
    "underlay-xdata-instead-of-subclass": dict(
        entities=line("A0") + UNDERLAY + "1001\nAPP\n1000\nignored\n"
    ),
    "underlay-noncanonical-entity-class": dict(
        entities=line("A0") + UNDERLAY.replace("AcDbEntity", "DifferentEntity") + UNDERLAY_ALTERNATE_REF,
        must_defer=True,
    ),
    "underlay-extra-subclass": dict(
        entities=line("A0") + UNDERLAY + UNDERLAY_ALTERNATE_REF + "100\nExtra\n",
        must_defer=True,
    ),
    "underlay-bad-format": dict(entities=line("A0") + PAPER_UNDERLAY + UNDERLAY_REF + "41\nBAD\n"),
    "underlay-broken-coordinate": dict(entities=line("A0") + UNDERLAY + UNDERLAY_REF + "10\n1\n40\n2\n"),
    "underlay-in-model-block": dict(
        entities=line("A0"), mutate=in_blocks(UNDERLAY + UNDERLAY_REF), must_defer=True
    ),
}
UNDERLAY_CASES.update({
    f"underlay-indexed-{fmt.lower()}-{version}-{space}": dict(
        entities=line("A0") + record.replace("PDFUNDERLAY", fmt + "UNDERLAY") + UNDERLAY_ALTERNATE_REF,
        version=version,
    )
    for fmt in ("PDF", "DWF", "DGN")
    for version in ("R2010", "R2013", "R2018")
    for space, record in (("model", UNDERLAY), ("paper", PAPER_UNDERLAY))
})
MODEL_BLOCK_CASES = {
    "model-block-only": dict(
        entities="",
        mutate=in_blocks(line("F2")),
        archived_links=[("F2", "dxf_1")],
    ),
    "model-block-before-entities": dict(
        entities=line("A0"),
        mutate=in_blocks(line("F2")),
        archived_links=[("F2", "dxf_1"), ("A0", "dxf_2")],
    ),
}
# UNVERIFIED (not run): further versions and a mixed-family block, plus shapes
# that need ownership or handle repair and therefore stay with the adapter.
MODEL_BLOCK_CASES.update({
    f"model-block-mixed-{version}": dict(
        entities=line("A0"), mutate=in_blocks(point("F3") + line("F2")), version=version
    )
    for version in ("R2010", "R2013", "R2018")
})
MODEL_BLOCK_CASES.update({
    f"model-block-{name}": dict(entities=line("A0"), mutate=in_blocks(record), must_defer=True)
    for name, record in (
        ("unowned", line("F2", owner=False)),
        ("without-handle", line()),
        ("colliding-handle", line("A0")),
        ("paper-flag", line("F2", "8\nL\n67\n1\n")),
    )
})
VIEWPORT = f"0\nVIEWPORT\n5\nF1\n330\n{OWNER}\n100\nAcDbEntity\n8\nKeymap\n100\nAcDbViewport\n"
PAPER_VIEWPORT = VIEWPORT.replace(f"330\n{OWNER}\n", f"330\n{PAPER_OWNER}\n").replace(
    "8\nKeymap\n", "8\nKeymap\n67\n1\n"
)
VIEWPORT_LAYER_ERROR = 'invalid DXF document: Invalid DXF attribute "name" for entity LINE'
VIEWPORT_CASES = {
    f"viewport-{version}-{space}": dict(
        entities=line("A0") + record + line("A1"), version=version
    )
    for version in ("R2010", "R2013", "R2018")
    for space, record in (("model", VIEWPORT), ("paper", PAPER_VIEWPORT))
}
VIEWPORT_CASES.update({
    f"viewport-frozen-layer-{space}-{name}": dict(
        entities=line("A0") + record + f"331\n{handle}\n", must_defer=True,
        archived_error=error,
    )
    for space, record in (("model", VIEWPORT), ("paper", PAPER_VIEWPORT))
    for name, handle, error in (
        ("dangling", "DEADBEEF", None), ("not-a-layer", "A0", VIEWPORT_LAYER_ERROR)
    )
})
UNNAMED_TABLE = "0\nTABLE\n5\nF1\n"
TABLE_SUBCLASS = "100\nAcDbSymbolTable\n70\n0\n"
TABLE_CASES = {
    "table-in-entities": dict(
        entities=line("A0") + UNNAMED_TABLE + "100\nAcDbEntity\n8\nX\n",
    ),
    "table-name-in-subclass": dict(
        entities=line("A0") + UNNAMED_TABLE + TABLE_SUBCLASS + "2\nLAYER\n",
    ),
    "table-before-later-invalid-handle": dict(
        entities=UNNAMED_TABLE + TABLE_SUBCLASS + line("ZZ"),
    ),
    "table-after-earlier-invalid-handle": dict(
        entities=line("ZZ") + UNNAMED_TABLE + TABLE_SUBCLASS,
    ),
    "table-before-mapping-geometry": dict(
        entities=line("A0").replace("11\n1\n21\n1", "11\n0\n21\n0") + UNNAMED_TABLE + TABLE_SUBCLASS,
    ),
    "table-missing-name-in-tables": dict(
        entities=line("A0"),
        mutate=append_to_section("TABLES", UNNAMED_TABLE + TABLE_SUBCLASS),
        must_defer=True,
        archived_error="invalid DXF document: 2",
    ),
    "table-named-paper": dict(
        entities=line("A0") + UNNAMED_TABLE + f"330\n{PAPER_OWNER}\n2\nLAYER\n" + TABLE_SUBCLASS,
        must_defer=True,
        archived_links=[("A0", "dxf_1")],
    ),
}
TABLE_CASES.update({
    f"table-unnamed-paper-{version}": dict(
        entities=line("A0") + UNNAMED_TABLE + f"330\n{PAPER_OWNER}\n" + TABLE_SUBCLASS,
        version=version,
    )
    for version in ("R2010", "R2013", "R2018")
})
QUALIFIED_RAW = CLASS_CASES | UNDERLAY_CASES | MODEL_BLOCK_CASES | VIEWPORT_CASES | TABLE_CASES


def assert_links(name, reference, expected):
    assert reference["ok"], (name, reference)
    links = [
        (row["handle"], row["feature_id"])
        for row in reference["entity_summary"]["entity_mapping"]
    ]
    assert links == expected, (name, "archived mapping", links)


def run_raw(name, spec, *, require_native=False):
    original = raw_text(spec["entities"], spec.get("mutate"), version=spec.get("version", "R2010"))
    if "bytes" in spec:  # byte-level damage (legacy code pages)
        original = spec["bytes"](original)
    plain = {"units": spec.get("units", "meter"), "crs_code": 3857, "curve_tolerance_m": spec.get("tol")}
    with tempfile.TemporaryDirectory(prefix="ovg-cad-raw-") as td:
        d = Path(td)
        (d / "driver.py").write_text(DRIVER, encoding="utf-8")
        (d / "original.dxf").write_bytes(original)
        o = oracle(
            dict(plain, action="parse_dxf", payload_path=str(d / "original.dxf")), d
        )
        if "detail_status" in o:  # uncaught reference exception
            o = {
                "ok": False,
                "status": o["detail_status"],
                "code": None,
                "message": o["message"],
            }
        n = native(dict(plain, action="inspect_cad"), original, None, d)
        if spec.get("must_defer"):
            if spec.get("archived_error"):
                assert (o["ok"], o.get("status"), o.get("code"), o.get("message")) == (
                    False, 422, "INVALID_DXF", spec["archived_error"]
                ), (name, o)
            if "archived_links" in spec:
                assert_links(name, o, spec["archived_links"])
            assert n == {"requires_format_adapter": True}, (name, "expected adapter", o, n)
            return "deferred (required format adapter)"
        if "archived_links" in spec:
            assert_links(name, o, spec["archived_links"])
        if n.get("requires_format_adapter") and not require_native:
            return "deferred"
        if same_outcome(o, n, name):
            return "pass (refused identically)"
        for key in ("family", "crs_code", "sha256", "inspection_fingerprint",
                    "schema_rev", "loss_report", "entity_summary"):
            close(o[key], n[key], "raw/" + key)
        wkts(o["wkts"], n["wkts"])
        return "pass"


def run_class_delta():
    req, original, candidate = case("meter", "LineString", 3857, False, "none", "plain")
    # This used to disappear as paper space, so an edited drawing could produce
    # a GIS update even though the reference rejects this model-space record.
    candidate = append_to_section("ENTITIES", GRAPHIC_CLASS + "67\n1\n")(
        candidate.decode("utf-8")
    ).encode("utf-8")
    with tempfile.TemporaryDirectory(prefix="ovg-cad-class-delta-") as td:
        d = Path(td)
        (d / "driver.py").write_text(DRIVER, encoding="utf-8")
        original_path = d / "original.dxf"
        original_path.write_bytes(original)
        candidate_path = d / "candidate-input.dxf"
        candidate_path.write_bytes(candidate)
        placed = oracle(dict(req, action="parse_dxf", payload_path=str(original_path)), d)
        assert placed["ok"], placed
        delta = dict(
            document_id=DOC,
            version=1,
            entity_summary=placed["entity_summary"],
            original_sha=sha(original),
            candidate_sha=sha(candidate),
            imported_content_revision="a" * 64,
            current_content_revision="a" * 64,
            imported_schema_revision="b" * 64,
            current_schema_revision="b" * 64,
        )
        old = oracle(dict(delta, action="preview_native_import", original_path=str(original_path),
                          candidate_path=str(candidate_path)), d)
        assert old.get("detail_status") == 500, old
        expected = dict(ok=False, status=old["detail_status"], message=old["message"])
        actual = native(dict(delta, action="preview_native_cad"), original, candidate, d)
        assert same_outcome(expected, actual, "CLASS delta")
        return "pass (candidate refused identically)"


# Placement profiles: exact orthogonal grids plus general rotation, scale and
# fractional/noisy controls (the numerical receipt profiles).
PROFILES = (
    ("meter", "LineString", 3857, False),
    ("millimeter", "Point", 3857, True),
    ("centimeter", "Polygon", 5899, False),
    ("meter", "Point", 3857, (23.7, 1.0, 0.0, 0.000001)),
    ("millimeter", "LineString", 3857, (-17.3, 1.0, 0.0, 0.000001)),
    ("centimeter", "Polygon", 5899, (13.5, 1.0, 0.0, 0.000001)),
    ("meter", "Polygon", 3857, (31.0, 1.0031, 0.0, 0.000001)),
    ("meter", "LineString", 3857, (7.25, 0.9987, 0.013, 0.05)),
    ("millimeter", "Polygon", 5899, (-44.4, 1.0007, 0.021, 0.05)),
    ("meter", "PolygonGrow", 3857, False),
    ("millimeter", "PolylineShrink", 3857, (23.7, 1.0, 0.0, 0.000001)),
    ("centimeter", "PolygonRepeatedGrow", 5899, (13.5, 1.0, 0.0, 0.000001)),
    ("meter", "PolylineWidths", 3857, False),
)


def main():
    results = {}
    for extra in EXTRAS:
        for deco in ("plain", "xdata", "xdict", "reactors"):
            if extra != "none" and deco != "plain":
                continue
            for unit, kind, crs, rotated in (
                PROFILES
                if extra == "none" and deco == "plain"
                else (
                    ("meter", "LineString", 3857, False),
                    ("millimeter", "Point", 3857, True),
                    ("centimeter", "Polygon", 5899, False),
                )
            ):
                tag = (
                    "-".join(map(str, rotated))
                    if isinstance(rotated, tuple)
                    else rotated
                )
                name = f"{extra}-{deco}-{unit}-{kind}-{crs}-{tag}"
                if not name.startswith(os.environ.get("OVG_E10_ONLY", "")):
                    continue
                try:
                    results[name] = run(unit, kind, crs, rotated, extra, deco)
                except Exception as exc:  # noqa: BLE001 - report every failure
                    results[name] = f"FAIL {exc!r}"[:400]
                print(name, results[name], flush=True)
    for version in ("R2010", "R2013", "R2018"):
        for missing, endpoint in enumerate(("start", "end")):
            for suffix, edited in (("edit-omitted", missing), ("edit-present", 1 - missing)):
                name = f"draft-missing-line-{version}-{endpoint}-{suffix}"
                if not name.startswith(os.environ.get("OVG_E10_ONLY", "")):
                    continue
                try:
                    results[name] = run_missing_line_draft(version, missing, edited)
                except Exception as exc:  # noqa: BLE001 - report every failure
                    results[name] = f"FAIL {exc!r}"[:400]
                print(name, results[name], flush=True)
    draft_controls = (
        ("draft-missing-line-R2010-start-xdata", 0, {"extended": True}),
        ("draft-missing-line-R2010-start-misplaced-owner", 0, {"misplaced_owner": True}),
        ("draft-missing-line-R2010-start-xy-only", 0, {"present_z": False}),
        ("draft-missing-line-R2010-end-xy-only", 1, {"present_z": False}),
    )
    for name, missing, options in draft_controls:
        if not name.startswith(os.environ.get("OVG_E10_ONLY", "")):
            continue
        try:
            results[name] = run_missing_line_draft("R2010", missing, missing, **options)
        except Exception as exc:  # noqa: BLE001 - report every failure
            results[name] = f"FAIL {exc!r}"[:400]
        print(name, results[name], flush=True)
    for version in ("R2010", "R2013", "R2018"):
        for fmt in ("pdf", "dwf", "dgn"):
            name = f"underlay-{fmt}-{version}"
            if not name.startswith(os.environ.get("OVG_E10_ONLY", "")):
                continue
            try:
                result = run("meter", "LineString", 3857, False, partial(add_underlays, fmt), "plain", version=version)
                assert result == "pass (delta/native-xy refused identically)", result
                results[name] = result
            except Exception as exc:  # noqa: BLE001 - report every failure
                results[name] = f"FAIL {exc!r}"[:400]
            print(name, results[name], flush=True)
    for raw_name, spec in (RAW | QUALIFIED_RAW).items():
        name = f"raw-{raw_name}"
        if not name.startswith(os.environ.get("OVG_E10_ONLY", "")):
            continue
        try:
            results[name] = run_raw(name, spec, require_native=raw_name in QUALIFIED_RAW)
        except Exception as exc:  # noqa: BLE001 - report every failure
            results[name] = f"FAIL {exc!r}"[:400]
        print(name, results[name], flush=True)
    name = "raw-class-delta-candidate"
    if name.startswith(os.environ.get("OVG_E10_ONLY", "")):
        try:
            results[name] = run_class_delta()
        except Exception as exc:  # noqa: BLE001 - report every failure
            results[name] = f"FAIL {exc!r}"[:400]
        print(name, results[name], flush=True)
    summary = {
        k: sum(1 for v in results.values() if v.startswith(k))
        for k in ("pass", "deferred", "FAIL")
    }
    print(json.dumps(summary))
    if not results:
        raise SystemExit("OVG_E10_ONLY matched no DXF fixtures")
    raise SystemExit(1 if summary["FAIL"] else 0)


if __name__ == "__main__":
    main()
