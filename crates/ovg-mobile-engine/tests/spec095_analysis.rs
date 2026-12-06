//! SPEC 095 edge cases on the mobile/desktop executor. The answers themselves are in the shared
//! parity fixture checked by `spec089_analysis.rs` (and by PostGIS on Web).
use geo::{Geometry, Point};
use ovg_mobile_engine::processing::{run, Input, ResultSet};
use ovg_mobile_engine::{AlgorithmId, Error};
use ovg_spatial::encode_wkb;
use serde_json::{json, Value};

fn point(id: &str, x: f64, y: f64, attributes: Value) -> Input {
    Input {
        id: id.into(),
        wkb: encode_wkb(&Geometry::Point(Point::new(x, y)), None).unwrap(),
        attributes,
    }
}

fn exec(
    tool: AlgorithmId,
    input: &[Input],
    overlay: &[Input],
    params: Value,
) -> Result<ResultSet, Error> {
    run(tool, 3857, input, overlay, &params, || false, |_| {})
}

#[test]
fn degenerate_point_sets() {
    let same = [point("a", 1., 1., json!({})), point("b", 1., 1., json!({}))];
    // Like ST_VoronoiPolygons: one distinct point gives no cells.
    assert!(exec(
        AlgorithmId::Voronoi,
        &same,
        &[],
        json!({"buffer_percent": 10})
    )
    .unwrap()
    .rows
    .is_empty());
    let line: Vec<Input> = (0..3)
        .map(|i| point(&format!("p{i}"), f64::from(i), 0., json!({})))
        .collect();
    // Collinear points: strips of Voronoi cells, no Delaunay triangle.
    assert_eq!(
        exec(
            AlgorithmId::Voronoi,
            &line,
            &[],
            json!({"buffer_percent": 10})
        )
        .unwrap()
        .rows
        .len(),
        3
    );
    assert!(exec(AlgorithmId::Delaunay, &line, &[], json!({}))
        .unwrap()
        .rows
        .is_empty());
}

#[test]
fn grid_sample_and_row_bounds_are_refused() {
    let pts: Vec<Input> = (0..3)
        .map(|i| {
            point(
                &format!("p{i}"),
                f64::from(i),
                f64::from(i % 2),
                json!({"z": i}),
            )
        })
        .collect();
    assert!(matches!(
        exec(
            AlgorithmId::KdeHeatmap,
            &pts,
            &[],
            json!({"radius": 1.0, "cell_size": 0.001})
        ),
        Err(Error::Limit)
    ));
    assert!(matches!(
        exec(AlgorithmId::Kriging, &pts, &[], json!({"field": "z", "cell_size": 1.0})),
        Err(Error::Spatial(m)) if m.contains("kriging needs")
    ));
    assert!(matches!(
        exec(AlgorithmId::Hotspot, &pts, &[], json!({"field": "z"})),
        Err(Error::Spatial(m)) if m.contains("distance is required")
    ));
    let many: Vec<Input> = (0..128)
        .map(|i| point(&format!("q{i}"), f64::from(i), 0., json!({})))
        .collect();
    assert!(matches!(
        exec(AlgorithmId::DistanceMatrix, &many, &many, json!({})),
        Err(Error::Limit)
    ));
}

#[test]
fn hotspot_rows_keep_the_input_attributes() {
    let pts = [
        point("a", 0., 0., json!({"v": 1})),
        point("b", 1., 0., json!({"v": 3})),
        point("c", 5., 0., json!({"v": 8})),
    ];
    let rows = exec(
        AlgorithmId::Hotspot,
        &pts,
        &[],
        json!({"field": "v", "distance": 1.0}),
    )
    .unwrap()
    .rows;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].attributes["input"], json!({"v": 1}));
    assert_eq!(rows[2].source_ids, ["c"]);
}
