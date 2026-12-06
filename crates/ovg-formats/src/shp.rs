//! ESRI Shapefile: archive grouping, record walking, geometry decoding, `.prj` → EPSG,
//! a general reader and a ZIP writer. The Web transfer profile builds on the same primitives.
use crate::dbf::{self, Cell, RawTable};
use crate::geom::{close, Pos};
use crate::{archive, Dataset, Error, Feature, Geometry, Kind};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub type Parts = BTreeMap<String, Vec<u8>>;
pub type Groups = BTreeMap<String, Parts>;
pub type Issue = (&'static str, &'static str);

const INVALID: Error = Error::invalid(
    "INVALID_SHAPEFILE",
    "Invalid or mismatched Shapefile components.",
);

/// EPSG code, name and WKT for every CRS the platform can write to a `.prj`.
pub fn crs_definitions() -> impl Iterator<Item = (i32, &'static str, &'static str)> {
    include_str!("crs.tsv").lines().filter_map(|row| {
        let (code, rest) = row.split_once('\t')?;
        let (name, wkt) = rest.split_once('\t')?;
        Some((code.parse().ok()?, name, wkt))
    })
}

/// Shapefile members of a ZIP grouped by path stem and lower-case extension.
pub fn unpack(data: &[u8], max_entries: usize, max_bytes: usize) -> Result<Groups, Error> {
    let mut groups = Groups::new();
    for (name, buf) in archive::unpack(data, max_entries, max_bytes)? {
        if let Some((stem, ext)) = name.rsplit_once('.') {
            let ext = ext.to_ascii_lowercase();
            if matches!(ext.as_str(), "shp" | "shx" | "dbf" | "prj" | "cpg") {
                groups.entry(stem.to_owned()).or_default().insert(ext, buf);
            }
        }
    }
    if groups.is_empty() {
        return Err(Error::invalid(
            "MISSING_SHAPEFILE_COMPONENTS",
            "ZIP archive does not contain Shapefile (.shp/.shx/.dbf) components.",
        ));
    }
    Ok(groups)
}

/// Shape type of a valid SHP/SHX main header.
pub fn header(bytes: &[u8]) -> Option<i32> {
    let h = bytes.get(..100)?;
    let length = u32::from_be_bytes(h[24..28].try_into().ok()?);
    if h[..4] != 9994u32.to_be_bytes()
        || u64::from(length) * 2 != bytes.len() as u64
        || h[28..32] != 1000u32.to_le_bytes()
    {
        return None;
    }
    Some(i32::from_le_bytes(h[32..36].try_into().ok()?))
}

/// Next record content at `expected`, cross-checked against the SHX entry when present.
pub fn next_record<'a>(
    shp: &'a [u8],
    shx: Option<&[u8]>,
    idx: usize,
    expected: &mut usize,
) -> Option<&'a [u8]> {
    let offset = *expected;
    let head = shp.get(offset..offset + 8)?;
    if let Some(shx) = shx {
        let pos = 100 + idx * 8;
        let entry = shx.get(pos..pos + 8)?;
        let words = u32::from_be_bytes(entry[..4].try_into().ok()?);
        if u64::from(words) * 2 != offset as u64 || head[4..] != entry[4..] {
            return None;
        }
    }
    let length = u32::from_be_bytes(head[4..].try_into().ok()?) as usize;
    let end = offset.checked_add(8)?.checked_add(length.checked_mul(2)?)?;
    let content = shp.get(offset + 8..end)?;
    *expected = end;
    Some(content)
}

const TRUNCATED: Issue = ("INVALID_GEOMETRY", "Invalid Shapefile geometry record.");
const NULL: Issue = ("NULL_GEOMETRY", "Feature has null/empty geometry.");
fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}
fn point(data: &[u8]) -> Result<Pos, Issue> {
    let x = f64::from_le_bytes(data[..8].try_into().map_err(|_| TRUNCATED)?);
    let y = f64::from_le_bytes(data[8..16].try_into().map_err(|_| TRUNCATED)?);
    if !x.is_finite() || !y.is_finite() {
        return Err(("INVALID_GEOMETRY", "Non-finite coordinate."));
    }
    Ok([x, y])
}

