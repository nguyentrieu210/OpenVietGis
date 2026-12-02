"""E10 CAD/DXF differential parity: inspect, import, export, georef inspect/import/draft, and native delta preview."""

from __future__ import annotations

import argparse
import copy
import hashlib
import io
import json
import os
import sys
import tempfile
from pathlib import Path

import ezdxf

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "rust-parity"))
sys.path.insert(0, str(ROOT / "tools" / "benchmark" / "rust-platform"))

import benchmark_runner as baseline
import e13_field_offline as offline_helpers
import run as parity

API = "/api/v1"


def require(cond: bool, msg: str) -> None:
    if not cond:
        raise AssertionError(msg)


def _make_dxf_bytes(pts: list[tuple[float, float]], *, include_unsupported_text: bool = False) -> bytes:
    doc = ezdxf.new("R2010")
    doc.header["$INSUNITS"] = 6
    msp = doc.modelspace()
    for x, y in pts:
        msp.add_point((x, y), dxfattribs={"layer": "SURVEY"})
    if include_unsupported_text:
        msp.add_text("Note", dxfattribs={"layer": "ANNO", "height": 1.0}).set_placement((pts[0][0], pts[0][1]))
    buf = io.StringIO()
    doc.write(buf)
    return buf.getvalue().encode("utf-8")


def _make_underlay_dxf_bytes() -> bytes:
    doc = ezdxf.new("R2010")
    doc.units = 6
    model = doc.modelspace()
    model.add_point((10, 20), dxfattribs={"layer": "SURVEY"})
    definition = doc.add_underlay_def("reference.pdf")
    model.add_underlay(definition, (100, 200), (2, 3, 1), 25, {"layer": "OVERLAY"})
    model.add_point((40, 60), dxfattribs={"layer": "SURVEY"})
    doc.layout("Layout1").add_underlay(definition, (70, 80), dxfattribs={"layer": "SHEET"})
    stream = io.StringIO()
    doc.write(stream)
    return stream.getvalue().encode("utf-8")


def _with_paper_like_class(payload: bytes) -> bytes:
    entities = b"  0\nSECTION\n  2\nENTITIES\n"
    start = payload.index(entities) + len(entities)
    end = payload.index(b"  0\nENDSEC\n", start)
    # DXFClass ignores these graphic-looking tags. The legacy loader places
    # the record in model space and inspection rejects its missing layer.
    record = b"  0\nCLASS\n  5\nF1\n100\nAcDbEntity\n  8\nANNO\n 67\n1\n"
    return payload[:end] + record + payload[end:]


def _norm_document_bound(body):
    out = copy.deepcopy(body)

    def walk(value):
        if isinstance(value, dict):
            for key, item in value.items():
                if key in {"cad_document_id", "inspection_fingerprint"} and isinstance(item, str):
                    value[key] = f"<{key}>"
                else:
                    walk(item)
        elif isinstance(value, list):
            for item in value:
                walk(item)

    walk(out)
    return out


def _norm_inspect(body):
    return _norm_document_bound(body)


def _norm_import(body):
    out = _norm_document_bound(body)
    for k in ("id", "source_id", "layer_id", "content_revision", "created_at"):
        if k in out and out[k] is not None:
            out[k] = f"<{k}>"
    return out


def _norm_draft(body):
    out = copy.deepcopy(body)
    for k in ("document_id", "conversion_id", "source_id", "layer_id", "content_revision", "schema_revision", "preview_fingerprint"):
        if k in out and out[k] is not None:
            out[k] = f"<{k}>"
    return out


def _norm_native(body):
    out = dict(body)
    for k in ("conversion_id", "source_id", "base_content_revision", "base_schema_revision"):
        if k in out and out[k] is not None:
            out[k] = f"<{k}>"
    return out


