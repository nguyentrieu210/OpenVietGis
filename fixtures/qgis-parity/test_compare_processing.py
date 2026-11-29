"""Fail-closed checks for independent planar and mixed-CRS processing comparison."""
import json
import tempfile
import unittest
from pathlib import Path

from compare_processing import compare, _polygon_signature


def union_rows():
    return [
        {"source_feature_id": "p1", "overlay_feature_id": "clip", "area_m2": 5000,
         "wkt": "MULTIPOLYGON (((50.00000000000000711 0, 50.00000000000000711 100, 100 100, 100 0, 50.00000000000000711 0)))"},
        {"source_feature_id": "p2", "overlay_feature_id": "clip", "area_m2": 5000,
         "wkt": "MULTIPOLYGON (((100 0, 100 100, 150 100, 150 0, 100 0)))"},
        {"source_feature_id": "p1", "overlay_feature_id": None, "area_m2": 5000,
         "wkt": "MULTIPOLYGON (((0 0, 0 100, 50.00000000000000711 100, 50.00000000000000711 0, 0 0)))"},
        {"source_feature_id": "p2", "overlay_feature_id": None, "area_m2": 5000,
         "wkt": "MULTIPOLYGON (((200 100, 200 0, 150 0, 150 100, 200 100)))"},
        {"source_feature_id": "p3", "overlay_feature_id": None, "area_m2": 10000,
         "wkt": "MULTIPOLYGON (((200 0, 300 0, 300 100, 200 100, 200 0)))"},
        {"source_feature_id": None, "overlay_feature_id": "clip", "area_m2": 1.9184653865522705e-12,
         "wkt": "MULTIPOLYGON (((50.00000000000000711 100, 50.00000000000000711 100.00000000000001421, 150 100.00000000000001421, 150 100, 100 100, 50.00000000000000711 100)))"},
    ]


class ComparisonTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        self.qgis, self.rust = root / "qgis", root / "rust"
        (self.qgis / "reference").mkdir(parents=True)
        self.rust.mkdir()
        for directory in (self.qgis, self.rust):
            (directory / "candidate-sha.txt").write_text("a" * 40)
        self.q = {
            "qgis_version": "3.44.16", "crs": "EPSG:3857", "fixture_sha256": "b" * 64,
            "actual": {
                "buffer": {"features": 1, "area_m2": 312.1445152258},
                "clip": {"features": 2, "area_m2": 10000},
                "dissolve_zone": {"features": 2, "areas_m2": {"A": 20000, "B": 10000}},
                "mixed_crs_union": {"features": 6, "area_m2": 30000.000000000004, "rows": union_rows()},
                "mixed_crs_spatial_join": {"features": 1, "rows": [
                    {"source_feature_id": "pt", "overlay_feature_id": "p1",
                     "source_code": "pt", "overlay_code": "p1"}]},
                "reverse_mixed_crs_spatial_join": {"features": 1, "rows": [
                    {"source_feature_id": "pt", "overlay_feature_id": "p1",
                     "source_code": "pt", "overlay_code": "p1"}]},
                "mixed_crs_reproject": {"crs": "EPSG:3857", "features": 1, "rows": [
                    {"source_feature_id": "pt", "overlay_feature_id": None,
                     "source_code": "pt", "x": 50.0, "y": 50.0}]},
            },
        }
        source_values = {
            "p1": ["p1", "p1", "A", 2, True, "Ô thử A"],
            "p2": ["p2", "p2", "A", 10, False, None],
            "p3": ["p3", "p3", "B", None, True, "Ô thử B"],
        }
        for row in self.q["actual"]["mixed_crs_union"]["rows"]:
            source = source_values.get(row["source_feature_id"])
            overlay_id = row["overlay_feature_id"]
            overlay = [overlay_id, overlay_id, "Clip"] if overlay_id is not None else [None, None, None]
            values = (source or [None] * 6) + overlay
            row["attributes"] = {
                "code": values[0], "source_feature_id": values[1], "zone": values[2],
                "height": values[3], "active": values[4], "note": values[5],
                "code_2": values[6], "overlay_feature_id": values[7], "name": values[8],
            }
        self.r = json.loads(json.dumps(self.q))
        del self.r["qgis_version"]
        for row in self.r["actual"]["mixed_crs_union"]["rows"]:
            qgis_attrs = row["attributes"]
            row["attributes"] = {
                "source_feature_id": row["source_feature_id"],
                "overlay_feature_id": row["overlay_feature_id"],
                **{f"input_{i}": qgis_attrs[field] for i, field in enumerate(
                    ("code", "source_feature_id", "zone", "height", "active", "note")
                )},
                **{f"overlay_{i}": qgis_attrs[field] for i, field in enumerate(
                    ("code_2", "overlay_feature_id", "name")
                )},
            }
        reproject = self.r["actual"]["mixed_crs_reproject"]["rows"][0]
        reproject["code"] = reproject.pop("source_code")

    def run_compare(self):
        (self.qgis / "reference/qgis-oracle.json").write_text(json.dumps(self.q))
        (self.rust / "processing.json").write_text(json.dumps(self.r))
        result = compare(self.qgis, self.rust)
        # Exercise the same serialization used by the command-line CI report.
        return json.loads(json.dumps(result, allow_nan=False))

    def test_matching_measurements_and_lineage(self):
        # QGIS and Rust may serialize a ring in a different start order and as
        # Polygon versus MultiPolygon; coordinates and lineage must still match.
        self.r["actual"]["mixed_crs_union"]["rows"][0]["wkt"] = (
            "POLYGON ((100 0, 50.000000000000007110 0, "
            "50.000000000000007110 100, 100 100, 100 0))"
        )
        self.assertEqual(len(self.run_compare()["checks"]), 8)


    def test_polygon_signature_ignores_ring_start_winding_and_component_order(self):
        first = {
            "wkt": "MULTIPOLYGON (((0 0, 10 0, 10 10, 0 10, 0 0), "
                   "(1 1, 1 2, 2 2, 2 1, 1 1), "
                   "(5 5, 5 6, 6 6, 6 5, 5 5)), "
                   "((20 20, 22 20, 22 22, 20 22, 20 20)))"
        }
        equivalent = {
            "wkt": "MULTIPOLYGON (((22.0 22, 22 20, 20 20, 20 22, 22 22)), "
                   "((10 10, 10 0, 0 0, 0 10, 10 10), "
                   "(6 6, 6 5, 5 5, 5 6, 6 6), "
                   "(2 2, 2 1, 1 1, 1 2, 2 2)))"
        }
        self.assertEqual(
            _polygon_signature(first, "test"),
            _polygon_signature(equivalent, "test"),
        )

    def test_report_preserves_spatial_join_lineage_in_json(self):
        report = self.run_compare()
        checks = {check["algorithm"]: check for check in report["checks"]}
        for algorithm in ("mixed_crs_spatial_join", "reverse_mixed_crs_spatial_join"):
            self.assertEqual(checks[algorithm]["lineage"], [
                {"source_feature_id": "pt", "overlay_feature_id": "p1", "count": 1}
            ])

    def test_union_wkt_binary64_roundtrip_spellings_match(self):
        # Reproduce the independently measured QGIS/Rust artifact spellings.
        for row in self.r["actual"]["mixed_crs_union"]["rows"]:
            row["wkt"] = row["wkt"].replace(
                "50.00000000000000711", "50.00000000000001"
            ).replace("100.00000000000001421", "100.00000000000001")
        self.assertEqual(len(self.run_compare()["checks"]), 8)

    def test_union_wkt_adjacent_binary64_values_are_not_equal(self):
        # The short Rust spelling is one ULP above 50. Zero tolerance
        # still rejects replacing that coordinate by exactly 50.
        row = self.r["actual"]["mixed_crs_union"]["rows"][0]
        row["wkt"] = row["wkt"].replace("50.00000000000000711", "50")
        with self.assertRaisesRegex(ValueError, "Union WKT topology mismatch"):
            self.run_compare()

    def test_polygon_signature_preserves_edge_topology(self):
        square = {"wkt": "POLYGON ((0 0, 4 0, 4 4, 0 4, 0 0))"}
        crossed = {"wkt": "POLYGON ((0 0, 4 4, 4 0, 0 4, 0 0))"}
        self.assertEqual(
            sorted({(0, 0), (4, 0), (4, 4), (0, 4)}),
            sorted({(0, 0), (4, 4), (4, 0), (0, 4)}),
        )
        self.assertNotEqual(
            _polygon_signature(square, "test"),
            _polygon_signature(crossed, "test"),
        )

    def test_polygon_signature_preserves_hole_roles(self):
        holed = {
            "wkt": "POLYGON ((0 0, 10 0, 10 10, 0 10, 0 0), "
                   "(2 2, 2 4, 4 4, 4 2, 2 2))"
        }
        separate_component = {
            "wkt": "MULTIPOLYGON (((0 0, 10 0, 10 10, 0 10, 0 0)), "
                   "((2 2, 2 4, 4 4, 4 2, 2 2)))"
        }
        self.assertNotEqual(
            _polygon_signature(holed, "test"),
            _polygon_signature(separate_component, "test"),
        )


    def test_polygon_signature_preserves_sub_ulp_overlay_sliver(self):
        sliver = {
            "wkt": "POLYGON ((50.00000000000000711 100, "
                   "50.00000000000000711 100.00000000000001421, "
                   "150 100.00000000000001421, 150 100, 100 100, "
                   "50.00000000000000711 100))"
        }
        collapsed = {
            "wkt": "POLYGON ((50.00000000000000711 100, "
                   "50.00000000000000711 100, 150 100, 150 100, "
                   "100 100, 50.00000000000000711 100))"
        }
        self.assertNotEqual(
            _polygon_signature(sliver, "test"),
            _polygon_signature(collapsed, "test"),
        )

    def test_polygon_signature_rejects_malformed_or_unsupported_wkt(self):
        for wkt in (
            "POLYGON ((0 0, 4 0, 4 4, 0 4))",
            "POLYGON ((0 0, 4 0, 0 0))",
            "POLYGON Z ((0 0 1, 4 0 1, 4 4 1, 0 4 1, 0 0 1))",
            "LINESTRING (0 0, 4 4)",
            "POLYGON ((0 0, NaN 0, 4 4, 0 4, 0 0))",
            "POLYGON ((0-1 0, 4 0, 4 4, 0 4, 0 0))",
            "POLYGON ((0 0, 1e999 0, 4 4, 0 0))",
            "POLYGON ((0 0, 1e-999 0, 4 4, 0 0))",
        ):
            with self.subTest(wkt=wkt), self.assertRaisesRegex(
                ValueError, "Invalid 2D polygon WKT"
            ):
                _polygon_signature({"wkt": wkt}, "test")

    def test_commit_mismatch(self):
        (self.rust / "candidate-sha.txt").write_text("c" * 40)
        with self.assertRaisesRegex(ValueError, "commit"):
            self.run_compare()

    def test_fixture_mismatch(self):
        self.r["fixture_sha256"] = "c" * 64
        with self.assertRaisesRegex(ValueError, "digest"):
            self.run_compare()

    def test_area_mismatch(self):
        self.r["actual"]["clip"]["area_m2"] += 0.01
        with self.assertRaisesRegex(ValueError, "Area mismatch"):
            self.run_compare()

    def test_nonfinite_area(self):
        self.r["actual"]["buffer"]["area_m2"] = float("nan")
        with self.assertRaisesRegex(ValueError, "Invalid area"):
            self.run_compare()

    def test_group_mismatch(self):
        self.r["actual"]["dissolve_zone"]["areas_m2"] = {"A": 30000}
        with self.assertRaisesRegex(ValueError, "group mismatch"):
            self.run_compare()

    def test_count_mismatch(self):
        self.r["actual"]["clip"]["features"] = 1
        with self.assertRaisesRegex(ValueError, "Feature count mismatch"):
            self.run_compare()

    def test_union_sliver_count_mismatch(self):
        self.r["actual"]["mixed_crs_union"]["features"] += 1
        self.r["actual"]["mixed_crs_union"]["rows"].append({
            "source_feature_id": None, "overlay_feature_id": "clip", "area_m2": 1e-12,
        })
        with self.assertRaisesRegex(ValueError, "mixed_crs_union"):
            self.run_compare()

    def test_union_lineage_mismatch(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["source_feature_id"] = "wrong"
        with self.assertRaisesRegex(ValueError, "Union lineage mismatch"):
            self.run_compare()

    def test_union_source_schema_attribute_mismatch(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["input_2"] = "wrong-zone"
        with self.assertRaisesRegex(ValueError, "Union attribute mismatch"):
            self.run_compare()

    def test_union_overlay_schema_attribute_mismatch(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["overlay_2"] = "wrong-name"
        with self.assertRaisesRegex(ValueError, "Union attribute mismatch"):
            self.run_compare()

    def test_union_missing_qgis_attribute(self):
        del self.q["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["code_2"]
        with self.assertRaisesRegex(ValueError, "Missing Union attribute evidence: QGIS/code_2"):
            self.run_compare()

    def test_union_missing_rust_attribute(self):
        del self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["input_0"]
        with self.assertRaisesRegex(ValueError, "Missing Union attribute evidence: Rust/input_0"):
            self.run_compare()

    def test_union_source_code_must_match_lineage(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["input_0"] = None
        with self.assertRaisesRegex(ValueError, "Union source code/lineage mismatch"):
            self.run_compare()

    def test_union_overlay_code_must_match_lineage(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["overlay_0"] = None
        with self.assertRaisesRegex(ValueError, "Union overlay code/lineage mismatch"):
            self.run_compare()

    def test_union_missing_qgis_source_detail(self):
        del self.q["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["height"]
        with self.assertRaisesRegex(ValueError, "Missing Union attribute evidence: QGIS/height"):
            self.run_compare()

    def test_union_missing_rust_overlay_detail(self):
        del self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["overlay_2"]
        with self.assertRaisesRegex(ValueError, "Missing Union attribute evidence: Rust/overlay_2"):
            self.run_compare()

    def test_union_unmatched_source_has_null_attributes(self):
        self.r["actual"]["mixed_crs_union"]["rows"][5]["attributes"]["input_2"] = "A"
        with self.assertRaisesRegex(ValueError, "Unexpected Union source attributes without lineage"):
            self.run_compare()

    def test_union_unmatched_overlay_has_null_attributes(self):
        self.r["actual"]["mixed_crs_union"]["rows"][2]["attributes"]["overlay_2"] = "Clip"
        with self.assertRaisesRegex(ValueError, "Unexpected Union overlay attributes without lineage"):
            self.run_compare()

    def test_union_missing_qgis_lineage_key(self):
        del self.q["actual"]["mixed_crs_union"]["rows"][0]["source_feature_id"]
        with self.assertRaisesRegex(ValueError, "Missing Union lineage evidence: QGIS/source_feature_id"):
            self.run_compare()

    def test_union_missing_rust_lineage_key(self):
        del self.r["actual"]["mixed_crs_union"]["rows"][0]["overlay_feature_id"]
        with self.assertRaisesRegex(ValueError, "Missing Union lineage evidence: Rust/overlay_feature_id"):
            self.run_compare()

    def test_union_source_zone_cannot_be_null(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["input_2"] = None
        with self.assertRaisesRegex(ValueError, "Invalid Union source attribute types"):
            self.run_compare()

    def test_union_invalid_source_attribute_type(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["attributes"]["input_4"] = "true"
        with self.assertRaisesRegex(ValueError, "Invalid Union source attribute types"):
            self.run_compare()

    def test_union_attributes_remain_bound_to_lineage(self):
        rows = self.r["actual"]["mixed_crs_union"]["rows"]
        # p1 and p2 share zone A; their heights are distinct.
        first, second = rows[0]["attributes"], rows[1]["attributes"]
        self.assertNotEqual(first["input_3"], second["input_3"])
        first["input_3"], second["input_3"] = second["input_3"], first["input_3"]
        with self.assertRaisesRegex(ValueError, "Union attribute mismatch"):
            self.run_compare()

    def test_union_wkt_coordinate_mismatch(self):
        self.r["actual"]["mixed_crs_union"]["rows"][0]["wkt"] = (
            "POLYGON ((100 0, 50 0, 50 99.9, 100 100, 100 0))"
        )
        with self.assertRaisesRegex(ValueError, "Union WKT topology mismatch"):
            self.run_compare()

    def test_spatial_join_attributes_mismatch(self):
        self.r["actual"]["mixed_crs_spatial_join"]["rows"][0]["overlay_code"] = "wrong"
        with self.assertRaisesRegex(ValueError, "Spatial Join attribute mismatch"):
            self.run_compare()

    def test_spatial_join_missing_qgis_source_code(self):
        del self.q["actual"]["mixed_crs_spatial_join"]["rows"][0]["source_code"]
        with self.assertRaisesRegex(
            ValueError, "Missing Spatial Join attribute evidence: mixed_crs_spatial_join/QGIS/source_code"
        ):
            self.run_compare()

    def test_spatial_join_missing_rust_overlay_code(self):
        del self.r["actual"]["mixed_crs_spatial_join"]["rows"][0]["overlay_code"]
        with self.assertRaisesRegex(
            ValueError, "Missing Spatial Join attribute evidence: mixed_crs_spatial_join/Rust/overlay_code"
        ):
            self.run_compare()

    def test_reproject_code_schema_mapping(self):
        self.r["actual"]["mixed_crs_reproject"]["rows"][0]["code"] = "pt"
        self.assertEqual(len(self.run_compare()["checks"]), 8)

    def test_reproject_attribute_mismatch(self):
        self.r["actual"]["mixed_crs_reproject"]["rows"][0]["code"] = "wrong"
        with self.assertRaisesRegex(ValueError, "Reproject attribute mismatch: code"):
            self.run_compare()

    def test_reproject_missing_qgis_attribute(self):
        del self.q["actual"]["mixed_crs_reproject"]["rows"][0]["source_code"]
        with self.assertRaisesRegex(ValueError, "Missing Reproject attribute evidence: QGIS/source_code"):
            self.run_compare()

    def test_reproject_count_mismatch(self):
        self.r["actual"]["mixed_crs_reproject"]["features"] = 2
        with self.assertRaisesRegex(ValueError, "Feature count mismatch: mixed_crs_reproject"):
            self.run_compare()

    def test_reproject_lineage_mismatch(self):
        self.r["actual"]["mixed_crs_reproject"]["rows"][0]["source_feature_id"] = "wrong"
        with self.assertRaisesRegex(ValueError, "Reproject feature lineage mismatch"):
            self.run_compare()

    def test_reproject_swapped_coordinate_pairs_fail(self):
        qrows = self.q["actual"]["mixed_crs_reproject"]["rows"]
        rrows = self.r["actual"]["mixed_crs_reproject"]["rows"]
        qrows.append({
            "source_feature_id": "pt2", "overlay_feature_id": None,
            "source_code": "pt2", "x": 60.0, "y": 60.0,
        })
        rrows.append({
            "source_feature_id": "pt2", "overlay_feature_id": None,
            "code": "pt2", "x": 60.0, "y": 60.0,
        })
        self.q["actual"]["mixed_crs_reproject"]["features"] = 2
        self.r["actual"]["mixed_crs_reproject"]["features"] = 2
        rrows[0]["x"], rrows[0]["y"] = 60.0, 60.0
        rrows[1]["x"], rrows[1]["y"] = 50.0, 50.0
        with self.assertRaisesRegex(ValueError, "Reproject coordinate mismatch"):
            self.run_compare()

    def test_reproject_coordinate_mismatch(self):
        self.r["actual"]["mixed_crs_reproject"]["rows"][0]["x"] += 0.1
        with self.assertRaisesRegex(ValueError, "Reproject coordinate mismatch"):
            self.run_compare()


if __name__ == "__main__":
    unittest.main()