/// XY parts of one record of member type `shape` (Point, MultiPoint, PolyLine, Polygon and
/// their Z/M forms). Points and multipoints return one part. Rings are returned as stored.
pub fn parts(data: &[u8], shape: i32, max_points: usize) -> Result<Vec<Vec<Pos>>, Issue> {
    let kind = i32::from_le_bytes(
        data.get(..4)
            .ok_or(TRUNCATED)?
            .try_into()
            .map_err(|_| TRUNCATED)?,
    );
    if kind == 0 {
        return Err(NULL);
    }
    if kind != shape {
        return Err(("UNSUPPORTED_GEOMETRY", "Shape type disagrees with member."));
    }
    let plain = kind < 10;
    let limit = (
        "INVALID_GEOMETRY",
        "Geometry exceeds the supported vertex limit.",
    );
    match kind % 10 {
        1 => {
            let p = data
                .get(4..)
                .filter(|p| p.len() == 16 || !plain && p.len() >= 16)
                .ok_or(TRUNCATED)?;
            Ok(vec![vec![point(p)?]])
        }
        8 => {
            let n = u32_at(data, 36).ok_or(TRUNCATED)?;
            if n == 0 {
                return Err(NULL);
            }
            if n > max_points {
                return Err(limit);
            }
            let xy = data
                .get(40..)
                .filter(|c| c.len() / 16 >= n && (!plain || c.len() == n * 16))
                .ok_or(TRUNCATED)?;
            Ok(vec![xy[..n * 16]
                .chunks_exact(16)
                .map(point)
                .collect::<Result<_, _>>()?])
        }
        3 | 5 => {
            let count = u32_at(data, 36).ok_or(TRUNCATED)?;
            let points = u32_at(data, 40).ok_or(TRUNCATED)?;
            if count == 0 || points == 0 {
                return Err(NULL);
            }
            if points > max_points {
                return Err(limit);
            }
            let split = count
                .checked_mul(4)
                .and_then(|n| n.checked_add(44))
                .ok_or(TRUNCATED)?;
            let indices = data.get(44..split).ok_or(TRUNCATED)?;
            let xy_len = points.checked_mul(16).ok_or(TRUNCATED)?;
            let coords = data
                .get(split..)
                .filter(|p| {
                    if plain {
                        p.len() == xy_len
                    } else {
                        p.len() >= xy_len
                    }
                })
                .ok_or(TRUNCATED)?;
            let mut starts = indices
                .chunks_exact(4)
                .map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as usize)
                .peekable();
            if starts.peek() != Some(&0) {
                return Err(TRUNCATED);
            }
            let mut out = Vec::with_capacity(count);
            while let Some(start) = starts.next() {
                let end = starts.peek().copied().unwrap_or(points);
                if start >= end || end > points {
                    return Err(TRUNCATED);
                }
                out.push(
                    coords[start * 16..end * 16]
                        .chunks_exact(16)
                        .map(point)
                        .collect::<Result<_, _>>()?,
                );
            }
            Ok(out)
        }
        _ => Err(("UNSUPPORTED_GEOMETRY", "Unsupported Shapefile shape type.")),
    }
}

/// Twice the signed area; ESRI exteriors are clockwise (negative).
pub fn signed_area(ring: &[Pos]) -> f64 {
    ring.windows(2)
        .map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1])
        .sum()
}

fn contains(ring: &[Pos], p: Pos) -> bool {
    let mut inside = false;
    for w in ring.windows(2) {
        let ([x1, y1], [x2, y2]) = (w[0], w[1]);
        if (y1 > p[1]) != (y2 > p[1]) && p[0] < (x2 - x1) * (p[1] - y1) / (y2 - y1) + x1 {
            inside = !inside;
        }
    }
    inside
}