def _check_inspection_edge_cases(oracle, rust, base_o, base_r, headers, clean_dxf):
    def inspect(payload):
        files = {"file": ("survey.dxf", payload, "application/dxf")}
        data = {"units": "meter", "crs_code": "3857"}
        return (
            oracle.post(f"{base_o}/cad/inspect", headers=headers, files=files, data=data),
            rust.post(f"{base_r}/cad/inspect", headers=headers, files=files, data=data),
        )

    payload = _make_underlay_dxf_bytes()
    old, new = inspect(payload)
    offline_helpers.compare("E10 model underlay stays unsupported", old, new, expect_status=200)
    body = new.json()
    expected_rows = [
        ("POINT", "SURVEY", "mapped", "dxf_1"),
        ("PDFUNDERLAY", "OVERLAY", "unsupported", None),
        ("POINT", "SURVEY", "mapped", "dxf_3"),
    ]
    rows = [
        (row["entity"], row["layer"], row["disposition"], row["feature_id"])
        for row in body["entity_summary"]["entity_mapping"]
    ]
    require(rows == expected_rows, f"unexpected model-space mapping: {rows}")
    require(body["entity_summary"]["published_feature_count"] == 2, "underlay changed the feature count")
    loss = body["loss_report"]
    require(loss["unsupported_entities"] == {"PDFUNDERLAY": 1}, f"missing underlay loss: {loss}")
    require(loss["requires_acknowledgement"] is True, "underlay loss must require acknowledgement")
    require(body["geometry_valid"] is True and body["published"] is False, "inspect must remain a preview")
    digest = hashlib.sha256(payload).hexdigest()
    profile = ["dxf-2d-bounded-v1", digest, "meter", 3857, None]
    fingerprint = hashlib.sha256(json.dumps(profile).encode("utf-8")).hexdigest()
    require(body["sha256"] == digest, "underlay inspect returned the wrong source digest")
    require(body["inspection_fingerprint"] == fingerprint, "underlay inspection receipt drift")

    old, new = inspect(_with_paper_like_class(clean_dxf))
    for label, response in (("oracle", old), ("rust", new)):
        require(response.status_code == 500, f"{label} unexpectedly accepted CLASS: {response.text}")
        require(response.headers["content-type"] == "text/plain; charset=utf-8", f"{label} changed CLASS error type")
        require(response.content == b"Internal Server Error", f"{label} changed public CLASS error body")
    print("PASS E10 paper-like CLASS refused identically")


