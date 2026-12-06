import assert from "node:assert/strict";
import test from "node:test";
import { DISPLAY_CRS, EXCHANGE_CRS, findCrs, projectForDisplay, displayCrsWarning } from "./src/crs-display.ts";

const near = (a, b, tol) => assert.ok(Math.abs(a - b) <= tol, `${a} vs ${b} (±${tol})`);

test("UTM 48N: central meridian, meridian arc and symmetry", () => {
  const utm = findCrs("EPSG:32648");
  const [x0, y0] = projectForDisplay(105, 0, utm);
  near(x0, 500000, 1e-6); near(y0, 0, 1e-6);
  // WGS 84 meridian arc to 10° = 1 105 854.83 m, times k0 0.9996
  near(projectForDisplay(105, 10, utm)[1], 1105854.83 * 0.9996, 0.05);
  const [e, n] = projectForDisplay(106.7, 10.776, utm), [w] = projectForDisplay(103.3, 10.776, utm);
  near(e - 500000, 500000 - w, 1e-6); assert.ok(e > 685000 && e < 687000 && n > 1190000 && n < 1193000);
});

test("Web Mercator origin and geographic pass-through", () => {
  const [x, y] = projectForDisplay(0, 0, findCrs("EPSG:3857"));
  near(x, 0, 1e-6); near(y, 0, 1e-6);
  assert.deepEqual(projectForDisplay(105, 21, findCrs("EPSG:4326")), [105, 21]);
});

test("VN-2000 TM-3 differs from WGS 84 TM-3 by the datum shift only (tens to a few hundred metres)", () => {
  const vn = projectForDisplay(105.75, 10.8, findCrs("VN2000-TM3-105.75"));
  near(vn[0], 500000, 400); // on the central meridian
  assert.ok(vn[1] > 1_190_000 && vn[1] < 1_196_000);
});

test("PROJ control point, explicit VN2000 parameters, and conservative display extent",()=>{
  // Independent cs2cs output on the fixture coordinate, not a cadastral control point.
  const p=projectForDisplay(106.7,10.776,findCrs("EPSG:32648"));
  near(p[0],685878.879904,.01);near(p[1],1191727.524344,.01);
  // SPEC 086: EPSG:6960 (coordinate frame), the operation stored data uses. The former
  // 549016.708826/1191718.033723 was PROJ's default operation here, ~0.54 m off EPSG:6960.
  const v=projectForDisplay(106.7,10.776,findCrs("VN2000-TM3-106.25"));
  near(v[0],549016.201447,.01);near(v[1],1191717.833847,.01);
  assert.equal(displayCrsWarning(106.7,10.776,findCrs("VN2000-TM3-106.25")),null);
  assert.ok(displayCrsWarning(110,10,findCrs("VN2000-TM3-106.25")));
  assert.ok(displayCrsWarning(105,-1,findCrs("EPSG:32648")));
  assert.ok(displayCrsWarning(0,89,findCrs("EPSG:3857")));
});

// PostGIS ST_TransformPipeline(EPSG::6960) then the zone projection, from
// crates/ovg-spatial/tests/fixtures/vn2000_postgis_differential.json (wgs84_input -> wgs84_input_to_projected).
const CONTROLS = [
  ["utm48-north", 3405, [103.501892881, 21.499042874], [344618.7896252613, 2378231.1999719082]],
  ["utm49-south", 3406, [109.301784869, 11.998965639], [314914.56933520606, 1327124.6431572398]],
  ["danang", 5899, [108.201821269, 16.048976346], [548149.0842427637, 1775050.9399307934]],
  ["dongnai", 5899, [107.051786264, 10.948979528], [423491.71933249815, 1210902.9795270287]],
  ["laichau", 9205, [103.461904962, 22.399048495], [547361.8535406347, 2477918.312973532]],
  ["kiengiang", 9207, [104.98178573, 9.99899048], [552622.2146161373, 1105782.5243962714]],
  ["hanoi-9209", 9209, [105.851882673, 21.029014035], [536378.8958757811, 2326205.619474708]],
  ["hcmc", 9210, [106.701786246, 10.778981497], [603893.4758077493, 1192172.8533075717]],
  ["namdinh", 9212, [106.171874281, 20.419008017], [491651.4946967587, 2258639.309282064]],
  ["phuyen", 9218, [109.301792502, 13.088965463], [586750.2960575335, 1447659.9887403569]],
];

test("SPEC 086: status bar VN-2000 coordinates match PostGIS EPSG:6960 within 5 cm", () => {
  for (const [id, epsg, [lon, lat], [x, y]] of CONTROLS) {
    const [px, py] = projectForDisplay(lon, lat, DISPLAY_CRS.find(c => c.epsg === epsg));
    assert.ok(Math.hypot(px - x, py - y) <= 0.05, `${id}: ${Math.hypot(px - x, py - y)} m`);
  }
});

test("SPEC 086: exchange CRS list covers every VN-2000 zone by province; UTM is exchange-only", () => {
  assert.deepEqual(EXCHANGE_CRS.map(c => c.code).sort((a, b) => a - b), [3405, 3406, 3857, 4326, 4756, 5896, 5897, 5898, 5899, 9205, 9206, 9207, 9208, 9209, 9210, 9211, 9212, 9213, 9214, 9215, 9216, 9217, 9218, 32648, 32649]);
  assert.deepEqual(EXCHANGE_CRS.filter(c => !c.storage).map(c => c.code), [32648, 32649]);
  assert.ok(EXCHANGE_CRS.find(c => c.code === 9212).label.includes("Bình Phước"));
  assert.ok(EXCHANGE_CRS.find(c => c.code === 5899).label.includes("Quảng Ninh"));
});
