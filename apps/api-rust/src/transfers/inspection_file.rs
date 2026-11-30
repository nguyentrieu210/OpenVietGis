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
// ZipArchive indexes by name and merges duplicate names. Count the original
// central-directory entries before trusting its lookup table, including ZIP64.
pub(crate) fn central_count(data: &[u8], start: usize, max: usize) -> Option<usize> {
    let mut rest = data.get(start..)?;
    let mut count = 0;
    while rest.starts_with(b"PK\x01\x02") {
        let head = rest.get(..46)?;
        let length = [28, 30, 32]
            .into_iter()
            .map(|i| u16::from_le_bytes([head[i], head[i + 1]]) as usize)
            .sum::<usize>();
        rest = rest.get(46 + length..)?;
        count += 1;
        if count > max {
            break;
        }
    }
    Some(count)
}

const REPORT_LIMIT: usize = 64 * 1024 * 1024;
#[derive(Debug)]
pub(crate) struct InputError {
    status: u16,
    pub(crate) code: &'static str,
    pub(crate) message: &'static str,
}
impl InputError {
    pub(super) fn invalid(code: &'static str, message: &'static str) -> Self {
        Self {
            status: 422,
            code,
            message,
        }
    }
    pub(super) fn limit(code: &'static str, message: &'static str) -> Self {
        Self {
            status: 413,
            code,
            message,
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
fn run(
    request: &Path,
    reader: impl FnOnce(&Path, Request, &mut BoundedWriter<BufWriter<File>>) -> Result<(), Error>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let _limits = limits::apply(15, REPORT_LIMIT)?;
    let parent = request.parent().ok_or("missing scratch directory")?;
    if request.metadata()?.len() > REPORT_LIMIT as u64 {
        return Err("request too large".into());
    }
    let options: Request = serde_json::from_reader(File::open(request)?)?;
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
            json!({"ok":false,"status":error.status,"code":error.code,"message":error.message})
        }
    };
    serde_json::to_writer(io::stdout().lock(), &response)?;
    Ok(())
}