def _check_export(oracle, rust, base, headers):
    """A legacy project must export from the Rust route without a CAD interpreter."""
    points = [(100.25, 200.75), (110.5, 210.5), (120.0, 201.25)]
    for family in ("Point", "LineString", "Polygon"):
        drawing = ezdxf.new("R2010")
        drawing.units = 6
        if family == "Point":
            drawing.modelspace().add_point(points[0])
        else:
            drawing.modelspace().add_lwpolyline(points, close=family == "Polygon")
        stream = io.StringIO()
        drawing.write(stream)
        payload = stream.getvalue().encode("utf-8")
        files = {"file": ("survey.dxf", payload, "application/dxf")}
        data = {"units": "meter", "crs_code": "3857"}
        inspection = oracle.post(f"{base}/cad/inspect", headers=headers, files=files, data=data)
        require(inspection.status_code == 200, f"fixture inspect failed {inspection.text}")
        imported = oracle.post(f"{base}/cad/import", headers=headers, files=files, data={
            **data, "layer_name": f"Đo đạc {family}", "acknowledge_loss": "true",
            "expected_sha256": inspection.json()["sha256"],
            "expected_inspection_fingerprint": inspection.json()["inspection_fingerprint"],
        })
        require(imported.status_code == 201, f"fixture import failed {imported.text}")
        body = {"layer_id": imported.json()["layer_id"], "units": "meter",
                "expected_content_revision": imported.json()["content_revision"], "acknowledge_attribute_loss": True}
        route = f"{base}/cad/export"
        for change in ({"expected_content_revision": "0" * 64}, {"acknowledge_attribute_loss": False}):
            ref = oracle.post(route, headers=headers, json={**body, **change})
            got = rust.post(route, headers=headers, json={**body, **change})
            require(ref.status_code == got.status_code and ref.status_code in (409, 422), "export guard mismatch")
        for unit, code, scale in (("meter", 6, 1), ("centimeter", 5, 100), ("millimeter", 4, 1000)):
            results = []
            for client in (oracle, rust):
                response = client.post(route, headers=headers, json={**body, "units": unit})
                require(response.status_code == 200, f"{family}/{unit} export failed: {response.text[:180]}")
                require(response.headers["x-content-sha256"] == hashlib.sha256(response.content).hexdigest(), "wrong DXF checksum")
                doc = ezdxf.read(io.StringIO(response.content.decode("utf-8")))
                require(doc.dxfversion == "AC1024" and doc.units == code, "wrong DXF version/units")
                audit = doc.audit()
                require(not audit.errors and not audit.fixes, f"CAD reader had to repair {family}/{unit}: {audit.errors + audit.fixes}")
                entity, = doc.modelspace()
                require(entity.dxf.owner == doc.modelspace().block_record_handle and doc.layers.has_entry(entity.dxf.layer), "missing model-space owner or layer")
                coords = [tuple(entity.dxf.location)[:2]] if family == "Point" else entity.get_points("xy")
                results.append((entity.dxftype(), entity.dxf.layer, list(coords), bool(getattr(entity, "closed", False))))
            require(results[0] == results[1], f"reference mismatch {family}/{unit}")
            expected = points[:1] if family == "Point" else points + (points[:1] if family == "Polygon" else [])
            require(results[1][2] == [(x * scale, y * scale) for x, y in expected], "DXF coordinate scaling mismatch")
            print(f"PASS E10 native DXF {family}/{unit}, opens without repairs, layer and coordinates preserved")


