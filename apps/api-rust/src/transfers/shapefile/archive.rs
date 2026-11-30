use super::InputError;
use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

const BYTES: usize = 50 * 1024 * 1024;
const ENTRIES: usize = 64;
pub(super) type Parts = BTreeMap<String, Vec<u8>>;
pub(super) type Groups = BTreeMap<String, Parts>;
fn invalid() -> InputError {
    InputError::invalid(
        "INVALID_ZIP",
        "Archive contains corrupt or unsupported compressed data.",
    )
}

// ZipArchive indexes by name and merges duplicate names. Count the original
// central-directory entries before trusting its lookup table, including ZIP64.
fn central_count(data: &[u8], start: usize) -> Result<usize, InputError> {
    let mut rest = data.get(start..).ok_or_else(invalid)?;
    let mut count = 0;
    while rest.starts_with(b"PK\x01\x02") {
        let head = rest.get(..46).ok_or_else(invalid)?;
        let length = [28, 30, 32]
            .into_iter()
            .map(|i| u16::from_le_bytes([head[i], head[i + 1]]) as usize)
            .sum::<usize>();
        rest = rest.get(46 + length..).ok_or_else(invalid)?;
        count += 1;
        if count > ENTRIES {
            return Err(InputError::limit(
                "ARCHIVE_ENTRY_LIMIT_EXCEEDED",
                "Archive entry count exceeds maximum of 64.",
            ));
        }
    }
    Ok(count)
}

pub(super) fn unpack(data: &[u8]) -> Result<Groups, InputError> {
    let mut zip = ZipArchive::new(Cursor::new(data))
        .map_err(|_| InputError::invalid("INVALID_ZIP", "Corrupt or invalid ZIP archive."))?;
    let count = central_count(data, zip.central_directory_start() as usize)?;
    let duplicate = || {
        InputError::invalid(
            "ARCHIVE_DUPLICATE_ENTRY",
            "Archive contains duplicate member names.",
        )
    };
    if count != zip.len() {
        return Err(duplicate());
    }
    let mut groups = Groups::new();
    let mut seen = HashSet::new();
    let mut remaining = BYTES;
    for i in 0..count {
        let raw = zip.by_index_raw(i).map_err(|_| invalid())?;
        let name = raw.name().replace('\\', "/");
        if name.is_empty()
            || name.starts_with('/')
            || name.contains(':')
            || raw.name_raw().contains(&0)
            || name.split('/').any(|part| part == "..")
        {
            return Err(InputError::invalid(
                "ARCHIVE_PATH_TRAVERSAL",
                "Archive contains unsafe entry path.",
            ));
        }
        if raw.is_symlink() {
            return Err(InputError::invalid(
                "ARCHIVE_SYMLINK_REJECTED",
                "Archive symbolic links are not permitted.",
            ));
        }
        if raw.encrypted() {
            return Err(InputError::invalid(
                "ARCHIVE_ENCRYPTED",
                "Encrypted ZIP archives are not supported.",
            ));
        }
        let size = raw.size();
        if raw.is_dir() {
            if size != 0 {
                return Err(InputError::invalid(
                    "INVALID_ZIP",
                    "Directory entry contains data.",
                ));
            }
            continue;
        }
        if size > BYTES as u64 {
            return Err(InputError::limit(
                "ARCHIVE_SIZE_EXCEEDED",
                "Archive entry exceeds expanded size limit.",
            ));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(duplicate());
        }
        let bomb = || {
            InputError::limit(
                "ARCHIVE_BOMB_REJECTED",
                "Archive expansion exceeds safe byte budget.",
            )
        };
        if size > remaining as u64 {
            return Err(bomb());
        }
        drop(raw);
        let mut file = zip.by_index(i).map_err(|_| invalid())?;
        let mut buf = Vec::new();
        Read::by_ref(&mut file)
            .take(size + 1)
            .read_to_end(&mut buf)
            .map_err(|_| invalid())?;
        if buf.len() as u64 != size {
            return Err(invalid());
        }
        remaining -= buf.len();
        if name.starts_with("__MACOSX/") || name.rsplit('/').next().unwrap_or("").starts_with("._")
        {
            continue;
        }
        if let Some((stem, ext)) = name.rsplit_once('.') {
            let ext = ext.to_ascii_lowercase();
            if matches!(ext.as_str(), "shp" | "shx" | "dbf" | "prj" | "cpg") {
                groups.entry(stem.to_owned()).or_default().insert(ext, buf);
            }
        }
    }
    if groups.is_empty() {
        return Err(InputError::invalid(
            "MISSING_SHAPEFILE_COMPONENTS",
            "ZIP archive does not contain Shapefile (.shp/.shx/.dbf) components.",
        ));
    }
    Ok(groups)
}
