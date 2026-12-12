use miniz_oxide::deflate::compress_to_vec;
use sha2::{Digest, Sha256};
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process,
};

const REQUIRED_FILES: &[&str] = &[
    "__init__.py",
    "metadata.txt",
    "client.py",
    "managed_client.py",
    "snapshot_cache.py",
    "drafts.py",
    "browser_login.py",
    "plugin.py",
    "realtime.py",
    "snapshot_native.py",
    "workspace.py",
    "README.md",
    "R027-MANUAL-SYNC.md",
];
const FIXED_ZIP_DATE: (u16, u16) = (((2026 - 1980) << 9) | (11 << 5) | 23, 0);
const ZIP_LOCAL_HEADER: u32 = 0x0403_4b50;
const ZIP_CENTRAL_HEADER: u32 = 0x0201_4b50;
const ZIP_END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;

#[derive(Debug)]
struct ZipEntry {
    name: String,
    source: Vec<u8>,
    compressed: Vec<u8>,
    crc32: u32,
    local_offset: u32,
}

fn main() {
    if let Err(error) = run_cli() {
        eprintln!("QGIS plugin packaging failed: {error}");
        process::exit(1);
    }
}

fn run_cli() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let mut output = None;
    let mut native = false;
    let mut plugin_root = default_plugin_root();
    while let Some(arg) = args.next() {
        if arg == "--native" {
            native = true;
        } else if arg == "--output" {
            output = Some(PathBuf::from(
                args.next().ok_or("--output requires a path")?,
            ));
        } else if arg == "--plugin-root" {
            plugin_root = PathBuf::from(args.next().ok_or("--plugin-root requires a path")?);
        } else {
            return Err(format!("unknown argument: {}", arg.to_string_lossy()).into());
        }
    }
    let output = output.ok_or("--output is required")?;
    let checksum = package(&output, &plugin_root, native)?;
    let resolved_output = resolve_output_path(&output, &plugin_root)?;
    println!(
        "QGIS plugin ZIP: {} (SHA-256 {checksum})",
        resolved_output.display()
    );
    Ok(())
}

fn default_plugin_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../integrations/qgis_plugin/openvietgis_connector")
}

#[cfg(test)]
fn package_qgis_plugin(output: &Path, plugin_root: &Path) -> io::Result<String> {
    package(output, plugin_root, false)
}

fn package(output: &Path, plugin_root: &Path, native: bool) -> io::Result<String> {
    let plugin_root = plugin_root.canonicalize()?;
    let output = resolve_output_path(output, &plugin_root)?;

    for filename in REQUIRED_FILES {
        let path = plugin_root.join(filename);
        let metadata = fs::symlink_metadata(&path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                invalid_input(format!("Missing QGIS plugin file: {filename}"))
            } else {
                error
            }
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(invalid_input(format!(
                "Missing QGIS plugin file: {filename}"
            )));
        }
    }

    let metadata = fs::read_to_string(plugin_root.join("metadata.txt"))?;
    if !metadata.contains("[general]") || !metadata.contains("qgisMinimumVersion=") {
        return Err(invalid_input("Invalid QGIS plugin metadata."));
    }
    if !metadata.contains("experimental=True") {
        return Err(invalid_input(
            "Plugin remains experimental pending native and live acceptance.",
        ));
    }
    if !metadata.contains("qgisMinimumVersion=3.34") {
        return Err(invalid_input(
            "Python 3.10+ plugin requires reviewed QGIS 3.34+ profile.",
        ));
    }

    let mut filenames = REQUIRED_FILES.to_vec();
    filenames.sort_unstable();
    let mut entries = Vec::with_capacity(filenames.len());
    for filename in filenames {
        let source = fs::read(plugin_root.join(filename))?;
        let compressed = compress_to_vec(&source, 9);
        entries.push(ZipEntry {
            name: format!("openvietgis_connector/{filename}"),
            crc32: crc32fast::hash(&source),
            source,
            compressed,
            local_offset: 0,
        });
    }

    if native {
        // Only take the host-specific sibling built by Cargo, never a library
        // supplied in a user-selected plugin source directory.
        let filename = format!(
            "{}ovg_qgis_snapshots{}",
            env::consts::DLL_PREFIX,
            env::consts::DLL_SUFFIX
        );
        let path = env::current_exe()?.with_file_name(&filename);
        if !fs::symlink_metadata(&path)?.file_type().is_file() {
            return Err(invalid_input("Expected a regular native QGIS library"));
        }
        let source = fs::read(path)?;
        entries.push(ZipEntry {
            name: format!("openvietgis_connector/{filename}"),
            crc32: crc32fast::hash(&source),
            compressed: compress_to_vec(&source, 9),
            source,
            local_offset: 0,
        });
    }

    let sidecar = sidecar_path(&output)?;
    if fs::symlink_metadata(&sidecar).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(invalid_input("SHA-256 sidecar cannot be a symbolic link."));
    }

    let archive = build_zip(&mut entries)?;
    let checksum = format!("{:x}", Sha256::digest(&archive));
    let mut file = File::create(&output)?;
    file.write_all(&archive)?;
    file.sync_all()?;

    let mut digest_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(sidecar)?;
    writeln!(
        digest_file,
        "{checksum}  {}",
        output.file_name().unwrap().to_string_lossy()
    )?;
    digest_file.sync_all()?;
    Ok(checksum)
}

