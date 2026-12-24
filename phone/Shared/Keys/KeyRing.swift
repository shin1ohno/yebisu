import BellKit
import CryptoKit
import Foundation
import LocalAuthentication

/// The private keys of a device that is about to be paired. They become the keys
/// of a pairing with `KeyRing.save`, and vanish when pairing fails.
struct NewKeys: Sendable {
    let everyday: SigningKey
    /// A watch has none.
    let presence: SigningKey?
    let seal: OpeningKey

    func announced(name: String, kind: DeviceKind) throws -> DeviceKeys {
        try DeviceKeys(
            name: name, kind: kind, everyday: everyday.publicKey, presence: presence?.publicKey, seal: seal.publicKey
        )
    }
}

/// The keys of this device by pairing. Every pairing has keys of its own, stored
/// under the number the hub gave to this device.
enum KeyRing {
    private static let store = KeychainStore.signing

    enum Failure: Error {
        /// Without a code there is nothing that could prove a person's presence.
        case noPasscode
    }

    private enum Account {
        static func everyday(_ device: DeviceId) -> String { "everyday.\(device.hex)" }
        static func presence(_ device: DeviceId) -> String { "presence.\(device.hex)" }
    }

    static func make() throws -> NewKeys {
        #if os(watchOS)
        return NewKeys(everyday: try SigningKey(new: .everyday), presence: nil, seal: try OpeningKey())
        #else
        #if !targetEnvironment(simulator)
        var problem: NSError?
        if !LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: &problem),
           problem?.code == LAError.Code.passcodeNotSet.rawValue {
            throw Failure.noPasscode
        }
        #endif
        return NewKeys(
            everyday: try SigningKey(new: .everyday), presence: try SigningKey(new: .presence), seal: try OpeningKey()
        )
        #endif
    }

    /// Stores the keys. Call it before the pairing itself is stored: the pairing
    /// names the device, and only then do these keys count.
    static func save(_ keys: NewKeys, hub: HostId, device: DeviceId) throws {
        try store.write(keys.everyday.stored, as: Account.everyday(device), access: .afterFirstUnlock)
        if let presence = keys.presence {
            try store.write(presence.stored, as: Account.presence(device), access: .whenUnlocked)
        }
        try SealKeys.save(keys.seal, hub: hub, device: device)
    }

    /// Removes the keys of earlier pairings; of all when `nil`.
    static func keep(only device: DeviceId?) {
        let kept = device.map { [Account.everyday($0), Account.presence($0)] } ?? []
        for account in (try? store.accounts()) ?? [] where !kept.contains(account) { store.remove(account) }
        SealKeys.keep(only: device)
    }

    /// Whether the keys of this pairing exist. A backup that was restored on
    /// another device brings files, but never keys. Throws when the keychain
    /// cannot be read now.
    static func hasKeys(for device: DeviceId) throws -> Bool {
        try store.read(Account.everyday(device)) != nil
    }

    fileprivate static func everyday(_ device: DeviceId) throws -> SigningKey {
        guard let stored = try store.read(Account.everyday(device)) else { throw SigningFailure.keyUnavailable }
        return try SigningKey(stored: stored)
    }

    fileprivate static func presence(_ device: DeviceId, asked context: LAContext) throws -> SigningKey {
        guard let stored = try store.read(Account.presence(device)) else { throw SigningFailure.keyUnavailable }
        return try SigningKey(stored: stored, context: context)
    }
}

/// Signs with the keys of one pairing. It reads them at every use, so it works
/// again by itself after the first unlock.
struct DeviceSigner: AnswerSigner {
    let device: DeviceId

    var hasPresenceKey: Bool {
        #if os(watchOS)
        false
        #else
        true
        #endif
    }

    func sign(_ message: Data, level: TrustLevel) async throws -> Data {
        guard level == .presence else { return try KeyRing.everyday(device).signature(for: message) }
        #if os(watchOS)
        throw SigningFailure.needsApp
        #else
        // A new context for every answer: an earlier Face ID must not count.
        let context = LAContext()
        try await Self.ask(context)
        return try KeyRing.presence(device, asked: context).signature(for: message)
        #endif
    }

    #if !os(watchOS)
    /// Asks the person before the key is used. The key itself would ask too, but
    /// it would block a thread for as long as the person thinks.
    private static func ask(_ context: LAContext) async throws {
        let reason = KeyStrings.presenceReason
        context.localizedReason = reason
        do {
            #if targetEnvironment(simulator)
            let passed = try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            #else
            let passed = try await context.evaluateAccessControl(
                try DeviceKey.access(.presence), operation: .useKeySign, localizedReason: reason
            )
            #endif
            guard passed else { throw SigningFailure.declined }
        } catch let error as LAError {
            switch error.code {
            case .userCancel, .appCancel, .systemCancel, .userFallback, .authenticationFailed:
                throw SigningFailure.declined
            #if targetEnvironment(simulator)
            case .passcodeNotSet: return
            #endif
            default: throw SigningFailure.keyUnavailable
            }
        }
    }
    #endif
}

/// The words of the system's own Face ID and code dialogs.
enum KeyStrings {
    static let presenceReason = "この操作には本人確認が必要です。"
}
