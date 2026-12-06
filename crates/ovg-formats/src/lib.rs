//! Pure-Rust vector file formats shared by the Web API and the Desktop host.
//! Every reader treats its input as untrusted: sizes and counts are bounded and
//! malformed bytes return an [`Error`], never a panic.
use serde_json::{Map, Value};
use std::io::Read;
use std::path::Path;

pub mod archive;
mod csvwkt;
pub mod dbf;
pub mod dxf;
mod fgb;
pub mod geom;
#[cfg(feature = "geoparquet")]
mod geoparquet;
mod kml;
pub mod shp;

pub use geom::Geometry;

/// Largest file a host may hand to [`read`].
pub const MAX_INPUT_BYTES: usize = 256 * 1024 * 1024;
/// Largest feature count any reader returns.
pub const MAX_FEATURES: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error {
    pub code: &'static str,
    pub message: &'static str,
    /// Size or count limit rather than malformed content.
    pub limit: bool,
    /// Zero-based index of the record that failed, in file order.
    pub record: Option<usize>,
}
impl Error {
    pub const fn invalid(code: &'static str, message: &'static str) -> Self {
        Self {
            code,
            message,
            limit: false,
            record: None,
        }
    }
    pub const fn limit(code: &'static str, message: &'static str) -> Self {
        Self {
            code,
            message,
            limit: true,
            record: None,
        }
    }
    pub(crate) const fn at(self, record: usize) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        match self.record {
            Some(i) => write!(f, " (record index {i})"),
            None => Ok(()),
        }
    }
}
impl std::error::Error for Error {}

pub(crate) const TOO_MANY: Error = Error::limit("FEATURE_LIMIT", "File has too many features.");
/// Present but malformed geometry; readers attach the record index.
pub(crate) const BAD_GEOMETRY: Error =
    Error::invalid("INVALID_GEOMETRY", "A record has malformed geometry.");

/// Expansion bounds of one [`read`]; each host passes the profile it enforces.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Members of a Shapefile ZIP or KMZ archive.
    pub archive_entries: usize,
    /// Bytes an archive may expand to.
    pub archive_bytes: usize,
    /// Bytes GeoParquet page headers may make the decoder allocate.
    pub parquet_bytes: usize,
}
impl Limits {
    /// In-process Desktop reads.
    pub const DESKTOP: Self = Self {
        archive_entries: 1024,
        archive_bytes: MAX_INPUT_BYTES,
        parquet_bytes: 1024 * 1024 * 1024,
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    pub geometry: Geometry,
    pub properties: Map<String, Value>,
}
impl Feature {
    /// RFC 7946 Feature object.
    pub fn to_geojson(&self) -> Value {
        serde_json::json!({"type":"Feature","geometry":self.geometry.to_geojson(),"properties":self.properties})
    }
}

#[derive(Debug, Default)]
pub struct Dataset {
    pub features: Vec<Feature>,
    /// EPSG code declared by the file, when it declares one.
    pub epsg: Option<i32>,
    /// Records with an empty geometry (null shapes, empty CSV cells, KML placemarks without
    /// geometry). Malformed geometry fails the read instead.
    pub skipped: usize,
}
impl Dataset {
    pub(crate) fn push(&mut self, feature: Feature) -> Result<(), Error> {
        if self.features.len() >= MAX_FEATURES {
            return Err(TOO_MANY);
        }
        self.features.push(feature);
        Ok(())
    }
    /// RFC 7946 FeatureCollection bytes.
    pub fn to_geojson(&self) -> Vec<u8> {
        let features: Vec<Value> = self.features.iter().map(Feature::to_geojson).collect();
        serde_json::to_vec(&serde_json::json!({"type":"FeatureCollection","features":features}))
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    ShapefileZip,
    Kml,
    Kmz,
    Csv,
    FlatGeobuf,
    GeoParquet,
}
impl Format {
    pub fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "zip" => Self::ShapefileZip,
            "kml" => Self::Kml,
            "kmz" => Self::Kmz,
            "csv" | "tsv" | "txt" => Self::Csv,
            "fgb" => Self::FlatGeobuf,
            "parquet" | "geoparquet" => Self::GeoParquet,
            _ => return None,
        })
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::ShapefileZip => "zip",
            Self::Kml => "kml",
            Self::Kmz => "kmz",
            Self::Csv => "csv",
            Self::FlatGeobuf => "fgb",
            Self::GeoParquet => "parquet",
        }
    }
    /// Content first; the file name only separates KMZ from Shapefile ZIP and marks CSV text.
    pub fn sniff(bytes: &[u8], filename: &str) -> Option<Self> {
        let ext = filename
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase());
        let ext = ext.as_deref();
        if bytes.starts_with(b"fgb\x03") {
            return Some(Self::FlatGeobuf);
        }
        if bytes.starts_with(b"PAR1") && bytes.ends_with(b"PAR1") {
            return Some(Self::GeoParquet);
        }
        if bytes.starts_with(b"PK\x03\x04") {
            return (ext == Some("kmz")).then_some(Self::Kmz);
        }
        let head = &bytes[..bytes.len().min(4096)];
        let start = head.iter().position(|b| !b.is_ascii_whitespace());
        let text = start.map_or(&head[..0], |i| &head[i..]);
        let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
        if text.starts_with(b"<") && head.windows(4).any(|w| w.eq_ignore_ascii_case(b"<kml")) {
            return Some(Self::Kml);
        }
        if matches!(ext, Some("csv" | "tsv" | "txt"))
            && !text.starts_with(b"{")
            && !head.contains(&0)
        {
            return Some(Self::Csv);
        }
        None
    }
}

