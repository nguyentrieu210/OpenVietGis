use super::codec::{
    extent_value, is_feature_id, normalize_encoding, supported_crs, Field, Finding,
    MAX_TRANSFER_FEATURES,
};
use super::inspection_file::{Error, InputError, Request};
use serde_json::{json, Map, Value};
use std::{collections::HashSet, io::Write, path::Path};
mod archive;
mod dbf;
mod geometry;
pub(crate) use archive::unpack_with_limits;
pub(crate) use dbf::RawTable;
pub(crate) use geometry::{header as shape_header, next_record};
#[cfg(test)]
mod tests;

/// Numeric value of `PARAMETER["name",value]` in upper-cased, space-free WKT1.
fn parameter(flat: &str, name: &str) -> Option<f64> {
    let marker = format!("PARAMETER[\"{name}\",");
    let rest = &flat[flat.find(&marker)? + marker.len()..];
    rest[..rest.find(']')?].parse().ok()
}

/// Transverse Mercator `.prj` without an EPSG authority (ESRI, MapInfo or a QGIS
/// custom CRS): match datum, central meridian and scale to a supported zone.
fn transverse_mercator_code(flat: &str) -> Option<i32> {
    let vn2000 = [
        "VIETNAM_2000",
        "VN_2000",
        "VN-2000",
        "VN2000",
        "TOWGS84[-191.904",
    ]
    .iter()
    .any(|s| flat.contains(s));
    let wgs84 = ["DATUM[\"WGS_1984\"", "DATUM[\"D_WGS_1984\""]
        .iter()
        .any(|s| flat.contains(s));
    let tm = flat.contains("TRANSVERSE_MERCATOR") || flat.contains("GAUSS_KRUGER");
    let zero = |name| parameter(flat, name).unwrap_or(0.0).abs() < 1e-9;
    if !tm
        || vn2000 == wgs84
        || (parameter(flat, "FALSE_EASTING")? - 500_000.0).abs() > 1e-6
        || !zero("FALSE_NORTHING")
        || !zero("LATITUDE_OF_ORIGIN")
    {
        return None;
    }
    let meridian = parameter(flat, "CENTRAL_MERIDIAN")?;
    let scale = parameter(flat, "SCALE_FACTOR")?;
    ovg_core::crs::exchange_crs_codes()
        .into_iter()
        .filter(|code| ovg_core::crs::is_native_vn2000(*code) == vn2000)
        .find(|code| {
            ovg_core::crs::transverse_mercator(*code)
                .is_some_and(|(m, k)| (m - meridian).abs() < 1e-7 && (k - scale).abs() < 1e-9)
        })
        .and_then(|code| i32::try_from(code).ok())
}

pub(super) fn projection(raw: &[u8]) -> Option<i32> {
    let decoded = String::from_utf8_lossy(raw);
    let text = decoded.trim();
    if let Some(t) = text
        .strip_suffix(']')
        .and_then(|t| t.trim_end().strip_suffix(']'))
    {
        for (marker, quoted) in [("AUTHORITY[\"EPSG\"", true), ("ID[\"EPSG\"", false)] {
            let Some((_, suffix)) = t.rsplit_once(marker) else {
                continue;
            };
            let Some(raw) = suffix.trim_start().strip_prefix(',') else {
                continue;
            };
            let code = if quoted {
                raw.trim_start()
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
            } else {
                Some(raw.trim_start())
            };
            if let Some(code) =
                code.filter(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()))
            {
                return code.parse().ok().filter(|n: &i32| supported_crs(*n));
            }
        }
    }
    let upper = text.to_ascii_uppercase();
    if upper.starts_with("GEOGCS[") {
        if ["\"WGS_1984\"", "\"GCS_WGS_1984\"", "\"WGS 84\""]
            .iter()
            .any(|s| upper.contains(s))
            && (upper.contains("DATUM[\"WGS_1984\"") || upper.contains("DATUM[\"D_WGS_1984\""))
        {
            return Some(4326);
        }
        if upper.contains("VIETNAM_2000") || upper.replace(' ', "").contains("TOWGS84[-191.904") {
            return Some(4756);
        }
    }
    if upper.starts_with("PROJCS[") {
        if upper.contains("PSEUDO-MERCATOR") || upper.contains("MERCATOR_AUXILIARY_SPHERE") {
            return Some(3857);
        }
        return transverse_mercator_code(&upper.replace(' ', ""));
    }
    None
}

