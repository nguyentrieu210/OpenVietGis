use super::{local_tiles::replace, valid_link_domain, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

const NS: &str = "http://schemas.android.com/apk/res/android";
const ANCHOR: &str = "    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {";
const START: &str = "        super.configureFlutterEngine(flutterEngine)";
const MEMBERS: &str = "    private var mobileLinks: org.openvietgis.secure.MobileAppLinks? = null\n    private var mobileVault: org.openvietgis.secure.MobileCredentialVault? = null\n";
const LIFECYCLE: &str = r#"    override fun onNewIntent(intent: android.content.Intent) {
        mobileLinks?.receive(intent)
        super.onNewIntent(intent)
    }
    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        mobileLinks?.close()
        mobileLinks = null
        mobileVault?.close()
        mobileVault = null
        super.cleanUpFlutterEngine(flutterEngine)
    }
}
"#;

pub(super) fn activities(dir: &Path, eligible: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            activities(&entry.path(), eligible)?;
        } else if kind.is_file() && entry.file_name() == "MainActivity.kt" {
            eligible.push(entry.path());
        }
    }
    Ok(())
}

fn activity(source: &str, domain: &str) -> Result<String> {
    let source = source.replace("\r\n", "\n");
    if source.contains("MobileAppLinks") {
        return Err("Identity bridge already installed; review existing host".into());
    }
    if source.matches(ANCHOR).count() != 1
        || source.matches(START).count() != 1
        || source.contains("override fun onNewIntent(")
        || source.contains("override fun cleanUpFlutterEngine(")
    {
        return Err("Install media provider first; unexpected activity template".into());
    }
    let code = source
        .trim_end()
        .strip_suffix('}')
        .ok_or("Unexpected MainActivity body")?;
    let init = format!("{START}\n        mobileLinks = org.openvietgis.secure.MobileAppLinks(this, flutterEngine.dartExecutor.binaryMessenger, \"{domain}\")\n        mobileVault = org.openvietgis.secure.MobileCredentialVault(this, flutterEngine.dartExecutor.binaryMessenger)");
    Ok(code
        .replace(ANCHOR, &format!("{MEMBERS}{ANCHOR}"))
        .replace(START, &init)
        + LIFECYCLE)
}

