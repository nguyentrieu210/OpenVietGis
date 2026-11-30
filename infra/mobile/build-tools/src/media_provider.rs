use super::{android_identity::activities, local_tiles::replace, Result};
use plist::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};
use toml_edit::DocumentMut;

type Outputs = Vec<(PathBuf, Vec<u8>)>;
const MEDIA: &str = "infra/mobile/native/media";
const NS: &str = "http://schemas.android.com/apk/res/android";
const CAMERA: &str = "org.openvietgis.secure.CameraCaptureActivity";
const IOS_ANCHOR: &str =
    "return super.application(application, didFinishLaunchingWithOptions: launchOptions)";
const CAMERA_KEY: &str = "Capture a survey photo when you choose to attach it to a GIS feature.";
const IOS_HEADER: &str = "\n#include <stdint.h>\n#include <stddef.h>\nvoid ovg_ios_media_install(int32_t (*capture)(uint8_t *, size_t), int32_t (*view)(const uint8_t *, size_t));\n";
const KEEP: &str = "\n-keep class org.openvietgis.secure.MediaKeys { *; }\n";

fn shared(repo: &Path, host: &Path, out: &mut Outputs) -> Result<String> {
    let src = repo.join("crates/ovg-mobile-ffi");
    let rust = host.join("rust");
    let path = rust.join("Cargo.toml");
    let mut doc = fs::read_to_string(&path)?.parse::<DocumentMut>()?;
    let canonical = fs::read_to_string(src.join("Cargo.toml"))?.parse::<DocumentMut>()?;
    let deps = doc["dependencies"]
        .as_table_mut()
        .ok_or("Missing Cargo dependencies")?;
    if !deps.contains_key("ovg-project-store") {
        return Err("shared store dependency missing".into());
    }
    for name in [
        "zeroize",
        "chacha20poly1305",
        "x25519-dalek",
        "hkdf",
        "sha2",
    ] {
        if !deps.contains_key(name) {
            deps.insert(name, canonical["dependencies"][name].clone());
        }
    }
    let android = r#"cfg(target_os = "android")"#;
    if doc
        .get("target")
        .and_then(|t| t.get(android))
        .and_then(|t| t.get("dependencies"))
        .and_then(|d| d.get("jni"))
        .is_none()
    {
        doc["target"][android]["dependencies"]["jni"] =
            canonical["target"][android]["dependencies"]["jni"].clone();
    }
    let pkg = doc
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .ok_or("missing generated crate name")?;
    let name = doc
        .get("lib")
        .and_then(|lib| lib.get("name"))
        .and_then(|n| n.as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| pkg.replace('-', "_"));
    if !name
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("unexpected native library name".into());
    }
    out.push((path, doc.to_string().into_bytes()));
    let lib = rust.join("src/lib.rs");
    let mut source = fs::read_to_string(&lib)?;
    for module in ["media_keys", "media_transfer"] {
        let file = format!("src/{module}.rs");
        out.push((rust.join(&file), fs::read(src.join(file))?));
        let decl = format!("mod {module};");
        if !source.lines().any(|line| line.trim() == decl) {
            source.insert_str(0, &format!("{decl}\n"));
        }
    }
    out.push((lib, source.into_bytes()));
    Ok(name)
}

fn kotlin(source: &str, name: &str) -> Result<String> {
    let source = source.replace("\r\n", "\n");
    let package = source
        .lines()
        .find_map(|line| line.strip_prefix("package "))
        .map(str::trim)
        .filter(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_.".contains(&c))
        })
        .ok_or("unexpected activity package")?;
    let template = include_str!("../../native/media/MainActivity.kt.in")
        .replace("\r\n", "\n")
        .replace("@PACKAGE@", package)
        .replace("@LIBRARY@", name);
    if source == template {
        return Ok(template);
    }
    let class = source
        .match_indices("class MainActivity")
        .find(|(offset, _)| {
            source[..*offset]
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .trim()
                .is_empty()
        })
        .map(|(offset, keyword)| &source[offset + keyword.len()..])
        .and_then(|s| s.trim_start().strip_prefix(':'))
        .and_then(|s| s.trim_start().strip_prefix("FlutterActivity()"))
        .ok_or("activity template changed")?;
    if !class.trim().is_empty() && class.split_whitespace().collect::<String>() != "{}" {
        return Err("activity template changed".into());
    }
    Ok(template)
}

// Insert into the original document to retain comments, placeholders and namespace aliases.
fn append_children(
    xml: &mut String,
    range: std::ops::Range<usize>,
    tag: &str,
    children: &str,
) -> Result<()> {
    if children.is_empty() {
        return Ok(());
    }
    if xml[range.clone()].ends_with("/>") {
        xml.replace_range(range.end - 2..range.end, &format!(">{children}</{tag}>"));
    } else {
        let pos = range.start + xml[range].rfind("</").ok_or("Invalid closing element")?;
        xml.insert_str(pos, children);
    }
    Ok(())
}
fn android_xml(source: &str) -> Result<String> {
    let doc = roxmltree::Document::parse(source)?;
    let root = doc.root_element();
    let app = root
        .children()
        .find(|n| n.has_tag_name("application"))
        .ok_or("application missing")?;
    let mut children = String::new();
    for (tag, name, attrs) in [
        ("uses-permission", "android.permission.CAMERA", ""),
        (
            "uses-feature",
            "android.hardware.camera",
            r#" android:required="false""#,
        ),
        (
            "uses-permission",
            "android.permission.BLUETOOTH",
            r#" android:maxSdkVersion="30""#,
        ),
        (
            "uses-permission",
            "android.permission.BLUETOOTH_CONNECT",
            "",
        ),
        (
            "uses-feature",
            "android.hardware.usb.host",
            r#" android:required="false""#,
        ),
    ] {
        if !root
            .children()
            .any(|n| n.has_tag_name(tag) && n.attribute((NS, "name")) == Some(name))
        {
            children.push_str(&format!(
                r#"<{tag} xmlns:android="{NS}" android:name="{name}"{attrs}/>"#
            ));
        }
    }
    let mut result = source.to_owned();
    append_children(&mut result, root.range(), "manifest", &children)?;
    if let Some(existing) = app
        .children()
        .find(|n| n.has_tag_name("activity") && n.attribute((NS, "name")) == Some(CAMERA))
    {
        if existing.attribute((NS, "exported")) != Some("false")
            || existing.attribute((NS, "screenOrientation")) != Some("portrait")
        {
            return Err("Unexpected camera capture activity".into());
        }
    } else {
        let capture = format!(
            r#"<activity xmlns:android="{NS}" android:name="{CAMERA}" android:exported="false" android:screenOrientation="portrait"/>"#
        );
        append_children(&mut result, app.range(), "application", &capture)?;
    }
    Ok(result)
}