struct Member<'a> {
    name: &'a str,
    parts: &'a archive::Parts,
    table: Option<dbf::Table>,
    kind: i32,
    family: &'static str,
    crs: Option<i32>,
    cpg: Option<&'static str>,
    reason: Option<String>,
}
impl<'a> Member<'a> {
    fn new(name: &'a str, parts: &'a archive::Parts, encoding: Option<&str>) -> Self {
        let mut m = Self {
            name,
            parts,
            table: None,
            kind: 0,
            family: "unknown",
            crs: None,
            cpg: None,
            reason: None,
        };
        let missing = ["shp", "shx", "dbf"]
            .into_iter()
            .filter(|s| !parts.contains_key(*s))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            m.reason = Some(format!(
                "Incomplete Shapefile set; missing: {}.",
                missing.join(", ")
            ));
            return m;
        }
        m.cpg = parts.get("cpg").and_then(|b| {
            normalize_encoding(
                &b.iter()
                    .copied()
                    .filter(u8::is_ascii)
                    .map(char::from)
                    .collect::<String>(),
            )
        });
        m.crs = parts.get("prj").and_then(|b| projection(b));
        let table = dbf::Table::open(&parts["dbf"], m.cpg.or(encoding).unwrap_or("latin-1"));
        let kind = geometry::header(&parts["shp"]);
        let good_index = kind.is_some()
            && kind == geometry::header(&parts["shx"])
            && table.as_ref().is_some_and(|t| {
                (parts["shx"].len() - 100) % 8 == 0 && (parts["shx"].len() - 100) / 8 == t.count
            });
        if !good_index {
            m.reason = Some(
                "Shapefile components could not be decoded with the selected encoding.".into(),
            );
            return m;
        }
        m.kind = kind.unwrap();
        m.family = match m.kind {
            1 => "Point",
            3 => "LineString",
            5 => "Polygon",
            _ => "unsupported",
        };
        let count = table.as_ref().unwrap().count;
        m.reason = if m.family == "unsupported" {
            Some(format!("Unsupported Shapefile shapeType {}.", m.kind))
        } else if count > MAX_TRANSFER_FEATURES {
            Some(format!(
                "Feature count {count} exceeds limit of {MAX_TRANSFER_FEATURES}."
            ))
        } else {
            None
        };
        m.table = table;
        m
    }
    fn fields(&self) -> Vec<Value> {
        self.table
            .as_ref()
            .map(|t| t.fields.iter().map(Field::wire).collect())
            .unwrap_or_default()
    }
    fn wire(&self) -> Value {
        json!({"name":self.name,"eligible":self.reason.is_none(),"reason":self.reason,"geometry_family":self.family,
            "dimensions":if self.table.is_some(){"XY"}else{"unknown"},"feature_count":self.table.as_ref().map_or(0,|t|t.count),
            "detected_crs":self.crs,"detected_encoding":self.cpg,"fields":self.fields()})
    }
    fn parse(&self, req: &Request, out: &mut impl Write) -> Result<(), Error> {
        let t = self.table.as_ref().unwrap();
        let db = &self.parts["dbf"];
        let declared = req
            .declared_encoding
            .as_deref()
            .and_then(normalize_encoding);
        let has_non_ascii_name = t.fields.iter().any(|field| !field.source_name.is_ascii());
        let needs = self.cpg.is_none()
            && declared.is_none()
            && (has_non_ascii_name || !db[t.start..].is_ascii());
        let resolved = self
            .cpg
            .or(declared)
            .or_else(|| (!needs).then_some("utf-8"));
        let enc = resolved.unwrap_or("latin-1");
        let mut findings = Vec::new();
        if let (Some(file), Some(chosen)) = (self.cpg, declared) {
            if file != chosen {
                findings.push(
                    Finding::new(
                        "ENCODING_CONFLICT",
                        format!("Declared encoding '{chosen}' conflicts with .cpg '{file}'."),
                        None,
                    )
                    .wire(),
                )
            }
        }
        if t.excess {
            findings.push(Finding::new("TOO_MANY_FIELDS", "Field count exceeds 100.", None).wire())
        }
        let crs = self
            .crs
            .or_else(|| req.declared_source_crs.and_then(|v| i32::try_from(v).ok()))
            .unwrap_or(4326);
        let mut seen = HashSet::new();
        let mut bounds: Option<[f64; 4]> = None;
        let mut first = true;
        let mut offset = 100;
        let bad_index =
            || InputError::invalid("INVALID_ZIP", "Shapefile index and records disagree.");
        out.write_all(br#"{"features":["#)?;
        for idx in 0..t.count {
            let row = t.row(db, idx);
            let bytes = geometry::record(&self.parts["shp"], &self.parts["shx"], idx, &mut offset)
                .ok_or_else(bad_index)?;
            if row[0] == b'*' {
                continue;
            }
            if row[0] != b' ' {
                return Err(
                    InputError::invalid("INVALID_ZIP", "Invalid DBF deletion flag.").into(),
                );
            }
            let geom = match geometry::decode(bytes, self.kind) {
                Ok(g) => g,
                Err((code, msg)) => {
                    findings.push(Finding::new(code, msg, Some(idx)).wire());
                    continue;
                }
            };
            let source_id = match t.id(row, enc) {
                Ok(id) => id,
                Err(()) => {
                    let mut finding = Finding::new(
                        "ENCODING_DECODE_FAILED",
                        format!("DBF attributes could not be decoded cleanly as '{enc}'."),
                        Some(idx),
                    );
                    finding.field_name = Some("OVG_FID".into());
                    findings.push(finding.wire());
                    continue;
                }
            };
            let mut id = source_id
                .filter(|s| is_feature_id(s))
                .unwrap_or_else(|| format!("feat-{:06}", idx + 1));
            if !seen.insert(id.clone()) {
                id = format!("feat-{:06}", idx + 1);
                if !seen.insert(id.clone()) {
                    findings.push(
                        Finding::new(
                            "INVALID_ATTRIBUTE_VALUE",
                            "Generated feature ID conflicts with an existing ID.",
                            Some(idx),
                        )
                        .wire(),
                    );
                    continue;
                }
            }
            let mut attrs = Map::new();
            for (i, field) in t.fields.iter().enumerate() {
                match t.value(row, i, enc) {
                    Ok(v) => {
                        attrs.insert(field.field_id.clone(), v);
                    }
                    Err(message) => {
                        let mut finding = if message == "Invalid DBF text encoding." {
                            Finding::new(
                                "ENCODING_DECODE_FAILED",
                                format!("DBF attributes could not be decoded cleanly as '{enc}'."),
                                Some(idx),
                            )
                        } else {
                            Finding::new("INVALID_ATTRIBUTE_VALUE", message, Some(idx))
                        };
                        finding.field_name = Some(field.source_name.clone());
                        findings.push(finding.wire());
                    }
                }
            }
            for [x, y] in geom.positions() {
                bounds = Some(match bounds {
                    None => [x, y, x, y],
                    Some(b) => [x.min(b[0]), y.min(b[1]), x.max(b[2]), y.max(b[3])],
                })
            }
            if !first {
                out.write_all(b",")?
            }
            first = false;
            #[derive(serde::Serialize)]
            struct Record {
                feature_id: String,
                attributes: Map<String, Value>,
                geometry: super::codec::Geom,
            }
            serde_json::to_writer(
                &mut *out,
                &Record {
                    feature_id: id,
                    attributes: attrs,
                    geometry: geom,
                },
            )?;
        }
        if offset != self.parts["shp"].len() {
            return Err(bad_index().into());
        }
        out.write_all(b"]")?;
        let meta = json!({"member_name":self.name,"fields":self.fields(),"detected_crs":self.crs,"detected_encoding":resolved,
            "requires_encoding_resolution":needs,"geometry_family":self.family,"dimensions":"XY",
            "extent":bounds.map(|b|extent_value(b,crs)),"findings":findings});
        for (key, value) in meta.as_object().unwrap() {
            out.write_all(b",")?;
            serde_json::to_writer(&mut *out, key)?;
            out.write_all(b":")?;
            serde_json::to_writer(&mut *out, value)?;
        }
        out.write_all(b"}")?;
        Ok(())
    }
}