/// Group ESRI rings into polygons: clockwise rings start polygons, the rest become holes of
/// the exterior that contains them. Files with no clockwise ring keep every ring as exterior.
fn polygons(rings: Vec<Vec<Pos>>) -> Option<Geometry> {
    let rings: Vec<Vec<Pos>> = rings.into_iter().map(close).collect();
    if rings.iter().any(|r| r.len() < 4) {
        return None;
    }
    let any_exterior = rings.iter().any(|r| signed_area(r) < 0.0);
    let (mut shells, mut holes): (Vec<Vec<Vec<Pos>>>, Vec<Vec<Pos>>) = (Vec::new(), Vec::new());
    for ring in rings {
        if !any_exterior || signed_area(&ring) < 0.0 {
            shells.push(vec![ring]);
        } else {
            holes.push(ring);
        }
    }
    for hole in holes {
        let owner = shells
            .iter()
            .position(|s| contains(&s[0], hole[0]))
            .unwrap_or(shells.len() - 1);
        shells[owner].push(hole);
    }
    Some(if shells.len() == 1 {
        Geometry::Polygon(shells.remove(0))
    } else {
        Geometry::MultiPolygon(shells)
    })
}

/// General decoding of one record; `Ok(None)` for a null shape.
pub fn geometry(data: &[u8], shape: i32) -> Result<Option<Geometry>, Issue> {
    let mut p = match parts(data, shape, usize::MAX) {
        Err(issue) if issue == NULL => return Ok(None),
        other => other?,
    };
    let bad = ("INVALID_GEOMETRY", "Invalid Shapefile geometry record.");
    let g = match shape % 10 {
        1 => Geometry::Point(p[0][0]),
        8 => Geometry::MultiPoint(p.remove(0)),
        3 if p.len() == 1 => Geometry::LineString(p.remove(0)),
        3 => Geometry::MultiLineString(p),
        _ => polygons(p).ok_or(bad)?,
    };
    g.checked().map(Some).ok_or(bad)
}

fn param(flat: &str, name: &str) -> Option<f64> {
    let (_, rest) = flat.split_once(&format!("PARAMETER[\"{name}\","))?;
    rest.split(']').next()?.trim().parse().ok()
}

/// Transverse Mercator `.prj` without an EPSG authority (ESRI, MapInfo or a QGIS
/// custom CRS): match datum, central meridian and scale to an exchange CRS zone.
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
    let zero = |name| param(flat, name).unwrap_or(0.0).abs() < 1e-9;
    if !tm
        || vn2000 == wgs84
        || (param(flat, "FALSE_EASTING")? - 500_000.0).abs() > 1e-6
        || !zero("FALSE_NORTHING")
        || !zero("LATITUDE_OF_ORIGIN")
    {
        return None;
    }
    let meridian = param(flat, "CENTRAL_MERIDIAN")?;
    let scale = param(flat, "SCALE_FACTOR")?;
    ovg_core::crs::exchange_crs_codes()
        .into_iter()
        .filter(|code| ovg_core::crs::is_native_vn2000(*code) == vn2000)
        .find(|code| {
            ovg_core::crs::transverse_mercator(*code)
                .is_some_and(|(m, k)| (m - meridian).abs() < 1e-7 && (k - scale).abs() < 1e-9)
        })
        .and_then(|code| i32::try_from(code).ok())
}

