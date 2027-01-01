#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Synchronization
import Testing
@testable import BellKit

/// A hub with one linked host that does not take the hub's word for a new device.
private final class LinkedHub: HubTransport {
    struct State {
        var devices: [[String: Any]] = []
        var knowsTheCall = true
        /// The endorsements that arrived.
        var signed: [(device: String, signature: Data)] = []
    }

    let state: Mutex<State>

    init(_ devices: sending [[String: Any]]) { state = Mutex(State(devices: devices)) }

    func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        let now = start
        switch (request.method, request.path) {
        case (_, "/v1/ping"): return try reply(["hub": Sample.host.hex])
        case (_, "/v1/session/challenge"):
            return try reply(["challenge": "AQ", "nonce": Base64URL.encode(Data(repeating: 2, count: 32))])
        case (_, "/v1/session"): return try reply(["token": "AQ", "expires_ms": now + 43_200_000])
        case (.get, "/v1/endorsements"):
            return try state.withLock { state in
                guard state.knowsTheCall else { return HubReply(status: 404, body: Data(#"{"v":1,"error":"not_found"}"#.utf8)) }
                return try reply(["devices": state.devices])
            }
        case (.post, "/v1/endorse"):
            let body = try Vectors.object(#require(request.body))
            let (device, signature) = try (body.text("device"), #require(Base64URL.decode(body.text("signature"))))
            state.withLock { $0.signed.append((device, signature)) }
            return try reply([:])
        default: throw TransportFailure.notConnected
        }
    }

    private func reply(_ body: [String: Any]) throws -> HubReply {
        HubReply(status: 200, body: try JSONSerialization.data(withJSONObject: body.merging(["v": 1, "now_ms": start]) { $1 }))
    }
}

/// A known device vouches for a new one with its presence key.
struct EndorsementTests {
    private static func point(_ byte: UInt8) throws -> String {
        let key = try P256.Signing.PrivateKey(rawRepresentation: Data(repeating: byte, count: 32))
        return Base64URL.encode(key.publicKey.x963Representation)
    }

    private static func entry(_ kind: String = "tablet", device: DeviceId = byte(0xE1), name: String = "iPad") throws -> [String: Any] {
        var keys = ["everyday": try point(1)]
        if kind != "watch" { keys["presence"] = try point(2) }
        return [
            "device": device.hex, "name": name, "kind": kind, "keys": keys, "seal": try point(3), "paired_ms": start - 60_000,
            "hosts": ["mini"],
        ]
    }

    private static func read(_ entry: [String: Any]) throws -> WaitingDevice {
        try JSONDecoder().decode(WaitingDevice.self, from: JSONSerialization.data(withJSONObject: entry))
    }

    private func client(_ hub: LinkedHub, _ signer: SoftwareSigner) -> HubClient {
        HubClient(PairedHub(
            hub: Sample.host, device: signer.device, fingerprint: Fingerprint(certificate: Data("x".utf8)),
            addresses: AddressBook(["https://10.0.0.1:1"])
        ), signer: signer, transport: hub)
    }

    /// The host's own bytes, digits and signature for the private keys 32 × 01, 02
    /// and 03. A separate program computed the same hashes.
    @Test func theSignedBytesAreTheHosts() throws {
        let file = try Vectors.shared("endorse")
        let (hub, device) = try (HostId(hex: file.text("hub")), DeviceId(hex: file.text("device")))
        let known = try P256.Signing.PublicKey(x963Representation: #require(Base64URL.decode(file.object("presence").text("public"))))
        let cases = try file.list("cases")
        #expect(try cases.map { try $0.text("kind") } == ["tablet", "watch"])
        for entry in cases {
            var listed = try Self.entry(entry.text("kind"), device: device)
            // The keys that this side makes from the same private ones.
            #expect(try listed["keys"] as? [String: String] == entry["keys"] as? [String: String] && listed.text("seal") == entry.text("seal"))
            listed["keys"] = entry["keys"]
            let waiting = try Self.read(listed)
            let bytes = waiting.signedBytes(hub: hub)
            #expect(try bytes == entry.hex("framed_hex") && Hex.encode(Framed.sha256(bytes)) == entry.text("sha256"))
            #expect(try waiting.keys.check(hub: hub) == entry.text("digits") && waiting.number == "82caed27")
            let signature = try P256.Signing.ECDSASignature(rawRepresentation: #require(Base64URL.decode(entry.text("signature"))))
            #expect(known.isValidSignature(signature, for: bytes))
        }
    }

    @Test func theDigitsBelongToTheKeysAlone() throws {
        let waiting = try Self.read(Self.entry())
        let digits = waiting.keys.check(hub: Sample.host)
        // Another identifier or name shows the same, another key does not.
        #expect(try Self.read(Self.entry(device: byte(0xE2), name: "x")).keys.check(hub: Sample.host) == digits)
        var other = try Self.entry()
        other["keys"] = ["everyday": try Self.point(1), "presence": try Self.point(4)]
        #expect(try Self.read(other).keys.check(hub: Sample.host) != digits)
        #expect(waiting.keys.check(hub: byte(1)) != digits)
        // The new device computes them itself.
        let key = { (byte: UInt8) in try P256.Signing.PrivateKey(rawRepresentation: Data(repeating: byte, count: 32)).publicKey }
        let own = try DeviceKeys(
            name: "iPad", kind: .tablet, everyday: key(1), presence: key(2),
            seal: P256.KeyAgreement.PrivateKey(rawRepresentation: Data(repeating: 3, count: 32)).publicKey
        )
        #expect(DevicePoints(own).check(hub: Sample.host) == digits)
    }

    @Test func aDeviceSignsWhatThePersonSaw() async throws {
        let hub = try LinkedHub([Self.entry(name: "i\u{202E}Pad\n2"), ["device": "nonsense"]])
        let signer = SoftwareSigner()
        let client = client(hub, signer)
        let waiting = try await client.waitingDevices()
        #expect(waiting.count == 1 && waiting[0].name == "i\u{FFFD}Pad 2" && waiting[0].kind == .tablet)
        #expect(waiting[0].pairedMs == start - 60_000 && waiting[0].hosts == ["mini"])
        await #expect(throws: DeviceComparison.Changed()) {
            try await client.endorse(waiting[0], shown: waiting[0].keys.check(hub: byte(1)))
        }
        #expect(hub.state.withLock { $0.signed.isEmpty })
        try await client.endorse(waiting[0], shown: waiting[0].keys.check(hub: Sample.host))
        let signed = hub.state.withLock { $0.signed }
        #expect(signed.count == 1 && signed[0].device == waiting[0].device.hex)
        let signature = try P256.Signing.ECDSASignature(rawRepresentation: signed[0].signature)
        let bytes = waiting[0].signedBytes(hub: Sample.host)
        #expect(try #require(signer.presence).publicKey.isValidSignature(signature, for: bytes))
        #expect(!signer.everyday.publicKey.isValidSignature(signature, for: bytes))
    }

    @Test func nobodyVouchesForItselfAndAWatchForNobody() async throws {
        let hub = try LinkedHub([Self.entry(device: Sample.device)])
        let own = try await client(hub, SoftwareSigner()).waitingDevices()
        #expect(own.map(\.device) == [Sample.device])
        await #expect(throws: SigningFailure.needsApp) { try await client(hub, SoftwareSigner()).endorse(own[0], shown: own[0].keys.check(hub: Sample.host)) }
        let other = try Self.read(Self.entry())
        await #expect(throws: SigningFailure.needsApp) { try await client(hub, SoftwareSigner(presence: nil)).endorse(other, shown: other.keys.check(hub: Sample.host)) }
        #expect(hub.state.withLock { $0.signed.isEmpty })
    }

    @Test func aHubWithoutLinkedHostsHasNobodyWaiting() async throws {
        let hub = try LinkedHub([Self.entry()])
        hub.state.withLock { $0.knowsTheCall = false }
        #expect(try await client(hub, SoftwareSigner()).waitingDevices().isEmpty)
    }

    @Test func keysThatAreNoneAreRefused() throws {
        for (field, value) in [("everyday", try Self.point(3)), ("everyday", "AAAA"), ("everyday", Base64URL.encode(Data(repeating: 4, count: 65)))] {
            var entry = try Self.entry()
            entry["keys"] = [field: value, "presence": try Self.point(2)]
            #expect(throws: (any Error).self) { try Self.read(entry) }
        }
        // A hub that lists a phone without a second key is not hidden from the person.
        var phone = try Self.entry("phone")
        phone["keys"] = ["everyday": try Self.point(1)]
        #expect(try Self.read(phone).keys.presence == nil)
        var watch = try Self.entry("watch")
        watch["keys"] = ["everyday": try Self.point(1), "presence": try Self.point(2)]
        #expect(throws: BellError.key) { try Self.read(watch) }
    }

    @Test func theSampleHasOneUntilSomebodyVouches() async throws {
        let scratch = Scratch()
        let stores = try BellStores(folder: scratch.url)
        let hub = try SampleHub(.devices)
        try hub.prepare(stores)
        let paired = try #require(try stores.hub.load())
        #expect(paired.keyCheck?.count == 19)
        let client = HubClient(paired, signer: SampleHub.signer(), transport: hub)
        let waiting = try await client.waitingDevices()
        #expect(waiting.map(\.name) == ["iPad"])
        try await client.endorse(waiting[0], shown: waiting[0].keys.check(hub: paired.hub))
        #expect(try await client.waitingDevices().isEmpty)
        #expect(try await HubClient(paired, signer: SampleHub.signer(), transport: SampleHub(.list)).waitingDevices().isEmpty)
    }
}