fn resolve_output_path(output: &Path, plugin_root: &Path) -> io::Result<PathBuf> {
    let plugin_root = plugin_root.canonicalize()?;
    let output = expand_home(output)?;
    let output = if output.is_absolute() {
        output
    } else {
        env::current_dir()?.join(output)
    };
    let normalized = normalize_absolute(&output)?;
    if normalized.starts_with(&plugin_root) {
        return Err(invalid_input(
            "Output ZIP cannot live inside QGIS plugin source directory.",
        ));
    }

    let parent = normalized
        .parent()
        .ok_or_else(|| invalid_input("Output ZIP must have a parent directory."))?;
    let mut nearest = parent;
    let mut missing = Vec::new();
    loop {
        match fs::symlink_metadata(nearest) {
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let component = nearest
                    .file_name()
                    .ok_or_else(|| invalid_input("Cannot resolve output directory."))?;
                missing.push(component.to_os_string());
                nearest = nearest
                    .parent()
                    .ok_or_else(|| invalid_input("Cannot resolve output directory."))?;
            }
            Err(error) => return Err(error),
        }
    }
    let mut planned_parent = nearest.canonicalize()?;
    for component in missing.iter().rev() {
        planned_parent.push(component);
    }
    if planned_parent.starts_with(&plugin_root) {
        return Err(invalid_input(
            "Output ZIP cannot live inside QGIS plugin source directory.",
        ));
    }

    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    if parent.starts_with(&plugin_root) {
        return Err(invalid_input(
            "Output ZIP cannot live inside QGIS plugin source directory.",
        ));
    }
    let filename = normalized
        .file_name()
        .ok_or_else(|| invalid_input("Output ZIP must have a filename."))?;
    let candidate = parent.join(filename);
    let resolved = match fs::symlink_metadata(&candidate) {
        Ok(_) => candidate.canonicalize()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => candidate,
        Err(error) => return Err(error),
    };
    if resolved.starts_with(&plugin_root) {
        return Err(invalid_input(
            "Output ZIP cannot live inside QGIS plugin source directory.",
        ));
    }
    Ok(resolved)
}

fn expand_home(path: &Path) -> io::Result<PathBuf> {
    let text = path.as_os_str().to_string_lossy();
    if text == "~" || text.starts_with("~/") || text.starts_with("~\\") {
        let home: OsString = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .ok_or_else(|| invalid_input("Cannot expand ~ without a home directory."))?;
        let suffix = text.strip_prefix('~').unwrap();
        return Ok(PathBuf::from(home).join(suffix.trim_start_matches(['/', '\\'])));
    }
    Ok(path.to_path_buf())
}

fn normalize_absolute(path: &Path) -> io::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()?.join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    Ok(normalized)
}

fn sidecar_path(output: &Path) -> io::Result<PathBuf> {
    let filename = output
        .file_name()
        .ok_or_else(|| invalid_input("Output ZIP must have a filename."))?;
    let mut sidecar = OsString::from(filename);
    sidecar.push(".sha256");
    Ok(output.with_file_name(sidecar))
}

