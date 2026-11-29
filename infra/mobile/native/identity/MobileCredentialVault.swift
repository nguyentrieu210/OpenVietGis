import Flutter
import Security
import Foundation

/// Refresh-only Keychain vault. No synchronizable or migratable credential.
final class OVGMobileCredentialVault {
    private let channel: FlutterMethodChannel
    private let service = "org.openvietgis.mobile.refresh.v1"
    init(messenger: FlutterBinaryMessenger) {
        channel = FlutterMethodChannel(name: "org.openvietgis/mobile_identity_vault", binaryMessenger: messenger)
        channel.setMethodCallHandler { [weak self] call, result in
            guard let self = self else { result(FlutterMethodNotImplemented); return }
            guard let args = call.arguments as? [String: Any],
                  let scope = args["scope"] as? String,
                  self.matches(scope, "^[a-f0-9]{64}$") else {
                result(FlutterError(code: "INVALID_SCOPE", message: "Invalid vault scope", details: nil)); return
            }
            do {
                switch call.method {
                case "save":
                    guard let refresh = args["refresh"] as? String,
                          self.matches(refresh, "^ovg_mr_[A-Za-z0-9_-]{43}$") else { throw VaultError.unavailable }
                    try self.save(scope, refresh); result(nil)
                case "take": result(try self.take(scope))
                case "delete": try self.delete(scope); result(nil)
                default: result(FlutterMethodNotImplemented)
                }
            } catch {
                result(FlutterError(code: "VAULT_UNAVAILABLE", message: "Secure credential storage unavailable", details: nil))
            }
        }
    }
    private enum VaultError: Error { case unavailable }
    private func matches(_ value: String, _ pattern: String) -> Bool {
        value.range(of: pattern, options: .regularExpression) != nil
    }
    private func query(_ scope: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: scope,
         kSecAttrSynchronizable as String: false]
    }
    private func save(_ scope: String, _ refresh: String) throws {
        let q = query(scope)
        let attributes: [String: Any] = [
            kSecValueData as String: Data(refresh.utf8),
            kSecAttrAccessible as String: kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly
        ]
        let status = SecItemUpdate(q as CFDictionary, attributes as CFDictionary)
        if status == errSecSuccess { return }
        guard status == errSecItemNotFound else { throw VaultError.unavailable }
        var entry = q
        attributes.forEach { entry[$0.key] = $0.value }
        guard SecItemAdd(entry as CFDictionary, nil) == errSecSuccess else { throw VaultError.unavailable }
    }
    private func delete(_ scope: String) throws {
        let status = SecItemDelete(query(scope) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw VaultError.unavailable }
    }
    private func take(_ scope: String) throws -> String? {
        var q = query(scope)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var value: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &value)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = value as? Data,
              data.count == 50, let refresh = String(data: data, encoding: .ascii),
              matches(refresh, "^ovg_mr_[A-Za-z0-9_-]{43}$") else { throw VaultError.unavailable }
        // Remove before returning so uncertain refresh cannot replay this token.
        try delete(scope)
        return refresh
    }
    deinit { channel.setMethodCallHandler(nil) }
}
