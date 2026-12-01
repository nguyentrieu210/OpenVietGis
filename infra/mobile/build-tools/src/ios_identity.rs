use super::{local_tiles::replace, Result};
use plist::Value;
use std::{fs, io::Cursor, path::Path};

const STARTUP: &str =
    "return super.application(application, didFinishLaunchingWithOptions: launchOptions)";
const HANDLER: &str = r#"
  override func application(_ application: UIApplication, continue userActivity: NSUserActivity,
      restorationHandler: @escaping ([UIUserActivityRestoring]?) -> Void) -> Bool {
    if mobileLinks?.receive(userActivity) == true { return true }
    return super.application(application, continue: userActivity, restorationHandler: restorationHandler)
  }
"#;
const PROPERTIES: &str = "\n  private var mobileLinks: OVGMobileUniversalLinks?\n  private var mobileVault: OVGMobileCredentialVault?\n";

fn swift_delegate(source: &str, domain: &str) -> Result<String> {
    if source.matches(STARTUP).count() != 1
        || !source.contains("OVGMediaIO.install()")
        || source.contains("OVGMobileUniversalLinks")
    {
        return Err("Install media provider first; AppDelegate template changed".into());
    }
    let body = source
        .split_once("class AppDelegate")
        .and_then(|(_, rest)| rest.trim_start().strip_prefix(':'))
        .and_then(|s| s.trim_start().strip_prefix("FlutterAppDelegate"))
        .and_then(|s| s.trim_start().strip_prefix('{'))
        .ok_or("Expected FlutterAppDelegate")?;
    let mut swift = source.to_string();
    swift.insert_str(source.len() - body.len(), PROPERTIES);
    let startup = format!(
        r#"if let controller = window?.rootViewController as? FlutterViewController {{
      mobileLinks = OVGMobileUniversalLinks(messenger: controller.binaryMessenger, host: "{domain}")
      mobileVault = OVGMobileCredentialVault(messenger: controller.binaryMessenger)
    }}
    {STARTUP}"#
    );
    swift = swift.replacen(STARTUP, &startup, 1);
    let offset = swift
        .match_indices("override func application(")
        .map(|(offset, _)| offset)
        .find(|offset| {
            swift[..*offset]
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .trim()
                .is_empty()
        })
        .ok_or("Unexpected existing Universal Links handler")?;
    if swift.contains("continue userActivity:") {
        return Err("Unexpected existing Universal Links handler".into());
    }
    // Insert above the method, including blank lines belonging to that method.
    let method = swift[..offset].trim_end().len();
    let start = swift[method..offset]
        .find('\n')
        .map_or(offset, |n| method + n + 1);
    swift.insert_str(start, HANDLER);
    for bridge in [
        include_str!("../../native/identity/MobileUniversalLinks.swift"),
        include_str!("../../native/identity/MobileCredentialVault.swift"),
    ] {
        swift.push('\n');
        swift.push_str(bridge);
    }
    Ok(swift)
}

pub(super) fn install(host: &Path, domain: &str, entitlements: &Path) -> Result<()> {
    if !super::valid_link_domain(domain) {
        return Err("Expected reviewed DNS host".into());
    }
    let ios = host.join("ios").canonicalize()?;
    let runner = ios.join("Runner");
    let entitlements = entitlements.canonicalize()?;
    if !entitlements.starts_with(&runner) {
        return Err("Use Runner's reviewed entitlements file".into());
    }
    let capability = format!("applinks:{domain}");
    let signed = Value::from_file(&entitlements)?;
    let associated = signed
        .as_dictionary()
        .and_then(|d| d.get("com.apple.developer.associated-domains"))
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|v| v.as_string() == Some(&capability)));
    if !associated {
        return Err("Associated domain not configured".into());
    }
    let relative = entitlements
        .strip_prefix(&ios)?
        .to_str()
        .ok_or("Invalid entitlements path")?
        .replace('\\', "/");
    let project = fs::read_to_string(ios.join("Runner.xcodeproj/project.pbxproj"))?;
    let selected = project
        .match_indices("CODE_SIGN_ENTITLEMENTS")
        .any(|(i, key)| {
            let rest = &project[i + key.len()..];
            let value = rest
                .trim_start()
                .strip_prefix('=')
                .and_then(|s| s.split_once(';'))
                .map(|(s, _)| s.trim());
            value.is_some_and(|v| {
                v.strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(v)
                    == relative
            })
        });
    if !selected {
        return Err(
            "Entitlements not selected for Runner signing; review Xcode configuration".into(),
        );
    }
    let plist = runner.join("Info.plist");
    let original = fs::read(&plist)?;
    let mut info = Value::from_reader(Cursor::new(&original))?;
    let dictionary = info
        .as_dictionary_mut()
        .ok_or("Invalid Runner Info.plist")?;
    if dictionary.contains_key("UIApplicationSceneManifest") {
        return Err("Scene-based Universal Links integration requires review".into());
    }
    let delegate = runner.join("AppDelegate.swift");
    let swift = swift_delegate(
        &fs::read_to_string(&delegate)?.replace("\r\n", "\n"),
        domain,
    )?;
    dictionary.insert("FlutterDeepLinkingEnabled".into(), Value::Boolean(false));
    let mut xml = Vec::new();
    info.to_writer_xml(&mut xml)?;
    replace(&plist, &xml)?;
    if let Err(error) = replace(&delegate, swift.as_bytes()) {
        replace(&plist, &original)?;
        return Err(error);
    }
    Ok(())
}
