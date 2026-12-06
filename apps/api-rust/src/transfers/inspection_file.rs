//! Resource-limited E07 binary format readers. The child only opens fixed files in its staging directory.
use super::{codec::MAX_UPLOAD_BYTES, geopackage, shapefile};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
};
pub(crate) mod limits;
pub(crate) use ovg_formats::archive::central_count;

const REPORT_LIMIT: usize = 64 * 1024 * 1024;
#[derive(Debug)]
pub(crate) struct InputError {
    status: u16,
    pub(crate) code: &'static str,
    pub(crate) message: &'static str,
    /// Zero-based record that failed, reported with the message.
    pub(crate) record: Option<usize>,
}
impl InputError {
    pub(super) fn invalid(code: &'static str, message: &'static str) -> Self {
        Self {
            status: 422,
            code,
            message,
            record: None,
        }
    }
    pub(super) fn limit(code: &'static str, message: &'static str) -> Self {
        Self {
            status: 413,
            code,
            message,
            record: None,
        }
    }
}
#[derive(Debug)]
pub(super) enum Error {
    Input(InputError),
    Output(io::Error),
}
impl From<InputError> for Error {
    fn from(e: InputError) -> Self {
        Self::Input(e)
    }
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Output(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Output(e.into())
    }
}
impl From<geopackage::FormatError> for Error {
    fn from(e: geopackage::FormatError) -> Self {
        match e {
            geopackage::FormatError::Input(msg) => {
                InputError::invalid("INVALID_GEOPACKAGE", msg).into()
            }
            geopackage::FormatError::Output(e) => Self::Output(e),
        }
    }
}
#[derive(Deserialize)]
pub(super) struct Request {
    pub(super) selected_member: Option<String>,
    pub(super) declared_source_crs: Option<i64>,
    pub(super) declared_encoding: Option<String>,
}