fn manifest(source: &str, domain: &str) -> Result<String> {
    let doc = roxmltree::Document::parse(source)?;
    let root = doc.root_element();
    let app = root
        .children()
        .find(|n| n.has_tag_name("application"))
        .ok_or("application missing")?;
    let mut activities = app.children().filter(|n| {
        n.has_tag_name("activity")
            && n.attribute((NS, "name"))
                .is_some_and(|name| name.ends_with("MainActivity"))
    });
    let main = activities
        .next()
        .ok_or("Unexpected MainActivity declaration")?;
    if activities.next().is_some() {
        return Err("Unexpected MainActivity declaration".into());
    }
    if main
        .children()
        .any(|n| n.has_tag_name("intent-filter") && n.attribute((NS, "autoVerify")) == Some("true"))
    {
        return Err("Existing verified association requires review".into());
    }
    if !matches!(
        main.attribute((NS, "launchMode")),
        Some("singleTop" | "singleTask")
    ) {
        return Err("Expected singleTop or singleTask activity".into());
    }
    let prefix = main.lookup_prefix(NS).ok_or("Android namespace missing")?;
    let mut updates = Vec::new();
    for node in main.children().filter(|n| {
        n.has_tag_name("meta-data")
            && n.attribute((NS, "name")) == Some("flutter_deeplinking_enabled")
    }) {
        if let Some(value) = node.attribute_node((NS, "value")) {
            updates.push((value.range_value(), "false".to_string()));
        } else {
            let insert = node.range().start + "<meta-data".len();
            let p = node.lookup_prefix(NS).ok_or("Android namespace missing")?;
            updates.push((insert..insert, format!(" {p}:value=\"false\"")));
        }
    }
    let mut add = String::new();
    if updates.is_empty() {
        add.push_str(&format!(
            r#"<meta-data {prefix}:name="flutter_deeplinking_enabled" {prefix}:value="false"/>"#
        ));
    }
    add.push_str(&format!(r#"<intent-filter {prefix}:autoVerify="true"><action {prefix}:name="android.intent.action.VIEW"/><category {prefix}:name="android.intent.category.DEFAULT"/><category {prefix}:name="android.intent.category.BROWSABLE"/><data {prefix}:scheme="https" {prefix}:host="{domain}" {prefix}:path="/mobile/callback"/></intent-filter>"#));
    let range = main.range();
    if source[range.clone()].ends_with("/>") {
        updates.push((range.end - 2..range.end, format!(">{add}</activity>")));
    } else {
        let end = range.start + source[range].rfind("</").ok_or("Unclosed activity")?;
        updates.push((end..end, add));
    }
    let mut out = source.to_string();
    for (range, replacement) in updates.into_iter().rev() {
        out.replace_range(range, &replacement);
    }
    Ok(out)
}

pub(super) fn install(host: &Path, domain: &str) -> Result<()> {
    if !valid_link_domain(domain) {
        return Err("Expected reviewed HTTPS DNS host".into());
    }
    let main = host.join("android/app/src/main");
    let kotlin = main.join("kotlin");
    let mut found = Vec::new();
    activities(&kotlin, &mut found)?;
    let [path] = found.as_slice() else {
        return Err("Expected generated Android host".into());
    };
    let source = activity(&fs::read_to_string(path)?, domain)?;
    let xml = main.join("AndroidManifest.xml");
    let original = fs::read_to_string(&xml)?;
    let configured = manifest(&original, domain)?;
    let secure = kotlin.join("org/openvietgis/secure");
    for (name, content) in [
        (
            "MobileAppLinks.kt",
            include_bytes!("../../native/identity/MobileAppLinks.kt").as_slice(),
        ),
        (
            "MobileCredentialVault.kt",
            include_bytes!("../../native/identity/MobileCredentialVault.kt").as_slice(),
        ),
    ] {
        replace(&secure.join(name), content)?;
    }
    replace(&xml, configured.as_bytes())?;
    if let Err(error) = replace(path, source.as_bytes()) {
        replace(&xml, original.as_bytes())?;
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_metadata_and_install_one_callback_under_the_selected_activity() {
        let source = format!(
            r#"<manifest xmlns:a="{NS}"><application>
          <activity a:name=".OtherActivity"/>
          <activity a:name=".MainActivity" a:launchMode="singleTask">
            <meta-data a:name="custom" a:value="unchanged"/>
            <meta-data a:name="flutter_deeplinking_enabled" a:value="true"/>
            <meta-data a:name="flutter_deeplinking_enabled"/>
          </activity></application></manifest>"#
        );
        let configured = manifest(&source, "survey.example.vn").unwrap();
        let doc = roxmltree::Document::parse(&configured).unwrap();
        let links: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("data"))
            .collect();
        assert_eq!(links.len(), 1);
        let link = links[0];
        assert_eq!(link.attribute((NS, "host")), Some("survey.example.vn"));
        assert_eq!(link.attribute((NS, "path")), Some("/mobile/callback"));
        assert_eq!(link.attribute((NS, "scheme")), Some("https"));
        let filter = link.parent_element().unwrap();
        assert_eq!(filter.attribute((NS, "autoVerify")), Some("true"));
        assert_eq!(
            filter.parent_element().unwrap().attribute((NS, "name")),
            Some(".MainActivity")
        );
        let meta: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("meta-data"))
            .map(|n| n.attribute((NS, "value")))
            .collect();
        assert_eq!(meta, [Some("unchanged"), Some("false"), Some("false")]);
        assert!(manifest(&configured, "other.example.vn").is_err());
        assert!(manifest(
            &source.replace("singleTask", "standard"),
            "survey.example.vn"
        )
        .is_err());
    }
}
