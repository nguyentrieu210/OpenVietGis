use std::{fs, path::Path, process::Command};

#[test]
fn generated_host_installs_native_media_after_vendoring_and_shared_core() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let host = temp.path();
    let run = |cmd: &str, needs_repo: bool| {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_ovg-mobile-build"));
        cli.arg(cmd);
        if needs_repo {
            cli.arg(repo);
        }
        cli.arg(host).output().unwrap()
    };
    let pubspec = host.join("pubspec.yaml");
    fs::copy(repo.join("apps/mobile-flutter/pubspec.yaml"), &pubspec).unwrap();
    assert!(run("vendor-pubspec", false).status.success());
    let deps = fs::read_to_string(&pubspec).unwrap();
    assert!(deps.contains("path: vendor/flutter-plugin-sdk/renderer"));
    assert!(!deps.contains("../../packages/"));
    let rust = host.join("rust");
    fs::create_dir_all(&rust).unwrap();
    fs::write(
        rust.join("Cargo.toml"),
        "[package]\nname = \"host-kit\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    assert!(run("prepare", true).status.success());
    let app = host.join("android/app");
    let main = app.join("src/main");
    let dir = main.join("kotlin/org/example");
    fs::create_dir_all(&dir).unwrap();
    let activity = dir.join("MainActivity.kt");
    let xml = main.join("AndroidManifest.xml");
    fs::write(
        &activity,
        "package org.example\nclass MainActivity : FlutterActivity() {}\n",
    )
    .unwrap();
    fs::write(&xml, "<manifest><application/></manifest>").unwrap();
    fs::write(app.join("build.gradle.kts"), "plugins {}\n").unwrap();
    let ios = host.join("ios/Runner");
    fs::create_dir_all(&ios).unwrap();
    fs::write(ios.join("Runner-Bridging-Header.h"), "// Runner\n").unwrap();
    fs::write(ios.join("AppDelegate.swift"), "unknown startup").unwrap();
    plist::Value::Dictionary(plist::Dictionary::new())
        .to_file_binary(ios.join("Info.plist"))
        .unwrap();
    let first = run("media-provider", true);
    assert!(!first.status.success());
    assert!(String::from_utf8_lossy(&first.stderr).contains("startup anchor"));
    assert!(!main
        .join("kotlin/org/openvietgis/secure/MediaKeys.kt")
        .exists());
    assert_eq!(
        fs::read_to_string(&xml).unwrap(),
        "<manifest><application/></manifest>"
    );
    fs::write(
        ios.join("AppDelegate.swift"),
        "return super.application(application, didFinishLaunchingWithOptions: launchOptions)",
    )
    .unwrap();
    for _ in 0..2 {
        let installed = run("media-provider", true);
        assert!(
            installed.status.success(),
            "{}",
            String::from_utf8_lossy(&installed.stderr)
        );
    }
    let activity = fs::read_to_string(activity).unwrap();
    assert!(activity.contains("System.loadLibrary(\"host_kit\")"));
    assert!(activity.contains("GnssSerial(this, MethodChannel"));
    let manifest = fs::read_to_string(xml).unwrap();
    let doc = roxmltree::Document::parse(&manifest).unwrap();
    let ns = "http://schemas.android.com/apk/res/android";
    assert_eq!(
        doc.descendants()
            .filter(|n| n.attribute((ns, "name")) == Some("android.permission.CAMERA"))
            .count(),
        1
    );
    let capture = doc
        .descendants()
        .find(|n| n.has_tag_name("activity"))
        .unwrap();
    assert_eq!(capture.attribute((ns, "exported")), Some("false"));
    assert_eq!(
        fs::read_to_string(app.join("build.gradle.kts"))
            .unwrap()
            .matches("androidx.camera:camera-view:")
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(ios.join("AppDelegate.swift"))
            .unwrap()
            .matches("OVGMediaIO.install()")
            .count(),
        1
    );
    let info = plist::Value::from_file(ios.join("Info.plist")).unwrap();
    assert!(info.as_dictionary().unwrap()["NSCameraUsageDescription"]
        .as_string()
        .unwrap()
        .contains("GIS feature"));
}
