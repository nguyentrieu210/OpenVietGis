//! Write the interoperable vector layer and its lossless private projection together.
use crate::field_snapshot::{self, EmbedError};
use ovg_spatial::{compute_bbox, encode_wkb, parse_geojson, BBox, ValidationLimits};
use rusqlite::{params, params_from_iter, types::Value as Sql, OpenFlags};
use serde_json::{json, Value};
use std::path::Path;

struct Column<'a> {
    id: &'a str,
    name: &'a str,
    sql_type: &'static str,
}

impl<'a> Column<'a> {
    fn from_mapping(mapping: &'a Value) -> Result<Self, EmbedError> {
        let sql_type = match mapping["type"].as_str() {
            Some("text") => "TEXT",
            Some("integer") => "INTEGER",
            Some("decimal") => "REAL",
            Some("boolean") => "BOOLEAN",
            Some("timestamp") => "DATETIME",
            _ => return Err(EmbedError::InvalidData),
        };
        Ok(Self {
            id: mapping["field_id"]
                .as_str()
                .ok_or(EmbedError::InvalidData)?,
            name: mapping["output"].as_str().ok_or(EmbedError::InvalidData)?,
            sql_type,
        })
    }

    fn value(&self, attributes: &Value) -> Result<Sql, EmbedError> {
        let v = &attributes[self.id];
        if v.is_null() {
            return Ok(Sql::Null);
        }
        match self.sql_type {
            "TEXT" | "DATETIME" => v.as_str().map(|s| Sql::Text(s.to_owned())),
            "INTEGER" => v.as_i64().map(Sql::Integer),
            "BOOLEAN" => v.as_bool().map(|b| Sql::Integer(i64::from(b))),
            "REAL" => v
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .map(Sql::Real),
            _ => None,
        }
        .ok_or(EmbedError::InvalidData)
    }
}

