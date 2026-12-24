#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation

/// A challenge of the hub. It can be answered once and within a minute.
struct Challenge: Decodable, Sendable {
    let challenge: String
    let nonce: Data

    private enum CodingKeys: String, CodingKey { case challenge, nonce }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        challenge = try c.decode(String.self, forKey: .challenge)
        guard challenge.utf8.count <= 64, Base64URL.decode(challenge) != nil else { throw BellError.encoding("challenge") }
        nonce = try Base64URL.decode(try c.decode(String.self, forKey: .nonce), length: 32, name: "nonce")
    }
}

/// What a device signs a challenge for. The bytes differ for each purpose, so a
/// signature for one is worthless for another, and they name the hub, so no
/// other hub can use it.
public enum SessionProof: Sendable {
    /// Everyday key: start a session.
    case signIn
    /// Presence key: let this session type into terminals for five minutes.
    case elevate
    /// Presence key: pair this watch.
    case watch(WatchKeys)

    public var level: TrustLevel {
        switch self {
        case .signIn: .locked
        case .elevate, .watch: .presence
        }
    }

    func signedBytes(hub: HostId, device: DeviceId, nonce: Data) -> Data {
        var framed = Framed(.session)
        framed.bytes(hub.bytes)
        framed.bytes(device.bytes)
        framed.bytes(nonce)
        switch self {
        case .signIn: break
        case .elevate: framed.text("elevate")
        case let .watch(watch):
            framed.text("watch")
            framed.text(watch.name)
            framed.bytes(watch.everyday.x963Representation)
            framed.bytes(watch.seal.x963Representation)
        }
        return framed.data
    }
}

/// The public keys a watch asks its phone to have paired.
public struct WatchKeys: Sendable {
    public let name: String
    public let everyday: P256.Signing.PublicKey
    public let seal: P256.KeyAgreement.PublicKey

    public init(name: String, everyday: P256.Signing.PublicKey, seal: P256.KeyAgreement.PublicKey) {
        self.name = SafeText.line(name, limit: 64)
        self.everyday = everyday
        self.seal = seal
    }

    /// The keys as the watch sent them, base64url.
    public init(name: String, everyday: String, seal: String) throws {
        guard let everyday = Base64URL.decode(everyday), let seal = Base64URL.decode(seal), everyday != seal,
              let signing = try? P256.Signing.PublicKey(x963Representation: everyday),
              let sealing = try? P256.KeyAgreement.PublicKey(x963Representation: seal)
        else { throw BellError.key }
        self.init(name: name, everyday: signing, seal: sealing)
    }
}

/// A started session. The token lives in memory only.
public struct Session: Decodable, Sendable {
    let token: String
    /// The hub's clock.
    let expiresMs: UInt64
    let addresses: [String]

    private enum CodingKeys: String, CodingKey {
        case token, addresses
        case expiresMs = "expires_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        token = try c.decode(String.self, forKey: .token)
        // It becomes a header, so nothing but the characters of base64url.
        guard (1...128).contains(token.utf8.count), Base64URL.decode(token) != nil else {
            throw BellError.encoding("token")
        }
        expiresMs = try c.decode(UInt64.self, forKey: .expiresMs)
        addresses = try c.decodeIfPresent([String].self, forKey: .addresses) ?? []
    }
}

/// Until when this session may type into terminals.
public struct Elevation: Decodable, Hashable, Sendable {
    public let untilMs: UInt64
    public let nowMs: UInt64

    private enum CodingKeys: String, CodingKey {
        case untilMs = "until_ms"
        case nowMs = "now_ms"
    }

    /// How long it lasts, free of this device's clock.
    public var lasts: Duration { .milliseconds(Int64(clamping: untilMs > nowMs ? untilMs - nowMs : 0)) }
}

extension HubAPI {
    static func challenge(for device: DeviceId) throws -> HubCall<Challenge> {
        HubCall(HubRequest(.post, "/v1/session/challenge", body: try BoundedJSON.encode(["device": device.hex])))
    }

    static func signIn(_ challenge: Challenge, signature: Data) throws -> HubCall<Session> {
        HubCall(HubRequest(.post, "/v1/session", body: try answer(to: challenge, signature)))
    }

    static func elevate(_ challenge: Challenge, signature: Data) throws -> HubCall<Elevation> {
        HubCall(HubRequest(.post, "/v1/elevate", body: try answer(to: challenge, signature)))
    }

    static func enrol(_ watch: WatchKeys, _ challenge: Challenge, signature: Data) throws -> HubCall<Welcome> {
        struct Body: Encodable {
            let name: String
            let keys: [String: String]
            let seal: String
            let challenge: String
            let signature: String
        }
        let body = Body(
            name: watch.name, keys: ["everyday": Base64URL.encode(watch.everyday.x963Representation)],
            seal: Base64URL.encode(watch.seal.x963Representation), challenge: challenge.challenge,
            signature: Base64URL.encode(signature)
        )
        return HubCall(HubRequest(.post, "/v1/devices/watch", body: try BoundedJSON.encode(body)))
    }

    private static func answer(to challenge: Challenge, _ signature: Data) throws -> Data {
        guard signature.count == 64 else { throw BellError.signature }
        return try BoundedJSON.encode(["challenge": challenge.challenge, "signature": Base64URL.encode(signature)])
    }
}