fn android(repo: &Path, app: &Path, name: &str, out: &mut Outputs) -> Result<()> {
    let main = app.join("src/main");
    let dir = main.join("kotlin");
    if dir.try_exists()? {
        let mut found = Vec::new();
        activities(&dir, &mut found)?;
        let [path] = found.as_slice() else {
            return Err("unexpected activity template".into());
        };
        out.push((
            path.clone(),
            kotlin(&fs::read_to_string(path)?, name)?.into_bytes(),
        ));
        let secure = dir.join("org/openvietgis/secure");
        for (folder, file) in [
            (MEDIA, "MediaKeys.kt"),
            (MEDIA, "CameraCaptureActivity.kt"),
            ("infra/mobile/native/gnss", "GnssSerial.kt"),
        ] {
            out.push((secure.join(file), fs::read(repo.join(folder).join(file))?));
        }
        let manifest = main.join("AndroidManifest.xml");
        out.push((
            manifest.clone(),
            android_xml(&fs::read_to_string(&manifest)?)?.into_bytes(),
        ));
        let gradle = app.join("build.gradle.kts");
        let mut source = fs::read_to_string(&gradle)?;
        let mut missing = Vec::new();
        for dep in [
            "androidx.activity:activity:1.9.3",
            "androidx.camera:camera-core:1.4.2",
            "androidx.camera:camera-camera2:1.4.2",
            "androidx.camera:camera-lifecycle:1.4.2",
            "androidx.camera:camera-view:1.4.2",
        ] {
            let line = format!("    implementation(\"{dep}\")");
            if !source.lines().any(|l| l.trim() == line.trim()) {
                missing.push(line);
            }
        }
        if !missing.is_empty() {
            source.push_str(&format!("\n dependencies {{\n{}\n}}\n", missing.join("\n")));
        }
        out.push((gradle, source.into_bytes()));
    }
    let rules = app.join("proguard-rules.pro");
    let mut current = if rules.try_exists()? {
        fs::read_to_string(&rules)?
    } else {
        String::new()
    };
    if !current.lines().any(|line| line.trim() == KEEP.trim()) {
        current.push_str(KEEP);
    }
    out.push((rules, current.into_bytes()));
    Ok(())
}

fn ios(repo: &Path, runner: &Path, out: &mut Outputs) -> Result<()> {
    let delegate = runner.join("AppDelegate.swift");
    let mut source = fs::read_to_string(&delegate)?.replace("\r\n", "\n");
    if source.matches(IOS_ANCHOR).count() != 1 {
        return Err("AppDelegate startup anchor changed".into());
    }
    let bridge = fs::read_to_string(repo.join(MEDIA).join("MediaIO.swift"))?.replace("\r\n", "\n");
    if !source.contains("OVGMediaIO.install()") {
        source = source.replacen(
            IOS_ANCHOR,
            &format!("OVGMediaIO.install()\n    {IOS_ANCHOR}"),
            1,
        );
        source.push('\n');
        source.push_str(&bridge);
    } else if !source.contains(&bridge) {
        return Err("Unexpected existing iOS media bridge".into());
    }
    out.push((delegate, source.into_bytes()));
    let header = runner.join("Runner-Bridging-Header.h");
    let mut src = fs::read_to_string(&header)?.replace("\r\n", "\n");
    if !src.contains(IOS_HEADER.trim()) {
        src.push_str(IOS_HEADER);
    }
    out.push((header, src.into_bytes()));
    let path = runner.join("Info.plist");
    let mut plist = Value::from_file(&path)?;
    plist
        .as_dictionary_mut()
        .ok_or("invalid Runner Info.plist")?
        .insert(
            "NSCameraUsageDescription".into(),
            Value::String(CAMERA_KEY.into()),
        );
    let mut bytes = Vec::new();
    plist.to_writer_xml(&mut bytes)?;
    out.push((path, bytes));
    Ok(())
}
pub(super) fn install(repo: &Path, host: &Path) -> Result<()> {
    let mut out = Vec::new();
    let name = shared(repo, host, &mut out)?;
    let app = host.join("android/app");
    if app.is_dir() {
        android(repo, &app, &name, &mut out)?;
    }
    let runner = host.join("ios/Runner");
    if runner.is_dir() {
        ios(repo, &runner, &mut out)?;
    }
    // Validate both platforms first. Each replacement is atomic and retries skip identical outputs.
    for (path, bytes) in out {
        if !path.try_exists()? || fs::read(&path)? != bytes {
            replace(&path, &bytes)?;
        }
    }
    Ok(())
}
