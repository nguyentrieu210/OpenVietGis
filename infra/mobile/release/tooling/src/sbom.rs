use crate::{valid_hex, Result};
use clap::Args;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::PathBuf,
};

#[derive(Args)]
pub struct Inputs {
    #[arg(long)]
    cargo: PathBuf,
    #[arg(long)]
    cargo_lock: PathBuf,
    #[arg(long)]
    dart: PathBuf,
    #[arg(long)]
    pub_lock: PathBuf,
    #[arg(long)]
    commit: String,
    #[arg(long)]
    out: PathBuf,
}

#[derive(Deserialize, PartialEq, Eq, Hash)]
struct PackageKey {
    name: String,
    version: String,
    source: Option<String>,
}

#[derive(Deserialize)]
struct Locked {
    #[serde(flatten)]
    key: PackageKey,
    checksum: Option<String>,
}
#[derive(Deserialize)]
struct Lock {
    package: Vec<Locked>,
}
#[derive(Deserialize)]
struct CargoPackage {
    #[serde(flatten)]
    key: PackageKey,
    id: String,
    license: Option<String>,
}
#[derive(Deserialize)]
struct Node {
    id: String,
    dependencies: Vec<String>,
}
#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<CargoPackage>,
    resolve: Option<Resolve>,
}
#[derive(Deserialize)]
struct PubPackage {
    name: String,
    version: String,
    #[serde(default)]
    dependencies: Vec<String>,
}
#[derive(Deserialize)]
struct Pub {
    packages: Vec<PubPackage>,
}

fn component(name: &str, version: &str, id: &str, ecosystem: &str) -> Value {
    json!({
        "type": "library", "name": name, "version": version, "bom-ref": id,
        "properties": [{"name": "ovg:ecosystem", "value": ecosystem}]
    })
}

fn inventory(meta: Metadata, lock: Lock, dart: Pub) -> Result<(Vec<Value>, Vec<Value>)> {
    let checks: HashMap<_, _> = lock
        .package
        .into_iter()
        .filter_map(|p| p.checksum.map(|sum| (p.key, sum)))
        .collect();
    let mut components = Vec::new();
    let mut seen = HashSet::new();
    for pkg in meta.packages {
        let id = format!("cargo:{}", pkg.id);
        if !seen.insert(id.clone()) {
            return Err("duplicate Cargo package ID".into());
        }
        let mut c = component(&pkg.key.name, &pkg.key.version, &id, "cargo");
        if let Some(license) = pkg.license.filter(|l| !l.is_empty()) {
            c["licenses"] = json!([{"license":{"name": license}}]);
        }
        if let Some(sum) = checks.get(&pkg.key) {
            if !valid_hex(sum, 64) {
                return Err("invalid Cargo package checksum".into());
            }
            c["hashes"] = json!([{"alg":"SHA-256","content":sum}]);
        }
        components.push(c);
    }
    let mut dependencies = Vec::new();
    if let Some(resolve) = meta.resolve {
        for n in resolve.nodes {
            let ids: Vec<_> = n
                .dependencies
                .iter()
                .map(|d| format!("cargo:{d}"))
                .collect();
            dependencies.push(json!({"ref":format!("cargo:{}", n.id),"dependsOn":ids}));
        }
    }
    let mut pubrefs = HashMap::new();
    for p in &dart.packages {
        let id = format!("pub:{}@{}", p.name, p.version);
        components.push(component(&p.name, &p.version, &id, "pub"));
        if pubrefs.insert(&p.name, id).is_some() {
            return Err("duplicate resolved Pub package".into());
        }
    }
    for p in &dart.packages {
        let ids: Vec<_> = p
            .dependencies
            .iter()
            .filter_map(|d| pubrefs.get(d))
            .collect();
        dependencies.push(json!({"ref":pubrefs[&p.name],"dependsOn":ids}));
    }
    Ok((components, dependencies))
}

pub fn run(a: Inputs) -> Result<()> {
    if !valid_hex(&a.commit, 40) {
        return Err("invalid candidate commit".into());
    }
    let bytes = fs::read(&a.cargo_lock)?;
    let lock = toml::from_str(std::str::from_utf8(&bytes)?)?;
    let cargo_hash = format!("{:x}", Sha256::digest(bytes));
    let pub_hash = format!("{:x}", Sha256::digest(fs::read(&a.pub_lock)?));
    let (components, dependencies) = inventory(
        serde_json::from_reader(File::open(a.cargo)?)?,
        lock,
        serde_json::from_reader(File::open(a.dart)?)?,
    )?;
    let report = json!({
        "bomFormat":"CycloneDX","specVersion":"1.5","version":1,
        "metadata":{
            "component":{"type":"application","name":"OpenVietGIS mobile candidate","version":a.commit},
            "properties":[
                {"name":"ovg:coverage","value":"partial; resolved cargo and pub only; native/Gradle/license audit pending"},
                {"name":"ovg:cargo-lock-sha256","value":cargo_hash},
                {"name":"ovg:pub-lock-sha256","value":pub_hash}
            ]
        },
        "components":components,"dependencies":dependencies
    });
    let parent = a
        .out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), &report)?;
    tmp.persist(a.out)?;
    Ok(())
}
