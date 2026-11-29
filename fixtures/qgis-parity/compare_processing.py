"""Compare actual independently measured Rust and QGIS processing artifacts."""
import argparse
import json
import math
import re
from decimal import Decimal, InvalidOperation
from collections import Counter, defaultdict
from pathlib import Path


def _count(reference: dict, candidate: dict, algorithm: str) -> int:
    qgis_count = reference.get("features")
    rust_count = candidate.get("features")
    if (type(qgis_count) is not int or type(rust_count) is not int
            or qgis_count <= 0 or qgis_count != rust_count):
        raise ValueError(
            f"Feature count mismatch: {algorithm}: QGIS={qgis_count}, Rust={rust_count}"
        )
    return qgis_count


def _finite_area(value, algorithm: str) -> float:
    if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
        raise ValueError(f"Invalid area: {algorithm}: {value!r}")
    return float(value)


def _rows(value: dict, algorithm: str) -> list[dict]:
    rows = value.get("rows")
    if not isinstance(rows, list) or len(rows) != value.get("features"):
        raise ValueError(f"Missing row level output evidence: {algorithm}")
    if any(not isinstance(row, dict) for row in rows):
        raise ValueError(f"Invalid row level output evidence: {algorithm}")
    return rows


def _lineage_counts(rows: list[dict]) -> Counter:
    return Counter((row.get("source_feature_id"), row.get("overlay_feature_id")) for row in rows)


def _union_attribute_counts(rows: list[dict], engine: str) -> Counter:
    """Normalize all fixture source/overlay fields by lineage across engine schemas."""
    source_qgis = ("code", "source_feature_id", "zone", "height", "active", "note")
    overlay_qgis = ("code_2", "overlay_feature_id", "name")
    source_rust = tuple(f"input_{i}" for i in range(len(source_qgis)))
    overlay_rust = tuple(f"overlay_{i}" for i in range(len(overlay_qgis)))
    source_fields, overlay_fields = (
        (source_qgis, overlay_qgis) if engine == "QGIS" else (source_rust, overlay_rust)
    )
    values = Counter()
    for row in rows:
        attrs = row.get("attributes")
        if not isinstance(attrs, dict):
            raise ValueError(f"Missing Union attribute evidence: {engine}/attributes")
        for field in source_fields + overlay_fields:
            if field not in attrs:
                raise ValueError(f"Missing Union attribute evidence: {engine}/{field}")
        source_values = tuple(attrs[field] for field in source_fields)
        overlay_values = tuple(attrs[field] for field in overlay_fields)
        if "source_feature_id" not in row or "overlay_feature_id" not in row:
            missing = "source_feature_id" if "source_feature_id" not in row else "overlay_feature_id"
            raise ValueError(f"Missing Union lineage evidence: {engine}/{missing}")
        source_id, overlay_id = row["source_feature_id"], row["overlay_feature_id"]
        if (source_id is not None and not isinstance(source_id, str)
                or overlay_id is not None and not isinstance(overlay_id, str)):
            raise ValueError(f"Invalid Union lineage evidence: {engine}")
        source_code, source_attribute_id = source_values[:2]
        overlay_code, overlay_attribute_id = overlay_values[:2]
        if source_id is None:
            if any(value is not None for value in source_values):
                raise ValueError(f"Unexpected Union source attributes without lineage: {engine}")
            normalized_source = None
        else:
            if source_code != source_id or source_attribute_id != source_id:
                raise ValueError(f"Union source code/lineage mismatch: {engine}")
            if (not isinstance(source_values[2], str)
                    or source_values[3] is not None and type(source_values[3]) is not int
                    or type(source_values[4]) is not bool
                    or source_values[5] is not None and not isinstance(source_values[5], str)):
                raise ValueError(f"Invalid Union source attribute types: {engine}")
            normalized_source = source_values
        if overlay_id is None:
            if any(value is not None for value in overlay_values):
                raise ValueError(f"Unexpected Union overlay attributes without lineage: {engine}")
            normalized_overlay = None
        else:
            if overlay_code != overlay_id or overlay_attribute_id != overlay_id:
                raise ValueError(f"Union overlay code/lineage mismatch: {engine}")
            if not isinstance(overlay_values[2], str):
                raise ValueError(f"Invalid Union overlay attribute types: {engine}")
            normalized_overlay = overlay_values
        try:
            key = (
                source_id, overlay_id,
                json.dumps(normalized_source, ensure_ascii=False, allow_nan=False),
                json.dumps(normalized_overlay, ensure_ascii=False, allow_nan=False),
            )
        except (TypeError, ValueError) as exc:
            raise ValueError(f"Invalid Union attribute evidence: {engine}") from exc
        values[key] += 1
    return values


