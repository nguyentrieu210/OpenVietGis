//! The E07 GeoPackage reader runs as a separate command without database credentials.
use super::codec::{
    extent_value, is_feature_id, sanitize_field_id, Field, Finding, MAX_TRANSFER_FEATURES,
    MAX_TRANSFER_FIELDS, MAX_UPLOAD_BYTES,
};
#[cfg(test)]
use super::inspection_file::BoundedWriter;
use super::inspection_file::Request;
use rusqlite::{limits::Limit, types::ValueRef, Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

mod geometry;

#[cfg(test)]
mod tests;
mod values;

const INVALID: &str = "Unreadable GeoPackage database.";
#[derive(Debug)]
pub(super) enum FormatError {
    Input(&'static str),
    Output(io::Error),
}
impl From<rusqlite::Error> for FormatError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Input(INVALID)
    }
}
impl From<io::Error> for FormatError {
    fn from(e: io::Error) -> Self {
        Self::Output(e)
    }
}
impl From<serde_json::Error> for FormatError {
    fn from(e: serde_json::Error) -> Self {
        Self::Output(e.into())
    }
}
type Result<T> = std::result::Result<T, FormatError>;

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
fn ordinary(c: &Connection, name: &str) -> Result<bool> {
    let kind: Option<String> = c
        .query_row(
            &format!("PRAGMA main.table_list({})", ident(name)),
            [],
            |r| r.get(2),
        )
        .optional()?;
    Ok(kind.as_deref() == Some("table"))
}

struct Member {
    name: String,
    kind: String,
    reason: Option<String>,
    dims: &'static str,
    count: i64,
    srid: Option<i64>,
    epsg: Option<i32>,
    geom: String,
    pk: Option<String>,
    has_id: bool,
    excess_fields: bool,
    fields: Vec<Field>,
}
impl Member {
    fn fields_wire(&self) -> Vec<Value> {
        self.fields.iter().map(Field::wire).collect()
    }
    fn wire(&self) -> Value {
        json!({"name":self.name,"eligible":self.reason.is_none(),"reason":self.reason,
            "geometry_family":self.kind,"dimensions":self.dims,"feature_count":self.count,
            "detected_crs":self.epsg,"detected_encoding":"utf-8","fields":self.fields_wire()})
    }
}

fn column_type(raw: &str) -> &'static str {
    let decl = raw.to_ascii_uppercase();
    if decl.contains("BOOL") {
        "boolean"
    } else if decl.contains("INT") {
        "integer"
    } else if ["REAL", "DOUBLE", "FLOAT", "NUMERIC", "DEC"]
        .iter()
        .any(|s| decl.contains(s))
    {
        "decimal"
    } else if decl.contains("DATETIME") || decl.contains("TIMESTAMP") {
        "timestamp"
    } else {
        "text"
    }
}

