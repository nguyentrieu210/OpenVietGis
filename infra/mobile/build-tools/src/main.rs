use serde_json::Value;
use std::{env, error::Error, fs, path::Path};
use toml_edit::{value, DocumentMut};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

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
    if one("rusqlite")?["version"] != "0.41.0" {
        return Err("unexpected SQLite wrapper version".into());
    }
    let sqlite = one("libsqlite3-sys")?;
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
        [cmd, file] if cmd == "check-graph" => {
            let metadata = serde_json::from_reader(fs::File::open(file)?)?;
            let managed = check_graph(&metadata)?;
            println!("Shared native graph: one instance of every required crate");
            if managed {
                println!("Managed candidate: single SQLite ABI with SQLCipher");
            }
            Ok(())
        }
        _ => Err("usage: ovg-mobile-build prepare REPO HOST | check-graph METADATA".into()),
    }
}
