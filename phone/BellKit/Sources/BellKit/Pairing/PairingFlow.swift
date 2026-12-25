#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation

public enum DeviceKind: String, Codable, Sendable { case phone, tablet, watch }

/// The public keys of a new device. The private ones never leave it.
public struct DeviceKeys: Sendable {
    public let name: String
    public let kind: DeviceKind
    public let everyday: P256.Signing.PublicKey
    /// A watch has none.
    public let presence: P256.Signing.PublicKey?
    public let seal: P256.KeyAgreement.PublicKey

    /// Throws when two keys are the same: then one could speak for the other.
    public init(
        name: String, kind: DeviceKind, everyday: P256.Signing.PublicKey, presence: P256.Signing.PublicKey?,
        seal: P256.KeyAgreement.PublicKey
    ) throws {
        let points = [everyday.x963Representation, seal.x963Representation] + (presence.map { [$0.x963Representation] } ?? [])
        guard Set(points).count == points.count, kind != .watch || presence == nil else { throw BellError.key }
        self.name = SafeText.line(name, limit: 64)
        self.kind = kind
        self.everyday = everyday
        self.presence = presence
        self.seal = seal
    }
}

/// The six digits that show that the hub talks to this very device. They cover
/// the token, every key and the hub's nonce, and this device computes them
/// itself, so a computer in between that swaps a key shows other digits.
enum PairingCode {
    /// Bytes of a token and of a nonce.
    static let secret = 32

    static func digits(token: Data, keys: DeviceKeys, nonce: Data) -> String {
        var framed = Framed(.pair)
        framed.bytes(token)
        framed.bytes(keys.everyday.x963Representation)
        framed.bytes(keys.presence?.x963Representation ?? Data())
        framed.bytes(keys.seal.x963Representation)
        framed.bytes(nonce)
        let value = framed.sha256.prefix(4).reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
        let digits = String(value % 1_000_000)
        return String(repeating: "0", count: 6 - digits.count) + digits
    }
}

/// What a claim of the code gives back.
struct PairingClaim: Decodable, Sendable {
    let claim: String
    let code: String
    let nonce: Data

    private enum CodingKeys: String, CodingKey { case claim, code, nonce }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        claim = try c.decode(String.self, forKey: .claim)
        // It becomes a part of a path.
        guard (1...64).contains(claim.utf8.count), Base64URL.decode(claim) != nil else { throw BellError.encoding("claim") }
        code = try c.decode(String.self, forKey: .code)
        nonce = try Base64URL.decode(try c.decode(String.self, forKey: .nonce), length: PairingCode.secret, name: "nonce")
    }
}

/// What an approved device needs to start.
public struct Welcome: Decodable, Hashable, Sendable {
    public struct KnownHost: Decodable, Hashable, Sendable {
        public let host: HostId
        public let name: String

        private enum CodingKeys: String, CodingKey { case host, name }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            host = try c.decode(HostId.self, forKey: .host)
            name = SafeText.line(try c.decode(String.self, forKey: .name), limit: Card.Limit.name)
        }
    }

    public let device: DeviceId
    public let hub: HostId
    public let addresses: [String]
    public let hosts: [KnownHost]
}

/// Whether the person at the hub has decided.
enum ClaimState: Decodable, Sendable {
    case waiting, denied, expired
    case approved(Welcome)

    private enum CodingKeys: String, CodingKey { case state }

    init(from decoder: Decoder) throws {
        switch try decoder.container(keyedBy: CodingKeys.self).decode(String.self, forKey: .state) {
        case "waiting": self = .waiting
        case "denied": self = .denied
        case "expired": self = .expired
        case "approved": self = .approved(try Welcome(from: decoder))
        default: throw BellError.shape("claim")
        }
    }
}

/// Pairs this device with the hub of a scanned code.
public struct PairingFlow: Sendable {
    /// Between two questions whether the person at the hub has decided.
    static let interval: Duration = .milliseconds(1_500)
    /// As long as a claim waits at the hub, and a little more.
    static let limit: Duration = .seconds(125)

    public enum Failure: Error, Hashable, Sendable {
        case unreachable
        /// Another device used the code first. The hub has denied both.
        case used
        case expired
        case denied
        /// The digits do not belong to this device's keys: somebody is in between.
        case tampered
        /// The hub takes no more claims from this address for a while.
        case tooManyTries(HubRefusal)
        /// The hub has as many devices as it can, or one with such a key.
        case noRoom(HubRefusal)
        case refused(status: Int)