fn build_zip(entries: &mut [ZipEntry]) -> io::Result<Vec<u8>> {
    let (dos_date, dos_time) = FIXED_ZIP_DATE;
    let mut archive = Vec::new();
    for entry in entries.iter_mut() {
        entry.local_offset = u32_len(archive.len(), "ZIP exceeds 4 GiB.")?;
        let name = entry.name.as_bytes();
        let name_len = u16_len(name.len(), "ZIP path is too long.")?;
        let compressed_len = u32_len(entry.compressed.len(), "ZIP entry exceeds 4 GiB.")?;
        let source_len = u32_len(entry.source.len(), "ZIP entry exceeds 4 GiB.")?;

        push_u32(&mut archive, ZIP_LOCAL_HEADER);
        push_u16(&mut archive, 20);
        push_u16(&mut archive, 0);
        push_u16(&mut archive, 8);
        push_u16(&mut archive, dos_time);
        push_u16(&mut archive, dos_date);
        push_u32(&mut archive, entry.crc32);
        push_u32(&mut archive, compressed_len);
        push_u32(&mut archive, source_len);
        push_u16(&mut archive, name_len);
        push_u16(&mut archive, 0);
        archive.extend_from_slice(name);
        archive.extend_from_slice(&entry.compressed);
    }

    let central_offset = u32_len(archive.len(), "ZIP exceeds 4 GiB.")?;
    for entry in entries.iter() {
        let name = entry.name.as_bytes();
        let name_len = u16_len(name.len(), "ZIP path is too long.")?;
        let compressed_len = u32_len(entry.compressed.len(), "ZIP entry exceeds 4 GiB.")?;
        let source_len = u32_len(entry.source.len(), "ZIP entry exceeds 4 GiB.")?;

        push_u32(&mut archive, ZIP_CENTRAL_HEADER);
        push_u16(&mut archive, (3 << 8) | 20);
        push_u16(&mut archive, 20);
        push_u16(&mut archive, 0);
        push_u16(&mut archive, 8);
        push_u16(&mut archive, dos_time);
        push_u16(&mut archive, dos_date);
        push_u32(&mut archive, entry.crc32);
        push_u32(&mut archive, compressed_len);
        push_u32(&mut archive, source_len);
        push_u16(&mut archive, name_len);
        push_u16(&mut archive, 0);
        push_u16(&mut archive, 0);
        push_u16(&mut archive, 0);
        push_u16(&mut archive, 0);
        push_u32(&mut archive, 0o100644 << 16);
        push_u32(&mut archive, entry.local_offset);
        archive.extend_from_slice(name);
    }

    let central_size = u32_len(archive.len(), "ZIP exceeds 4 GiB.")? - central_offset;
    let entries = u16_len(entries.len(), "ZIP contains too many entries.")?;
    push_u32(&mut archive, ZIP_END_OF_CENTRAL_DIRECTORY);
    push_u16(&mut archive, 0);
    push_u16(&mut archive, 0);
    push_u16(&mut archive, entries);
    push_u16(&mut archive, entries);
    push_u32(&mut archive, central_size);
    push_u32(&mut archive, central_offset);
    push_u16(&mut archive, 0);
    Ok(archive)
}

fn push_u16(output: &mut Vec<u8>, value: u16) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(output: &mut Vec<u8>, value: u32) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn u16_len(value: usize, message: &'static str) -> io::Result<u16> {
    u16::try_from(value).map_err(|_| invalid_input(message))
}

fn u32_len(value: usize, message: &'static str) -> io::Result<u32> {
    u32::try_from(value).map_err(|_| invalid_input(message))
}