/// Decode one file. `encoding` applies to Shapefile DBF text without a `.cpg`.
pub fn read(
    format: Format,
    bytes: &[u8],
    encoding: Option<&str>,
    limits: Limits,
) -> Result<Dataset, Error> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(Error::limit(
            "FILE_TOO_LARGE",
            "File exceeds the size limit.",
        ));
    }
    guard(|| match format {
        Format::ShapefileZip => shp::read_zip(bytes, encoding, limits),
        Format::Kml => kml::read(bytes),
        Format::Kmz => kml::read_kmz(bytes, limits),
        Format::Csv => csvwkt::read(bytes),
        Format::FlatGeobuf => fgb::read(bytes),
        #[cfg(feature = "geoparquet")]
        Format::GeoParquet => geoparquet::read(bytes, limits.parquet_bytes),
        #[cfg(not(feature = "geoparquet"))]
        Format::GeoParquet => Err(UNSUPPORTED),
    })
}

/// Read a local file with the Desktop limits. A `.shp` path also reads its `.shx`, `.dbf`,
/// `.prj` and `.cpg` siblings.
pub fn read_path(path: &Path, encoding: Option<&str>) -> Result<Dataset, Error> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("shp") {
        let mut parts = shp::Parts::new();
        let mut budget = MAX_INPUT_BYTES;
        for sibling in ["shp", "shx", "dbf", "prj", "cpg"] {
            let found = [sibling.to_owned(), sibling.to_ascii_uppercase()]
                .into_iter()
                .map(|e| path.with_extension(e))
                .find(|p| p.is_file());
            if let Some(p) = found {
                let bytes = read_file(&p, budget)?;
                budget -= bytes.len();
                parts.insert(sibling.to_owned(), bytes);
            }
        }
        return guard(|| shp::read_parts(&parts, encoding));
    }
    let format = Format::from_extension(ext).ok_or(Error::invalid(
        "UNSUPPORTED_FORMAT",
        "Unsupported file type.",
    ))?;
    read(
        format,
        &read_file(path, MAX_INPUT_BYTES)?,
        encoding,
        Limits::DESKTOP,
    )
}

fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>, Error> {
    let unreadable = Error::invalid("FILE_UNREADABLE", "File could not be read.");
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| unreadable)?;
    if bytes.len() > limit {
        return Err(Error::limit(
            "FILE_TOO_LARGE",
            "File exceeds the size limit.",
        ));
    }
    Ok(bytes)
}