pub(super) struct BoundedWriter<W> {
    pub(super) inner: W,
    pub(super) remaining: usize,
}
impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.remaining {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let n = self.inner.write(buf)?;
        self.remaining -= n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Invoked before starting Tokio, logging, or connecting to any service. All file
/// names are fixed under the private staging directory created by the parent.
pub fn inspect_file_request(request: &Path) -> std::result::Result<(), Box<dyn std::error::Error>> {
    run(request, geopackage_reader)
}
fn geopackage_reader(
    path: &Path,
    req: Request,
    out: &mut BoundedWriter<BufWriter<File>>,
) -> Result<(), Error> {
    geopackage::inspect(path, req, out).map_err(Error::from)
}
pub fn inspect_shapefile_request(
    request: &Path,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    run(request, shapefile::inspect)
}

#[derive(Deserialize)]
struct Conversion {
    format: String,
}

/// KML, KMZ, CSV, FlatGeobuf or GeoParquet to the RFC 7946 FeatureCollection the GeoJSON
/// import path inspects. Web layers are WGS 84: a file must declare WGS 84 (KML and
/// GeoParquet without a `crs` do so by specification); another, unknown or missing CRS is
/// refused rather than silently reinterpreted, and so are records without geometry.
pub fn convert_vector_request(
    request: &Path,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    run(request, convert)
}
fn convert(
    path: &Path,
    req: Conversion,
    out: &mut BoundedWriter<BufWriter<File>>,
) -> Result<(), Error> {
    let format = ovg_formats::Format::from_extension(&req.format).ok_or(InputError::invalid(
        "UNSUPPORTED_FORMAT",
        "Unsupported conversion format.",
    ))?;
    let data = ovg_formats::read(
        format,
        &std::fs::read(path)?,
        None,
        super::shapefile::PROFILE,
    )
    .map_err(InputError::from)?;
    match data.epsg {
        Some(4326) => {}
        Some(_) => {
            return Err(InputError::invalid(
                "CRS_MISMATCH",
                "File CRS is not WGS 84; reproject it to EPSG:4326 or import it in Desktop.",
            )
            .into())
        }
        // shortcut: CSV has no CRS and the upload carries no CRS choice, so only
        // longitude/latitude values pass as WGS 84; add a declared CRS to the upload to
        // accept other CSV.
        None if format == ovg_formats::Format::Csv => {
            let lonlat = data
                .features
                .iter()
                .flat_map(|f| f.geometry.paths())
                .flatten()
                .all(|[x, y]| (-180.0..=180.0).contains(x) && (-90.0..=90.0).contains(y));
            if !lonlat {
                return Err(InputError::invalid(
                    "CRS_MISMATCH",
                    "CSV coordinates are not WGS 84 longitude/latitude; reproject them to EPSG:4326 or import the file in Desktop with its EPSG.",
                )
                .into());
            }
        }
        None => {
            return Err(InputError::invalid(
                "UNSUPPORTED_CRS",
                "File CRS is missing or not recognised; reproject it to EPSG:4326 or import it in Desktop.",
            )
            .into())
        }
    }
    if data.skipped > 0 {
        return Err(InputError::invalid(
            "NULL_GEOMETRY",
            "Some records have no usable geometry; fix or remove them before importing.",
        )
        .into());
    }
    let json = data.to_geojson();
    if json.len() > MAX_UPLOAD_BYTES {
        return Err(InputError::limit(
            "UPLOAD_SIZE_EXCEEDED",
            "Converted GeoJSON exceeds the upload size limit.",
        )
        .into());
    }
    out.write_all(&json)?;
    Ok(())
}
fn run<R: serde::de::DeserializeOwned>(
    request: &Path,
    reader: impl FnOnce(&Path, R, &mut BoundedWriter<BufWriter<File>>) -> Result<(), Error>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    limits::apply(15, REPORT_LIMIT)?;
    let parent = request.parent().ok_or("missing scratch directory")?;
    if request.metadata()?.len() > REPORT_LIMIT as u64 {
        return Err("request too large".into());
    }
    let options: R = serde_json::from_reader(File::open(request)?)?;
    let input = parent.join("source.bin");
    if input.metadata()?.len() > MAX_UPLOAD_BYTES as u64 {
        return Err("oversized input".into());
    }
    let mut out = BoundedWriter {
        inner: BufWriter::new(File::create(parent.join("inspection.json"))?),
        remaining: REPORT_LIMIT,
    };
    let response = match reader(&input, options, &mut out) {
        Ok(()) => {
            out.flush()?;
            json!({"ok":true})
        }
        Err(Error::Output(e)) => return Err(e.into()),
        Err(Error::Input(error)) => {
            let message = match error.record {
                Some(i) => format!("{} (record index {i})", error.message),
                None => error.message.to_owned(),
            };
            json!({"ok":false,"status":error.status,"code":error.code,"message":message})
        }
    };
    serde_json::to_writer(io::stdout().lock(), &response)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert_bytes(format: &str, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        let dir = std::env::temp_dir().join(format!("ovg-convert-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("source.bin");
        std::fs::write(&input, bytes).unwrap();
        let mut out = BoundedWriter {
            inner: BufWriter::new(File::create(dir.join("inspection.json")).unwrap()),
            remaining: REPORT_LIMIT,
        };
        let result = convert(
            &input,
            Conversion {
                format: format.into(),
            },
            &mut out,
        );
        out.flush().unwrap();
        drop(out);
        let json = std::fs::read(dir.join("inspection.json")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        result.map(|()| json)
    }
    fn code(result: Result<Vec<u8>, Error>) -> &'static str {
        match result {
            Err(Error::Input(e)) => e.code,
            _ => "",
        }
    }

    #[test]
    fn converted_files_enter_the_geojson_profile_or_are_refused() {
        let kml = r#"<kml xmlns="http://www.opengis.net/kml/2.2"><Folder><name>Mốc</name>
            <Placemark><name>M1</name><Point><coordinates>106.7,10.8</coordinates></Point></Placemark>
            </Folder></kml>"#
        .as_bytes();
        let parsed =
            super::super::codec::parse_geojson(&convert_bytes("kml", kml).unwrap()).unwrap();
        assert!(parsed.findings.is_empty());
        assert_eq!((parsed.family, parsed.records.len()), ("Point", 1));
        // Every record must carry geometry, and only WGS 84 is accepted on the Web.
        let csv = b"ten,WKT\nA,POINT (106.7 10.8)\nB,\n";
        assert_eq!(code(convert_bytes("csv", csv)), "NULL_GEOMETRY");
        let point = ovg_formats::Feature {
            geometry: ovg_formats::Geometry::Point([500000.0, 1200000.0]),
            properties: Default::default(),
        };
        let fgb = |epsg| {
            ovg_formats::write(
                ovg_formats::Format::FlatGeobuf,
                "a",
                std::slice::from_ref(&point),
                epsg,
            )
            .unwrap()
        };
        assert_eq!(code(convert_bytes("fgb", &fgb(5899))), "CRS_MISMATCH");
        // A CRS without a usable EPSG code (code 0) is not taken as WGS 84.
        assert_eq!(code(convert_bytes("fgb", &fgb(0))), "UNSUPPORTED_CRS");
        assert_eq!(code(convert_bytes("kml", b"<html/>")), "INVALID_KML");
        // CSV has no CRS: longitude/latitude values pass, projected metres do not.
        assert!(convert_bytes("csv", b"ten,lon,lat\nA,106.7,10.8\n").is_ok());
        let metres = b"ten,x,y\nA,500000,1200000\n";
        assert_eq!(code(convert_bytes("csv", metres)), "CRS_MISMATCH");
        // Corrupt geometry fails the file and names its record.
        match convert_bytes("csv", b"ten,x,y\nA,106,10\nB,abc,10\n") {
            Err(Error::Input(e)) => assert_eq!((e.code, e.record), ("INVALID_COORDINATE", Some(1))),
            other => panic!("{other:?}"),
        }
    }
}