pub(super) fn inspect(path: &Path, req: Request, out: &mut impl Write) -> Result<(), Error> {
    inspect_bytes(&std::fs::read(path)?, req, out)
}
fn inspect_bytes(bytes: &[u8], req: Request, out: &mut impl Write) -> Result<(), Error> {
    let files = archive::unpack(bytes)?;
    let members: Vec<_> = files
        .iter()
        .map(|(name, parts)| {
            Member::new(
                name,
                parts,
                req.declared_encoding
                    .as_deref()
                    .and_then(normalize_encoding),
            )
        })
        .collect();
    let mut eligible = members.iter().filter(|m| m.reason.is_none());
    let selected = if let Some(s) = req.selected_member.as_deref() {
        eligible.find(|m| m.name == s)
    } else {
        let first = eligible.next();
        first.filter(|_| eligible.next().is_none())
    };
    out.write_all(br#"{"members":["#)?;
    for (i, m) in members.iter().enumerate() {
        if i > 0 {
            out.write_all(b",")?
        }
        serde_json::to_writer(&mut *out, &m.wire())?;
    }
    out.write_all(br#"],"parsed":"#)?;
    if let Some(member) = selected {
        member.parse(&req, out)?
    } else {
        out.write_all(b"null")?
    }
    out.write_all(b"}")?;
    Ok(())
}