fn epsg(c: &Connection, has_srs: bool, srid: Option<i64>) -> Result<Option<i32>> {
    let row = if has_srs {
        c.query_row("SELECT organization,organization_coordsys_id FROM main.gpkg_spatial_ref_sys WHERE srs_id=?1",[srid],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).optional()?
    } else {
        None
    };
    let code = match row {
        Some((org, code)) if org.eq_ignore_ascii_case("EPSG") => Some(code),
        // Custom (e.g. QGIS "USER") VN-2000 definitions are recognised by their parameters;
        // an unreadable or missing definition stays unsupported.
        Some(_) => c
            .query_row(
                "SELECT definition FROM main.gpkg_spatial_ref_sys WHERE srs_id=?1",
                [srid],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
            .and_then(|wkt| super::shapefile::projection(wkt.as_bytes()))
            .map(i64::from),
        None => srid,
    };
    Ok(code
        .and_then(|s| i32::try_from(s).ok())
        .filter(|s| super::codec::supported_crs(*s)))
}

fn inventory(c: &Connection) -> Result<Vec<Member>> {
    for name in ["gpkg_contents", "gpkg_geometry_columns"] {
        if !ordinary(c, name)? {
            return Err(FormatError::Input(
                "SQLite database is missing required GeoPackage metadata tables.",
            ));
        }
    }
    let has_srs = ordinary(c, "gpkg_spatial_ref_sys")?;
    if !has_srs && c.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE name='gpkg_spatial_ref_sys' COLLATE NOCASE)",
        [], |r| r.get::<_,bool>(0),
    )? {
        return Err(FormatError::Input("GeoPackage spatial reference metadata must be an ordinary table."));
    }
    let mut meta = c.prepare(
        "SELECT c.table_name, coalesce(c.data_type,''), c.srs_id,
          coalesce(g.column_name,''), upper(coalesce(g.geometry_type_name,'')),
          coalesce(g.z,0), coalesce(g.m,0)
        FROM main.gpkg_contents c
        LEFT JOIN main.gpkg_geometry_columns g ON g.table_name=c.table_name
        ORDER BY c.table_name",
    )?;
    let mut rows = meta.query([])?;
    let mut members = Vec::new();
    while let Some(r) = rows.next()? {
        let name: String = r.get(0)?;
        let dtype: String = r.get(1)?;
        let geom: String = r.get(3)?;
        let mut member = Member {
            name,
            kind: "unknown".into(),
            reason: None,
            dims: "unknown",
            count: 0,
            srid: r.get(2)?,
            epsg: None,
            geom,
            pk: None,
            has_id: false,
            excess_fields: false,
            fields: Vec::new(),
        };
        if dtype != "features" || member.geom.is_empty() {
            member.reason = Some(format!(
                "Member data_type '{dtype}' is not a vector feature layer."
            ));
            members.push(member);
            continue;
        }
        if !ordinary(c, &member.name)? {
            return Err(FormatError::Input(
                "Vector member must be an ordinary table.",
            ));
        }
        member.epsg = epsg(c, has_srs, member.srid)?;
        let table = ident(&member.name);
        member.count = c.query_row(&format!("SELECT count(*) FROM main.{table}"), [], |r| {
            r.get(0)
        })?;
        let mut cols = c.prepare(&format!("PRAGMA main.table_info({table})"))?;
        let mut colrows = cols.query([])?;
        let mut used = Vec::new();
        let mut has_geom = false;
        while let Some(col) = colrows.next()? {
            let source: String = col.get("name")?;
            has_geom |= source == member.geom;
            if source == "ovg_feature_id" {
                member.has_id = true
            }
            if col.get::<_, i64>("pk")? == 1 {
                member.pk = Some(source);
                continue;
            }
            if source == member.geom || source == "ovg_feature_id" {
                continue;
            }
            if member.fields.len() == MAX_TRANSFER_FIELDS {
                member.excess_fields = true;
                continue;
            }
            let ordinal = member.fields.len();
            let id = sanitize_field_id(&source, &mut used, ordinal);
            member.fields.push(Field {
                name: if source.is_empty() {
                    id.clone()
                } else {
                    source.chars().take(120).collect()
                },
                field_id: id,
                field_type: column_type(&col.get::<_, String>("type")?),
                nullable: col.get::<_, i64>("notnull")? == 0,
                ordinal,
                source_name: source,
            });
        }
        if !has_geom {
            return Err(FormatError::Input("Missing GeoPackage geometry column."));
        }
        let kind: String = r.get(4)?;
        member.kind = match kind.as_str() {
            "POINT" => "Point".into(),
            "LINESTRING" => "LineString".into(),
            "POLYGON" => "Polygon".into(),
            _ => kind.to_ascii_lowercase(),
        };
        member.dims = if r.get::<_, i64>(5)? > 0 {
            "XYZ"
        } else if r.get::<_, i64>(6)? > 0 {
            "XYM"
        } else {
            "XY"
        };
        member.reason = if member.dims != "XY" {
            Some("Only 2D XY vector layers are supported.".into())
        } else if !matches!(
            kind.as_str(),
            "POINT" | "LINESTRING" | "POLYGON" | "GEOMETRY"
        ) {
            Some(format!(
                "Geometry type '{kind}' is outside supported single-part XY profile."
            ))
        } else if member.count > MAX_TRANSFER_FEATURES as i64 {
            Some(format!(
                "Feature count {} exceeds limit of {MAX_TRANSFER_FEATURES}.",
                member.count
            ))
        } else {
            None
        };
        members.push(member);
    }
    Ok(members)
}

fn open_source(path: &Path) -> Result<Connection> {
    let mut magic = [0; 16];
    if File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_err()
        || &magic != b"SQLite format 3\0"
    {
        return Err(FormatError::Input("File is not a valid SQLite GeoPackage."));
    }
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")?;
    c.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    c.set_limit(Limit::SQLITE_LIMIT_LENGTH, (MAX_UPLOAD_BYTES + 1024) as i32)?;
    c.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    Ok(c)
}

