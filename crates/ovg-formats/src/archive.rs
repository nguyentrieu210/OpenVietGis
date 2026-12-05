//! Bounded ZIP handling for untrusted archives (Shapefile ZIP, KMZ).
use crate::Error;
use std::io::{Cursor, Read, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

/// ZipArchive indexes by name and merges duplicate names. Count the original
/// central-directory entries before trusting its lookup table, including ZIP64.
pub fn central_count(data: &[u8], start: usize, max: usize) -> Option<usize> {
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

const CORRUPT: Error = Error::invalid(
    "INVALID_ZIP",
    "Archive contains corrupt or unsupported compressed data.",
);

/// Every regular member as `(path, bytes)`, macOS metadata dropped. Rejects traversal,
/// symlinks, encryption, duplicates and expansion beyond `max_bytes` in total.
pub fn unpack(
    data: &[u8],
    max_entries: usize,
    max_bytes: usize,
) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut zip = ZipArchive::new(Cursor::new(data))
        .map_err(|_| Error::invalid("INVALID_ZIP", "Corrupt or invalid ZIP archive."))?;
    let count =
        central_count(data, zip.central_directory_start() as usize, max_entries).ok_or(CORRUPT)?;
    if count > max_entries {
        return Err(Error::limit(
            "ARCHIVE_ENTRY_LIMIT_EXCEEDED",
            if max_entries == 64 {
                "Archive entry count exceeds maximum of 64."
            } else {
                "Archive entry count exceeds the allowed limit."
            },
        ));
    }
    let duplicate = Error::invalid(
        "ARCHIVE_DUPLICATE_ENTRY",
        "Archive contains duplicate member names.",
    );
    if count != zip.len() {
        return Err(duplicate);
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut remaining = max_bytes;
    for i in 0..count {
        let raw = zip.by_index_raw(i).map_err(|_| CORRUPT)?;
        let name = raw.name().map_err(|_| CORRUPT)?.replace('\\', "/");
        if name.is_empty()
            || name.starts_with('/')
            || name.contains(':')
            || raw.name_raw().contains(&0)
            || name.split('/').any(|part| part == "..")
        {
            return Err(Error::invalid(
                "ARCHIVE_PATH_TRAVERSAL",
                "Archive contains unsafe entry path.",
            ));
        }
        if raw.is_symlink() {
            return Err(Error::invalid(
                "ARCHIVE_SYMLINK_REJECTED",
                "Archive symbolic links are not permitted.",
            ));
        }
        if raw.encrypted() {
            return Err(Error::invalid(
                "ARCHIVE_ENCRYPTED",
                "Encrypted ZIP archives are not supported.",
            ));
        }
        let size = raw.size();
        if raw.is_dir() {
            if size != 0 {
                return Err(Error::invalid(
                    "INVALID_ZIP",
                    "Directory entry contains data.",
                ));
            }
            continue;
        }
        if size > max_bytes as u64 {
            return Err(Error::limit(
                "ARCHIVE_SIZE_EXCEEDED",
                "Archive entry exceeds expanded size limit.",
            ));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(duplicate);
        }
        if size > remaining as u64 {
            return Err(Error::limit(
                "ARCHIVE_BOMB_REJECTED",
                "Archive expansion exceeds safe byte budget.",
            ));
        }
        drop(raw);
        let mut file = zip.by_index(i).map_err(|_| CORRUPT)?;
        let mut buf = Vec::new();
        Read::by_ref(&mut file)
            .take(size + 1)
            .read_to_end(&mut buf)
            .map_err(|_| CORRUPT)?;
        if buf.len() as u64 != size {
            return Err(CORRUPT);
        }
        remaining -= buf.len();
        if name.starts_with("__MACOSX/") || name.rsplit('/').next().unwrap_or("").starts_with("._")
        {
            continue;
        }
        out.push((name, buf));
    }
    Ok(out)
}

/// Deflated ZIP of in-memory members.
pub fn zip(members: &[(String, Vec<u8>)]) -> Result<Vec<u8>, Error> {
    let failed = Error::invalid("WRITE_FAILED", "Archive could not be written.");
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in members {
        zip.start_file(name.as_str(), opts).map_err(|_| failed)?;
        zip.write_all(bytes).map_err(|_| failed)?;
    }
    Ok(zip.finish().map_err(|_| failed)?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_zip(names: &[&str], body: &[u8]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for n in names {
            zip.start_file(*n, SimpleFileOptions::default()).unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn hostile_archives_are_refused() {
        let code = |z: Vec<u8>, max: usize| unpack(&z, 64, max).unwrap_err().code;
        assert_eq!(
            code(raw_zip(&["../x.kml"], b"a"), 99),
            "ARCHIVE_PATH_TRAVERSAL"
        );
        assert_eq!(
            code(raw_zip(&["C:/x.kml"], b"a"), 99),
            "ARCHIVE_PATH_TRAVERSAL"
        );
        assert_eq!(
            code(raw_zip(&["a.kml", "A.KML"], b"a"), 99),
            "ARCHIVE_DUPLICATE_ENTRY"
        );
        // A highly compressible member larger than the expansion budget.
        assert_eq!(
            code(raw_zip(&["a.kml"], &[b' '; 4096]), 1024),
            "ARCHIVE_SIZE_EXCEEDED"
        );
        assert_eq!(
            code(raw_zip(&["a", "b", "c"], &[b' '; 600]), 1024),
            "ARCHIVE_BOMB_REJECTED"
        );
        assert_eq!(
            unpack(b"PK\x03\x04junk", 64, 99).unwrap_err().code,
            "INVALID_ZIP"
        );
        let ok = unpack(&raw_zip(&["d/a.kml", "__MACOSX/._a.kml"], b"x"), 64, 99).unwrap();
        assert_eq!(ok, vec![("d/a.kml".to_owned(), b"x".to_vec())]);
    }
}
