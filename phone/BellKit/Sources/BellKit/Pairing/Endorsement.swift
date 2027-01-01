import Foundation

/// A new device that some hosts do not accept yet.
///
/// A host that is linked to the hub does not take the hub's word for a new device:
/// one of the owner's devices that it knows already has to sign the new one's keys
/// with its presence key. The hub carries the list and the signature, and cannot
/// make one. Everything about that is in this file, the calls included.
///
/// `GET /v1/endorsements` (session), where `hosts` and `presence` may be left out:
///
///     {"v":1,"now_ms":1798104300000,"devices":[{"device":"32 hex","name":"iPad","kind":"tablet",
///       "keys":{"everyday":"base64url","presence":"base64url"},"seal":"base64url",
///       "paired_ms":1798104200000,"hosts":["mini"]}]}
///
/// `POST /v1/endorse` (session) takes `{"device":"32 hex","signature":"base64url"}` and
/// answers `{"v":1,"now_ms":1798104300000}`.
public struct WaitingDevice: Hashable, Sendable, Identifiable {
    public let device: DeviceId
    /// Chosen by the new device, so it proves nothing.
    public let name: String
    public let kind: DeviceKind
    /// When it was paired, on the hub's clock.
    public let pairedMs: UInt64
    /// The hosts that wait for the signature, by name; empty when the hub does not say.
    public let hosts: [String]
    public let keys: DevicePoints

    public var id: DeviceId { device }

    /// The start of its identifier, as `yebisu-bell devices` shows it.
    public var number: String { String(device.hex.prefix(8)) }

    /// What the presence key of a known device signs.
    func signedBytes(hub: HostId) -> Data {
        var framed = Framed(.endorse)
        framed.bytes(hub.bytes)
        framed.bytes(device.bytes)
        keys.add(to: &framed)
        return framed.data
    }
}

/// The public keys of one device as points of 65 bytes.
public struct DevicePoints: Hashable, Sendable {
    let everyday: Data
    /// A watch has none.
    let presence: Data?
    let seal: Data

    init(_ keys: DeviceKeys) {
        everyday = keys.everyday.x963Representation
        presence = keys.presence?.x963Representation
        seal = keys.seal.x963Representation
    }

    fileprivate func add(to framed: inout Framed) {
        framed.bytes(everyday)
        framed.bytes(presence ?? Data())
        framed.bytes(seal)
    }

    /// Sixteen digits that both devices show, for the person to compare. The hub
    /// hands out the identifier and passes on the name, so neither shows that these
    /// are the keys of the device in the person's hand. The digits do: a hub that
    /// puts in a key of its own would have to find one with the same digits, which
    /// takes 2^64 tries. The identifier is left out of them, because a hub could try
    /// identifiers much faster than keys.
    public func check(hub: HostId) -> String {
        var framed = Framed(.endorse)
        framed.bytes(hub.bytes)
        add(to: &framed)
        let digits = Array(Hex.encode(framed.sha256.prefix(8)).uppercased())
        return stride(from: 0, to: digits.count, by: 4).map { String(digits[$0..<$0 + 4]) }.joined(separator: " ")
    }
}

extension WaitingDevice: Decodable {
    private enum CodingKeys: String, CodingKey {
        case device, name, kind, keys, seal, hosts
        case pairedMs = "paired_ms"
    }

    private enum KeyNames: String, CodingKey { case everyday, presence }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        device = try c.decode(DeviceId.self, forKey: .device)
        kind = try c.decode(DeviceKind.self, forKey: .kind)
        pairedMs = try c.decode(UInt64.self, forKey: .pairedMs)
        let hosts = try c.decodeIfPresent([String].self, forKey: .hosts) ?? []
        self.hosts = hosts.prefix(32).map { SafeText.line($0, limit: Card.Limit.name) }
        let points = try c.nestedContainer(keyedBy: KeyNames.self, forKey: .keys)
        // Reading them as keys refuses whatever is no point of the curve, and a
        // device whose keys are not all different.
        let keys = try DeviceKeys(
            name: c.decode(String.self, forKey: .name), kind: kind,
            everyday: .init(x963Representation: Self.point(points.decode(String.self, forKey: .everyday))),
            presence: points.decodeIfPresent(String.self, forKey: .presence).map { try .init(x963Representation: Self.point($0)) },
            seal: .init(x963Representation: Self.point(c.decode(String.self, forKey: .seal)))
        )
        name = keys.name
        self.keys = DevicePoints(keys)
    }

    private static func point(_ text: String) throws -> Data {
        try Base64URL.decode(text, length: 65, name: "key")
    }
}

/// The devices that wait, without those that this device cannot read.
struct WaitingDevices: Decodable, Sendable {
    /// More than a hub can have.
    static let most = 32
    let devices: [WaitingDevice]

    private enum CodingKeys: String, CodingKey { case devices }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        devices = Array(try c.decode(Lossy<WaitingDevice>.self, forKey: .devices).elements.prefix(Self.most))
    }
}

extension HubAPI {
    static let endorsements = HubCall<WaitingDevices>(HubRequest(.get, "/v1/endorsements"))

    static func endorse(_ device: DeviceId, signature: Data) throws -> HubCall<Done> {
        guard signature.count == 64 else { throw BellError.signature }
        let body = ["device": device.hex, "signature": Base64URL.encode(signature)]
        return HubCall(HubRequest(.post, "/v1/endorse", body: try BoundedJSON.encode(body)))
    }
}

extension HubClient {
    /// The devices that wait until a known one vouches for them. This device can be
    /// among them. A hub that has no linked hosts may not know the call.
    public func waitingDevices() async throws -> [WaitingDevice] {
        do {
            return try await call(HubAPI.endorsements).devices
        } catch let refusal as HubRefusal where refusal.status == 404 || refusal.status == 405 {
            return []
        }
    }

    /// Vouches for exactly the keys in `waiting`. `shown` are the digits that the
    /// person has compared. The system asks for Face ID, Touch ID or the code.
    public func endorse(_ waiting: WaitingDevice, shown: String) async throws {
        guard waiting.keys.check(hub: hub) == shown else { throw DeviceComparison.Changed() }
        // No host would take a device's word for itself.
        guard signer.hasPresenceKey, waiting.device != device else { throw SigningFailure.needsApp }
        let signature = try await signer.sign(waiting.signedBytes(hub: hub), level: .presence)
        _ = try await call(HubAPI.endorse(waiting.device, signature: signature))
    }
}
