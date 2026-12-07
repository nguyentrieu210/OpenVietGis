//! SPEC 101 / ADR-016: one storage CRS per layer store; WGS 84 at the display and edit boundary.
use ovg_local_storage::{Error, LocalStore, Mutation};
use ovg_spatial::{transform_national, Coord2D};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::PathBuf;
use uuid::Uuid;

const QUOTA: u64 = 32 * 1024 * 1024;
/// Hanoi parcel corners in WGS 84; EPSG:5897 is VN-2000 / TM-3 zone 105°E.
const PARCEL: [(f64, f64); 5] = [
    (105.85, 21.03),
    (105.851, 21.03),
    (105.851, 21.031),
    (105.85, 21.031),
    (105.85, 21.03),
];

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("ovg-crs-{}", Uuid::new_v4()));
    std::fs::create_dir(&d).unwrap();
    d
}
fn to(srid: u32, (x, y): (f64, f64)) -> (f64, f64) {
    let p = transform_national(4326, srid, Coord2D::new(x, y)).unwrap();
    (p.x, p.y)
}
fn polygon(ring: &[(f64, f64)]) -> Vec<u8> {
    let mut v = vec![1, 3, 0, 0, 0, 1, 0, 0, 0];
    v.extend((ring.len() as u32).to_le_bytes());
    for (x, y) in ring {
        v.extend(x.to_le_bytes());
        v.extend(y.to_le_bytes());
    }
    v
}
/// Vertices of a one-ring polygon or a point, as written by `encode_wkb`.
fn coords(wkb: &[u8]) -> Vec<(f64, f64)> {
    let f = |i: usize| f64::from_le_bytes(wkb[i..i + 8].try_into().unwrap());
    if wkb[1] == 1 {
        return vec![(f(5), f(13))];
    }
    (0..u32::from_le_bytes(wkb[9..13].try_into().unwrap()) as usize)
        .map(|i| (f(13 + 16 * i), f(21 + 16 * i)))
        .collect()
}
fn insert(s: &LocalStore, wkb: Vec<u8>) -> Result<Uuid, Error> {
    let id = Uuid::new_v4();
    s.apply(&Mutation {
        operation_id: Uuid::new_v4(),
        feature_id: id,
        expected_revision: 0,
        wkb: Some(wkb),
        attributes: json!({"so_thua": 12}),
    })?;
    Ok(id)
}
fn schema(p: &PathBuf) -> (i64, i64) {
    let c = Connection::open(p).unwrap();
    let v = c
        .query_row("SELECT schema_version FROM ovg_local_metadata", [], |r| {
            r.get(0)
        })
        .unwrap();
    let s = c
        .query_row(
            "SELECT srs_id FROM gpkg_geometry_columns WHERE table_name='features'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    (v, s)
}

#[test]
fn created_store_records_its_crs_and_older_builds_refuse_it() {
    let d = dir();
    let p = d.join("vn2000.gpkg");
    assert_eq!(LocalStore::create(&p, QUOTA, 5897).unwrap().srid(), 5897);
    assert_eq!(LocalStore::open(&p, QUOTA).unwrap().srid(), 5897);
    let (version, srid) = schema(&p);
    assert_eq!((version, srid), (4, 5897));
    // The release before SPEC 101 opened only schema 1, 2 or 3 and returned UNSUPPORTED_DATABASE otherwise.
    assert!(!matches!(version, 1..=3));
    let c = Connection::open(&p).unwrap();
    let (org, code, wkt): (String, i64, String) = c
        .query_row("SELECT organization,organization_coordsys_id,definition FROM gpkg_spatial_ref_sys WHERE srs_id=5897", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((org.as_str(), code), ("EPSG", 5897));
    assert!(wkt.starts_with("PROJCS[\"VN-2000"));
    drop(c);
    // `create` never reuses a file and only takes Desktop layer CRSs.
    assert!(LocalStore::create(&p, QUOTA, 5897).is_err());
    assert!(matches!(
        LocalStore::create(&d.join("lambert.gpkg"), QUOTA, 2154),
        Err(Error::Unsupported)
    ));
    assert_eq!(
        LocalStore::create(&d.join("utm.gpkg"), QUOTA, 32648)
            .unwrap()
            .srid(),
        32648
    );
    // Mobile and existing projects: an empty file still becomes a WGS 84 schema 3 store.
    let m = d.join("mobile.gpkg");
    assert_eq!(LocalStore::open(&m, QUOTA).unwrap().srid(), 4326);
    assert_eq!(schema(&m), (3, 4326));
    // Schema 4 marks exactly the non-4326 stores.
    Connection::open(&m)
        .unwrap()
        .execute("UPDATE ovg_local_metadata SET schema_version=4", [])
        .unwrap();
    assert!(matches!(
        LocalStore::open(&m, QUOTA),
        Err(Error::Unsupported)
    ));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn storage_keeps_native_coordinates_and_reads_speak_wgs84() {
    let d = dir();
    let s = LocalStore::create(&d.join("l.gpkg"), QUOTA, 5897).unwrap();
    let native: Vec<_> = PARCEL.iter().map(|&p| to(5897, p)).collect();
    let before = s.change_marker().unwrap();
    let id = insert(&s, polygon(&native)).unwrap();
    assert!(s.change_marker().unwrap() > before);
    // Identify returns WGS 84 for the map and the stored VN-2000 coordinates as they are.
    let f: Value = serde_json::from_str(&s.feature_json(id).unwrap()).unwrap();
    assert_eq!(f["native"]["crs"], 5897);
    let ring = f["native"]["geometry"]["coordinates"][0].as_array().unwrap();
    assert_eq!((ring[0][0].as_f64().unwrap(), ring[0][1].as_f64().unwrap()), native[0]);
    assert!((f["geometry"]["coordinates"][0][0][0].as_f64().unwrap() - PARCEL[0].0).abs() < 1e-7);
    assert_eq!(coords(&s.page_native(0, 10).unwrap()[0].1.wkb), native);
    let rows = s.query([105.8, 21.0, 105.9, 21.1], 0, 10).unwrap();
    assert_eq!(rows.len(), 1);
    for (a, b) in coords(&rows[0].1.wkb).iter().zip(PARCEL) {
        assert!(
            (a.0 - b.0).abs() < 1e-7 && (a.1 - b.1).abs() < 1e-7,
            "{a:?} {b:?}"
        );
    }
    assert!(s
        .query([106.5, 10.5, 106.9, 10.9], 0, 10)
        .unwrap()
        .is_empty());
    assert!(s.query([0., 0., 1., 1.], 0, 10).unwrap().is_empty());
    assert_eq!(s.query([-180., -90., 180., 90.], 0, 10).unwrap().len(), 1);
    let found: Value = serde_json::from_str(&s.search_features("12", 0, 10).unwrap()).unwrap();
    assert!((found[0]["bbox"][0].as_f64().unwrap() - 105.85).abs() < 1e-7);
    // Every stored vertex must reach WGS 84 on the national route.
    assert!(matches!(
        insert(
            &s,
            vec![1, 1, 0, 0, 0]
                .into_iter()
                .chain(5.0e6_f64.to_le_bytes())
                .chain(2.3e6_f64.to_le_bytes())
                .collect()
        ),
        Err(Error::Invalid)
    ));
    // GeoJSON input is WGS 84 and lands on the same route.
    s.import_geojson(json!({"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[105.85,21.03]},"properties":{}}]}).to_string().as_bytes()).unwrap();
    let page = s.page_native(0, 10).unwrap();
    assert_eq!(coords(&page[1].1.wkb), vec![to(5897, (105.85, 21.03))]);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn map_edits_keep_untouched_vertices_and_undo_exactly() {
    let d = dir();
    let s = LocalStore::create(&d.join("l.gpkg"), QUOTA, 5897).unwrap();
    let native: Vec<_> = PARCEL.iter().map(|&p| to(5897, p)).collect();
    let id = insert(&s, polygon(&native)).unwrap();
    let f: Value = serde_json::from_str(&s.feature_json(id).unwrap()).unwrap();
    let mut ring = f["geometry"]["coordinates"][0].clone();
    let x = ring[2][0].as_f64().unwrap() + 0.0001;
    let y = ring[2][1].as_f64().unwrap();
    ring[2][0] = json!(x);
    s.replace_geometry_json(id, 1, &json!({"type":"Polygon","coordinates":[ring]}))
        .unwrap();
    let after = coords(&s.page_native(0, 1).unwrap()[0].1.wkb);
    for i in [0, 1, 3, 4] {
        assert_eq!(after[i], native[i], "vertex {i} drifted");
    }
    let moved = to(5897, (x, y));
    assert!((after[2].0 - moved.0).abs() < 1e-6 && (after[2].1 - moved.1).abs() < 1e-6);
    assert!(s.history_step(false).unwrap());
    assert_eq!(coords(&s.page_native(0, 1).unwrap()[0].1.wkb), native);
    assert!(s.history_step(true).unwrap());
    assert_eq!(coords(&s.page_native(0, 1).unwrap()[0].1.wkb), after);
    // Attribute edits keep the stored geometry bit for bit.
    s.update_attributes(id, 4, json!({"so_thua": 13})).unwrap();
    assert_eq!(coords(&s.page_native(0, 1).unwrap()[0].1.wkb), after);
    // A new parcel snapped to two corners of this one stores exactly the same VN-2000 coordinates.
    let shown = f["geometry"]["coordinates"][0].clone();
    let corner = |i: usize| [shown[i][0].as_f64().unwrap(), shown[i][1].as_f64().unwrap()];
    let (a, b) = (corner(0), corner(3));
    let next = Uuid::new_v4();
    s.commit_edit(
        Uuid::new_v4(),
        &[ovg_local_storage::editing::Edit {
            feature_id: next,
            expected_revision: 0,
            wkb: Some(polygon(&[(a[0], a[1]), (b[0], b[1]), (b[0] - 0.001, b[1]), (a[0] - 0.001, a[1]), (a[0], a[1])])),
            attributes: json!({}),
        }],
    )
    .unwrap();
    let snapped = s.page_native(0, 10).unwrap().into_iter().find(|(_, f)| f.feature_id == next).unwrap();
    let c = coords(&snapped.1.wkb);
    assert_eq!((c[0], c[1]), (after[0], after[3]));
    // A sketch outside the route area is refused with the route's error code.
    let mut far = f["geometry"]["coordinates"][0].clone();
    far[2][0] = json!(120.0);
    let refused = s
        .replace_geometry_json(id, 5, &json!({"type":"Polygon","coordinates":[far]}))
        .unwrap_err();
    assert!(matches!(refused, Error::OutOfArea), "{refused}");
    assert_eq!(refused.to_string(), "TRANSFORMATION_OUT_OF_AREA");
    std::fs::remove_dir_all(d).unwrap();
}

fn line(points: &[(f64, f64)]) -> Vec<u8> {
    let mut w = vec![1, 2, 0, 0, 0];
    w.extend((points.len() as u32).to_le_bytes());
    for (x, y) in points {
        w.extend(x.to_le_bytes());
        w.extend(y.to_le_bytes());
    }
    w
}
fn line_coords(wkb: &[u8]) -> Vec<(f64, f64)> {
    let f = |i: usize| f64::from_le_bytes(wkb[i..i + 8].try_into().unwrap());
    (0..u32::from_le_bytes(wkb[5..9].try_into().unwrap()) as usize)
        .map(|i| (f(9 + 16 * i), f(17 + 16 * i)))
        .collect()
}

#[test]
fn queries_read_past_index_false_positives() {
    let d = dir();
    let s = LocalStore::create(&d.join("l.gpkg"), QUOTA, 5897).unwrap();
    // 600 points about 5 m east of the box come first, past one 512-row SQL chunk: inside the
    // padded index box only.
    let point = |x: f64, y: f64| {
        let (x, y) = to(5897, (x, y));
        vec![1, 1, 0, 0, 0].into_iter().chain(x.to_le_bytes()).chain(y.to_le_bytes()).collect::<Vec<u8>>()
    };
    for _ in 0..600 {
        insert(&s, point(105.85105, 21.0305)).unwrap();
    }
    let inside = insert(&s, point(105.8505, 21.0305)).unwrap();
    let rows = s.query([105.85, 21.03, 105.851, 21.031], 0, 5).unwrap();
    assert_eq!(rows.iter().map(|(_, f)| f.feature_id).collect::<Vec<_>>(), vec![inside]);
    assert!(s.query([105.85, 21.03, 105.851, 21.031], rows[0].0, 1).unwrap().is_empty());
    assert_eq!(s.query([105.85, 21.03, 105.8512, 21.031], 0, 1000).unwrap().len(), 601);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn split_and_merge_on_a_projected_layer_keep_stored_vertices() {
    let d = dir();
    let s = LocalStore::create(&d.join("l.gpkg"), QUOTA, 5897).unwrap();
    let road: Vec<_> = [(105.85, 21.03), (105.851, 21.031), (105.852, 21.03)].iter().map(|&p| to(5897, p)).collect();
    let id = insert(&s, line(&road)).unwrap();
    let child = s.split_feature(id, 1, 1).unwrap();
    let rows = s.page_native(0, 10).unwrap();
    let part = |f: Uuid| line_coords(&rows.iter().find(|(_, r)| r.feature_id == f).unwrap().1.wkb);
    assert_eq!((part(id), part(child)), (road[..2].to_vec(), road[1..].to_vec()));
    s.merge_features(id, 2, child, 1).unwrap();
    let rows = s.page_native(0, 10).unwrap();
    assert_eq!((rows.len(), line_coords(&rows[0].1.wkb)), (1, road));
    std::fs::remove_dir_all(d).unwrap();
}

/// SC-009: writes the VN-2000 layer file that the release before SPEC 101 must refuse.
/// Run by CI with `--ignored` and OVG_SC009_FIXTURE set; see tests/pre101/sc009.rs.
#[test]
#[ignore]
fn write_vn2000_fixture() {
    let p = PathBuf::from(std::env::var("OVG_SC009_FIXTURE").unwrap());
    let s = LocalStore::create(&p, QUOTA, 5897).unwrap();
    insert(&s, polygon(&PARCEL.iter().map(|&p| to(5897, p)).collect::<Vec<_>>())).unwrap();
    s.checkpoint().unwrap();
}

#[test]
fn feature_layer_export_keeps_the_layer_crs() {
    let d = dir();
    let s = LocalStore::create(&d.join("l.gpkg"), QUOTA, 5897).unwrap();
    insert(
        &s,
        polygon(&PARCEL.iter().map(|&p| to(5897, p)).collect::<Vec<_>>()),
    )
    .unwrap();
    let out = d.join("out.gpkg");
    s.export_feature_layer(&out).unwrap();
    let c = Connection::open(&out).unwrap();
    let srs: i64 = c.query_row("SELECT g.srs_id FROM gpkg_geometry_columns g JOIN gpkg_contents c USING(table_name) JOIN gpkg_spatial_ref_sys s ON s.srs_id=g.srs_id WHERE c.srs_id=g.srs_id AND s.organization='EPSG' AND s.organization_coordsys_id=5897", [], |r| r.get(0)).unwrap();
    assert_eq!(srs, 5897);
    let blob: Vec<u8> = c
        .query_row("SELECT geom FROM features", [], |r| r.get(0))
        .unwrap();
    assert_eq!(&blob[4..8], &5897_u32.to_le_bytes());
    assert_eq!(&blob[8..], &s.page_native(0, 1).unwrap()[0].1.wkb[..]);
    std::fs::remove_dir_all(d).unwrap();
}
