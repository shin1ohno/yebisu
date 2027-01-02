#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation

/// Opens what a hub sealed to this device, so that Apple relays only
/// ciphertext: `one-time point (65) || nonce (12) || ciphertext || tag (16)`,
/// AES-256-GCM under `HKDF-SHA256(salt: point || device, ikm: ECDH, info)`, with
/// `info` as the associated data (docs/bell-contract.md, "Sealing").
public enum Seal {
    /// Names what was sealed, so an alert cannot pass for the state of a Live
    /// Activity or the other way round.
    public enum Purpose: String, Sendable {
        case alert = "yebisu-bell-alert-v1"
        case activity = "yebisu-bell-activity-v1"
    }

    /// Apple delivers at most 4,096 bytes; nothing longer is worth decoding.
    static let maxText = 4_096
    private static let pointLength = 65
    private static let nonceLength = 12
    private static let tagLength = 16

    /// The plaintext of `sealed`. The key may live in the Secure Enclave, so the
    /// caller performs the key agreement.
    public static func open(_ sealed: String, purpose: Purpose, with key: some SealKey) throws -> Data {
        guard sealed.utf8.count <= maxText else { throw BellError.size("sealed") }
        guard let bytes = Base64URL.decode(sealed) else { throw BellError.encoding("sealed") }
        guard bytes.count >= pointLength + nonceLength + tagLength,
              let sender = try? P256.KeyAgreement.PublicKey(x963Representation: bytes.prefix(pointLength))
        else { throw BellError.open }
        let info = Data(purpose.rawValue.utf8)
        let body = bytes.dropFirst(pointLength + nonceLength)
        do {
            let secret = try key.sharedSecret(with: sender).hkdfDerivedSymmetricKey(
                using: SHA256.self,
                salt: bytes.prefix(pointLength) + key.publicKey.x963Representation,
                sharedInfo: info,
                outputByteCount: 32
            )
            let box = try AES.GCM.SealedBox(
                nonce: AES.GCM.Nonce(data: bytes.dropFirst(pointLength).prefix(nonceLength)),
                ciphertext: body.dropLast(tagLength),
                tag: body.suffix(tagLength)
            )
            return try AES.GCM.open(box, using: secret, authenticating: info)
        } catch {
            throw BellError.open
        }
    }
}

/// This device's sealing key for one hub. Each hub is given a key of its own at
/// pairing, so the key that opens a push also says which hub sent it.
public protocol SealKey: Sendable {
    var hub: HostId { get }
    var publicKey: P256.KeyAgreement.PublicKey { get }
    func sharedSecret(with sender: P256.KeyAgreement.PublicKey) throws -> SharedSecret
}

/// A key that lies in memory: for tests and for the Simulator, which has no
/// Secure Enclave.
public struct SoftwareSealKey: SealKey {
    public let hub: HostId
    private let key: P256.KeyAgreement.PrivateKey

    public init(hub: HostId, key: P256.KeyAgreement.PrivateKey) {
        self.hub = hub
        self.key = key
    }

    public var publicKey: P256.KeyAgreement.PublicKey { key.publicKey }

    public func sharedSecret(with sender: P256.KeyAgreement.PublicKey) throws -> SharedSecret {
        try key.sharedSecretFromKeyAgreement(with: sender)
    }
}
