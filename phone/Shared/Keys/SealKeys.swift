import BellKit
import CryptoKit
import Foundation

/// The sealing key of one pairing, ready to open pushes and activity states.
struct StoredSealKey: SealKey {
    let hub: HostId
    private let key: OpeningKey

    init(hub: HostId, key: OpeningKey) {
        self.hub = hub
        self.key = key
    }

    var publicKey: P256.KeyAgreement.PublicKey { key.publicKey }

    func sharedSecret(with sender: P256.KeyAgreement.PublicKey) throws -> SharedSecret {
        try key.sharedSecret(with: sender)
    }
}

/// Keeps the sealing keys twice: in the keychain, and as a file in the App Group.
///
/// The process that draws a Live Activity on a locked phone cannot use the
/// keychain (`errSecNotAvailable`), but it can read the file. The file is no
/// readable key: on a device it holds a handle that only this Secure Enclave can
/// use. Opening on a locked phone this way was shown by the fork's project after
/// the pinned revision.
///
/// One item per hub and device number, so that a new pairing never overwrites the
/// key of the one that is still valid.
enum SealKeys {
    private static let store = KeychainStore.sealing

    private struct Name: Hashable {
        private static let prefix = "seal"
        let hub: HostId
        let device: DeviceId

        /// `seal.HUB.DEVICE`, for the keychain and for the file alike.
        var text: String { "\(Self.prefix).\(hub.hex).\(device.hex)" }

        init(hub: HostId, device: DeviceId) {
            self.hub = hub
            self.device = device
        }

        init?(_ text: String) {
            let fields = text.split(separator: ".").map(String.init)
            guard fields.count == 3, fields[0] == Self.prefix, let hub = try? HostId(hex: fields[1]),
                  let device = try? DeviceId(hex: fields[2])
            else { return nil }
            self.init(hub: hub, device: device)
        }
    }

    /// Every key that can be used now. One that cannot is left out: a broken
    /// pairing must not silence the others. Empty before the first unlock.
    static func all() -> [any SealKey] {
        var found: [Name: Data] = [:]
        for name in files() {
            found[name] = try? Data(contentsOf: file(name))
        }
        // The keychain is the first copy, wherever it can be read.
        for account in (try? store.accounts()) ?? [] {
            guard let name = Name(account), let stored = try? store.read(account) else { continue }
            found[name] = stored
        }
        return found.compactMap { name, stored in
            (try? OpeningKey(stored: stored)).map { StoredSealKey(hub: name.hub, key: $0) }
        }
    }

    static func save(_ key: OpeningKey, hub: HostId, device: DeviceId) throws {
        let name = Name(hub: hub, device: device)
        // The old file goes first, so the two copies never hold different keys.
        try? FileManager.default.removeItem(at: file(name))
        try store.write(key.stored, as: name.text, access: .afterFirstUnlock)
        try mirror(key.stored, name)
    }

    /// Writes files that are missing, for example after the app was installed
    /// again. The app calls it at launch.
    static func mirror() {
        for account in (try? store.accounts()) ?? [] {
            guard let name = Name(account), let stored = try? store.read(account) else { continue }
            if (try? Data(contentsOf: file(name))) != stored { try? mirror(stored, name) }
        }
    }

    /// Removes the keys of every pairing but this one; of all when `nil`.
    static func keep(only device: DeviceId?) {
        for name in files() where name.device != device {
            try? FileManager.default.removeItem(at: file(name))
        }
        for account in (try? store.accounts()) ?? [] {
            if let name = Name(account), name.device != device { store.remove(account) }
        }
    }

    private static func mirror(_ stored: Data, _ name: Name) throws {
        try stored.write(to: file(name), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    private static func folder() throws -> URL {
        let folder = try AppGroup.folder().appending(path: "keys", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    private static func file(_ name: Name) throws -> URL { try folder().appending(path: name.text) }

    private static func files() -> [Name] {
        guard let folder = try? folder(), let names = try? FileManager.default.contentsOfDirectory(atPath: folder.path)
        else { return [] }
        return names.compactMap { Name($0) }
    }
}