def _least_ring_rotation(ring: tuple[tuple[Decimal, Decimal], ...]) -> tuple:
    """Return the lexicographically least cyclic rotation in linear time."""
    size = len(ring)
    doubled = ring + ring
    first, second, offset = 0, 1, 0
    while first < size and second < size and offset < size:
        left, right = doubled[first + offset], doubled[second + offset]
        if left == right:
            offset += 1
            continue
        if left > right:
            first += offset + 1
            if first <= second:
                first = second + 1
        else:
            second += offset + 1
            if second <= first:
                second = first + 1
        offset = 0
    start = min(first, second)
    return doubled[start:start + size]


def _polygon_signature(row: dict, algorithm: str) -> tuple:
    """Parse and canonicalize a 2D Polygon/MultiPolygon without losing topology."""
    wkt = row.get("wkt")
    if not isinstance(wkt, str):
        raise ValueError(f"Missing geometry WKT evidence: {algorithm}")
    token_pattern = re.compile(
        r"MULTIPOLYGON|POLYGON|[(),]|[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][-+]?\d+)?",
        re.IGNORECASE,
    )
    tokens = []
    cursor = 0
    for match in token_pattern.finditer(wkt):
        separator = wkt[cursor:match.start()]
        if separator.strip():
            raise ValueError(f"Invalid 2D polygon WKT: {algorithm}")
        token = match.group(0)
        is_number = token[0].isdigit() or token[0] in "+-."
        previous_is_number = bool(tokens) and (
            tokens[-1][0].isdigit() or tokens[-1][0] in "+-."
        )
        if is_number and previous_is_number and not separator:
            raise ValueError(f"Invalid 2D polygon WKT: {algorithm}")
        tokens.append(token.upper() if token[0].isalpha() else token)
        cursor = match.end()
    if wkt[cursor:].strip() or not tokens:
        raise ValueError(f"Invalid 2D polygon WKT: {algorithm}")

    position = 0

    def fail() -> None:
        raise ValueError(f"Invalid 2D polygon WKT: {algorithm}")

    def peek():
        return tokens[position] if position < len(tokens) else None

    def expect(token: str) -> None:
        nonlocal position
        if peek() != token:
            fail()
        position += 1

    def coordinate_number() -> Decimal:
        nonlocal position
        token = peek()
        if token is None or token in {"(", ")", ","}:
            fail()
        position += 1
        try:
            value = Decimal(token)
            if not value.is_finite():
                fail()
            # GEOS/PostGIS and QGIS use IEEE-754 binary64 XY coordinates.
            # QGIS fixed-decimal and Rust shortest-roundtrip WKT can spell the
            # very same binary value differently. Compare that value exactly,
            # not a decimal grid or epsilon: adjacent floats stay distinct,
            # including the one-ULP overlay sliver in this fixture.
            binary = float(value)
            if not math.isfinite(binary) or (binary == 0 and not value.is_zero()):
                fail()
            return Decimal.from_float(binary) if binary else Decimal(0)
        except (InvalidOperation, ValueError, OverflowError):
            fail()

    def canonical_ring(points: list[tuple[Decimal, Decimal]]) -> tuple:
        if len(points) < 4 or points[0] != points[-1]:
            fail()
        open_ring = tuple(points[:-1])
        if len(set(open_ring)) < 3:
            fail()
        forward = _least_ring_rotation(open_ring)
        reverse = _least_ring_rotation(tuple(reversed(open_ring)))
        return min(forward, reverse)

    def read_ring() -> tuple:
        expect("(")
        points = [(coordinate_number(), coordinate_number())]
        while peek() == "," and position + 1 < len(tokens) and tokens[position + 1] != "(":
            expect(",")
            points.append((coordinate_number(), coordinate_number()))
        expect(")")
        return canonical_ring(points)

    def read_polygon() -> tuple:
        expect("(")
        rings = [read_ring()]
        while peek() == ",":
            expect(",")
            rings.append(read_ring())
        expect(")")
        # First ring is the shell. Keep its role separate from sorted holes.
        return (rings[0], *sorted(rings[1:]))

    kind = peek()
    if kind not in {"POLYGON", "MULTIPOLYGON"}:
        fail()
    position += 1
    if kind == "POLYGON":
        polygons = [read_polygon()]
    else:
        expect("(")
        polygons = [read_polygon()]
        while peek() == ",":
            expect(",")
            polygons.append(read_polygon())
        expect(")")
    if position != len(tokens):
        fail()
    return tuple(sorted(polygons))


