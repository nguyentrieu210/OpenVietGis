use super::Result;
use std::{fs, io::Write, path::Path};

const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";
const CONFIG: &str = "@xml/ovg_loopback_security";
const POLICY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<network-security-config>
  <base-config cleartextTrafficPermitted="false" />
  <domain-config cleartextTrafficPermitted="true">
    <domain includeSubdomains="false">127.0.0.1</domain>
  </domain-config>
</network-security-config>
"#;

fn manifest(source: &str) -> Result<String> {
    let doc = roxmltree::Document::parse(source)?;
    let app = doc
        .root_element()
        .children()
        .find(|n| {
            n.is_element() && n.tag_name().namespace().is_none() && n.has_tag_name("application")
        })
        .ok_or("missing application")?;
    if app.attribute((ANDROID_NS, "usesCleartextTraffic")) == Some("true") {
        return Err("global cleartext forbidden".into());
    }
    match app.attribute((ANDROID_NS, "networkSecurityConfig")) {
        Some(CONFIG) => return Ok(source.to_owned()),
        Some(_) => return Err("existing network security policy requires review".into()),
        None => {}
    }
    let new_attr = if let Some(prefix) = app
        .namespaces()
        .find(|ns| ns.name().is_some() && ns.uri() == ANDROID_NS)
        .and_then(|ns| ns.name())
    {
        format!(r#" {prefix}:networkSecurityConfig="{CONFIG}""#)
    } else {
        let prefix = (0..)
            .map(|i| format!("ovgAndroid{i}"))
            .find(|name| app.lookup_namespace_uri(Some(name)).is_none())
            .unwrap();
        format!(r#" xmlns:{prefix}="{ANDROID_NS}" {prefix}:networkSecurityConfig="{CONFIG}""#)
    };
    // Preserve comments, resource placeholders, namespace bindings and formatting.
    let mut out = source.to_owned();
    out.insert_str(app.range().start + "<application".len(), &new_attr);
    Ok(out)
}

fn ios_info(file: &Path) -> Result<Vec<u8>> {
    let mut info = plist::Value::from_file(file)?;
    let dict = info
        .as_dictionary_mut()
        .ok_or("invalid Runner Info.plist")?;
    const ATS: &str = "NSAppTransportSecurity";
    if !dict.contains_key(ATS) {
        dict.insert(ATS.into(), plist::Value::Dictionary(Default::default()));
    }
    let ats = dict
        .get_mut(ATS)
        .unwrap()
        .as_dictionary_mut()
        .ok_or("invalid NSAppTransportSecurity")?;
    if ats
        .get("NSAllowsArbitraryLoads")
        .and_then(plist::Value::as_boolean)
        == Some(true)
    {
        return Err("global ATS exception forbidden".into());
    }
    ats.insert(
        "NSAllowsLocalNetworking".into(),
        plist::Value::Boolean(true),
    );
    let mut bytes = Vec::new();
    info.to_writer_xml(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("missing output directory")?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    if let Ok(metadata) = path.metadata() {
        staged.as_file().set_permissions(metadata.permissions())?;
    }
    staged.persist(path)?;
    Ok(())
}

pub(super) fn configure(host: &Path) -> Result<()> {
    let main = host.join("android/app/src/main");
    let android = main.join("AndroidManifest.xml");
    let ios = host.join("ios/Runner/Info.plist");
    // Validate both generated hosts before publishing either configuration.
    let android_xml = android
        .try_exists()?
        .then(|| manifest(&fs::read_to_string(&android)?))
        .transpose()?;
    let ios_xml = ios.try_exists()?.then(|| ios_info(&ios)).transpose()?;
    if let Some(xml) = android_xml {
        replace(
            &main.join("res/xml/ovg_loopback_security.xml"),
            POLICY.as_bytes(),
        )?;
        replace(&android, xml.as_bytes())?;
    }
    if let Some(bytes) = ios_xml {
        replace(&ios, &bytes)?;
    }
    Ok(())
}
