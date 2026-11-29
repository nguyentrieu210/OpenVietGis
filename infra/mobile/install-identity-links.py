"""Opt-in generated Android app-link host. Requires an independently provisioned
Digital Asset Links association for the exact release signer and package.
Never generates a fictitious signing fingerprint or enables login by default.
"""
import re
import shutil
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

repo, host = map(lambda s: Path(s).resolve(), sys.argv[1:3])
domain = sys.argv[3]
if not re.fullmatch(r"[a-z0-9](?:[a-z0-9.-]*[a-z0-9])?", domain) or "." not in domain or len(domain) > 253 or any(not re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", p) for p in domain.split(".")):
    raise SystemExit("Expected reviewed HTTPS DNS host")
src = host / "android/app/src/main/kotlin"
activities = list(src.rglob("MainActivity.kt"))
if len(activities) != 1:
    raise SystemExit("Expected generated Android host")
activity = activities[0]
s = activity.read_text()
if "MobileAppLinks" in s:
    raise SystemExit("Identity bridge already installed; review existing host")
anchor = "    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {"
start = "        super.configureFlutterEngine(flutterEngine)"
if s.count(anchor) != 1 or s.count(start) != 1:
    raise SystemExit("Install media provider first; unexpected activity template")
manifest = host / "android/app/src/main/AndroidManifest.xml"
ns = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ns)
attr = lambda k: "{" + ns + "}" + k
tree = ET.parse(manifest)
app = tree.getroot().find("application")
main = [a for a in app.findall("activity") if a.get(attr("name"), "").endswith("MainActivity")] if app is not None else []
if len(main) != 1:
    raise SystemExit("Unexpected MainActivity declaration")
main = main[0]
if any(f.get(attr("autoVerify")) == "true" for f in main.findall("intent-filter")):
    raise SystemExit("Existing verified association requires review")
if main.get(attr("launchMode")) not in ("singleTop", "singleTask"):
    raise SystemExit("Expected singleTop or singleTask activity")
# Disable Flutter's generic router handling; the dedicated native bridge owns callbacks.
existing = [m for m in main.findall("meta-data") if m.get(attr("name")) == "flutter_deeplinking_enabled"]
if existing:
    for m in existing:
        m.set(attr("value"), "false")
else:
    ET.SubElement(main, "meta-data", {attr("name"): "flutter_deeplinking_enabled", attr("value"): "false"})
f = ET.SubElement(main, "intent-filter", {attr("autoVerify"): "true"})
ET.SubElement(f, "action", {attr("name"): "android.intent.action.VIEW"})
for name in ("DEFAULT", "BROWSABLE"):
    ET.SubElement(f, "category", {attr("name"): "android.intent.category." + name})
ET.SubElement(f, "data", {attr("scheme"): "https", attr("host"): domain, attr("path"): "/mobile/callback"})
s = s.replace(anchor, '    private var mobileLinks: org.openvietgis.secure.MobileAppLinks? = null\n    private var mobileVault: org.openvietgis.secure.MobileCredentialVault? = null\n' + anchor)
s = s.replace(start, start + '\n        mobileLinks = org.openvietgis.secure.MobileAppLinks(this, flutterEngine.dartExecutor.binaryMessenger, "' + domain + '")\n        mobileVault = org.openvietgis.secure.MobileCredentialVault(this, flutterEngine.dartExecutor.binaryMessenger)')
s = s.rstrip()
if not s.endswith("}"):
    raise SystemExit("Unexpected MainActivity body")
s = s[:-1] + """    override fun onNewIntent(intent: android.content.Intent) {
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
"""
dst = src / "org/openvietgis/secure/MobileAppLinks.kt"
dst.parent.mkdir(parents=True, exist_ok=True)
shutil.copyfile(repo / "infra/mobile/native/identity/MobileAppLinks.kt", dst)
shutil.copyfile(repo / "infra/mobile/native/identity/MobileCredentialVault.kt", dst.parent / "MobileCredentialVault.kt")
activity.write_text(s)
tree.write(manifest, encoding="utf-8", xml_declaration=True)
