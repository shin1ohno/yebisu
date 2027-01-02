#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation

/// Who asks the iPhone for the open questions. A watch that the owner removed at the
/// hub stays connected to its iPhone, so that alone gives it no right to read.
///
/// The signature is of the watch's everyday key. Nobody but the watch can send these
/// messages, and a repeated one brings the questions to the same watch, so its age is
/// limited and nothing else.
public struct WatchProof: Codable, Hashable, Sendable {
    /// The clock of a watch follows its iPhone.
    static let freshMs: UInt64 = 120_000

    public let device: DeviceId
    public let sentMs: UInt64
    /// base64url
    public let signature: String

    static func signed(by signer: any AnswerSigner, for hub: HostId, nowMs: UInt64) async throws -> Self {
        let bytes = signedBytes(hub: hub, device: signer.device, sentMs: nowMs)
        // The everyday key works before the watch is on a wrist.
        let signature = try await signer.sign(bytes, level: .locked)
        return Self(device: signer.device, sentMs: nowMs, signature: Base64URL.encode(signature))
    }

    func isFresh(nowMs: UInt64) -> Bool {
        (nowMs > sentMs ? nowMs - sentMs : sentMs - nowMs) <= Self.freshMs
    }

    func isSigned(with key: P256.Signing.PublicKey, for hub: HostId) -> Bool {
        guard let raw = Base64URL.decode(signature), let signature = try? P256.Signing.ECDSASignature(rawRepresentation: raw) else {
            return false
        }
        return key.isValidSignature(signature, for: Self.signedBytes(hub: hub, device: device, sentMs: sentMs))
    }

    private static func signedBytes(hub: HostId, device: DeviceId, sentMs: UInt64) -> Data {
        var framed = Framed(.watch)
        framed.bytes(hub.bytes)
        framed.bytes(device.bytes)
        framed.u64(sentMs)
        return framed.data
    }
}

/// A watch that this phone enrolled and that the hub still has as paired.
public struct EnrolledWatch: Hashable, Sendable {
    public let device: DeviceId
    public let everyday: P256.Signing.PublicKey

    public init(device: DeviceId, everyday: P256.Signing.PublicKey) {
        self.device = device
        self.everyday = everyday
    }

    public static func == (a: Self, b: Self) -> Bool {
        a.device == b.device && a.everyday.x963Representation == b.everyday.x963Representation
    }

    public func hash(into hasher: inout Hasher) { hasher.combine(device) }
}

extension EnrolledWatch: Decodable {
    private enum CodingKeys: String, CodingKey { case device, keys }
    private struct Keys: Decodable { let everyday: String }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        device = try c.decode(DeviceId.self, forKey: .device)
        guard let point = Base64URL.decode(try c.decode(Keys.self, forKey: .keys).everyday),
              let key = try? P256.Signing.PublicKey(x963Representation: point)
        else { throw BellError.key }
        everyday = key
    }
}
