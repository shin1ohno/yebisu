import Foundation
import Security

/// Generic passwords in the App Group's keychain group, never synced and never
/// restored to another device.
struct KeychainStore: Sendable {
    /// Keys that open pushes. The extension lists them on a locked phone, so
    /// nothing may lie here that a locked phone cannot read: one such item could
    /// spoil the whole list.
    static let sealing = Self(service: "com.shin1ohno.yebisu.phone.seal")
    /// Keys that sign. Always read by name.
    static let signing = Self(service: "com.shin1ohno.yebisu.phone.sign")

    enum Access {
        /// Also while the device is locked, once it was unlocked after a restart:
        /// for what a push or a press on a notice needs.
        case afterFirstUnlock
        /// For what only a person in front of the open app may use.
        case whenUnlocked

        var attribute: CFString {
            switch self {
            case .afterFirstUnlock: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            case .whenUnlocked: kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            }
        }
    }

    struct Failure: Error {
        /// `errSecInteractionNotAllowed` before the first unlock, and
        /// `errSecNotAvailable` in the process that draws a Live Activity.
        let status: OSStatus
    }

    private let service: String

    private func query(_ account: String? = nil) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
        ]
        if let account { query[kSecAttrAccount as String] = account }
        if let group = AppGroup.keychainGroup { query[kSecAttrAccessGroup as String] = group }
        return query
    }

    /// `nil` when there is no such item. An item that cannot be read now throws,
    /// so nobody takes a locked device for an empty one.
    func read(_ account: String) throws(Failure) -> Data? {
        var query = query(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        switch status {
        case errSecSuccess: return result as? Data
        case errSecItemNotFound: return nil
        default: throw Failure(status: status)
        }
    }

    func write(_ data: Data, as account: String, access: Access) throws(Failure) {
        let attributes: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: access.attribute,
        ]
        var status = SecItemUpdate(query(account) as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query(account).merging(attributes) { $1 } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Failure(status: status) }
    }

    func remove(_ account: String) {
        SecItemDelete(query(account) as CFDictionary)
    }

    /// The names of all items, without their content.
    func accounts() throws(Failure) -> [String] {
        var query = query()
        query[kSecReturnAttributes as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitAll
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        guard status != errSecItemNotFound else { return [] }
        guard status == errSecSuccess else { throw Failure(status: status) }
        return (result as? [[String: Any]] ?? []).compactMap { $0[kSecAttrAccount as String] as? String }
    }
}