/// EPSG code declared by a `.prj`: an outer EPSG authority, or a recognised WGS 84,
/// Web Mercator, VN-2000 or Transverse Mercator exchange CRS (VN-2000 TM-3/UTM,
/// WGS 84 UTM 48N/49N) definition. Hosts filter the code to the CRS they support.
pub fn prj_epsg(raw: &[u8]) -> Option<i32> {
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
                return code.parse().ok();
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

/// The only Shapefile set in a ZIP.
pub fn read_zip(
    bytes: &[u8],
    encoding: Option<&str>,
    limits: crate::Limits,
) -> Result<Dataset, Error> {
    let mut sets = unpack(bytes, limits.archive_entries, limits.archive_bytes)?
        .into_values()
        .filter(|p| p.contains_key("shp"));
    let parts = sets.next().ok_or(INVALID)?;
    if sets.next().is_some() {
        return Err(Error::invalid(
            "MULTIPLE_SHAPEFILES",
            "ZIP holds several Shapefiles; extract it and open one .shp.",
        ));
    }
    read_parts(&parts, encoding)
}

/// General reader: every supported shape type, multipart geometry, DBF code page from
/// `.cpg`, then `encoding`, then UTF-8 when valid, else Windows-1258.
pub fn read_parts(parts: &Parts, encoding: Option<&str>) -> Result<Dataset, Error> {
    let (Some(shp), Some(db)) = (parts.get("shp"), parts.get("dbf")) else {
        return Err(Error::invalid(
            "MISSING_SHAPEFILE_COMPONENTS",
            "Shapefile needs .shp and .dbf files.",
        ));
    };
    let shx = parts.get("shx").map(Vec::as_slice);
    let cpg = parts.get("cpg").and_then(|b| {
        dbf::normalize_encoding(String::from_utf8_lossy(b).trim_start_matches('\u{feff}'))
    });
    let declared = encoding.and_then(dbf::normalize_encoding);
    let probe = RawTable::open(db, "latin-1").ok_or(INVALID)?;
    let utf8 =
        RawTable::open(db, "utf-8").is_some() && std::str::from_utf8(&db[probe.start..]).is_ok();
    let enc = cpg
        .or(declared)
        .unwrap_or(if utf8 { "utf-8" } else { "windows-1258" });
    let table = RawTable::open(db, enc).ok_or(Error::invalid(
        "ENCODING_DECODE_FAILED",
        "DBF text does not match the selected encoding.",
    ))?;
    let kind = header(shp)
        .filter(|k| matches!(k, 1 | 3 | 5 | 8 | 11 | 13 | 15 | 18 | 21 | 23 | 25 | 28))
        .ok_or(Error::invalid(
            "UNSUPPORTED_GEOMETRY",
            "Unsupported or invalid Shapefile shape type.",
        ))?;
    if shx.is_some_and(|i| header(i) != Some(kind) || (i.len() - 100) / 8 != table.count) {
        return Err(INVALID);
    }
    if table.count > crate::MAX_FEATURES {
        return Err(crate::TOO_MANY);
    }
    let mut out = Dataset {
        epsg: parts.get("prj").and_then(|b| prj_epsg(b)),
        ..Dataset::default()
    };
    let mut offset = 100;
    for (idx, row) in table.records(db).enumerate() {
        let record = next_record(shp, shx, idx, &mut offset).ok_or(INVALID)?;
        match row[0] {
            b'*' => continue,
            b' ' => {}
            _ => return Err(INVALID),
        }
        // A null shape is empty and skipped; a corrupt one fails the whole read.
        let geometry = match geometry(record, kind) {
            Ok(Some(g)) => g,
            Ok(None) => {
                out.skipped += 1;
                continue;
            }
            Err((code, message)) => return Err(Error::invalid(code, message).at(idx)),
        };
        let mut properties = Map::new();
        for col in &table.columns {
            let value = match dbf::cell(col, row, enc).map_err(|_| {
                Error::invalid(
                    "ENCODING_DECODE_FAILED",
                    "DBF text does not match the selected encoding.",
                )
            })? {
                Cell::Null => Value::Null,
                Cell::Bool(b) => json!(b),
                Cell::Int(i) => json!(i),
                Cell::Num(n) => json!(n),
                Cell::Text(t) => json!(t),
            };
            properties.insert(col.name.clone(), value);
        }
        out.push(Feature {
            geometry,
            properties,
        })?;
    }
    if offset != shp.len() {
        return Err(INVALID);
    }
    Ok(out)
}

fn family(g: &Geometry) -> i32 {
    match g {
        Geometry::Point(_) => 1,
        Geometry::MultiPoint(_) => 8,
        Geometry::LineString(_) | Geometry::MultiLineString(_) => 3,
        Geometry::Polygon(_) | Geometry::MultiPolygon(_) => 5,
    }
}

fn shape_header(out: &mut [u8], kind: i32, bbox: [f64; 4]) {
    let words = (out.len() / 2) as u32;
    out[..4].copy_from_slice(&9994u32.to_be_bytes());
    out[24..28].copy_from_slice(&words.to_be_bytes());
    out[28..32].copy_from_slice(&1000u32.to_le_bytes());
    out[32..36].copy_from_slice(&kind.to_le_bytes());
    for (i, v) in bbox.iter().enumerate() {
        out[36 + 8 * i..44 + 8 * i].copy_from_slice(&v.to_le_bytes());
    }
}

fn bbox(paths: &[&[Pos]]) -> [f64; 4] {
    paths.iter().flat_map(|p| p.iter()).fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        },
    )
}

