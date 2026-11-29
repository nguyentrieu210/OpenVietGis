import UIKit
import Flutter

/// Candidate host. Reviewed build configuration is not evidence of successful AASA
/// association: only the OS-delivered browsing-web activity is accepted.
final class OVGMobileUniversalLinks {
    private let host: String
    private let channel: FlutterMethodChannel
    private var pending: String?
    private var deadline: TimeInterval?
    init(messenger: FlutterBinaryMessenger, host: String) {
        self.host = host
        self.channel = FlutterMethodChannel(name: "org.openvietgis/mobile_identity_links", binaryMessenger: messenger)
        channel.setMethodCallHandler { [weak self] call, result in
            guard let self = self else { result(FlutterMethodNotImplemented); return }
            switch call.method {
            case "configuredOrigin":
                result("https://\(self.host)")
            case "verifiedOrigin":
                // iOS provides no public equivalent of Android's domain verification status.
                result(nil)
            case "openAuthorization":
                guard self.deadline == nil,
                      let args = call.arguments as? [String: Any],
                      let raw = args["url"] as? String, raw.utf8.count <= 8192,
                      let u = URL(string: raw), self.valid(u, path: "/mobile/authorize"),
                      let parts = URLComponents(url: u, resolvingAgainstBaseURL: false),
                      parts.fragment == nil, parts.query != nil else {
                    result(FlutterError(code: "LINK_UNAVAILABLE", message: "Reviewed associated domain required", details: nil)); return
                }
                self.pending = nil
                self.deadline = ProcessInfo.processInfo.systemUptime + 300
                UIApplication.shared.open(u, options: [:]) { ok in
                    if !ok { self.cancel() }
                    result(ok)
                }
            case "takeCallback":
                let value = self.live ? self.pending : nil
                if value != nil || !self.live { self.cancel() }
                result(value)
            case "cancel": self.cancel(); result(nil)
            default: result(FlutterMethodNotImplemented)
            }
        }
    }
    private var live: Bool {
        guard let d = deadline else { return false }
        return ProcessInfo.processInfo.systemUptime <= d
    }
    private func valid(_ url: URL, path: String) -> Bool {
        guard let p = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return false }
        return p.scheme == "https" && p.host == host && p.port == nil && p.user == nil &&
            p.password == nil && p.percentEncodedPath == path
    }
    func receive(_ activity: NSUserActivity) -> Bool {
        guard activity.activityType == NSUserActivityTypeBrowsingWeb, let u = activity.webpageURL,
              valid(u, path: "/mobile/callback") else { return false }
        defer { activity.webpageURL = nil }
        guard live, pending == nil,
              let p = URLComponents(url: u, resolvingAgainstBaseURL: false), p.query == nil,
              let fragment = p.fragment, !fragment.isEmpty, u.absoluteString.utf8.count <= 8192 else { return true }
        pending = u.absoluteString
        return true
    }
    func cancel() { pending = nil; deadline = nil }
    deinit { channel.setMethodCallHandler(nil) }
}
