mod android_identity;
mod ios_identity;
mod local_tiles;
mod media_provider;

use serde_json::Value;
use std::{env, error::Error, fs, path::Path};
use toml_edit::{value, DocumentMut};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn valid_link_domain(domain: &str) -> bool {
    domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn copy_sources(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_sources(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn prepare(repo: &Path, host: &Path) -> Result<()> {
    let crates = std::path::absolute(repo)?.join("crates");
    let source = crates.join("ovg-mobile-ffi");
    let destination = host.join("rust");
    let manifest = destination.join("Cargo.toml");
    let generated = fs::read_to_string(&manifest)?.parse::<DocumentMut>()?;
    let name = generated
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .ok_or("missing generated crate name")?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("unexpected generated crate identity".into());
    }
    let mut native = fs::read_to_string(source.join("Cargo.toml"))?.parse::<DocumentMut>()?;
    if native["package"]["name"].as_str() != Some("ovg-mobile-ffi")
        || native["dependencies"]["flutter_rust_bridge"].as_str() != Some("=2.11.1")
    {
        return Err("unexpected FFI manifest".into());
    }
    native["package"]["name"] = value(name);
    let deps = native["dependencies"]
        .as_table_mut()
        .ok_or("missing dependencies")?;
    for name in [
        "ovg-project-store",
        "ovg-managed-mobile",
        "ovg-mobile-engine",
        "ovg-local-storage",
    ] {
        if deps.get(name).and_then(|d| d.get("path")).is_none() {
            return Err(format!("missing checkout dependency {name}").into());
        }
    }
    for (key, dependency) in deps.iter_mut() {
        let Some(path) = dependency.get("path") else {
            continue;
        };
        let relative = path.as_str().ok_or("invalid dependency path")?;
        let target = crates.join(key.get());
        if relative != format!("../{}", key.get()) || !target.join("Cargo.toml").is_file() {
            return Err(format!("unresolved checkout dependency {key}").into());
        }
        let target = target.to_str().ok_or("non-UTF-8 Cargo path")?;
        dependency["path"] = value(if cfg!(windows) {
            target.replace('\\', "/")
        } else {
            target.to_owned()
        });
    }
    copy_sources(&source.join("src"), &destination.join("src"))?;
    fs::write(manifest, native.to_string())?;
    println!("Generated native host uses canonical source and dependency manifest");
    Ok(())
}

fn check_graph(metadata: &Value) -> Result<bool> {
    let packages = metadata["packages"].as_array().ok_or("missing packages")?;
    let one = |name: &str| -> Result<&Value> {
        let mut matching = packages.iter().filter(|p| p["name"] == name);
        let first = matching
            .next()
            .ok_or_else(|| format!("missing package {name}"))?;
        if matching.next().is_some() {
            return Err(format!("more than one instance of {name}").into());
        }
        Ok(first)
    };
    for name in [
        "ovg-project-store",
        "ovg-mobile-engine",
        "ovg-local-storage",
        "ovg-spatial",
        "ovg-core",
        "ovg-processing",
        "ovg-sync",
    ] {
        if !one(name)?.get("source").is_some_and(Value::is_null) {
            return Err(format!("{name} must use the shared checkout").into());
        }
    }
    if one("rusqlite")?["version"] != "0.42.0" {
        return Err("unexpected SQLite wrapper version".into());
    }
    let sqlite = one("libsqlite3-sys")?;
    if sqlite["version"] != "0.40.0" {
        return Err("unexpected SQLite native library version".into());
    }
    if !packages.iter().any(|p| p["name"] == "ovg-managed-mobile") {
        return Ok(false);
    }
    if !one("ovg-managed-mobile")?
        .get("source")
        .is_some_and(Value::is_null)
    {
        return Err("managed store must use the shared checkout".into());
    }
    let id = sqlite["id"].as_str().ok_or("missing native package ID")?;
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("missing resolution")?;
    let features = nodes
        .iter()
        .find(|n| n["id"] == id)
        .and_then(|n| n["features"].as_array())
        .ok_or("missing resolved SQLite features")?;
    if !features
        .iter()
        .any(|f| f == "bundled-sqlcipher-vendored-openssl")
    {
        return Err("managed candidate requires native SQLCipher".into());
    }
    Ok(true)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, repo, host] if cmd == "prepare" => prepare(Path::new(repo), Path::new(host)),
        [cmd, repo, host] if cmd == "media-provider" => media_provider::install(Path::new(repo), Path::new(host)),
        [cmd, host] if cmd == "vendor-pubspec" => vendor_pubspec(Path::new(host)),
        [cmd, host] if cmd == "ios" => prepare_ios(Path::new(host)),
        [cmd, host, domain] if cmd == "android-identity-links" => android_identity::install(
            Path::new(host), domain.to_str().ok_or("Expected reviewed HTTPS DNS host")?,
        ),
        [cmd, host, domain, entitlements] if cmd == "ios-identity-links" => ios_identity::install(
            Path::new(host),
            domain.to_str().ok_or("Expected reviewed DNS host")?,
            Path::new(entitlements),
        ),
        [cmd, host] if cmd == "local-tiles" => local_tiles::configure(Path::new(host)),
        [cmd, file] if cmd == "check-graph" => {
            let metadata = serde_json::from_reader(fs::File::open(file)?)?;
            let managed = check_graph(&metadata)?;
            println!("Shared native graph: one instance of every required crate");
            if managed {
                println!("Managed candidate: single SQLite ABI with SQLCipher");
            }
            Ok(())
        }
        _ => Err(
            "usage: ovg-mobile-build prepare REPO HOST | media-provider REPO HOST | vendor-pubspec HOST | ios HOST | android-identity-links HOST DOMAIN | ios-identity-links HOST DOMAIN ENTITLEMENTS | local-tiles HOST | check-graph METADATA".into(),
        ),
    }
}

