"""Opt-in legacy Flutter AppDelegate bridge. Requires reviewed signing and an
existing associated-domains entitlement selected for the Runner target.
Scene-based templates require a separately reviewed integration.
"""
import plistlib
import re
import sys
from pathlib import Path

repo, host = map(lambda p: Path(p).resolve(), sys.argv[1:3])
domain = sys.argv[3]
entitlements = Path(sys.argv[4]).resolve()
if len(domain) > 253 or "." not in domain or any(not re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", p) for p in domain.split(".")):
    raise SystemExit("Expected reviewed DNS host")
runner = host / "ios/Runner"
if not entitlements.is_relative_to(runner):
    raise SystemExit("Use Runner's reviewed entitlements file")
data = plistlib.loads(entitlements.read_bytes())
if "applinks:" + domain not in data.get("com.apple.developer.associated-domains", []):
    raise SystemExit("Associated domain not configured")
project = (host / "ios/Runner.xcodeproj/project.pbxproj").read_text()
relative = entitlements.relative_to(host / "ios").as_posix()
if not re.search(r'CODE_SIGN_ENTITLEMENTS\s*=\s*"?'+re.escape(relative)+r'"?\s*;', project):
    raise SystemExit("Entitlements not selected for Runner signing; review Xcode configuration")
plist = runner / "Info.plist"
info = plistlib.loads(plist.read_bytes())
if "UIApplicationSceneManifest" in info:
    raise SystemExit("Scene-based Universal Links integration requires review")
delegate = runner / "AppDelegate.swift"
s = delegate.read_text()
anchor = "return super.application(application, didFinishLaunchingWithOptions: launchOptions)"
if s.count(anchor) != 1 or "OVGMobileUniversalLinks" in s or "OVGMediaIO.install()" not in s:
    raise SystemExit("Install media provider first; AppDelegate template changed")
match = re.search(r"class AppDelegate\s*:\s*FlutterAppDelegate\s*\{", s)
if not match:
    raise SystemExit("Expected FlutterAppDelegate")
s = s[:match.end()] + "\n  private var mobileLinks: OVGMobileUniversalLinks?\n  private var mobileVault: OVGMobileCredentialVault?\n" + s[match.end():]
s = s.replace(anchor, """if let controller = window?.rootViewController as? FlutterViewController {
      mobileLinks = OVGMobileUniversalLinks(messenger: controller.binaryMessenger, host: "%s")
      mobileVault = OVGMobileCredentialVault(messenger: controller.binaryMessenger)
    }
    """ % domain + anchor, 1)
# Insert the override inside the AppDelegate class, before the startup method.
method = re.search(r"(?m)^\s*override func application\(", s)
if not method or "continue userActivity:" in s:
    raise SystemExit("Unexpected existing Universal Links handler")
s = s[:method.start()] + """
  override func application(_ application: UIApplication, continue userActivity: NSUserActivity,
      restorationHandler: @escaping ([UIUserActivityRestoring]?) -> Void) -> Bool {
    if mobileLinks?.receive(userActivity) == true { return true }
    return super.application(application, continue: userActivity, restorationHandler: restorationHandler)
  }
""" + s[method.start():]
s += "\n" + (repo / "infra/mobile/native/identity/MobileUniversalLinks.swift").read_text()
s += "\n" + (repo / "infra/mobile/native/identity/MobileCredentialVault.swift").read_text()
info["FlutterDeepLinkingEnabled"] = False
delegate.write_text(s)
plist.write_bytes(plistlib.dumps(info))