/// Encode features. KML, KMZ and GeoParquet are WGS84 by definition.
pub fn write(
    format: Format,
    name: &str,
    features: &[Feature],
    epsg: i32,
) -> Result<Vec<u8>, Error> {
    let wgs84 = || {
        (epsg == 4326).then_some(()).ok_or(Error::invalid(
            "WGS84_REQUIRED",
            "This format stores WGS84 coordinates only.",
        ))
    };
    match format {
        Format::Csv => csvwkt::write(features),
        Format::Kml => wgs84().map(|()| kml::write(name, features).into_bytes()),
        Format::Kmz => wgs84().and_then(|()| {
            archive::zip(&[("doc.kml".into(), kml::write(name, features).into_bytes())])
        }),
        Format::ShapefileZip => shp::write_zip(name, features, epsg),
        Format::FlatGeobuf => fgb::write(name, features, epsg),
        #[cfg(feature = "geoparquet")]
        Format::GeoParquet => wgs84().and_then(|()| geoparquet::write(features)),
        #[cfg(not(feature = "geoparquet"))]
        Format::GeoParquet => Err(UNSUPPORTED),
    }
}

#[cfg(not(feature = "geoparquet"))]
const UNSUPPORTED: Error =
    Error::invalid("UNSUPPORTED_FORMAT", "GeoParquet support is not built in.");

/// Third-party decoders may panic on hostile bytes; report that as invalid input.
fn guard<T>(f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Err(Error::invalid(
        "INVALID_FILE",
        "File could not be decoded.",
    )))
}

/// Attribute column type that holds every value of a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Bool,
    Int,
    Num,
    Text,
}

/// Columns in first-seen order with the narrowest common type; null-only columns are text.
pub(crate) fn columns(features: &[Feature]) -> Vec<(String, Kind)> {
    let mut out: Vec<(String, Option<Kind>)> = Vec::new();
    for f in features {
        for (key, v) in &f.properties {
            let k = match v {
                Value::Null => None,
                Value::Bool(_) => Some(Kind::Bool),
                Value::Number(n) if n.is_i64() => Some(Kind::Int),
                Value::Number(_) => Some(Kind::Num),
                _ => Some(Kind::Text),
            };
            match out.iter_mut().find(|(n, _)| n == key) {
                None => out.push((key.clone(), k)),
                Some((_, old)) => {
                    *old = match (*old, k) {
                        (a, None) => a,
                        (None, b) => b,
                        (Some(a), Some(b)) if a == b => Some(a),
                        (Some(Kind::Int | Kind::Num), Some(Kind::Int | Kind::Num)) => {
                            Some(Kind::Num)
                        }
                        _ => Some(Kind::Text),
                    }
                }
            }
        }
    }
    out.into_iter()
        .map(|(n, k)| (n, k.unwrap_or(Kind::Text)))
        .collect()
}

