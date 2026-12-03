use super::*;
use std::path::PathBuf;

#[test]
fn sqlite_runtime_contains_wal_fix() {
    // SQLite 3.54.0 contains the fix for CVE-2026-119375.
    assert!(rusqlite::version_number() >= 3_054_000);
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("ovg-import-{}.gpkg", uuid::Uuid::new_v4()));
        Connection::open(&path)
            .unwrap()
            .execute_batch(include_str!("fixtures/members.sql"))
            .unwrap();
        Self(path)
    }
    fn report(&self, name: Option<&str>) -> Result<Value> {
        let mut out = Vec::new();
        inspect(
            &self.0,
            Request {
                selected_member: name.map(str::to_owned),
                declared_encoding: None,
                declared_source_crs: Some(4326),
            },
            &mut out,
        )?;
        Ok(serde_json::from_slice(&out).unwrap())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn catalog_and_each_selected_layer_match_reference() {
    // expected.json is the output of the reference E07 inspector/parser on members.sql.
    let expected: Value = serde_json::from_str(include_str!("fixtures/expected.json")).unwrap();
    let f = Fixture::new();
    let catalog = f.report(None).unwrap();
    assert_eq!(catalog["members"], expected["members"]);
    assert!(catalog["parsed"].is_null());
    for (name, parsed) in expected["parsed_by_name"].as_object().unwrap() {
        assert_eq!(&f.report(Some(name)).unwrap()["parsed"], parsed);
    }
    for name in ["Cao độ", "Ảnh", "absent"] {
        assert!(f.report(Some(name)).unwrap()["parsed"].is_null());
    }
}

#[test]
fn generated_feature_id_collision_is_reported_without_emitting_a_duplicate() {
    let fixture = Fixture::new();
    Connection::open(&fixture.0)
        .unwrap()
        .execute_batch(
            r#"UPDATE "Khảo sát A" SET ovg_feature_id = 'feat-000002' WHERE fid = 1;
               UPDATE "Khảo sát A" SET ovg_feature_id = NULL WHERE fid = 2;"#,
        )
        .unwrap();

    let report = fixture.report(Some("Khảo sát A")).unwrap();
    let parsed = &report["parsed"];
    let features = parsed["features"].as_array().unwrap();
    assert_eq!(features.len(), 1);
    assert_eq!(features[0]["feature_id"], "feat-000002");
    let findings = parsed["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["code"], "INVALID_ATTRIBUTE_VALUE");
    assert_eq!(findings[0]["feature_index"], 1);
}

#[test]
fn returns_feature_and_field_locations_for_invalid_rows() {
    let f = Fixture::new();
    let db = Connection::open(&f.0).unwrap();
    db.execute_batch(r#"UPDATE gpkg_spatial_ref_sys SET organization='EPSG', organization_coordsys_id=4326 WHERE srs_id=88;
        UPDATE "Khảo sát A" SET co_moc=3 WHERE fid=1;
        UPDATE "Khảo sát A" SET geom=NULL WHERE fid=2;
        INSERT INTO "Khảo sát A"(fid,geom) VALUES
        (3,X'47500001E610000001E9030000'),
        (4,X'4750000100000000010200000002000000'),
        (5,X'47500001110F00000101000000000000000000F03F000000000000F03F');"#).unwrap();
    let report = f.report(Some("Khảo sát A")).unwrap();
    let parsed = &report["parsed"];
    assert_eq!(parsed["dimensions"], "XYZ");
    assert_eq!(parsed["features"].as_array().unwrap().len(), 1);
    let findings = parsed["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 5);
    for (i, code) in [
        "INVALID_ATTRIBUTE_VALUE",
        "NULL_GEOMETRY",
        "UNSUPPORTED_DIMENSIONS",
        "INVALID_GEOMETRY",
        "CRS_MISMATCH",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(findings[i]["feature_index"], i);
        assert_eq!(findings[i]["code"], *code);
    }
    assert_eq!(findings[0]["field_name"], "co_moc");
    assert_eq!(findings[3]["message"], "Truncated WKB point");
}

#[test]
fn honors_report_limit_and_requires_ordinary_feature_and_metadata_tables() {
    let f = Fixture::new();
    let options = || Request {
        selected_member: None,
        declared_encoding: None,
        declared_source_crs: None,
    };
    let mut small = BoundedWriter {
        inner: Vec::new(),
        remaining: 32,
    };
    assert!(matches!(
        inspect(&f.0, options(), &mut small),
        Err(FormatError::Output(_))
    ));
    assert!(small.inner.len() <= 32);
    let db = Connection::open(&f.0).unwrap();
    db.execute_batch(
        "ALTER TABLE gpkg_spatial_ref_sys RENAME TO original_crs;
        CREATE VIEW gpkg_spatial_ref_sys AS SELECT * FROM original_crs;",
    )
    .unwrap();
    assert!(matches!(
        f.report(None),
        Err(FormatError::Input(
            "GeoPackage spatial reference metadata must be an ordinary table."
        ))
    ));
    db.execute_batch(
        "DROP VIEW gpkg_spatial_ref_sys; ALTER TABLE original_crs RENAME TO gpkg_spatial_ref_sys;",
    )
    .unwrap();
    db.execute_batch(
        r#"ALTER TABLE "Khảo sát A" RENAME TO original;
        CREATE VIEW "Khảo sát A" AS SELECT * FROM original;"#,
    )
    .unwrap();
    assert!(matches!(
        f.report(None),
        Err(FormatError::Input(
            "Vector member must be an ordinary table."
        ))
    ));
    db.execute_batch("DROP TABLE gpkg_contents").unwrap();
    assert!(matches!(
        f.report(None),
        Err(FormatError::Input(
            "SQLite database is missing required GeoPackage metadata tables."
        ))
    ));
}
