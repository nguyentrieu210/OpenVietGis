//! Vector export shared by E07 transfers and E13 offline field packages.
use crate::field_snapshot;
use ovg_spatial::{compute_bbox, encode_wkb, parse_geojson, BBox, ValidationLimits};
use rusqlite::{params, params_from_iter, types::Value as Sql, OpenFlags};
use rusqlite::{Connection, Transaction};
use serde_json::{json, Value};
use std::path::Path;
mod shapefile;
pub(crate) use shapefile::{dbf_header, empty_shape_header, utf8_prefix};

fn crs_definitions() -> impl Iterator<Item = (i32, &'static str, &'static str)> {
    include_str!("vector_export/crs.tsv").lines().map(|row| {
        let (code, rest) = row.split_once('\t').expect("CRS code");
        let (name, wkt) = rest.split_once('\t').expect("CRS name and WKT");
        (code.parse().expect("EPSG number"), name, wkt)
    })
}

#[derive(Debug)]
pub(crate) enum VectorError {
    SnapshotTooLarge,
    PackageTooLarge,
    Storage,
    Timeout,
    InvalidData,
    DbfOverflow(&'static str),
    InvalidAttributes(ovg_sync::field::FieldError),
}

impl From<rusqlite::Error> for VectorError {
    fn from(error: rusqlite::Error) -> Self {
        if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) {
            Self::PackageTooLarge
        } else {
            Self::Storage
        }
    }
}

struct Column<'a> {
    id: &'a str,
    name: &'a str,
    sql_type: &'static str,
}

impl<'a> Column<'a> {
    fn from_mapping(mapping: &'a Value, output_key: &str) -> Result<Self, VectorError> {
        let sql_type = match mapping["type"].as_str() {
            Some("text") => "TEXT",
            Some("integer") => "INTEGER",
            Some("decimal") => "REAL",
            Some("boolean") => "BOOLEAN",
            Some("timestamp") => "DATETIME",
            _ => return Err(VectorError::InvalidData),
        };
        Ok(Self {
            id: mapping["field_id"]
                .as_str()
                .ok_or(VectorError::InvalidData)?,
            name: mapping[output_key]
                .as_str()
                .ok_or(VectorError::InvalidData)?,
            sql_type,
        })
    }

    fn value(&self, attributes: &Value) -> Result<Sql, VectorError> {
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
                .or_else(|| v.as_f64())
                .map(Sql::Real),
            _ => None,
        }
        .ok_or(VectorError::InvalidData)
    }
}

pub(crate) fn write(
    path: &Path,
    srid: i32,
    family: &str,
    mappings: &[Value],
    snapshot: &Value,
) -> Result<String, VectorError> {
    let bytes = field_snapshot::encode(snapshot)?;
    let features = snapshot["features"]
        .as_array()
        .ok_or(VectorError::InvalidData)?;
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
            .map_err(VectorError::InvalidAttributes)?;
    }
    let mut db = create_database(path, field_snapshot::MAX_PACKAGE)?;
    let tx = db.transaction()?;
    let layer = Layer {
        deadline: None,
        name: "field_layer",
        srid,
        family,
        features,
    };
    layer.write(&tx, mappings, "output")?;
    let digest = field_snapshot::insert(&tx, &bytes)?;
    tx.commit()?;
    Ok(digest)
}

pub(crate) struct Layer<'a> {
    pub deadline: Option<std::time::Instant>,
    pub name: &'a str,
    pub srid: i32,
    pub family: &'a str,
    pub features: &'a [Value],
}

fn clean_name(name: &str) -> String {
    let mut result = String::new();
    let mut separator = false;
    for ch in name.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            result.push(ch);
            separator = false;
        } else if !separator {
            result.push('_');
            separator = true;
        }
    }
    result.trim_matches('_').to_owned()
}

fn table_name(name: &str) -> String {
    let clean = clean_name(name);
    let prefixed = match clean.as_bytes().first() {
        Some(c) if c.is_ascii_alphabetic() => clean.to_owned(),
        Some(_) => format!("layer_{clean}"),
        None => "layer_export".to_owned(),
    };
    prefixed.chars().take(60).collect()
}

fn create_database(path: &Path, limit: usize) -> Result<Connection, VectorError> {
    let db = field_snapshot::writable_with_limit(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        limit,
    )?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA application_id=1196444487; PRAGMA user_version=10300;",
    )?;
    Ok(db)
}