def check_native_inspection(binary, directory):
    """Compare the bounded Rust reader directly, including geometry it will publish."""
    import math
    import re
    import subprocess

    from openvietgis_api.adapters.cad.dxf_codec import parse_dxf_2d
    from openvietgis_api.domains.cad.domain import CadUnit
    from openvietgis_api.domains.editing.domain import geometry_to_wkt
    from openvietgis_api.domains.platform_errors import PlatformDomainError

    work = directory / "native-inspect"
    work.mkdir()

    def inspect(doc, unit="meter", tolerance=None):
        buf = io.StringIO()
        doc.write(buf)
        data = buf.getvalue().encode("utf-8")
        request = {
            "action": "inspect_cad",
            "units": unit,
            "crs_code": 3857,
            "curve_tolerance_m": tolerance,
        }
        (work / "request.json").write_text(json.dumps(request), encoding="utf-8")
        (work / "upload").write_bytes(data)
        result = subprocess.run(
            [str(binary), "--connector-transfer", str(work)],
            capture_output=True,
            check=True,
        )
        meta = json.loads(result.stdout)
        try:
            family, rows, summary, losses = parse_dxf_2d(
                data, units=CadUnit(unit), curve_tolerance_m=tolerance
            )
        except PlatformDomainError as exc:
            require(
                not meta["ok"]
                and meta["code"] == exc.code
                and meta["message"] == exc.message,
                f"native error mismatch {meta} / {exc}",
            )
            return
        require(meta["ok"], f"native inspection failed {meta}")
        report = json.loads((work / "result").read_bytes())
        require(
            report.get("ok") and report["family"] == family,
            f"native decoder did not handle fixture {family}",
        )
        summary["spatial_mapping"] = (
            "caller_asserted_projected_grid_xy_scaled_to_meters"
        )
        require(
            report["entity_summary"] == summary, "entity mapping differs from reference"
        )
        actual_loss = report["loss_report"]
        for actual, expected in zip(
            actual_loss["curve_details"], losses["curve_details"], strict=True
        ):
            a = actual.pop("max_chord_deviation_grid_m")
            b = expected.pop("max_chord_deviation_grid_m")
            require(
                math.isclose(a, b, rel_tol=1e-13, abs_tol=1e-15),
                "curve deviation bound differs",
            )
        require(actual_loss == losses, "native loss report mismatch")
        require(len(rows) == len(report["features"]), "native feature count mismatch")
        for row, actual in zip(rows, report["features"], strict=True):
            require(
                row["feature_id"] == actual["feature_id"]
                and row["attributes"] == actual["attributes"],
                "feature identity changed",
            )
            number = r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?"
            a, b = actual["wkt"], geometry_to_wkt(row["geometry"])
            require(
                re.sub(number, "#", a) == re.sub(number, "#", b),
                "DXF coordinate order or nesting changed",
            )
            require(
                all(
                    abs(float(x) - float(y)) <= 1e-9
                    for x, y in zip(
                        re.findall(number, a), re.findall(number, b), strict=True
                    )
                ),
                "DXF coordinates differ",
            )
        profile = [
            "dxf-2d-bounded-v1",
            hashlib.sha256(data).hexdigest(),
            unit,
            3857,
            tolerance,
        ]
        require(
            report["inspection_fingerprint"]
            == hashlib.sha256(json.dumps(profile).encode()).hexdigest(),
            "receipt drift",
        )

    for version in ("R2010", "R2013", "R2018"):
        doc = ezdxf.new(version)
        doc.units = 4
        space = doc.modelspace()
        space.add_point((1000, 2500), dxfattribs={"layer": "Đường_đo"})
        space.add_line((10, 30), (20, 40))
        space.add_text("ghi chú")
        inspect(doc, "millimeter")
        inspect(doc, "meter")
        space.add_circle((100, 500), radius=500)
        inspect(doc, "millimeter")
        inspect(doc, "millimeter", 0.025)
    for name in (
        "arc",
        "circle",
        "bulge",
        "closed",
        "width",
        "3d",
        "extrusion",
        "empty",
        "degenerate",
    ):
        doc = ezdxf.new("R2010")
        doc.units = 6
        space = doc.modelspace()
        if name == "arc":
            space.add_arc((100, 100), 3, 351, 20)
        if name == "circle":
            space.add_circle((100, 100), 3)
        if name == "bulge":
            space.add_lwpolyline([(0, 0, -0.5), (10, 10, 0)], format="xyb")
        if name == "closed":
            space.add_lwpolyline(
                [(0, 0, 0.6), (20, 0, 0), (0, 20, 0)], format="xyb", close=True
            )
        if name == "width":
            space.add_lwpolyline([(0, 0), (1, 1)], dxfattribs={"const_width": 1})
        if name == "3d":
            space.add_line((0, 1, 1), (3, 2, 0))
        if name == "extrusion":
            space.add_point((0, 0), dxfattribs={"extrusion": (0, 1, 0)})
        if name == "degenerate":
            space.add_line((1, 1), (1, 1))
        inspect(doc, tolerance=0.02)
    print(
        "PASS native DXF versions, units, mixed layers, stable receipt, curves, ring closure and rejection cases"
    )


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--candidate", type=Path, required=True)
    ap.add_argument("--browser", action="store_true", help="Exercise CAD import in the web Workbench against the candidate")
    ap.add_argument("--export-only", action="store_true", help="Exercise only the native CAD export route against a legacy project")
    args = ap.parse_args()
    binary = args.candidate.resolve()
    require(binary.is_file(), f"candidate binary not found: {binary}")
    admin_url = os.environ.get("OVG_PARITY_PG_ADMIN_URL", baseline.DEFAULT_ADMIN_PG_URL)

    with tempfile.TemporaryDirectory(prefix="ovg-e10-cad-") as tmp:
        work = Path(tmp)
        with parity.database(admin_url) as (owner_url, runtime_url):
            artifacts = work / "artifacts"
            artifacts.mkdir()
            parity.configure_python(owner_url, runtime_url, artifacts)
            os.environ["OPENVIETGIS_CAD_PYTHON"] = sys.executable
            if not args.export_only:
                check_native_inspection(binary, work)
            baseline.run_alembic_upgrade(owner_url, runtime_url)
            f = baseline.seed_benchmark_database(
                owner_url,
                seed=20261127,
                scales=["1k"],
                csrf_secret=baseline.DEFAULT_CSRF_SECRET,
            )

            org_id = str(f["org_a_id"])
            template_proj = str(f["project_a_id"])
            proj_o = offline_helpers.clone_project(owner_url, org_id, template_proj, "oracle")
            proj_r = offline_helpers.clone_project(owner_url, org_id, template_proj, "rust")
            base_o = f"{API}/organizations/{org_id}/projects/{proj_o}"
            base_r = f"{API}/organizations/{org_id}/projects/{proj_r}"
            csrf_a = parity.session_headers(
                f["session_a_token"], **{"x-openvietgis-csrf": f["csrf_a_token"]}
            )

            dxf_lossy = _make_dxf_bytes([(11872000.0, 1204000.0), (11872050.0, 1204050.0)], include_unsupported_text=True)
            dxf_local = _make_dxf_bytes([(10.0, 20.0), (40.0, 60.0)])
            dxf_local_v2 = _make_dxf_bytes([(12.0, 24.0), (40.0, 60.0)])

            from fastapi.testclient import TestClient
            from openvietgis_api.adapters.persistence.db import get_engine
            from openvietgis_api.main import app

            try:
                with (
                    TestClient(app, raise_server_exceptions=False) as oracle,
                    parity.rust_client(binary, runtime_url, work) as rust,
                ):
                    _check_export(oracle, rust, base_o, csrf_a)
                    if args.export_only:
                        return 0
                    # 1. /cad/inspect negative + valid
                    offline_helpers.compare(
                        "E10 inspect 4326 rejected 422",
                        oracle.post(
                            f"{base_o}/cad/inspect",
                            headers=csrf_a,
                            files={"file": ("a.dxf", dxf_lossy, "application/dxf")},
                            data={"units": "meter", "crs_code": "4326"},
                        ),
                        rust.post(
                            f"{base_r}/cad/inspect",
                            headers=csrf_a,
                            files={"file": ("a.dxf", dxf_lossy, "application/dxf")},
                            data={"units": "meter", "crs_code": "4326"},
                        ),
                        expect_status=422,
                    )
                    ins_o = oracle.post(
                        f"{base_o}/cad/inspect",
                        headers=csrf_a,
                        files={"file": ("survey.dxf", dxf_lossy, "application/dxf")},
                        data={"units": "meter", "crs_code": "3857"},
                    )
                    ins_r = rust.post(
                        f"{base_r}/cad/inspect",
                        headers=csrf_a,
                        files={"file": ("survey.dxf", dxf_lossy, "application/dxf")},
                        data={"units": "meter", "crs_code": "3857"},
                    )
                    offline_helpers.compare("E10 cad/inspect 200", ins_o, ins_r, norm=_norm_inspect, expect_status=200)
                    require(ins_o.json()["inspection_fingerprint"] == ins_r.json()["inspection_fingerprint"], "cross-version preview fingerprint differs")

                    _check_inspection_edge_cases(oracle, rust, base_o, base_r, csrf_a, dxf_local)

                    # 2. /cad/import loss-ack required 422 + valid 201 + dwg 422
                    offline_helpers.compare(
                        "E10 cad/import loss ack required 422",
                        oracle.post(
                            f"{base_o}/cad/import",
                            headers=csrf_a,
                            files={"file": ("survey.dxf", dxf_lossy, "application/dxf")},
                            data={"units": "meter", "crs_code": "3857", "layer_name": "CAD Survey"},
                        ),
                        rust.post(
                            f"{base_r}/cad/import",
                            headers=csrf_a,
                            files={"file": ("survey.dxf", dxf_lossy, "application/dxf")},
                            data={"units": "meter", "crs_code": "3857", "layer_name": "CAD Survey"},
                        ),
                        expect_status=422,
                    )
                    imp_o = oracle.post(
                        f"{base_o}/cad/import",
                        headers=csrf_a,
                        files={"file": ("survey.dxf", dxf_lossy, "application/dxf")},
                        data={
                            "units": "meter",
                            "crs_code": "3857",
                            "layer_name": "CAD Survey",
                            "acknowledge_loss": "true",
                            "expected_sha256": ins_o.json()["sha256"],
                            "expected_inspection_fingerprint": ins_o.json()["inspection_fingerprint"],
                        },
                    )
                    imp_r = rust.post(
                        f"{base_r}/cad/import",
                        headers=csrf_a,
                        files={"file": ("survey.dxf", dxf_lossy, "application/dxf")},
                        data={
                            "units": "meter",
                            "crs_code": "3857",
                            "layer_name": "CAD Survey",
                            "acknowledge_loss": "true",
                            "expected_sha256": ins_r.json()["sha256"],
                            "expected_inspection_fingerprint": ins_o.json()["inspection_fingerprint"],
                        },
                    )
                    offline_helpers.compare("E10 cad/import 201", imp_o, imp_r, norm=_norm_import, expect_status=201)

                    # DWG upload rejected with evidence persisted
                    dwg_o = oracle.post(
                        f"{base_o}/cad/import",
                        headers=csrf_a,
                        files={"file": ("legacy.dwg", b"AC1032abcdef", "application/octet-stream")},
                        data={"units": "meter", "crs_code": "3857"},
                    )
                    dwg_r = rust.post(
                        f"{base_r}/cad/import",
                        headers=csrf_a,
                        files={"file": ("legacy.dwg", b"AC1032abcdef", "application/octet-stream")},
                        data={"units": "meter", "crs_code": "3857"},
                    )
                    require(dwg_o.status_code == dwg_r.status_code == 422, "expected 422 on DWG upload")
                    require(dwg_r.json().get("code") == "DWG_ADAPTER_REQUIRED", f"bad dwg code: {dwg_r.json()}")

                    # 3. /cad/export
                    exp_o = oracle.post(
                        f"{base_o}/cad/export",
                        headers=csrf_a,
                        json={
                            "layer_id": imp_o.json()["layer_id"],
                            "units": "meter",
                            "expected_content_revision": imp_o.json()["content_revision"],
                            "acknowledge_attribute_loss": True,
                        },
                    )
                    exp_r = rust.post(
                        f"{base_r}/cad/export",
                        headers=csrf_a,
                        json={
                            "layer_id": imp_r.json()["layer_id"],
                            "units": "meter",
                            "expected_content_revision": imp_r.json()["content_revision"],
                            "acknowledge_attribute_loss": True,
                        },
                    )
                    require(exp_o.status_code == 200 and exp_r.status_code == 200, f"cad/export failed: {exp_r.status_code} {exp_r.text}")
                    require(
                        exp_r.headers["x-content-sha256"] == hashlib.sha256(exp_r.content).hexdigest(),
                        "cad/export sha mismatch",
                    )
                    exp_doc = ezdxf.read(io.StringIO(exp_r.content.decode("utf-8")))
                    require(len(list(exp_doc.modelspace())) == 2, "expected 2 exported DXF entities")

                    # 4. Upload local CAD document v1 + inspect-georef + import-georef
                    doc_o = oracle.post(
                        f"{base_o}/cad/documents",
                        headers=csrf_a,
                        files={"file": ("local.dxf", dxf_local, "application/dxf")},
                    ).json()
                    doc_r = rust.post(
                        f"{base_r}/cad/documents",
                        headers=csrf_a,
                        files={"file": ("local.dxf", dxf_local, "application/dxf")},
                    ).json()
                    did_o, did_r = doc_o["id"], doc_r["id"]

                    controls = [
                        [[0.0, 0.0], [11872000.0, 1204000.0]],
                        [[100.0, 0.0], [11872100.0, 1204000.0]],
                        [[0.0, 100.0], [11872000.0, 1204100.0]],
                    ]
                    georef_req = {
                        "crs_code": 3857,
                        "units": "meter",
                        "controls": controls,
                        "tolerance_m": 1.0,
                        "max_scale_deviation": 0.05,
                    }
                    ig_o = oracle.post(f"{base_o}/cad/documents/{did_o}/versions/1/inspect-georef", headers=csrf_a, json=georef_req)
                    ig_r = rust.post(f"{base_r}/cad/documents/{did_r}/versions/1/inspect-georef", headers=csrf_a, json=georef_req)
                    offline_helpers.compare("E10 inspect-georef 200", ig_o, ig_r, norm=_norm_inspect, expect_status=200)

                    # import-georef 201
                    imp_g_o = oracle.post(
                        f"{base_o}/cad/documents/{did_o}/versions/1/import-georef",
                        headers=csrf_a,
                        json={
                            **georef_req,
                            "layer_name": "Local Calibrated",
                            "expected_sha256": ig_o.json()["sha256"],
                            "expected_inspection_fingerprint": ig_o.json()["inspection_fingerprint"],
                            "acknowledge_loss": True,
                        },
                    )
                    imp_g_r = rust.post(
                        f"{base_r}/cad/documents/{did_r}/versions/1/import-georef",
                        headers=csrf_a,
                        json={
                            **georef_req,
                            "layer_name": "Local Calibrated",
                            "expected_sha256": ig_r.json()["sha256"],
                            "expected_inspection_fingerprint": ig_r.json()["inspection_fingerprint"],
                            "acknowledge_loss": True,
                        },
                    )
                    offline_helpers.compare("E10 import-georef 201", imp_g_o, imp_g_r, norm=_norm_import, expect_status=201)

                    # 5. export-georef-draft preview + download
                    layer_meta_o = oracle.get(f"{base_o}/layers/{imp_g_o.json()['layer_id']}", headers=csrf_a).json()["source"]
                    layer_meta_r = rust.get(f"{base_r}/layers/{imp_g_r.json()['layer_id']}", headers=csrf_a).json()["source"]
                    draft_req_o = {
                        "conversion_id": imp_g_o.json()["id"],
                        "expected_document_sha256": doc_o["sha256"],
                        "expected_content_revision": layer_meta_o["content_revision"],
                        "expected_schema_revision": layer_meta_o["schema_revision"],
                        "profile": "native-xy-dxf-v1",
                    }
                    draft_req_r = {
                        "conversion_id": imp_g_r.json()["id"],
                        "expected_document_sha256": doc_r["sha256"],
                        "expected_content_revision": layer_meta_r["content_revision"],
                        "expected_schema_revision": layer_meta_r["schema_revision"],
                        "profile": "native-xy-dxf-v1",
                    }
                    dp_o = oracle.post(f"{base_o}/cad/documents/{did_o}/versions/1/export-georef-draft", headers=csrf_a, json=draft_req_o)
                    dp_r = rust.post(f"{base_r}/cad/documents/{did_r}/versions/1/export-georef-draft", headers=csrf_a, json=draft_req_r)
                    offline_helpers.compare(
                        "E10 export-georef-draft preview 200",
                        dp_o,
                        dp_r,
                        norm=_norm_draft,
                        expect_status=200,
                    )
                    for side, response in (("oracle", dp_o), ("rust", dp_r)):
                        fingerprint = response.json()["preview_fingerprint"]
                        require(
                            len(fingerprint) == 64
                            and all(ch in "0123456789abcdef" for ch in fingerprint),
                            f"{side} draft preview fingerprint is not a sha256 hex digest",
                        )

                    dd_o = oracle.post(
                        f"{base_o}/cad/documents/{did_o}/versions/1/export-georef-draft",
                        headers=csrf_a,
                        json={
                            **draft_req_o,
                            "expected_preview_fingerprint": dp_o.json()["preview_fingerprint"],
                            "acknowledge_loss": True,
                        },
                    )
                    dd_r = rust.post(
                        f"{base_r}/cad/documents/{did_r}/versions/1/export-georef-draft",
                        headers=csrf_a,
                        json={
                            **draft_req_r,
                            "expected_preview_fingerprint": dp_r.json()["preview_fingerprint"],
                            "acknowledge_loss": True,
                        },
                    )
                    require(dd_o.status_code == 200 and dd_r.status_code == 200, f"draft download failed: {dd_r.status_code} {dd_r.text}")
                    require(
                        dd_r.headers["x-cad-preview-fingerprint"] == dp_r.json()["preview_fingerprint"],
                        "draft download fingerprint header mismatch",
                    )

                    # 6. Upload candidate v2 + preview-native-import
                    v2_o = oracle.post(
                        f"{base_o}/cad/documents/{did_o}/versions",
                        headers=csrf_a,
                        files={"file": ("local.dxf", dxf_local_v2, "application/dxf")},
                        data={"expected_version": "1"},
                    ).json()
                    v2_r = rust.post(
                        f"{base_r}/cad/documents/{did_r}/versions",
                        headers=csrf_a,
                        files={"file": ("local.dxf", dxf_local_v2, "application/dxf")},
                        data={"expected_version": "1"},
                    ).json()
                    pn_o = oracle.post(
                        f"{base_o}/cad/documents/{did_o}/versions/1/preview-native-import",
                        headers=csrf_a,
                        json={"conversion_id": imp_g_o.json()["id"], "expected_candidate_sha256": v2_o["sha256"]},
                    )
                    pn_r = rust.post(
                        f"{base_r}/cad/documents/{did_r}/versions/1/preview-native-import",
                        headers=csrf_a,
                        json={"conversion_id": imp_g_r.json()["id"], "expected_candidate_sha256": v2_r["sha256"]},
                    )
                    offline_helpers.compare("E10 preview-native-import 200", pn_o, pn_r, norm=_norm_native, expect_status=200)
                    require(len(pn_r.json()["operations"]) == 1, f"expected 1 native delta op, got {pn_r.json()}")
                    if args.browser:
                        import subprocess

                        doc = ezdxf.new("R2010")
                        doc.units = 6
                        space = doc.modelspace()
                        for x in (11872000, 11872050):
                            space.add_point((x, 1204000), dxfattribs={"layer": "Mốc"})
                        for i in range(26):
                            space.add_text(
                                f"Ghi chú {i}", dxfattribs={"layer": "Chú thích"}
                            )
                        file = work / "khao-sat.dxf"
                        doc.saveas(file)
                        env = {
                            **os.environ,
                            "OVG_IMPORT_ORG": org_id,
                            "OVG_IMPORT_PROJECT": proj_r,
                            "OVG_IMPORT_SESSION": f["session_a_token"],
                            "OVG_CAD_INPUT": str(file),
                            "OPENVIETGIS_API_PROXY_PORT": str(rust.base_url.port),
                        }
                        subprocess.run(
                            ["node", "spec083-cad-import-smoke.mjs"],
                            cwd=ROOT / "apps/web-next",
                            env=env,
                            check=True,
                            timeout=150,
                        )
            finally:
                get_engine().dispose()

    print("E10 CAD/DXF parity PASS", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
