//! Repository-root discovery and deterministic file walking shared by the gates.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// `--root`, then `OVG_REPO_ROOT`, then the nearest ancestor of the current
/// directory that looks like the OpenVietGIS checkout.
pub fn repo_root(explicit: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        return Ok(PathBuf::from(path));
    }
    if let Ok(path) = std::env::var("OVG_REPO_ROOT") {
        if !path.is_empty() {
            return Ok(PathBuf::from(path));
        }
    }
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    cwd.ancestors()
        .find(|dir| {
            dir.join("Cargo.toml").is_file()
                && dir.join("tools").is_dir()
                && dir.join("specs").is_dir()
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| "run inside the OpenVietGIS checkout or pass --root".to_owned())
}

/// Regular files below `base`, name-sorted. Any file or directory whose own
/// name is in `skip` is excluded (CPython checked every relative path part).
/// Symlinked directories are never entered; a symlink to a file is included.
pub fn walk_files(base: &Path, skip: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let Ok(reader) = fs::read_dir(&directory) else {
            continue;
        };
        let mut entries: Vec<_> = reader.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        // Reverse so the stack pops in ascending order.
        for entry in entries.into_iter().rev() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if skip.contains(&name.as_str()) {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file()
                || (kind.is_symlink() && fs::metadata(&path).is_ok_and(|m| m.is_file()))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Equivalent of `bytes.decode("utf-8", errors="ignore")`.
pub fn decode_ignore(mut bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    loop {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                out.push_str(text);
                return out;
            }
            Err(error) => {
                let (valid, rest) = bytes.split_at(error.valid_up_to());
                out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                match error.error_len() {
                    Some(skip) => bytes = &rest[skip..],
                    None => return out,
                }
            }
        }
    }
}

/// `path` relative to `root`, with `/` separators.
pub fn rel_posix(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// `.ext` including the dot, or an empty string (CPython `Path.suffix`).
pub fn suffix(path: &Path) -> String {
    path.extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_ignore_drops_invalid_bytes() {
        assert_eq!(decode_ignore(b"a\xffb\xc3\xa9c\xe2\x82"), "ab\u{e9}c");
    }

    #[test]
    fn suffix_and_relative_paths() {
        assert_eq!(suffix(Path::new("a/b.TS")), ".TS");
        assert_eq!(suffix(Path::new(".gitignore")), "");
        assert_eq!(
            rel_posix(Path::new("/r"), Path::new("/r/apps/x.ts")),
            "apps/x.ts"
        );
    }
}