/// Text form of a non-null value in a text column.
pub(crate) fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Shortest ASCII stem for archive members and layer names.
pub(crate) fn stem(name: &str, fallback: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(40)
        .collect();
    if s.is_empty() {
        fallback.into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn sample() -> Vec<Feature> {
        let g = |v: Value| Geometry::from_geojson(&v).unwrap();
        let props = |v: Value| v.as_object().unwrap().clone();
        vec![
            Feature {
                geometry: g(json!({"type":"Point","coordinates":[106.5,10.75]})),
                properties: props(json!({"ten":"Đông","so":3,"dt":1.5,"ok":true})),
            },
            Feature {
                geometry: g(json!({"type":"Point","coordinates":[107.0,11.0]})),
                properties: props(json!({"ten":"Tây","so":null,"dt":2,"ok":false})),
            },
        ]
    }

    #[test]
    fn sniff_uses_content_before_name() {
        assert_eq!(
            Format::sniff(b"fgb\x03fgb\x00", "x.bin"),
            Some(Format::FlatGeobuf)
        );
        assert_eq!(
            Format::sniff(b"PAR1....PAR1", "x"),
            Some(Format::GeoParquet)
        );
        assert_eq!(Format::sniff(b"PK\x03\x04", "a.kmz"), Some(Format::Kmz));
        assert_eq!(Format::sniff(b"PK\x03\x04", "a.zip"), None);
        assert_eq!(
            Format::sniff(b"\xef\xbb\xbf<?xml?><kml>", "a"),
            Some(Format::Kml)
        );
        assert_eq!(Format::sniff(b"a,b\n1,2", "a.csv"), Some(Format::Csv));
        assert_eq!(Format::sniff(b"{\"type\":1}", "a.csv"), None);
    }

    #[test]
    fn every_writer_round_trips_through_its_reader() {
        let features = sample();
        for format in [
            Format::Csv,
            Format::Kml,
            Format::Kmz,
            Format::ShapefileZip,
            Format::FlatGeobuf,
            #[cfg(feature = "geoparquet")]
            Format::GeoParquet,
        ] {
            let bytes = write(format, "Lớp thử", &features, 4326).unwrap();
            let back = read(format, &bytes, None, Limits::DESKTOP).unwrap();
            assert_eq!(back.features.len(), 2, "{format:?}");
            for a in &features {
                // The FlatGeobuf spatial index sorts features along a Hilbert curve.
                let b = back
                    .features
                    .iter()
                    .find(|b| b.properties["ten"] == a.properties["ten"]);
                assert_eq!(b.map(|b| &b.geometry), Some(&a.geometry), "{format:?}");
            }
            if !matches!(format, Format::Csv) {
                assert_eq!(back.epsg, Some(4326), "{format:?}");
            }
        }
    }

    #[test]
    fn non_wgs84_is_refused_where_the_format_cannot_say_it() {
        let f = sample();
        assert_eq!(
            write(Format::Kml, "a", &f, 5899).unwrap_err().code,
            "WGS84_REQUIRED"
        );
        let fgb = write(Format::FlatGeobuf, "a", &f, 5899).unwrap();
        assert_eq!(
            read(Format::FlatGeobuf, &fgb, None, Limits::DESKTOP)
                .unwrap()
                .epsg,
            Some(5899)
        );
    }

    #[test]
    fn malformed_geometry_fails_the_read_with_its_record() {
        let ring = |r: Vec<[f64; 2]>| Geometry::Polygon(vec![r]);
        let f = |geometry| Feature {
            geometry,
            properties: Map::new(),
        };
        // The second polygon's ring has three vertices: present but not a valid ring.
        let features = [
            f(ring(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.0]])),
            f(ring(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 0.0]])),
        ];
        for format in [
            Format::Csv,
            Format::Kml,
            Format::ShapefileZip,
            Format::FlatGeobuf,
            #[cfg(feature = "geoparquet")]
            Format::GeoParquet,
        ] {
            let bytes = write(format, "a", &features, 4326).unwrap();
            let err = read(format, &bytes, None, Limits::DESKTOP).unwrap_err();
            // The FlatGeobuf spatial index may reorder features.
            if format != Format::FlatGeobuf {
                assert_eq!(err.record, Some(1), "{format:?} {err}");
            }
            assert!(err.record.is_some(), "{format:?} {err}");
        }
    }

    #[test]
    fn truncated_binaries_fail_cleanly() {
        let f = sample();
        for format in [
            Format::ShapefileZip,
            Format::Kmz,
            Format::FlatGeobuf,
            #[cfg(feature = "geoparquet")]
            Format::GeoParquet,
        ] {
            let bytes = write(format, "a", &f, 4326).unwrap();
            for cut in [0, 7, bytes.len() / 2, bytes.len() - 1] {
                assert!(
                    read(format, &bytes[..cut], None, Limits::DESKTOP).is_err(),
                    "{format:?} {cut}"
                );
            }
        }
    }
}