def _compare_reproject_rows(reference: dict, candidate: dict) -> tuple[list[dict], list[dict]]:
    """Compare Reproject lineage and source attributes across normalized engine schemas."""
    _count(reference, candidate, "mixed_crs_reproject")
    qrows = _rows(reference, "mixed_crs_reproject")
    rrows = _rows(candidate, "mixed_crs_reproject")
    if _lineage_counts(qrows) != _lineage_counts(rrows):
        raise ValueError("Reproject feature lineage mismatch")

    def values(rows: list[dict], field: str, engine: str) -> Counter:
        if any(field not in row or row[field] is None for row in rows):
            raise ValueError(f"Missing Reproject attribute evidence: {engine}/{field}")
        return Counter(row[field] for row in rows)

    qvalues = values(qrows, "source_code", "QGIS")
    rvalues = values(rrows, "code", "Rust")
    if qvalues != rvalues:
        raise ValueError(f"Reproject attribute mismatch: code: QGIS={qvalues}, Rust={rvalues}")
    return qrows, rrows

def compare(qgis_root: Path, rust_root: Path) -> dict:
    qsha = (qgis_root / "candidate-sha.txt").read_text().strip()
    rsha = (rust_root / "candidate-sha.txt").read_text().strip()
    if not re.fullmatch(r"[a-f0-9]{40}", qsha) or qsha != rsha:
        raise ValueError("Evidence must refer to the same exact candidate commit")
    q = json.loads((qgis_root / "reference/qgis-oracle.json").read_text())
    r = json.loads((rust_root / "processing.json").read_text())
    if not str(q["qgis_version"]).startswith("3.44.") or q["crs"] != "EPSG:3857" or r["crs"] != q["crs"]:
        raise ValueError("QGIS version or CRS mismatch")
    fixture = q["fixture_sha256"]
    if not re.fullmatch(r"[a-f0-9]{64}", fixture) or fixture != r["fixture_sha256"]:
        raise ValueError("Fixture manifest digest mismatch")

    checks = []
    for alg in ("buffer", "clip", "dissolve_zone"):
        a, b = q["actual"][alg], r["actual"][alg]
        _count(a, b, alg)
        fields = ["area_m2"] if alg != "dissolve_zone" else sorted(a["areas_m2"])
        if alg == "dissolve_zone" and (set(fields) != {"A", "B"} or set(fields) != set(b["areas_m2"])):
            raise ValueError("Dissolve group mismatch")
        for key in fields:
            x, y = (a[key], b[key]) if alg != "dissolve_zone" else (a["areas_m2"][key], b["areas_m2"][key])
            x, y = _finite_area(x, f"{alg}/{key}"), _finite_area(y, f"{alg}/{key}")
            if not math.isclose(x, y, rel_tol=0, abs_tol=1e-6):
                raise ValueError(f"Area mismatch: {alg}/{key}: QGIS={x}, Rust={y}")
            checks.append({"algorithm": alg, "area": key, "qgis": x, "rust": y, "absolute_delta": abs(x-y)})

    qa, ra = q["actual"]["mixed_crs_union"], r["actual"]["mixed_crs_union"]
    _count(qa, ra, "mixed_crs_union")
    qrows, rrows = _rows(qa, "mixed_crs_union"), _rows(ra, "mixed_crs_union")
    for engine, rows in (("QGIS", qrows), ("Rust", rrows)):
        for row in rows:
            for field in ("source_feature_id", "overlay_feature_id"):
                if field not in row:
                    raise ValueError(f"Missing Union lineage evidence: {engine}/{field}")
    if _lineage_counts(qrows) != _lineage_counts(rrows):
        raise ValueError(
            f"Union lineage mismatch: QGIS={_lineage_counts(qrows)}, Rust={_lineage_counts(rrows)}"
        )
    qattributes = _union_attribute_counts(qrows, "QGIS")
    rattributes = _union_attribute_counts(rrows, "Rust")
    if qattributes != rattributes:
        raise ValueError(f"Union attribute mismatch: QGIS={qattributes}, Rust={rattributes}")
    qgeometry = Counter((
        row.get("source_feature_id"), row.get("overlay_feature_id"),
        _polygon_signature(row, "mixed_crs_union"),
    ) for row in qrows)
    rgeometry = Counter((
        row.get("source_feature_id"), row.get("overlay_feature_id"),
        _polygon_signature(row, "mixed_crs_union"),
    ) for row in rrows)
    if qgeometry != rgeometry:
        raise ValueError(f"Union WKT topology mismatch: QGIS={qgeometry}, Rust={rgeometry}")
    for row in qrows + rrows:
        _finite_area(row.get("area_m2"), "mixed_crs_union")
    qarea, rarea = _finite_area(qa.get("area_m2"), "mixed_crs_union"), _finite_area(ra.get("area_m2"), "mixed_crs_union")
    if not math.isclose(qarea, rarea, rel_tol=0, abs_tol=1e-6):
        raise ValueError(f"Area mismatch: mixed_crs_union: QGIS={qarea}, Rust={rarea}")
    # Compare piece count and area for every source/overlay lineage pair. This
    # catches numerical slivers whose aggregate area is below the area tolerance.
    def piece_summary(rows):
        counts, areas = Counter(), defaultdict(float)
        for row in rows:
            key = (row.get("source_feature_id"), row.get("overlay_feature_id"))
            counts[key] += 1
            areas[key] += _finite_area(row.get("area_m2"), "mixed_crs_union")
        return counts, areas
    qc, qby_area = piece_summary(qrows)
    rc, rby_area = piece_summary(rrows)
    if qc != rc:
        raise ValueError(f"Union pieces per lineage mismatch: QGIS={qc}, Rust={rc}")
    for key in qby_area:
        if not math.isclose(qby_area[key], rby_area[key], rel_tol=0, abs_tol=1e-6):
            raise ValueError(
                f"Union area mismatch for lineage {key}: QGIS={qby_area[key]}, Rust={rby_area[key]}"
            )
    checks.append({"algorithm": "mixed_crs_union", "features": len(qrows), "area_m2": qarea})

    for alg in ("mixed_crs_spatial_join", "reverse_mixed_crs_spatial_join"):
        a, b = q["actual"][alg], r["actual"][alg]
        _count(a, b, alg)
        qrows, rrows = _rows(a, alg), _rows(b, alg)
        qlineage, rlineage = _lineage_counts(qrows), _lineage_counts(rrows)
        if qlineage != rlineage:
            raise ValueError(f"Spatial Join lineage mismatch: {alg}: QGIS={qlineage}, Rust={rlineage}")
        for key in ("source_code", "overlay_code"):
            def attribute_values(rows: list[dict], engine: str) -> Counter:
                if any(key not in row or row[key] is None for row in rows):
                    raise ValueError(
                        f"Missing Spatial Join attribute evidence: {alg}/{engine}/{key}"
                    )
                return Counter(
                    (row.get("source_feature_id"), row.get("overlay_feature_id"), row[key])
                    for row in rows
                )

            qvalues = attribute_values(qrows, "QGIS")
            rvalues = attribute_values(rrows, "Rust")
            if qvalues != rvalues:
                raise ValueError(
                    f"Spatial Join attribute mismatch: {alg}/{key}: QGIS={qvalues}, Rust={rvalues}"
                )
        # JSON object keys cannot be tuples; keep the two IDs and multiplicity
        # as separate fields instead of stringifying or dropping lineage.
        lineage = [
            {"source_feature_id": source, "overlay_feature_id": overlay, "count": count}
            for (source, overlay), count in sorted(
                qlineage.items(), key=lambda item: json.dumps(item[0], ensure_ascii=False)
            )
        ]
        checks.append({"algorithm": alg, "features": len(qrows), "lineage": lineage})

    qa, ra = q["actual"]["mixed_crs_reproject"], r["actual"]["mixed_crs_reproject"]
    if qa.get("crs") != ra.get("crs") or qa.get("crs") != "EPSG:3857":
        raise ValueError(f"Reproject CRS mismatch: QGIS={qa.get('crs')}, Rust={ra.get('crs')}")
    qrows, rrows = _compare_reproject_rows(qa, ra)
    def coordinates_by_lineage(rows: list[dict], engine: str) -> dict[tuple, list[tuple[float, float]]]:
        grouped: dict[tuple, list[tuple[float, float]]] = defaultdict(list)
        for row in rows:
            source_id = row.get("source_feature_id")
            if source_id is None:
                raise ValueError(f"Missing Reproject source lineage: {engine}")
            x, y = row.get("x"), row.get("y")
            if (type(x) not in (int, float) or type(y) not in (int, float)
                    or not math.isfinite(x) or not math.isfinite(y)):
                raise ValueError(f"Invalid reproject coordinate: {engine}")
            grouped[(source_id, row.get("overlay_feature_id"))].append((float(x), float(y)))
        return grouped

    qcoords = coordinates_by_lineage(qrows, "QGIS")
    rcoords = coordinates_by_lineage(rrows, "Rust")
    if qcoords.keys() != rcoords.keys():
        raise ValueError(
            f"Reproject coordinate lineage mismatch: QGIS={qcoords.keys()}, Rust={rcoords.keys()}"
        )
    for lineage, qpoints in qcoords.items():
        rpoints = rcoords[lineage]
        if len(qpoints) != len(rpoints):
            raise ValueError(f"Reproject coordinate count mismatch: {lineage}")
        # Pair coordinates within each feature lineage before applying tolerance;
        # comparing X/Y axes independently can accept swapped point pairs.
        qpoints, rpoints = sorted(qpoints), sorted(rpoints)
        if any(
            not math.isclose(qx, rx, rel_tol=0, abs_tol=1e-6)
            or not math.isclose(qy, ry, rel_tol=0, abs_tol=1e-6)
            for (qx, qy), (rx, ry) in zip(qpoints, rpoints, strict=True)
        ):
            raise ValueError(
                f"Reproject coordinate mismatch for lineage {lineage}: "
                f"QGIS={qpoints}, Rust={rpoints}"
            )
    checks.append({"algorithm": "mixed_crs_reproject", "features": len(qrows), "crs": qa["crs"]})

    return {
        "candidate_commit": qsha, "qgis_version": q["qgis_version"],
        "fixture_sha256": fixture, "checks": checks,
        "scope": "Planar and mixed-CRS processing fixtures for Buffer, Clip, Dissolve, Union, Spatial Join and Reproject; not full UI or QGIS feature parity",
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qgis", required=True, type=Path)
    parser.add_argument("--rust", required=True, type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.qgis, args.rust), indent=2))