        public var message: String {
            switch self {
            case .unreachable: "ホストに接続できません。同じネットワークか VPN につながっているか確認してください。"
            case .used: "このコードは使用済みです。新しいコードを表示してください。"
            case .expired: "コードの期限が切れました。新しいコードを表示してください。"
            case .denied: "ホスト側で拒否されました。"
            case let .tooManyTries(refusal), let .noRoom(refusal): refusal.message
            case .tampered: "確認番号が一致しません。ペアリングを中止しました。"
            case .refused: "ホストが受け付けませんでした。アプリとホストの版を確認してください。"
            }
        }
    }

    private let transport: any HubTransport
    private let pace: Pace

    /// `transport` must pin the fingerprint of the scanned code.
    public init(transport: any HubTransport, pace: Pace = .system) {
        self.transport = transport
        self.pace = pace
    }

    /// Claims the code, shows the digits through `digits`, and waits until the
    /// person has confirmed them at the hub.
    public func pair(
        _ link: PairingLink, as keys: DeviceKeys, digits: @Sendable (String) async -> Void
    ) async throws(Failure) -> PairedHub {
        let started = pace.elapsed()
        let claim: PairingClaim = try await call(HubAPI.claim(link, keys), at: link)
        guard let token = Base64URL.decode(link.token) else { throw .expired }
        let code = PairingCode.digits(token: token, keys: keys, nonce: claim.nonce)
        guard code == claim.code else { throw .tampered }
        await digits(code)
        while pace.elapsed() - started < Self.limit {
            do { try await pace.sleep(Self.interval) } catch { throw .unreachable }
            let state: ClaimState
            do {
                state = try await call(HubAPI.claimState(claim.claim), at: link)
            } catch {
                switch error {
                // The code still waits at the hub; the network may come back.
                case .unreachable, .tooManyTries: continue
                default: throw error
                }
            }
            switch state {
            case .waiting: continue
            case .denied: throw .denied
            case .expired: throw .expired
            case let .approved(welcome):
                var addresses = AddressBook()
                addresses.update(welcome.addresses, from: link.address)
                return PairedHub(
                    hub: welcome.hub, device: welcome.device, fingerprint: link.fingerprint, addresses: addresses,
                    keyCheck: DevicePoints(keys).check(hub: welcome.hub)
                )
            }
        }
        throw .expired
    }

    /// Never repeats a request by itself: a code claimed twice counts as stolen.
    private func call<Value>(_ call: HubCall<Value>?, at link: PairingLink) async throws(Failure) -> Value {
        guard let call else { throw .refused(status: 0) }
        do {
            return try call.value(of: try await transport.send(call.request, to: link.address))
        } catch let refusal as HubRefusal {
            switch refusal.word {
            case .pairingUsed: throw .used
            // The hub knows a claim no more after it was restarted.
            case .pairingExpired, .pairingInvalid, .notFound: throw .expired
            case .slowDown: throw .tooManyTries(refusal)
            case .refused: throw .noRoom(refusal)
            default: throw refusal.status >= 500 ? .unreachable : .refused(status: refusal.status)
            }
        } catch is TransportFailure {
            throw .unreachable
        } catch {
            throw .refused(status: 200)
        }
    }
}

extension HubAPI {
    static func claim(_ link: PairingLink, _ keys: DeviceKeys) -> HubCall<PairingClaim>? {
        struct Body: Encodable {
            let token: String
            let name: String
            let kind: DeviceKind
            let keys: [String: String]
            let seal: String
        }
        var points = ["everyday": Base64URL.encode(keys.everyday.x963Representation)]
        points["presence"] = keys.presence.map { Base64URL.encode($0.x963Representation) }
        let body = Body(
            token: link.token, name: keys.name, kind: keys.kind, keys: points,
            seal: Base64URL.encode(keys.seal.x963Representation)
        )
        guard let json = try? BoundedJSON.encode(body) else { return nil }
        return HubCall(HubRequest(.post, "/v1/pair/claim", body: json))
    }

    static func claimState(_ claim: String) -> HubCall<ClaimState>? {
        HubCall(HubRequest(.get, "/v1/pair/claim/\(claim)"))
    }
}
