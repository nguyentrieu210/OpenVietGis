use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use toml_edit::DocumentMut;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .to_owned()
}

fn manifest(dir: &Path) -> DocumentMut {
    fs::read_to_string(dir.join("Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap()
}

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ovg-host-{}-{nanos}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn desktop_and_mobile_resolve_same_checkout() {
    let repo = root();
    for folder in [
        "apps/desktop/src-tauri",
        "apps/desktop/managed-host",
        "crates/ovg-mobile-ffi",
        "crates/ovg-project-store",
        "crates/ovg-mobile-engine",
        "crates/ovg-local-storage",
    ] {
        let folder = repo.join(folder);
        for (name, dep) in manifest(&folder)["dependencies"].as_table().unwrap().iter() {
            if !name.starts_with("ovg-") {
                continue;
            }
            assert!(dep.get("git").is_none(), "{name}");
            let path = folder
                .join(dep["path"].as_str().unwrap())
                .canonicalize()
                .unwrap();
            let expected = match name {
                "ovg-desktop-managed-bridge" => repo.join("apps/desktop/managed-bridge"),
                "ovg-native-accelerator-candidates" => {
                    repo.join("crates/ovg-native-providers/advanced")
                }
                _ => repo.join("crates").join(name),
            };
            assert_eq!(path, expected.canonicalize().unwrap());
            assert_eq!(manifest(&path)["package"]["name"].as_str(), Some(name));
        }
    }
}

#[test]
fn plain_and_managed_sqlite_features_are_distinct() {
    let repo = root();
    let mut versions = std::collections::HashSet::new();
    for folder in [
        "apps/desktop/src-tauri",
        "crates/ovg-project-store",
        "crates/ovg-local-storage",
    ] {
        let doc = manifest(&repo.join(folder));
        let sqlite = &doc["dependencies"]["rusqlite"];
        versions.insert(sqlite["version"].as_str().unwrap().to_owned());
        let features = sqlite["features"].as_array().unwrap();
        assert!(features.iter().any(|f| f.as_str() == Some("bundled")));
        assert!(features
            .iter()
            .all(|f| !f.as_str().unwrap().contains("sqlcipher")));
    }
    assert_eq!(versions.len(), 1);
    let managed = manifest(&repo.join("crates/ovg-managed-mobile"));
    assert!(managed["dependencies"]["rusqlite"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f.as_str() == Some("bundled-sqlcipher-vendored-openssl")));
    assert!(managed.contains_key("workspace"));
    assert!(manifest(&repo.join("apps/desktop/managed-host")).contains_key("workspace"));
}

#[test]
fn workflows_package_the_checked_out_features() {
    for name in ["spec073-wave1-flutter.yml", "spec073-wave7-ios.yml"] {
        let workflow = fs::read_to_string(root().join(".github/workflows").join(name)).unwrap();
        assert!(workflow.contains("cp -R \"$GITHUB_WORKSPACE/apps/mobile-flutter/lib/.\" lib/"));
        assert!(workflow.contains("infra/mobile/build-tools/Cargo.toml\" -- prepare"));
        assert!(!workflow.contains("git = \"https://github.com/nguyentrieu210/OpenVietGis\""));
    }
}

#[test]
fn ios_host_meets_maplibre_floor_and_preserves_higher_targets() {
    let host = Scratch::new();
    let ios = host.0.join("ios");
    fs::create_dir_all(ios.join("Runner.xcodeproj")).unwrap();
    fs::create_dir_all(ios.join("Runner")).unwrap();
    let project = ios.join("Runner.xcodeproj/project.pbxproj");
    fs::write(
        &project,
        "\tIPHONEOS_DEPLOYMENT_TARGET = 15.0;\r\n\tIPHONEOS_DEPLOYMENT_TARGET = 16.2;\r\n",
    )
    .unwrap();
    let info = ios.join("Runner/Info.plist");
    let mut dict = plist::Dictionary::new();
    dict.insert("CFBundleName".into(), "OpenVietGIS".into());
    plist::Value::Dictionary(dict).to_file_xml(&info).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ovg-mobile-build"))
            .arg("ios")
            .arg(&host.0)
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(run());
    let result = fs::read_to_string(&project).unwrap();
    assert_eq!(
        result,
        "\tIPHONEOS_DEPLOYMENT_TARGET = 15.5;\r\n\tIPHONEOS_DEPLOYMENT_TARGET = 16.2;\r\n"
    );
    let settings = plist::Value::from_file(&info).unwrap();
    let settings = settings.as_dictionary().unwrap();
    assert_eq!(settings["CFBundleName"].as_string(), Some("OpenVietGIS"));
    assert!(settings["NSLocationWhenInUseUsageDescription"]
        .as_string()
        .unwrap()
        .contains("GPS"));
    assert!(!settings.contains_key("NSLocationAlwaysUsageDescription"));
    assert!(run());
    assert_eq!(result, fs::read_to_string(&project).unwrap());
}

#[test]
fn generated_host_preserves_source_features_and_crate_identity() {
    let repo = root();
    let temp = Scratch::new();
    let host = temp.0.join("Flutter host");
    fs::create_dir_all(host.join("rust/src")).unwrap();
    fs::write(host.join("rust/src/generated.rs"), "// generated").unwrap();
    let path = host.join("rust/Cargo.toml");
    fs::write(
        &path,
        "[package]\nname = 'generated_host'\nversion = '0.1.0'\n",
    )
    .unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_ovg-mobile-build"))
            .arg("prepare")
            .arg(&repo)
            .arg(&host)
            .output()
            .unwrap()
    };
    let output = run();
    assert!(output.status.success(), "{:?}", output);
    let doc = manifest(&host.join("rust"));
    let original = repo.join("crates/ovg-mobile-ffi");
    assert_eq!(doc["package"]["name"].as_str(), Some("generated_host"));
    assert_eq!(
        doc["features"].to_string(),
        manifest(&original)["features"].to_string()
    );
    for name in [
        "ovg-project-store",
        "ovg-managed-mobile",
        "ovg-mobile-engine",
        "ovg-local-storage",
    ] {
        assert_eq!(
            Path::new(doc["dependencies"][name]["path"].as_str().unwrap()),
            repo.join("crates").join(name)
        );
    }
    assert_eq!(
        fs::read(host.join("rust/src/api/simple.rs")).unwrap(),
        fs::read(original.join("src/api/simple.rs")).unwrap()
    );
    assert!(host.join("rust/src/generated.rs").is_file());
    let first = fs::read(&path).unwrap();
    assert!(run().status.success());
    assert_eq!(first, fs::read(&path).unwrap());
    let invalid = "[package]\nname='invalid crate'\n";
    fs::write(&path, invalid).unwrap();
    assert!(!run().status.success());
    assert_eq!(invalid, fs::read_to_string(&path).unwrap());
}

#[test]
fn graph_cli_rejects_duplicate_remote_and_unencrypted_managed_candidates() {
    let temp = Scratch::new();
    let path = temp.0.join("metadata.json");
    let mut packages = Vec::new();
    for name in [
        "ovg-project-store",
        "ovg-mobile-engine",
        "ovg-local-storage",
        "ovg-spatial",
        "ovg-core",
        "ovg-processing",
        "ovg-sync",
    ] {
        packages.push(json!({"name":name,"id":name,"source":null}));
    }
    packages.push(json!({"name":"rusqlite","id":"wrapper","version":"0.42.0"}));
    packages.push(json!({"name":"libsqlite3-sys","id":"sys","version":"0.40.0"}));
    let run = |v: Value| {
        fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_ovg-mobile-build"))
            .arg("check-graph")
            .arg(&path)
            .output()
            .unwrap()
            .status
            .success()
    };
    let mut input = json!({"packages":packages});
    assert!(run(input.clone()));
    input["packages"][0]["source"] = json!("git+https://example.invalid");
    assert!(!run(input.clone()));
    input["packages"][0]["source"] = Value::Null;
    let sqlite = input["packages"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|package| package["name"] == "libsqlite3-sys")
        .unwrap();
    sqlite["version"] = json!("0.39.1");
    assert!(!run(input.clone()));
    input["packages"] = json!(packages);
    let mut duplicate = input.clone();
    duplicate["packages"]
        .as_array_mut()
        .unwrap()
        .push(packages[0].clone());
    assert!(!run(duplicate));
    input["packages"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"ovg-managed-mobile","source":null}));
    input["resolve"] = json!({"nodes":[{"id":"sys","features":["bundled"]}]});
    assert!(!run(input.clone()));
    input["resolve"]["nodes"][0]["features"] = json!(["bundled-sqlcipher-vendored-openssl"]);
    assert!(run(input));
}
