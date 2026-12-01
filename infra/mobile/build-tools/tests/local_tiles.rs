use std::{fs, path::Path, process::Command};

const ANDROID: &str = "http://schemas.android.com/apk/res/android";
const ATS: &str = "NSAppTransportSecurity";

fn run(host: &Path) -> bool {
    Command::new(env!("CARGO_BIN_EXE_ovg-mobile-build"))
        .arg("local-tiles")
        .arg(host)
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn configure_both_hosts_preserving_existing_settings_and_repeat() {
    let host = tempfile::tempdir().unwrap();
    let main = host.path().join("android/app/src/main");
    let runner = host.path().join("ios/Runner");
    fs::create_dir_all(&main).unwrap();
    fs::create_dir_all(&runner).unwrap();
    let manifest = main.join("AndroidManifest.xml");
    fs::write(
        &manifest,
        format!(r#"<manifest xmlns:a="{ANDROID}"><application a:label="Đo đạc"/></manifest>"#),
    )
    .unwrap();
    let info = runner.join("Info.plist");
    let mut dict = plist::Dictionary::new();
    dict.insert("CFBundleName".into(), plist::Value::String("Đo đạc".into()));
    plist::Value::Dictionary(dict)
        .to_file_binary(&info)
        .unwrap();
    assert!(run(host.path()));
    let first = fs::read_to_string(&manifest).unwrap();
    let doc = roxmltree::Document::parse(&first).unwrap();
    let app = doc.root_element().first_element_child().unwrap();
    assert_eq!(
        app.attribute((ANDROID, "networkSecurityConfig")),
        Some("@xml/ovg_loopback_security")
    );
    assert_eq!(app.attribute((ANDROID, "label")), Some("Đo đạc"));
    let policy = fs::read_to_string(main.join("res/xml/ovg_loopback_security.xml")).unwrap();
    let xml = roxmltree::Document::parse(&policy).unwrap();
    let domains: Vec<_> = xml
        .descendants()
        .filter(|n| n.has_tag_name("domain"))
        .collect();
    assert_eq!(domains.len(), 1);
    assert_eq!(domains[0].text(), Some("127.0.0.1"));
    assert_eq!(domains[0].attribute("includeSubdomains"), Some("false"));
    assert_eq!(
        xml.root_element()
            .first_element_child()
            .unwrap()
            .attribute("cleartextTrafficPermitted"),
        Some("false")
    );
    let result = plist::Value::from_file(&info).unwrap();
    let dict = result.as_dictionary().unwrap();
    assert_eq!(dict["CFBundleName"].as_string(), Some("Đo đạc"));
    assert_eq!(
        dict[ATS].as_dictionary().unwrap()["NSAllowsLocalNetworking"].as_boolean(),
        Some(true)
    );
    assert!(run(host.path()));
    assert_eq!(fs::read_to_string(&manifest).unwrap(), first);
}

#[test]
fn reject_global_or_conflicting_policies_before_modifying_manifests() {
    let host = tempfile::tempdir().unwrap();
    let main = host.path().join("android/app/src/main");
    let runner = host.path().join("ios/Runner");
    fs::create_dir_all(&main).unwrap();
    fs::create_dir_all(&runner).unwrap();
    let manifest = main.join("AndroidManifest.xml");
    for attr in [
        r#"a:usesCleartextTraffic="true""#,
        r#"a:networkSecurityConfig="@xml/custom""#,
    ] {
        let xml = format!(r#"<manifest xmlns:a="{ANDROID}"><application {attr}/></manifest>"#);
        fs::write(&manifest, &xml).unwrap();
        assert!(!run(host.path()));
        assert_eq!(fs::read_to_string(&manifest).unwrap(), xml);
    }
    let xml = "<manifest><application/></manifest>";
    fs::write(&manifest, xml).unwrap();
    let info = runner.join("Info.plist");
    let insecure = "<plist version='1.0'><dict><key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoads</key><true/></dict></dict></plist>";
    fs::write(&info, insecure).unwrap();
    assert!(!run(host.path()));
    assert_eq!(fs::read_to_string(&info).unwrap(), insecure);
    assert_eq!(fs::read_to_string(&manifest).unwrap(), xml);
    assert!(!main.join("res/xml/ovg_loopback_security.xml").exists());
}
