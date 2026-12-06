//! SPEC 089: the mobile/desktop executor against the shared parity fixture that the Web
//! (PostGIS) executor checks in `crates/ovg-storage/tests/spec089_vector_analysis_parity.rs`.
use geo::{CoordsIter, Geometry, HausdorffDistance};
use ovg_mobile_engine::processing::{run, Input, ResultSet};
use ovg_mobile_engine::{AlgorithmId, Error};
use ovg_spatial::{encode_wkb, parse_geojson, parse_xy_wkb, ValidationLimits};
use serde_json::{json, Value};

const FIXTURE: &str =
    include_str!("../../ovg-processing/tests/fixtures/vector_analysis_parity.json");

fn inputs(rows: &Value) -> Vec<Input> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| Input {
            id: r["id"].as_str().unwrap().into(),
            wkb: encode_wkb(&geometry(&r["geometry"]), None).unwrap(),
            attributes: r["attributes"].clone(),
        })
        .collect()
}

fn geometry(value: &Value) -> Geometry<f64> {
    parse_geojson(value, &ValidationLimits::default()).unwrap()
}

fn algorithm(case: &Value) -> AlgorithmId {
    serde_json::from_value(case["algorithm"].clone()).unwrap()
}

fn execute(case: &Value) -> Result<ResultSet, Error> {
    run(
        algorithm(case),
        case["epsg"].as_u64().unwrap() as u32,
        &inputs(&case["input"]),
        &inputs(&case["overlay"]),
        &case["parameters"],
        || false,
        |_| {},
    )
}

fn close(a: &Value, b: &Value, tolerance: f64) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() <= tolerance,
        _ => a == b,
    }
}

#[test]
fn shared_fixture_matches_expected_geometry_ids_and_values() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let tolerance = fixture["tolerance"].as_f64().unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let result = execute(case).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(result.epsg, case["epsg"].as_u64().unwrap() as u32, "{name}");
        let mut actual: Vec<_> = result
            .rows
            .iter()
            .map(|row| {
                let g = parse_xy_wkb(&row.wkb, &ValidationLimits::default())
                    .unwrap()
                    .geometry;
                (row, g)
            })
            .collect();
        let expected = case["expected"].as_array().unwrap();
        assert_eq!(actual.len(), expected.len(), "{name}: row count");
        for want in expected {
            let want_geometry = geometry(&want["geometry"]);
            let found = actual.iter().position(|(row, g)| {
                row.source_ids.first().map(String::as_str) == want["source"].as_str()
                    && row.overlay_ids.first().map(String::as_str) == want["overlay"].as_str()
                    && want["values"].as_object().is_none_or(|values| {
                        values
                            .iter()
                            .all(|(k, v)| close(&row.attributes[k], v, tolerance))
                    })
                    && g.hausdorff_distance(&want_geometry) <= tolerance
                    && (case["vertices"] != true
                        || g.coords_count() == want_geometry.coords_count())
            });
            let index =
                found.unwrap_or_else(|| panic!("{name}: no match for {want} in {actual:?}"));
            actual.remove(index);
        }
    }
}

fn point(id: &str, x: f64, y: f64) -> Input {
    Input {
        id: id.into(),
        wkb: encode_wkb(&Geometry::Point(geo::Point::new(x, y)), None).unwrap(),
        attributes: json!({"name": id}),
    }
}

fn line(id: &str, coords: &[(f64, f64)]) -> Input {
    let g = Geometry::LineString(coords.to_vec().into());
    Input {
        id: id.into(),
        wkb: encode_wkb(&g, None).unwrap(),
        attributes: json!({}),
    }
}

#[test]
fn keeps_attributes_and_explicit_geographic_crs() {
    let result = run(
        AlgorithmId::Centroids,
        4326,
        &[point("a", 105.8, 21.0)],
        &[],
        &json!({}),
        || false,
        |_| {},
    )
    .unwrap();
    assert_eq!(result.epsg, 4326);
    assert_eq!(result.rows[0].attributes, json!({"name": "a"}));
    assert_eq!(result.rows[0].source_ids, ["a"]);
}