fn vendor_pubspec(host: &Path) -> Result<()> {
    let path = host.join("pubspec.yaml");
    let original = fs::read_to_string(&path)?;
    let updated = original
        .replace("../../packages/dart-sdk", "vendor/openvietgis_sdk")
        .replace("../../packages/ui-flutter", "vendor/openvietgis_ui")
        .replace(
            "../../packages/flutter-plugin-sdk",
            "vendor/flutter-plugin-sdk",
        );
    if updated != original {
        local_tiles::replace(&path, updated.as_bytes())?;
    }
    Ok(())
}

fn prepare_ios(host: &Path) -> Result<()> {
    let ios = host.join("ios");
    let project = ios.join("Runner.xcodeproj/project.pbxproj");
    let original = fs::read_to_string(&project)?;
    let mut patched = String::with_capacity(original.len());
    let mut targets = 0;
    for line in original.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(setting) = trimmed.strip_prefix("IPHONEOS_DEPLOYMENT_TARGET = ") {
            let version = setting
                .strip_suffix(';')
                .ok_or("invalid deployment setting")?;
            let mut numbers = version.split('.').map(str::parse::<u32>);
            let major = numbers.next().ok_or("empty deployment version")??;
            let minor = numbers.next().transpose()?.unwrap_or(0);
            numbers.next().transpose()?;
            if numbers.next().is_some() {
                return Err("invalid iOS deployment version".into());
            }
            targets += 1;
            if (major, minor) < (15, 5) {
                patched.push_str(&line.replace(trimmed, "IPHONEOS_DEPLOYMENT_TARGET = 15.5;"));
                continue;
            }
        }
        patched.push_str(line);
    }
    if targets == 0 {
        return Err("missing Xcode deployment target".into());
    }
    let info = ios.join("Runner/Info.plist");
    let mut plist = plist::Value::from_file(&info)?;
    let dict = plist
        .as_dictionary_mut()
        .ok_or("invalid Runner Info.plist")?;
    const GPS_KEY: &str = "NSLocationWhenInUseUsageDescription";
    if !dict.contains_key(GPS_KEY) {
        dict.insert(
            GPS_KEY.into(),
            plist::Value::String(
                "OpenVietGIS dùng vị trí khi bạn chọn ghi điểm GPS trong khảo sát.".into(),
            ),
        );
        plist.to_file_xml(info)?;
    }
    if patched != original {
        fs::write(project, patched)?;
    }
    Ok(())
}
