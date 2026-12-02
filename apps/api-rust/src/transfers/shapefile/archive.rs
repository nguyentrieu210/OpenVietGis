use super::InputError;
use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

const BYTES: usize = 50 * 1024 * 1024;
const ENTRIES: usize = 64;
pub(crate) type Parts = BTreeMap<String, Vec<u8>>;
pub(crate) type Groups = BTreeMap<String, Parts>;
fn invalid() -> InputError {
    InputError::invalid(
        "INVALID_ZIP",
        "Archive contains corrupt or unsupported compressed data.",
    )
}

pub(super) fn unpack(data: &[u8]) -> Result<Groups, InputError> {
    unpack_with_limits(data, ENTRIES, BYTES)
}

pub(crate) fn unpack_with_limits(
    data: &[u8],
    max_entries: usize,
    max_bytes: usize,
) -> Result<Groups, InputError> {
    let mut zip = ZipArchive::new(Cursor::new(data))
        .map_err(|_| InputError::invalid("INVALID_ZIP", "Corrupt or invalid ZIP archive."))?;
    let count = super::super::inspection_file::central_count(
        data,
        zip.central_directory_start() as usize,
        max_entries,
    )
    .ok_or_else(invalid)?;
    if count > max_entries {
        return Err(InputError::limit(
            "ARCHIVE_ENTRY_LIMIT_EXCEEDED",
            if max_entries == ENTRIES {
                "Archive entry count exceeds maximum of 64."
            } else {
                "Archive entry count exceeds the allowed limit."
            },
        ));
    }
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
    let mut remaining = max_bytes;
    for i in 0..count {
        let raw = zip.by_index_raw(i).map_err(|_| invalid())?;
        let name = raw.name().map_err(|_| invalid())?.replace('\\', "/");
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
        if size > max_bytes as u64 {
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