#[test]
fn rejects_wrong_families_missing_overlay_and_bad_parameters() {
    let pts = [point("a", 0., 0.), point("b", 1., 1.)];
    let lines = [line("l", &[(0., 0.), (1., 0.)])];
    let unsupported = |r: Result<ResultSet, Error>| matches!(r, Err(Error::Spatial(m)) if m == "UNSUPPORTED_LOCAL_PROCESSING_PROFILE");
    // Clustering needs points, count needs a Point overlay, merge needs equal families.
    assert!(unsupported(run(
        AlgorithmId::Dbscan,
        3857,
        &lines,
        &[],
        &json!({"eps": 1.0}),
        || false,
        |_| {}
    )));
    assert!(unsupported(run(
        AlgorithmId::ConvexHull,
        3857,
        &pts,
        &[],
        &json!({}),
        || false,
        |_| {}
    )));
    assert!(unsupported(run(
        AlgorithmId::MergeLayers,
        3857,
        &pts,
        &lines,
        &json!({}),
        || false,
        |_| {}
    )));
    assert!(matches!(
        run(
            AlgorithmId::NearestNeighbour,
            3857,
            &pts,
            &[],
            &json!({}),
            || false,
            |_| {}
        ),
        Err(Error::InvalidBatch)
    ));
    assert!(matches!(
        run(
            AlgorithmId::Simplify,
            3857,
            &lines,
            &[],
            &json!({"tolerance": "1"}),
            || false,
            |_| {}
        ),
        Err(Error::Spatial(_))
    ));
    assert!(matches!(
        run(
            AlgorithmId::Centroids,
            3857,
            &pts,
            &[],
            &json!({}),
            || true,
            |_| {}
        ),
        Err(Error::Cancelled)
    ));
}

#[test]
fn refuses_work_beyond_the_per_feature_vertex_bound() {
    let long = [line("l", &[(0., 0.), (10_000., 0.)])];
    let densify = run(
        AlgorithmId::Densify,
        3857,
        &long,
        &[],
        &json!({"max_segment_length": 1.0}),
        || false,
        |_| {},
    );
    assert!(matches!(densify, Err(Error::Limit)));
    let along = run(
        AlgorithmId::PointsAlongLines,
        3857,
        &long,
        &[],
        &json!({"distance": 1.0}),
        || false,
        |_| {},
    );
    assert!(matches!(along, Err(Error::Limit)));
    // Each line is under the per-feature bound, but together they pass the 4096-row output limit.
    let dense = [
        line("a", &[(0., 0.), (3000., 0.)]),
        line("b", &[(0., 1.), (3000., 1.)]),
    ];
    let many = run(
        AlgorithmId::PointsAlongLines,
        3857,
        &dense,
        &[],
        &json!({"distance": 1.0}),
        || false,
        |_| {},
    );
    assert!(matches!(many, Err(Error::Limit)));
    let fine = run(
        AlgorithmId::PointsAlongLines,
        3857,
        &long,
        &[],
        &json!({"distance": 2500.0}),
        || false,
        |_| {},
    )
    .unwrap();
    assert_eq!(fine.rows.len(), 5);
}

#[test]
fn kmeans_caps_clusters_at_point_count() {
    let pts = [point("b", 0., 0.), point("a", 5., 5.)];
    let r = run(
        AlgorithmId::Kmeans,
        3857,
        &pts,
        &[],
        &json!({"clusters": 10}),
        || false,
        |_| {},
    )
    .unwrap();
    let ids: Vec<_> = r
        .rows
        .iter()
        .map(|r| r.attributes["cluster_id"].clone())
        .collect();
    assert_eq!(ids, [json!(2), json!(1)]);
}