pub(crate) fn write(
    path: &Path,
    srid: i32,
    family: &str,
    mappings: &[Value],
    snapshot: &Value,
) -> Result<String, EmbedError> {
    let bytes = field_snapshot::encode(snapshot)?;
    let features = snapshot["features"]
        .as_array()
        .ok_or(EmbedError::InvalidData)?;
    if !matches!(family, "Point" | "LineString" | "Polygon") {
        return Err(EmbedError::InvalidData);
    }
    let columns = mappings
        .iter()
        .map(Column::from_mapping)
        .collect::<Result<Vec<_>, _>>()?;
    let mut db = field_snapshot::writable(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA application_id=1196444487; PRAGMA user_version=10300;",
    )?;
    let tx = db.transaction()?;
    tx.execute_batch(include_str!("field_geopackage.sql"))?;
    let mut definitions = String::from(
        "fid INTEGER PRIMARY KEY AUTOINCREMENT, geom BLOB, ovg_feature_id TEXT NOT NULL",
    );
    for column in &columns {
        definitions.push_str(&format!(
            ", \"{}\" {}",
            column.name.replace('"', "\"\""),
            column.sql_type
        ));
    }
    tx.execute(&format!("CREATE TABLE field_layer ({definitions})"), [])?;
    let placeholders = vec!["?"; columns.len() + 2].join(",");
    let mut insert = tx.prepare(&format!(
        "INSERT INTO field_layer VALUES (NULL,{placeholders})"
    ))?;
    // The canonical projection already bounds the total number of coordinates and rings.
    let limits = ValidationLimits {
        max_vertices: bytes.len(),
        max_rings_per_polygon: bytes.len(),
        ..Default::default()
    };
    let mut extent: Option<BBox> = None;
    for chunk in features.chunks(2000) {
        let updates: Vec<_> = chunk
            .iter()
            .map(|f| {
                json!({
                    "op_type":"update","feature_id":f["feature_id"],"properties":f["properties"]
                })
            })
            .collect();
        ovg_sync::field::validate_offline_ops(snapshot, &updates)
            .map_err(EmbedError::InvalidAttributes)?;
        for f in chunk {
            if f["geometry"]["type"] != family {
                return Err(EmbedError::InvalidData);
            }
            let geometry =
                parse_geojson(&f["geometry"], &limits).map_err(|_| EmbedError::InvalidData)?;
            let b = compute_bbox(&geometry).ok_or(EmbedError::InvalidData)?;
            extent = Some(match extent {
                None => b,
                Some(e) => BBox {
                    min_x: e.min_x.min(b.min_x),
                    min_y: e.min_y.min(b.min_y),
                    max_x: e.max_x.max(b.max_x),
                    max_y: e.max_y.max(b.max_y),
                },
            });
            let mut blob = Vec::from(*b"GP\x00\x01");
            blob.extend_from_slice(&srid.to_le_bytes());
            blob.extend(encode_wkb(&geometry, None).map_err(|_| EmbedError::InvalidData)?);
            let fid = f["feature_id"].as_str().ok_or(EmbedError::InvalidData)?;
            let mut row = vec![Sql::Blob(blob), Sql::Text(fid.to_owned())];
            for c in &columns {
                row.push(c.value(&f["properties"])?);
            }
            insert.execute(params_from_iter(row))?;
        }
    }
    drop(insert);
    tx.execute(
        "INSERT INTO gpkg_contents (table_name,data_type,identifier,min_x,min_y,max_x,max_y,srs_id)
         VALUES ('field_layer','features','field_layer',?1,?2,?3,?4,?5)",
        params![
            extent.map(|b| b.min_x),
            extent.map(|b| b.min_y),
            extent.map(|b| b.max_x),
            extent.map(|b| b.max_y),
            srid
        ],
    )?;
    tx.execute(
        "INSERT INTO gpkg_geometry_columns VALUES ('field_layer','geom',?1,?2,0,0)",
        params![family.to_ascii_uppercase(), srid],
    )?;
    let digest = field_snapshot::insert(&tx, &bytes)?;
    tx.commit()?;
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use sha2::{Digest, Sha256};

    #[test]
    fn registered_crs_typed_columns_and_legacy_geometry_bytes() {
        // WKB and WKT hashes from the reference exporter, independent of SQLite layout/time.
        let cases = [
            (
                "Point",
                json!([1, 2]),
                "10a39f36ce6fbfdb4ad86e3d96a0fcd00d2fe4ee71e8c5f889ed2b70932e9d7a",
                [1., 2., 1., 2.],
            ),
            (
                "LineString",
                json!([[1, 2], [5, 6]]),
                "906156dc1f1beb45c84f0598c4988a8cf6e6c4f6d5e55334ef24af0126de53d8",
                [1., 2., 5., 6.],
            ),
            (
                "Polygon",
                json!([
                    [[0, 0], [6, 0], [6, 6], [0, 0]],
                    [[3, 1], [4, 1], [4, 2], [3, 1]]
                ]),
                "ade7d09d73d33af4fc46ec56dcd914ad94667991048d66baddb4c9e80e1ffccd",
                [0., 0., 6., 6.],
            ),
        ];
        let mappings: Vec<_> = ["text","integer","decimal","boolean","timestamp","text"].iter().enumerate().map(|(i,ty)|
            json!({"field_id":format!("f{i}"),"type":ty,"output":format!("Cột \"{i}\"")})).collect();
        let fields: Vec<_> = mappings
            .iter()
            .map(|m| json!({"field_id":m["field_id"],"nullable":true,"type":m["type"]}))
            .collect();
        for srid in [4326i32, 3857, 4756, 5899] {
            for (family, coords, hash, bounds) in &cases {
                let properties = json!({"f0":"Mốc A","f1":3,"f2":"9.012345678901234567","f3":true,"f4":"2026-11-30T00:00:00Z","f5":null});
                let mut snapshot = json!({"fields":fields,"geometry_family":family,"aoi_bbox":{"min_x":0,"min_y":0,"max_x":10,"max_y":10},
                    "features":[{"feature_id":"moc_a","properties":properties,"geometry":{"type":family,"coordinates":coords}}]});
                let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
                std::fs::create_dir(&directory).unwrap();
                let path = directory.join("survey.gpkg");
                let digest = write(&path, srid, family, &mappings, &snapshot).unwrap();
                let db =
                    Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
                let mut select = db
                    .prepare("SELECT * FROM field_layer WHERE ovg_feature_id='moc_a'")
                    .unwrap();
                assert_eq!(
                    select.column_names()[3..],
                    [
                        "Cột \"0\"",
                        "Cột \"1\"",
                        "Cột \"2\"",
                        "Cột \"3\"",
                        "Cột \"4\"",
                        "Cột \"5\""
                    ]
                );
                let blob: Vec<u8> = select
                    .query_row([], |row| {
                        assert_eq!(row.get::<_, String>(3)?, "Mốc A");
                        assert_eq!(row.get::<_, i64>(4)?, 3);
                        assert_eq!(row.get::<_, f64>(5)?, 9.012345678901234567);
                        assert_eq!(row.get::<_, i64>(6)?, 1);
                        assert_eq!(row.get::<_, String>(7)?, "2026-11-30T00:00:00Z");
                        assert_eq!(row.get::<_, Sql>(8)?, Sql::Null);
                        row.get(1)
                    })
                    .unwrap();
                drop(select);
                assert_eq!(&blob[..4], b"GP\x00\x01");
                assert_eq!(&blob[4..8], &srid.to_le_bytes());
                assert_eq!(hex::encode(Sha256::digest(&blob[8..])), *hash);
                let actual: [f64; 4] = db
                    .query_row(
                        "SELECT min_x,min_y,max_x,max_y FROM gpkg_contents",
                        [],
                        |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
                    )
                    .unwrap();
                assert_eq!(&actual, bounds);
                let crs:String=db.query_row("SELECT group_concat(line,'') FROM (SELECT srs_id||' '||srs_name||' '||definition||char(10) AS line FROM gpkg_spatial_ref_sys WHERE organization='EPSG' ORDER BY srs_id)",[],|r|r.get(0)).unwrap();
                assert_eq!(
                    hex::encode(Sha256::digest(crs.as_bytes())),
                    "330147c30e30c2a0644291897d0b7725dd7753e3e9dd8524dba8ad91c827e4aa"
                );
                let mut decoded = Vec::new();
                field_snapshot::write_verified(&path, &digest, &mut decoded).unwrap();
                assert_eq!(serde_json::from_slice::<Value>(&decoded).unwrap(), snapshot);
                snapshot["features"] = json!([]);
                let empty = directory.join("empty.gpkg");
                write(&empty, srid, family, &mappings, &snapshot).unwrap();
                let empty_db = Connection::open(empty).unwrap();
                assert!(empty_db.query_row("SELECT min_x IS NULL AND max_y IS NULL AND (SELECT count(*) FROM field_layer)=0 FROM gpkg_contents",[],|r|r.get::<_,bool>(0)).unwrap());
                drop((empty_db, db));
                std::fs::remove_dir_all(directory).unwrap();
            }
        }
    }
}
