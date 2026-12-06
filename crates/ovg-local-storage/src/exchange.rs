//! Portable WGS84 feature layer, with one queryable column per attribute.
use super::{editing, Error, LocalStore, APP_ID, GPKG_CORE, VERSION};
use ovg_mobile_engine::attributes::Kind;
use rusqlite::{params_from_iter, types::Value as SqlValue, Connection, Transaction};
use serde_json::{Map, Value};
use std::{collections::HashMap, path::Path};

const MAX_FIELDS: usize = 256;

#[derive(Clone, Copy, PartialEq)]
enum ColumnType {
    Unknown,
    Text,
    Integer,
    Real,
    Boolean,
}

impl ColumnType {
    fn observed(value: &Value) -> Result<Self, Error> {
        Ok(match value {
            Value::Null => Self::Unknown,
            Value::Bool(_) => Self::Boolean,
            Value::String(_) => Self::Text,
            Value::Number(n) if n.is_i64() => Self::Integer,
            Value::Number(n) if n.is_f64() => Self::Real,
            _ => return Err(Error::Unsupported),
        })
    }

    fn merge(self, other: Self) -> Result<Self, Error> {
        match (self, other) {
            (_, Self::Unknown) => Ok(self),
            (Self::Unknown, _) => Ok(other),
            (Self::Integer, Self::Real) | (Self::Real, Self::Integer) => Ok(Self::Real),
            _ if self == other => Ok(self),
            _ => Err(Error::Unsupported),
        }
    }

    fn declaration(self) -> &'static str {
        match self {
            Self::Text | Self::Unknown => "TEXT",
            Self::Integer => "INTEGER",
            Self::Real => "REAL",
            Self::Boolean => "BOOLEAN",
        }
    }

    fn bind(self, value: Option<Value>) -> Result<SqlValue, Error> {
        match value {
            None | Some(Value::Null) => Ok(SqlValue::Null),
            Some(Value::String(s)) => Ok(SqlValue::Text(s)),
            Some(Value::Bool(b)) => Ok(SqlValue::Integer(i64::from(b))),
            Some(Value::Number(n)) => {
                if let Some(i) = n.as_i64() {
                    if self == Self::Real && (i as f64) as i128 != i128::from(i) {
                        return Err(Error::Unsupported);
                    }
                    Ok(SqlValue::Integer(i))
                } else {
                    n.as_f64().map(SqlValue::Real).ok_or(Error::Unsupported)
                }
            }
            _ => Err(Error::Unsupported),
        }
    }
}

struct Column {
    name: String,
    kind: ColumnType,
    required: bool,
    max_length: Option<usize>,
}

impl Column {
    fn definition(&self) -> String {
        let mut ty = self.kind.declaration().to_owned();
        if let Some(length) = self.max_length {
            ty.push_str(&format!("({length})"));
        }
        let required = if self.required { " NOT NULL" } else { "" };
        format!("{} {ty}{required}", quoted(&self.name))
    }
}

struct Columns {
    fields: Vec<Column>,
    positions: HashMap<String, usize>,
}

impl Columns {
    fn include(&mut self, name: &str, kind: ColumnType) -> Result<&mut Column, Error> {
        if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
            return Err(Error::Unsupported);
        }
        let key = name.to_ascii_lowercase();
        let i = if let Some(&i) = self.positions.get(&key) {
            let field = &mut self.fields[i];
            if field.name != name {
                return Err(Error::Unsupported);
            }
            field.kind = field.kind.merge(kind)?;
            i
        } else {
            if self.fields.len() >= MAX_FIELDS {
                return Err(Error::Limit);
            }
            let i = self.fields.len();
            self.positions.insert(key, i);
            self.fields.push(Column {
                name: name.to_owned(),
                kind,
                required: false,
                max_length: None,
            });
            i
        };
        Ok(&mut self.fields[i])
    }

    fn discover(source: &Transaction<'_>) -> Result<Self, Error> {
        let mut cols = Self {
            fields: Vec::new(),
            positions: HashMap::new(),
        };
        if let Some(schema) = editing::schema(source)? {
            for field in schema {
                let col = cols.include(
                    &field.name,
                    match field.kind {
                        Kind::Text => ColumnType::Text,
                        Kind::Integer => ColumnType::Integer,
                        Kind::Number => ColumnType::Real,
                        Kind::Boolean => ColumnType::Boolean,
                    },
                )?;
                col.required = field.required;
                col.max_length = field.max_length;
            }
        }
        let mut stmt = source.prepare("SELECT attributes FROM features ORDER BY fid")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            for (name, value) in
                attributes(row.get_ref(0)?.as_bytes().map_err(|_| Error::Invalid)?)?
            {
                cols.include(&name, ColumnType::observed(&value)?)?;
            }
        }
        if cols
            .fields
            .iter()
            .any(|field| field.kind == ColumnType::Unknown)
        {
            // An all-NULL field in an older untyped workspace has no recoverable type.
            return Err(Error::Unsupported);
        }
        Ok(cols)
    }

    fn unused_name(&self, base: &str) -> String {
        let mut name = base.to_owned();
        while self.positions.contains_key(&name) {
            name.insert_str(0, "ovg_");
        }
        name
    }
}