fn invalid_input(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::inflate::decompress_to_vec_with_limit;
    use std::collections::BTreeMap;
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = env::temp_dir().join(format!(
                "ovg-qgis-packager-{name}-{}-{timestamp}-{}",
                process::id(),
                NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn source_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../integrations/qgis_plugin/openvietgis_connector")
    }

    fn copy_reviewed_source(destination: &Path) {
        fs::create_dir_all(destination).unwrap();
        for filename in REQUIRED_FILES {
            fs::copy(source_root().join(filename), destination.join(filename)).unwrap();
        }
    }

    fn read_local_entries(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let mut cursor = 0usize;
        let mut entries = BTreeMap::new();
        loop {
            let signature = read_u32(bytes, cursor);
            if signature != ZIP_LOCAL_HEADER {
                assert_eq!(signature, ZIP_CENTRAL_HEADER);
                break;
            }
            let method = read_u16(bytes, cursor + 8);
            let crc32 = read_u32(bytes, cursor + 14);
            let compressed_len = read_u32(bytes, cursor + 18) as usize;
            let source_len = read_u32(bytes, cursor + 22) as usize;
            let name_len = read_u16(bytes, cursor + 26) as usize;
            let extra_len = read_u16(bytes, cursor + 28) as usize;
            let name_start = cursor + 30;
            let data_start = name_start + name_len + extra_len;
            let name =
                String::from_utf8(bytes[name_start..name_start + name_len].to_vec()).unwrap();
            let compressed = &bytes[data_start..data_start + compressed_len];
            assert_eq!(method, 8);
            let source = decompress_to_vec_with_limit(compressed, source_len).unwrap();
            assert_eq!(source.len(), source_len);
            assert_eq!(crc32fast::hash(&source), crc32);
            assert!(entries.insert(name, source).is_none());
            cursor = data_start + compressed_len;
        }
        entries
    }

    fn read_u16(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
    }

    fn read_u32(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn package_is_installable_deterministic_and_contains_only_reviewed_files() {
        let temp = TempDir::new("deterministic");
        let output = temp.0.join("openvietgis_connector.zip");
        let sha = package_qgis_plugin(&output, &source_root()).unwrap();
        let first = fs::read(&output).unwrap();
        assert_eq!(sha, format!("{:x}", Sha256::digest(&first)));
        assert_eq!(
            fs::read_to_string(sidecar_path(&output).unwrap()).unwrap(),
            format!("{sha}  openvietgis_connector.zip\n")
        );

        let entries = read_local_entries(&first);
        assert_eq!(entries.len(), REQUIRED_FILES.len());
        assert_eq!(
            entries.keys().cloned().collect::<Vec<_>>(),
            REQUIRED_FILES
                .iter()
                .map(|filename| format!("openvietgis_connector/{filename}"))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        );
        assert_eq!(
            entries["openvietgis_connector/metadata.txt"].as_slice(),
            fs::read(source_root().join("metadata.txt")).unwrap()
        );
        assert!(!entries.keys().any(|name| name.contains("/.")));
        assert!(!entries.keys().any(|name| name.ends_with(".pyc")));

        let other = temp.0.join("nested/openvietgis_connector.zip");
        assert_eq!(package_qgis_plugin(&other, &source_root()).unwrap(), sha);
        assert_eq!(fs::read(other).unwrap(), first);
    }

    #[test]
    fn packaging_rejects_missing_or_unreviewed_metadata() {
        let temp = TempDir::new("invalid");
        let plugin = temp.0.join("plugin");
        fs::create_dir_all(&plugin).unwrap();
        assert!(package_qgis_plugin(&temp.0.join("missing.zip"), &plugin).is_err());

        copy_reviewed_source(&plugin);
        fs::write(
            plugin.join("metadata.txt"),
            "[general]\nqgisMinimumVersion=3.34\n",
        )
        .unwrap();
        assert!(package_qgis_plugin(&temp.0.join("metadata.zip"), &plugin).is_err());
    }

    #[test]
    fn package_ignores_unreviewed_files_rejects_symlinks_and_source_output() {
        let temp = TempDir::new("symlink");
        let plugin = temp.0.join("plugin");
        copy_reviewed_source(&plugin);
        fs::write(plugin.join("local-notes.txt"), "synthetic local notes").unwrap();
        fs::write(
            plugin.join("unreviewed.py"),
            "# not part of reviewed release",
        )
        .unwrap();
        let output = temp.0.join("plugin.zip");
        package_qgis_plugin(&output, &plugin).unwrap();
        let entries = read_local_entries(&fs::read(&output).unwrap());
        assert!(!entries.keys().any(|name| name.contains("local-notes")));
        assert!(!entries.keys().any(|name| name.contains("unreviewed")));
        assert!(package_qgis_plugin(&plugin.join("forbidden.zip"), &plugin).is_err());

        let client = plugin.join("client.py");
        fs::remove_file(&client).unwrap();
        let link_result = create_file_symlink(&source_root().join("client.py"), &client);
        if link_result.is_err() {
            return;
        }
        assert!(package_qgis_plugin(&output, &plugin).is_err());
    }

    #[test]
    fn output_parent_symlink_cannot_create_directories_inside_plugin_source() {
        let temp = TempDir::new("output-symlink");
        let plugin = temp.0.join("plugin");
        copy_reviewed_source(&plugin);
        let alias = temp.0.join("plugin-alias");
        if create_dir_symlink(&plugin, &alias).is_err() {
            return;
        }

        let output = alias.join("not-created").join("plugin.zip");
        assert!(package_qgis_plugin(&output, &plugin).is_err());
        assert!(!plugin.join("not-created").exists());
    }

    #[cfg(unix)]
    fn create_file_symlink(source: &Path, link: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(source, link)
    }

    #[cfg(windows)]
    fn create_file_symlink(source: &Path, link: &Path) -> io::Result<()> {
        std::os::windows::fs::symlink_file(source, link)
    }

    #[cfg(unix)]
    fn create_dir_symlink(source: &Path, link: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(source, link)
    }

    #[cfg(windows)]
    fn create_dir_symlink(source: &Path, link: &Path) -> io::Result<()> {
        std::os::windows::fs::symlink_dir(source, link)
    }
}