fn record(g: &Geometry, kind: i32) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend(kind.to_le_bytes());
    let xy = |o: &mut Vec<u8>, p: &Pos| {
        o.extend(p[0].to_le_bytes());
        o.extend(p[1].to_le_bytes());
    };
    if let Geometry::Point(p) = g {
        if kind == 1 {
            xy(&mut o, p);
            return o;
        }
    }
    // ESRI rings: exterior clockwise, holes counter-clockwise.
    let oriented = |rings: &[Vec<Pos>]| -> Vec<Vec<Pos>> {
        rings
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut r = r.clone();
                if (i == 0) == (signed_area(&r) > 0.0) {
                    r.reverse();
                }
                r
            })
            .collect()
    };
    let paths: Vec<Vec<Pos>> = match g {
        Geometry::Point(p) => vec![vec![*p]],
        Geometry::MultiPoint(p) => vec![p.clone()],
        Geometry::LineString(l) => vec![l.clone()],
        Geometry::MultiLineString(m) => m.clone(),
        Geometry::Polygon(r) => oriented(r),
        Geometry::MultiPolygon(m) => m.iter().flat_map(|p| oriented(p)).collect(),
    };
    let refs: Vec<&[Pos]> = paths.iter().map(Vec::as_slice).collect();
    for v in bbox(&refs) {
        o.extend(v.to_le_bytes());
    }
    let total: usize = paths.iter().map(Vec::len).sum();
    if kind == 8 {
        o.extend((total as u32).to_le_bytes());
    } else {
        o.extend((paths.len() as u32).to_le_bytes());
        o.extend((total as u32).to_le_bytes());
        let mut start = 0u32;
        for p in &paths {
            o.extend(start.to_le_bytes());
            start += p.len() as u32;
        }
    }
    paths.iter().flatten().for_each(|p| xy(&mut o, p));
    o
}

