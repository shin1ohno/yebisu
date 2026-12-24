import CryptoKit
import Foundation
import LocalAuthentication
import Security

/// One private key of this device: in the Secure Enclave, or in memory in the
/// Simulator, which has none. A device never falls back to a software key.
///
/// What is stored is a byte for the kind and then CryptoKit's own form. For a
/// Secure Enclave key that is a handle only this device can use.
enum DeviceKey {
    enum Use {
        /// Signs in the background too, for a press on a notice of a locked phone.
        case everyday
        /// The system asks for Face ID, Touch ID or the code at every use.
        case presence
    }

    enum Failure: Error {
        case accessControl
        case damaged
    }

    /// The rule the Secure Enclave enforces for a key.
    static func access(_ use: Use) throws -> SecAccessControl {
        let (accessible, flags): (CFString, SecAccessControlCreateFlags) = switch use {
        case .everyday: (kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, .privateKeyUsage)
        case .presence: (kSecAttrAccessibleWhenUnlockedThisDeviceOnly, [.privateKeyUsage, .userPresence])
        }
        guard let access = SecAccessControlCreateWithFlags(nil, accessible, flags, nil) else { throw Failure.accessControl }
        return access
    }

    fileprivate static let software: UInt8 = 0
    fileprivate static let enclave: UInt8 = 1

    /// The two parts of a stored key.
    fileprivate static func split(_ stored: Data) throws -> (kind: UInt8, key: Data) {
        guard let kind = stored.first, stored.count > 1 else { throw Failure.damaged }
        return (kind, Data(stored.dropFirst()))
    }
}

/// A key that signs.
enum SigningKey: Sendable {
    case enclave(SecureEnclave.P256.Signing.PrivateKey)
    case software(P256.Signing.PrivateKey)

    init(new use: DeviceKey.Use) throws {
        #if targetEnvironment(simulator)
        self = .software(P256.Signing.PrivateKey())
        #else
        self = .enclave(try SecureEnclave.P256.Signing.PrivateKey(accessControl: DeviceKey.access(use)))
        #endif
    }

    /// `context` has already asked the person, for a key that needs presence.
    init(stored: Data, context: LAContext? = nil) throws {
        let (kind, key) = try DeviceKey.split(stored)
        switch kind {
        case DeviceKey.enclave:
            self = .enclave(try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: key, authenticationContext: context))
        #if targetEnvironment(simulator)
        case DeviceKey.software:
            self = .software(try P256.Signing.PrivateKey(rawRepresentation: key))
        #endif
        default: throw DeviceKey.Failure.damaged
        }
    }

    var stored: Data {
        switch self {
        case let .enclave(key): Data([DeviceKey.enclave]) + key.dataRepresentation
        case let .software(key): Data([DeviceKey.software]) + key.rawRepresentation
        }
    }

    var publicKey: P256.Signing.PublicKey {
        switch self {
        case let .enclave(key): key.publicKey
        case let .software(key): key.publicKey
        }
    }

    /// ECDSA P-256 with SHA-256: 64 bytes `r || s`.
    func signature(for message: Data) throws -> Data {
        switch self {
        case let .enclave(key): try key.signature(for: message).rawRepresentation
        case let .software(key): try key.signature(for: message).rawRepresentation
        }
    }
}

/// A key that opens what a hub sealed.
enum OpeningKey: Sendable {
    case enclave(SecureEnclave.P256.KeyAgreement.PrivateKey)
    case software(P256.KeyAgreement.PrivateKey)

    init() throws {
        #if targetEnvironment(simulator)
        self = .software(P256.KeyAgreement.PrivateKey())
        #else
        self = .enclave(try SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: DeviceKey.access(.everyday)))
        #endif
    }

    init(stored: Data) throws {
        let (kind, key) = try DeviceKey.split(stored)
        switch kind {
        case DeviceKey.enclave: self = .enclave(try SecureEnclave.P256.KeyAgreement.PrivateKey(dataRepresentation: key))
        #if targetEnvironment(simulator)
        case DeviceKey.software: self = .software(try P256.KeyAgreement.PrivateKey(rawRepresentation: key))
        #endif
        default: throw DeviceKey.Failure.damaged
        }
    }

    var stored: Data {
        switch self {
        case let .enclave(key): Data([DeviceKey.enclave]) + key.dataRepresentation
        case let .software(key): Data([DeviceKey.software]) + key.rawRepresentation
        }
    }

    var publicKey: P256.KeyAgreement.PublicKey {
        switch self {
        case let .enclave(key): key.publicKey
        case let .software(key): key.publicKey
        }
    }

    func sharedSecret(with sender: P256.KeyAgreement.PublicKey) throws -> SharedSecret {
        switch self {
        case let .enclave(key): try key.sharedSecretFromKeyAgreement(with: sender)
        case let .software(key): try key.sharedSecretFromKeyAgreement(with: sender)
        }
    }
}