fn attributes(bytes: &[u8]) -> Result<Map<String, Value>, Error> {
    serde_json::from_slice(bytes).map_err(|_| Error::Invalid)
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

impl LocalStore {
    pub fn export_feature_layer(&self, destination: &Path) -> Result<(), Error> {
        Self::publish_gpkg(destination, |temp| {
            let mut db = self.lock()?;
            let source = db.transaction()?;
            let columns = Columns::discover(&source)?;
            let geom = columns.unused_name("geom");
            let mut definitions = vec![
                format!("{} INTEGER PRIMARY KEY", columns.unused_name("fid")),
                format!("{} GEOMETRY NOT NULL", geom),
                format!("{} TEXT NOT NULL UNIQUE", columns.unused_name("stable_id")),
                format!("{} INTEGER NOT NULL", columns.unused_name("revision")),
            ];
            definitions.extend(columns.fields.iter().map(Column::definition));
            let mut output = Connection::open(temp)?;
            let tx = output.transaction()?;
            tx.pragma_update(None, "application_id", APP_ID)?;
            tx.pragma_update(None, "user_version", VERSION)?;
            tx.execute_batch(GPKG_CORE)?;
            // Geometry blobs, bounds and SRS stay in the layer CRS (SPEC 101 FR-010).
            crate::register_srs(&tx, self.srid)?;
            tx.execute_batch(&format!("CREATE TABLE features({})", definitions.join(",")))?;
            tx.execute(
                "INSERT INTO gpkg_contents(table_name,data_type,srs_id) VALUES ('features','features',?1)",
                [self.srid],
            )?;
            tx.execute(
                "INSERT INTO gpkg_geometry_columns VALUES ('features',?1,'GEOMETRY',?2,0,0)",
                rusqlite::params![&geom, self.srid],
            )?;
            let placeholders = vec!["?"; definitions.len()].join(",");
            {
                let mut insert =
                    tx.prepare(&format!("INSERT INTO features VALUES ({placeholders})"))?;
                let mut select = source.prepare(
                    "SELECT fid,geom,stable_id,revision,attributes FROM features ORDER BY fid",
                )?;
                let mut rows = select.query([])?;
                while let Some(row) = rows.next()? {
                    let mut values = vec![row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?];
                    let mut attrs =
                        attributes(row.get_ref(4)?.as_bytes().map_err(|_| Error::Invalid)?)?;
                    for field in &columns.fields {
                        values.push(field.kind.bind(attrs.remove(&field.name))?);
                    }
                    insert.execute(params_from_iter(values))?;
                }
            }
            let bounds = source.query_row(
                "SELECT MIN(minx),MIN(miny),MAX(maxx),MAX(maxy) FROM rtree_features_geom",
                [],
                |r| Ok([r.get::<_, Option<f64>>(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
            )?;
            tx.execute("UPDATE gpkg_contents SET min_x=?1,min_y=?2,max_x=?3,max_y=?4 WHERE table_name='features'", params_from_iter(bounds))?;
            tx.commit()?;
            source.commit()?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mutation;
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn incompatible_columns_do_not_publish_partial_exchange() {
        let dir = std::env::temp_dir().join(format!("ovg-exchange-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let db = LocalStore::open(&dir.join("workspace.gpkg"), 8 * 1024 * 1024).unwrap();
        let point = ovg_mobile_engine::edit::draft("point", &[106.0, 11.0]).unwrap();
        for attrs in [json!({"rank":9007199254740993_i64}), json!({"rank":2.5})] {
            db.apply(&Mutation {
                operation_id: Uuid::new_v4(),
                feature_id: Uuid::new_v4(),
                expected_revision: 0,
                wkb: Some(point.clone()),
                attributes: attrs,
            })
            .unwrap();
        }
        let path = dir.join("exchange.gpkg");
        assert!(matches!(
            db.export_feature_layer(&path),
            Err(Error::Unsupported)
        ));
        assert!(!path.exists());
        assert!(!std::fs::read_dir(&dir).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".ovg-export-")));
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn field_names_preserve_user_columns_and_refuse_case_collisions() {
        let mut cols = Columns {
            fields: Vec::new(),
            positions: HashMap::new(),
        };
        cols.include("FID", ColumnType::Integer).unwrap();
        cols.include("ovg_fid", ColumnType::Text).unwrap();
        assert_eq!(cols.unused_name("fid"), "ovg_ovg_fid");
        assert!(cols.include("fid", ColumnType::Unknown).is_err());
        let field = cols.include("Số \"cũ\"", ColumnType::Text).unwrap();
        assert_eq!(field.definition(), "\"Số \"\"cũ\"\"\" TEXT");
    }
}
