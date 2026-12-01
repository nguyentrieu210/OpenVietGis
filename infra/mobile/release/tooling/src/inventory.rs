use crate::{elf, Result};
use rawzip::{CompressionMethod, ZipArchive, RECOMMENDED_BUFFER_SIZE};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

pub const PACKAGE: &str = "org.openvietgis.openvietgis_mobile";
pub const FLUTTER: &str = "lib/arm64-v8a/libflutter.so";
const ENTRY_LIMIT: u64 = 256 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Serialize)]
pub struct Payload {
    path: String,
    sha256: String,
    bytes: u64,
}
#[derive(Serialize)]
pub struct Native {
    path: String,
    sha256: String,
    loads: Vec<elf::Load>,
}
pub struct Inventory {
    pub native: Vec<Native>,
    pub payload: Vec<Payload>,
    pub unpacked_bytes: u64,
}

pub fn valid_path(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains(['\\', '\0'])
        && !name.split('/').any(|c| c == "..")
}

// ZIP's default encoding for entries without the UTF-8 flag.
fn filename(bytes: &[u8], utf8: bool) -> Result<String> {
    if utf8 || bytes.is_ascii() {
        return Ok(std::str::from_utf8(bytes)?.into());
    }
    const HIGH:&str="ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ";
    Ok(bytes
        .iter()
        .map(|&b| {
            if b < 128 {
                char::from(b)
            } else {
                HIGH.chars().nth(usize::from(b) - 128).unwrap()
            }
        })
        .collect())
}
pub fn inspect(path: &Path) -> Result<Inventory> {
    let mut buffer = vec![0; RECOMMENDED_BUFFER_SIZE];
    let archive = ZipArchive::from_file(File::open(path)?, &mut buffer)?;
    let mut entries = archive.entries(&mut buffer);
    let mut names = HashSet::new();
    let mut total = 0u64;
    let mut native = Vec::new();
    let mut payload = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    while let Some(entry) = entries.next_entry()? {
        let name = filename(entry.file_path().as_bytes(), entry.flags().is_utf8())?;
        if !valid_path(&name) || !names.insert(name.clone()) {
            return Err("unsafe APK path".into());
        }
        if entry.is_dir() {
            continue;
        }
        let expected = entry.uncompressed_size_hint();
        if expected > ENTRY_LIMIT || expected > TOTAL_LIMIT - total {
            return Err("unpacked APK limit".into());
        }
        let library = name.starts_with("lib/");
        if library
            && !name
                .strip_prefix("lib/arm64-v8a/")
                .is_some_and(|file| file.len() > 3 && file.ends_with(".so") && !file.contains('/'))
        {
            return Err("unexpected native ABI".into());
        }
        if entry.flags().is_encrypted() {
            return Err("encrypted APK entry".into());
        }
        let member = archive.get_entry(entry.wayfinder())?;
        let source: Box<dyn Read> = match entry.compression_method() {
            CompressionMethod::STORE => Box::new(member.reader()),
            CompressionMethod::DEFLATE => {
                Box::new(flate2::read::DeflateDecoder::new(member.reader()))
            }
            _ => return Err("unsupported APK compression method".into()),
        };
        let mut source = member.verifying_reader(source);
        let mut hasher = Sha256::new();
        let mut data = Vec::new();
        let mut bytes = 0u64;
        loop {
            let n = source.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > expected {
                return Err("APK entry size mismatch".into());
            }
            hasher.update(&chunk[..n]);
            if library {
                data.extend_from_slice(&chunk[..n]);
            }
        }
        if bytes != expected {
            return Err("APK entry size mismatch".into());
        }
        total += bytes;
        let sha256 = format!("{:x}", hasher.finalize());
        if library {
            native.push(Native {
                path: name.clone(),
                sha256: sha256.clone(),
                loads: elf::inspect(Cursor::new(data))?,
            });
        }
        if !name.starts_with("META-INF/") {
            payload.push(Payload {
                path: name,
                sha256,
                bytes,
            });
        }
    }
    if names.len() as u64 != archive.entries_hint() {
        return Err("APK entry count mismatch".into());
    }
    if !names.contains("AndroidManifest.xml") || !native.iter().any(|n| n.path == FLUTTER) {
        return Err("incomplete Flutter APK".into());
    }
    native.sort_by(|a, b| a.path.cmp(&b.path));
    payload.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Inventory {
        native,
        payload,
        unpacked_bytes: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn apk_with(names: &[&str]) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut archive = rawzip::ZipArchiveWriter::new(&mut bytes);
        for name in names {
            let (mut entry, config) = archive.new_file(*name).start()?;
            let mut writer = config.wrap(&mut entry);
            writer.write_all(b"entry payload")?;
            let (_, descriptor) = writer.finish()?;
            entry.finish(descriptor)?;
        }
        archive.finish()?;
        Ok(bytes)
    }
    fn failure(bytes: &[u8]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.apk");
        std::fs::write(&path, bytes).unwrap();
        inspect(&path)
            .err()
            .expect("invalid archive accepted")
            .to_string()
    }
    #[test]
    fn rejects_duplicate_members_and_wrong_native_abi() {
        let duplicate = apk_with(&["AndroidManifest.xml", "AndroidManifest.xml"]).unwrap();
        assert_eq!(failure(&duplicate), "unsafe APK path");
        let other_abi = apk_with(&["lib/x86/libflutter.so"]).unwrap();
        assert_eq!(failure(&other_abi), "unexpected native ABI");
        let no_flutter = apk_with(&["AndroidManifest.xml"]).unwrap();
        assert_eq!(failure(&no_flutter), "incomplete Flutter APK");
    }
    #[test]
    fn verifies_member_contents_even_for_excluded_metadata() {
        let mut archive = apk_with(&["META-INF/test"]).unwrap();
        let index = archive
            .windows(13)
            .position(|s| s == b"entry payload")
            .unwrap();
        archive[index] ^= 1;
        let error = failure(&archive);
        assert!(
            error.to_lowercase().contains("checksum") || error.to_lowercase().contains("crc"),
            "{error}"
        );
    }
}