pub(super) fn inspect(path: &Path, options: Request, out: &mut impl Write) -> Result<()> {
    let c = open_source(path)?;
    let catalog = inventory(&c)?;
    let mut eligible = catalog.iter().filter(|m| m.reason.is_none());
    let selected = if let Some(name) = options.selected_member {
        eligible.find(|m| m.name == name)
    } else {
        let first = eligible.next();
        first.filter(|_| eligible.next().is_none())
    };
    out.write_all(br#"{"members":["#)?;
    for (index, member) in catalog.iter().enumerate() {
        if index != 0 {
            out.write_all(b",")?
        }
        serde_json::to_writer(&mut *out, &member.wire())?;
    }
    out.write_all(br#"],"parsed":"#)?;
    if let Some(member) = selected {
        parse(&c, member, options.declared_source_crs, out)?;
    } else {
        out.write_all(b"null")?;
    }
    out.write_all(b"}")?;
    Ok(())
}

fn parse(c: &Connection, m: &Member, declared: Option<i64>, out: &mut impl Write) -> Result<()> {
    let id = if m.has_id {
        Some("ovg_feature_id")
    } else {
        m.pk.as_deref()
    };
    let mut columns = vec![
        ident(&m.geom),
        id.map(ident).unwrap_or_else(|| "NULL".into()),
    ];
    columns.extend(m.fields.iter().map(|f| ident(&f.source_name)));
    let mut stmt = c.prepare(&format!(
        "SELECT {} FROM main.{}",
        columns.join(","),
        ident(&m.name)
    ))?;
    let mut rows = stmt.query([])?;
    out.write_all(br#"{"features":["#)?;
    let mut first = true;
    let mut findings = Vec::new();
    let mut families = HashSet::new();
    let mut seen = HashSet::new();
    let mut non_xy = false;
    let mut bounds: Option<[f64; 4]> = None;
    if m.excess_fields {
        findings.push(Finding::new("TOO_MANY_FIELDS", "Field count exceeds 100.", None).wire())
    }
    for idx in 0..MAX_TRANSFER_FEATURES {
        let Some(row) = rows.next()? else { break };
        let mut finding =
            |code, message: String| findings.push(Finding::new(code, message, Some(idx)).wire());
        let ValueRef::Blob(blob) = row.get_ref(0)? else {
            finding("NULL_GEOMETRY", "Feature has null geometry.".into());
            continue;
        };
        let (srid, geom) = match geometry::decode(blob) {
            Ok((srid, Some(geom))) => (srid, geom),
            Ok((_, None)) => {
                non_xy = true;
                finding(
                    "UNSUPPORTED_DIMENSIONS",
                    "Only 2D XY geometries are supported.".into(),
                );
                continue;
            }
            Err(message) => {
                finding("INVALID_GEOMETRY", message);
                continue;
            }
        };
        if m.epsg.is_some() && srid != 0 && m.srid != Some(i64::from(srid)) && m.epsg != Some(srid)
        {
            finding(
                "CRS_MISMATCH",
                "Feature SRID disagrees with layer CRS.".into(),
            );
            continue;
        }
        let raw = values::text(row.get_ref(1)?).filter(|s| is_feature_id(s) && !seen.contains(s));
        let fid = raw.unwrap_or_else(|| format!("feat-{:06}", idx + 1));
        if !seen.insert(fid.clone()) {
            finding(
                "INVALID_ATTRIBUTE_VALUE",
                "Generated feature ID conflicts with an existing ID.".into(),
            );
            continue;
        }
        let mut attrs = Map::new();
        for (i, f) in m.fields.iter().enumerate() {
            match values::attribute(f.field_type, row.get_ref(i + 2)?) {
                Ok(v) => {
                    attrs.insert(f.field_id.clone(), v);
                }
                Err(message) => {
                    let mut error = Finding::new("INVALID_ATTRIBUTE_VALUE", message, Some(idx));
                    error.field_name = Some(f.source_name.clone());
                    findings.push(error.wire());
                }
            }
        }
        for [x, y] in geom.positions() {
            bounds = Some(match bounds {
                Some(b) => [x.min(b[0]), y.min(b[1]), x.max(b[2]), y.max(b[3])],
                None => [x, y, x, y],
            })
        }
        families.insert(geom.family());
        if !first {
            out.write_all(b",")?
        }
        first = false;
        #[derive(serde::Serialize)]
        struct Feature {
            feature_id: String,
            attributes: Map<String, Value>,
            geometry: super::codec::Geom,
        }
        serde_json::to_writer(
            &mut *out,
            &Feature {
                feature_id: fid,
                attributes: attrs,
                geometry: geom,
            },
        )?;
    }
    let family = if families.len() > 1 {
        findings.push(
            Finding::new(
                "MIXED_GEOMETRY_FAMILY",
                "Mixed geometry families are not supported.",
                None,
            )
            .wire(),
        );
        "mixed"
    } else {
        families
            .into_iter()
            .next()
            .unwrap_or(match m.kind.as_str() {
                "LineString" => "LineString",
                "Polygon" => "Polygon",
                _ => "Point",
            })
    };
    let crs = m
        .epsg
        .or_else(|| declared.and_then(|v| i32::try_from(v).ok()))
        .unwrap_or(4326);
    out.write_all(b"]")?;
    let mut metadata = json!({"member_name":m.name,"geometry_family":family,"dimensions":if non_xy {"XYZ"} else {"XY"},
        "detected_crs":m.epsg,"detected_encoding":"utf-8","requires_encoding_resolution":false,
        "fields":m.fields_wire(),"extent":bounds.map(|b|extent_value(b,crs))});
    metadata["findings"] = Value::Array(findings);
    for (key, value) in metadata.as_object().unwrap() {
        out.write_all(b",")?;
        serde_json::to_writer(&mut *out, key)?;
        out.write_all(b":")?;
        serde_json::to_writer(&mut *out, value)?;
    }
    out.write_all(b"}")?;
    Ok(())
}

#[derive(Debug)]
pub(crate) enum SyncReadError {
    InvalidFormat(&'static str),
    InvalidLayer(String),
    Output(io::Error),
}
impl From<FormatError> for SyncReadError {
    fn from(error: FormatError) -> Self {
        match error {
            FormatError::Input(msg) => Self::InvalidFormat(msg),
            FormatError::Output(err) => Self::Output(err),
        }
    }
}

/// E12 operates on one vector layer. Check persisted IDs before the normal
/// import parser generates replacement IDs for duplicate or unlabelled rows.
pub(crate) fn sync_records(path: &Path, crs: i32) -> std::result::Result<Value, SyncReadError> {
    let db = open_source(path)?;
    let mut layers = inventory(&db)?.into_iter().filter(|m| m.kind != "unknown");
    let layer = layers.next().ok_or_else(|| {
        SyncReadError::InvalidLayer("Uploaded GeoPackage contains no vector feature layers.".into())
    })?;
    if layers.next().is_some() {
        return Err(SyncReadError::InvalidLayer(
            "Uploaded GeoPackage must contain exactly one vector layer for sync.".into(),
        ));
    }
    if let Some(reason) = layer.reason.as_ref() {
        return Err(SyncReadError::InvalidLayer(reason.clone()));
    }
    match layer.epsg {
        None => {
            return Err(SyncReadError::InvalidLayer(
                "Uploaded GeoPackage is missing an explicit supported EPSG CRS.".into(),
            ))
        }
        Some(code) if code != crs => {
            return Err(SyncReadError::InvalidLayer(format!(
                "Uploaded GeoPackage CRS EPSG:{code} does not match layer CRS EPSG:{crs}."
            )))
        }
        _ => {}
    }
    if layer.has_id {
        let sql=format!("SELECT CAST(ovg_feature_id AS TEXT) FROM {} WHERE ovg_feature_id IS NOT NULL GROUP BY ovg_feature_id HAVING COUNT(*)>1 LIMIT 1",ident(&layer.name));
        let duplicate = db
            .query_row(&sql, [], |row| row.get::<_, String>(0))
            .optional()
            .map_err(FormatError::from)?;
        if let Some(id) = duplicate {
            return Err(SyncReadError::InvalidLayer(format!(
                "Duplicate ovg_feature_id in uploaded GeoPackage: {id}"
            )));
        }
    }
    let mut out = Vec::new();
    parse(&db, &layer, Some(i64::from(crs)), &mut out)?;
    serde_json::from_slice(&out).map_err(|err| SyncReadError::Output(err.into()))
}
