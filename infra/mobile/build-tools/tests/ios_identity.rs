use plist::{Dictionary, Value};
use std::{fs, path::Path, process::Command};

#[test]
fn signing_and_template_failures_preserve_runner_before_install_and_on_retry() {
    let temp = tempfile::tempdir().unwrap();
    let host = temp.path();
    let ios = host.join("ios");
    let runner = ios.join("Runner");
    let xcode = ios.join("Runner.xcodeproj");
    fs::create_dir_all(&runner).unwrap();
    fs::create_dir(&xcode).unwrap();
    let entitlements = runner.join("Signed.entitlements");
    let mut caps = Dictionary::new();
    caps.insert(
        "com.apple.developer.associated-domains".into(),
        Value::Array(vec![Value::String("applinks:survey.example.vn".into())]),
    );
    Value::Dictionary(caps)
        .to_file_binary(&entitlements)
        .unwrap();
    let project = xcode.join("project.pbxproj");
    fs::write(
        &project,
        "CODE_SIGN_ENTITLEMENTS = Runner/Other.entitlements;",
    )
    .unwrap();
    let info = runner.join("Info.plist");
    let mut keys = Dictionary::new();
    keys.insert("CFBundleName".into(), Value::String("OpenVietGIS".into()));
    Value::Dictionary(keys).to_file_binary(&info).unwrap();
    let delegate = runner.join("AppDelegate.swift");
    let source = "class AppDelegate : FlutterAppDelegate {\n  override func application(_ application: UIApplication) -> Bool {\n    OVGMediaIO.install()\n    return super.application(application, didFinishLaunchingWithOptions: launchOptions)\n  }\n}\n";
    fs::write(&delegate, source).unwrap();
    let snapshot = || (fs::read(&info).unwrap(), fs::read(&delegate).unwrap());
    let run = |domain: &str, path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_ovg-mobile-build"))
            .arg("ios-identity-links")
            .arg(host)
            .arg(domain)
            .arg(path)
            .output()
            .unwrap()
            .status
            .success()
    };
    let before = snapshot();
    assert!(!run("survey.example.vn", &entitlements));
    fs::write(
        &project,
        "CODE_SIGN_ENTITLEMENTS = \"Runner/Signed.entitlements\";",
    )
    .unwrap();
    for domain in ["unassociated.example.vn", "survey..vn", "survey.vn/extra"] {
        assert!(!run(domain, &entitlements));
    }
    assert_eq!(before, snapshot());
    assert!(run("survey.example.vn", &entitlements));
    let installed = fs::read_to_string(&delegate).unwrap();
    assert!(installed.contains("host: \"survey.example.vn\""));
    assert!(installed.contains("mobileLinks?.receive(userActivity)"));
    let plist = Value::from_file(&info).unwrap();
    let dict = plist.as_dictionary().unwrap();
    assert_eq!(dict["FlutterDeepLinkingEnabled"].as_boolean(), Some(false));
    assert_eq!(dict["CFBundleName"].as_string(), Some("OpenVietGIS"));
    let after = snapshot();
    assert!(!run("survey.example.vn", &entitlements));
    assert_eq!(after, snapshot());
}