/// Shapefile ZIP (`.shp/.shx/.dbf/.cpg` and `.prj` when the EPSG code is known).
pub fn write_zip(name: &str, features: &[Feature], epsg: i32) -> Result<Vec<u8>, Error> {
    let kinds: std::collections::BTreeSet<i32> =
        features.iter().map(|f| family(&f.geometry)).collect();
    let kind =
        match kinds.into_iter().collect::<Vec<_>>().as_slice() {
            [k] => *k,
            [1, 8] => 8,
            [] => {
                return Err(Error::invalid(
                    "EMPTY_LAYER",
                    "Layer has no features to export.",
                ))
            }
            _ => return Err(Error::invalid(
                "MIXED_GEOMETRY",
                "Shapefile holds one geometry family; export GeoPackage, FlatGeobuf or GeoParquet.",
            )),
        };
    let too_large = Error::limit(
        "FILE_TOO_LARGE",
        "Shapefile exceeds the 2 GiB format limit.",
    );
    let mut shp = vec![0u8; 100];
    let mut shx = vec![0u8; 100];
    let mut all = Vec::new();
    for (i, f) in features.iter().enumerate() {
        let content = record(&f.geometry, kind);
        all.extend(f.geometry.paths());
        shx.extend(((shp.len() / 2) as u32).to_be_bytes());
        shx.extend(((content.len() / 2) as u32).to_be_bytes());
        shp.extend((i as u32 + 1).to_be_bytes());
        shp.extend(((content.len() / 2) as u32).to_be_bytes());
        shp.extend(content);
        if shp.len() > i32::MAX as usize {
            return Err(too_large);
        }
    }
    let b = bbox(&all);
    shape_header(&mut shp, kind, b);
    shape_header(&mut shx, kind, b);

    let columns = crate::columns(features);
    let mut used: Vec<String> = Vec::new();
    let names: Vec<String> = columns
        .iter()
        .enumerate()
        .map(|(i, (key, _))| {
            let base: String = key
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(10)
                .collect();
            let root = if base.trim_matches('_').is_empty() {
                format!("F{i}")
            } else {
                base
            };
            let mut name = root.clone();
            let mut n = 1;
            while used.iter().any(|u| u.eq_ignore_ascii_case(&name)) {
                let suffix = n.to_string();
                name = format!("{}{suffix}", &root[..root.len().min(10 - suffix.len())]);
                n += 1;
            }
            used.push(name.clone());
            name
        })
        .collect();
    let spec = |k: &Kind| match k {
        Kind::Bool => (b'L', 1u8, 0u8),
        Kind::Int => (b'N', 20, 0),
        Kind::Num => (b'N', 24, 8),
        Kind::Text => (b'C', 254, 0),
    };
    let mut db = Vec::new();
    dbf::header(
        &mut db,
        columns.iter().zip(&names).map(|((_, k), n)| {
            let (t, w, s) = spec(k);
            (n.as_str(), t, w, s)
        }),
        features.len(),
    )
    .map_err(|_| Error::invalid("DBF_SCHEMA", "Too many attribute columns for DBF."))?;
    for f in features {
        db.push(b' ');
        for (key, k) in &columns {
            let (_, width, _) = spec(k);
            let width = usize::from(width);
            let v = f.properties.get(key).unwrap_or(&Value::Null);
            let text = match (k, v) {
                (_, Value::Null) => String::new(),
                (Kind::Bool, Value::Bool(b)) => if *b { "T" } else { "F" }.into(),
                (Kind::Int, v) => format!("{:>width$}", v.as_i64().unwrap_or_default()),
                (Kind::Num, v) => format!("{:>width$.8}", v.as_f64().unwrap_or(0.0)),
                (_, Value::String(s)) => dbf::utf8_prefix(s, width).into(),
                (_, v) => dbf::utf8_prefix(&v.to_string(), width).into(),
            };
            if text.len() > width {
                return Err(Error::invalid(
                    "DBF_NUMBER_OVERFLOW",
                    "A number is too wide for a DBF column.",
                ));
            }
            db.extend(text.as_bytes());
            db.extend(std::iter::repeat_n(b' ', width - text.len()));
        }
    }
    db.push(0x1a);
    let stem = crate::stem(name, "layer");
    let mut members = vec![
        (format!("{stem}.shp"), shp),
        (format!("{stem}.shx"), shx),
        (format!("{stem}.dbf"), db),
        (format!("{stem}.cpg"), b"UTF-8".to_vec()),
    ];
    // A Shapefile without .prj opens with an unknown CRS, so refuse rather than drop it.
    let (_, _, wkt) = crs_definitions()
        .find(|(c, _, _)| *c == epsg)
        .ok_or(Error::invalid(
            "CRS_UNSUPPORTED",
            "No .prj definition for this CRS; export in another CRS or format.",
        ))?;
    members.push((format!("{stem}.prj"), wkt.as_bytes().to_vec()));
    archive::zip(&members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prj_detects_authority_and_vn2000_zones() {
        assert_eq!(
            prj_epsg(br#"PROJCRS["project",BASEGEOGCRS["base",AUTHORITY["EPSG","4326"]],ID["EPSG",5899]]"#),
            Some(5899)
        );
        let esri = |cm: &str| {
            format!(
                r#"PROJCS["VN_2000_TM3",GEOGCS["GCS_VN_2000",DATUM["D_Vietnam_2000",SPHEROID["WGS_1984",6378137.0,298.257223563]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]],PROJECTION["Transverse_Mercator"],PARAMETER["False_Easting",500000.0],PARAMETER["False_Northing",0.0],PARAMETER["Central_Meridian",{cm}],PARAMETER["Scale_Factor",0.9999],PARAMETER["Latitude_Of_Origin",0.0],UNIT["Meter",1.0]]"#
            )
        };
        assert_eq!(prj_epsg(esri("107.75").as_bytes()), Some(5899));
        assert_eq!(prj_epsg(esri("105.75").as_bytes()), Some(9210));
        assert_eq!(prj_epsg(esri("99.5").as_bytes()), None);
        for (code, _, wkt) in crs_definitions() {
            assert_eq!(prj_epsg(wkt.as_bytes()), Some(code));
        }
    }

    #[test]
    fn multipart_polygons_holes_and_z_shapes_read_back() {
        let g = |v| Geometry::from_geojson(&v).unwrap();
        let features = vec![
            Feature {
                geometry: g(json!({"type":"MultiPolygon","coordinates":[
                    [[[0,0],[10,0],[10,10],[0,10],[0,0]],[[2,2],[2,4],[4,4],[4,2],[2,2]]],
                    [[[20,20],[30,20],[30,30],[20,20]]]]})),
                properties: Map::new(),
            },
            Feature {
                geometry: g(json!({"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]]]})),
                properties: json!({"ma":"x","dien_tich_dat":12.5})
                    .as_object()
                    .unwrap()
                    .clone(),
            },
        ];
        let zip = write_zip("ranh", &features, 5899).unwrap();
        let back = read_zip(&zip, None, crate::Limits::DESKTOP).unwrap();
        assert_eq!(back.epsg, Some(5899));
        assert_eq!(back.features[1].properties["dien_tich_"], json!(12.5));
        // Orientation is normalised to ESRI on write; compare ring sets by area.
        let Geometry::MultiPolygon(m) = &back.features[0].geometry else {
            panic!()
        };
        assert_eq!((m.len(), m[0].len(), m[1].len()), (2, 2, 1));
        // PolygonZ record: same XY block followed by Z range and values.
        let mut z = record(&features[1].geometry, 5);
        z[..4].copy_from_slice(&15i32.to_le_bytes());
        z.extend([0u8; 16 + 4 * 8]);
        assert!(matches!(geometry(&z, 15), Ok(Some(Geometry::Polygon(_)))));
        assert_eq!(geometry(&z[..50], 15).unwrap_err().0, "INVALID_GEOMETRY");
        assert_eq!(write_zip("a", &[], 4326).unwrap_err().code, "EMPTY_LAYER");
    }

    #[test]
    fn corrupt_records_fail_and_null_shapes_are_skipped() {
        let point = |x: f64| Feature {
            geometry: Geometry::Point([x, 1.0]),
            properties: Map::new(),
        };
        let limits = crate::Limits::DESKTOP;
        assert_eq!(
            write_zip("p", &[point(1.0)], 32647).unwrap_err().code,
            "CRS_UNSUPPORTED"
        );
        let zip = write_zip("p", &[point(1.0), point(f64::NAN)], 4326).unwrap();
        let err = read_zip(&zip, None, limits).unwrap_err();
        assert_eq!((err.code, err.record), ("INVALID_GEOMETRY", Some(1)));
        // Same file with the second record turned into a null shape (type 0).
        let mut parts = unpack(
            &write_zip("p", &[point(1.0), point(2.0)], 4326).unwrap(),
            9,
            1 << 20,
        )
        .unwrap()
        .remove("p")
        .unwrap();
        let shp = parts.get_mut("shp").unwrap();
        let second = 100 + 8 + 20 + 8;
        shp[second..second + 4].copy_from_slice(&0i32.to_le_bytes());
        let back = read_parts(&parts, None).unwrap();
        assert_eq!((back.features.len(), back.skipped), (1, 1));
    }
}