impl Layer<'_> {
    fn check_time(&self) -> Result<(), VectorError> {
        if self
            .deadline
            .is_some_and(|end| std::time::Instant::now() >= end)
        {
            return Err(VectorError::Timeout);
        }
        Ok(())
    }
    pub(crate) fn geopackage(&self, path: &Path, mappings: &[Value]) -> Result<(), VectorError> {
        self.geopackage_with_limit(path, mappings, field_snapshot::MAX_PACKAGE)
    }
    pub(crate) fn geopackage_with_limit(
        &self,
        path: &Path,
        mappings: &[Value],
        limit: usize,
    ) -> Result<(), VectorError> {
        let mut db = create_database(path, limit)?;
        let tx = db.transaction()?;
        self.write(&tx, mappings, "output_name")?;
        tx.commit()?;
        Ok(())
    }

    fn write(
        &self,
        tx: &Transaction<'_>,
        mappings: &[Value],
        output_key: &str,
    ) -> Result<(), VectorError> {
        let Self {
            name,
            srid,
            family,
            features,
            ..
        } = *self;
        let table = table_name(name);
        if !matches!(family, "Point" | "LineString" | "Polygon") {
            return Err(VectorError::InvalidData);
        }
        let columns = mappings
            .iter()
            .map(|m| Column::from_mapping(m, output_key))
            .collect::<Result<Vec<_>, _>>()?;
        tx.execute_batch(include_str!("geopackage.sql"))?;
        {
            let mut register =
                tx.prepare("INSERT INTO gpkg_spatial_ref_sys VALUES (?1,?2,'EPSG',?2,?3,?1)")?;
            for (code, name, wkt) in crs_definitions() {
                register.execute(params![name, code, wkt])?;
            }
        }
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
        tx.execute(&format!("CREATE TABLE \"{table}\" ({definitions})"), [])?;
        let placeholders = vec!["?"; columns.len() + 2].join(",");
        let mut insert = tx.prepare(&format!(
            "INSERT INTO \"{table}\" VALUES (NULL,{placeholders})"
        ))?;
        // Both callers bound the serialized input before reaching the geometry writer.
        let limits = ValidationLimits {
            max_vertices: field_snapshot::MAX_PACKAGE,
            max_rings_per_polygon: field_snapshot::MAX_PACKAGE,
            ..Default::default()
        };
        let mut extent: Option<BBox> = None;
        for f in features {
            self.check_time()?;
            if f["geometry"]["type"] != family {
                return Err(VectorError::InvalidData);
            }
            let geometry =
                parse_geojson(&f["geometry"], &limits).map_err(|_| VectorError::InvalidData)?;
            let b = compute_bbox(&geometry).ok_or(VectorError::InvalidData)?;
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
            blob.extend(encode_wkb(&geometry, None).map_err(|_| VectorError::InvalidData)?);
            let fid = f["feature_id"].as_str().ok_or(VectorError::InvalidData)?;
            let mut row = vec![Sql::Blob(blob), Sql::Text(fid.to_owned())];
            for c in &columns {
                row.push(c.value(&f["properties"])?);
            }
            insert.execute(params_from_iter(row))?;
        }
        drop(insert);
        tx.execute(
        "INSERT INTO gpkg_contents (table_name,data_type,identifier,min_x,min_y,max_x,max_y,srs_id)
         VALUES (?6,'features',?7,?1,?2,?3,?4,?5)",
        params![
            extent.map(|b| b.min_x),
            extent.map(|b| b.min_y),
            extent.map(|b| b.max_x),
            extent.map(|b| b.max_y),
            srid,table,name
        ],
    )?;
        tx.execute(
            "INSERT INTO gpkg_geometry_columns VALUES (?3,'geom',?1,?2,0,0)",
            params![family.to_ascii_uppercase(), srid, table],
        )?;
        Ok(())
    }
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
        for srid in [4326i32, 3857, 4756, 5899, 9212, 32648] {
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
                    select.column_names().skip(3).collect::<Vec<_>>(),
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
                        assert_eq!(row.get::<_, f64>(5)?, 9.012_345_678_901_234);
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
                    "1bd856c94960a3a9e69198bc3eb0caf95072194ae6a5f1fe96122df0e4a95a5a"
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
