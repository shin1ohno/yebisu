#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Synchronization
import Testing
@testable import BellKit

struct PairingTests {
    private static let token = Base64URL.encode(Data(repeating: 9, count: 32))
    private static let print = String(repeating: "AB", count: 32)
    private let time = VirtualTime()

    private func keys(_ kind: DeviceKind = .phone) throws -> DeviceKeys {
        try DeviceKeys(name: "iPhone\n", kind: kind, everyday: P256.Signing.PrivateKey().publicKey, presence: P256.Signing.PrivateKey().publicKey, seal: P256.KeyAgreement.PrivateKey().publicKey)
    }

    @Test func aCodeIsReadWithSpacesAroundIt() throws {
        let link = try PairingLink(" https://100.64.0.1:7444/pair#t=\(Self.token)&fp=\(Self.print)\n")
        #expect(link.address == "https://100.64.0.1:7444" && link.token == Self.token)
        #expect(link.fingerprint.hex == Self.print.lowercased())
        let six = try PairingLink("https://[fd7a:115c:a1e0::1]:7444/pair#fp=\(Self.print.lowercased())&t=\(Self.token)")
        #expect(six.address == "https://[fd7a:115c:a1e0::1]:7444")
    }

    @Test func everythingElseIsRefused() {
        let good = "t=\(Self.token)&fp=\(Self.print)"
        let cases: [(String, PairingLink.Problem)] = [
            ("", .notALink), ("hello", .notALink), ("http://10.0.0.1/pair#\(good)", .notHTTPS),
            ("https://u:p@10.0.0.1/pair#\(good)", .notHTTPS), ("https://10.0.0.1/other#\(good)", .notAPairingCode),
            ("https://10.0.0.1/pair?t=1#\(good)", .notAPairingCode), ("https://10.0.0.1/pair", .damaged),
            ("https://10.0.0.1/pair#t=\(Self.token)", .damaged), ("https://10.0.0.1/pair#\(good.dropLast())", .damaged),
            ("https://10.0.0.1/pair#t=abc&fp=\(Self.print)", .damaged), ("https://10.0.0.1/pair#\(good)&t=\(Self.token)", .damaged),
            ("https://10.0.0.1/pair#\(good)" + String(repeating: "a", count: 600), .notALink),
        ]
        for (text, problem) in cases {
            #expect(throws: problem, "\(text)") { try PairingLink(text) }
            #expect(problem.message.hasSuffix("。"))
        }
    }

    @Test func theFingerprintNamesTheAuthorityInAChain() throws {
        let (leaf, authority) = (Data("leaf".utf8), Data("authority".utf8))
        let print = Fingerprint(certificate: authority)
        #expect(print.match(in: [leaf, authority]) == 1 && print.match(in: [leaf]) == nil)
        #expect(Fingerprint(print.description) == print && print.description.split(separator: ":").count == 32)
        #expect(Fingerprint("zz") == nil)
    }

    @Test func oneKeyCannotTakeTwoRoles() throws {
        let everyday = P256.Signing.PrivateKey()
        let seal = P256.KeyAgreement.PrivateKey().publicKey
        #expect(throws: BellError.key) {
            try DeviceKeys(name: "a", kind: .phone, everyday: everyday.publicKey, presence: everyday.publicKey, seal: seal)
        }
        #expect(throws: BellError.key) {
            try DeviceKeys(
                name: "a", kind: .phone, everyday: everyday.publicKey, presence: nil,
                seal: P256.KeyAgreement.PrivateKey(rawRepresentation: everyday.rawRepresentation).publicKey
            )
        }
        #expect(throws: BellError.key) {
            try DeviceKeys(name: "a", kind: .watch, everyday: everyday.publicKey, presence: P256.Signing.PrivateKey().publicKey, seal: seal)
        }
    }

    @Test func aWatchsKeysAreReadFromItsMessage() throws {
        let (everyday, seal) = (P256.Signing.PrivateKey().publicKey, P256.KeyAgreement.PrivateKey().publicKey)
        let points = [everyday.x963Representation, seal.x963Representation].map { Base64URL.encode($0) }
        let keys = try WatchKeys(name: "Watch", everyday: points[0], seal: points[1])
        #expect(keys.everyday.x963Representation == everyday.x963Representation)
        for (first, second) in [(points[0], points[0]), ("", points[1]), (points[0], "AAAA")] {
            #expect(throws: BellError.key) { try WatchKeys(name: "Watch", everyday: first, seal: second) }
        }
    }

    /// The hub's side of a pairing.
    private final class PairingHub: HubTransport {
        enum End { case approved, denied, expired, never, unknown }
        let end: End
        let tampers: Bool
        let refuses: (Int, String)?
        let polls = Mutex(0)

        init(_ end: End, tampers: Bool = false, refuses: (Int, String)? = nil) {
            (self.end, self.tampers, self.refuses) = (end, tampers, refuses)
        }

        func send(_ request: HubRequest, to address: String) async throws -> HubReply {
            if let refuses { return HubReply(status: refuses.0, body: Data(#"{"v":1,"error":"\#(refuses.1)"}"#.utf8)) }
            if request.path == "/v1/pair/claim" {
                let body = try Vectors.object(#require(request.body))
                let points = try body.object("keys")
                var framed = Framed(.pair)
                let nonce = Data(repeating: 8, count: 32)
                for point in [try body.text("token"), try points.text("everyday"), try points.text("presence"), try body.text("seal")] {
                    framed.bytes(try #require(Base64URL.decode(point)))
                }
                framed.bytes(nonce)
                let value = framed.sha256.prefix(4).reduce(UInt32(0)) { $0 << 8 | UInt32($1) } % 1_000_000
                let code = String(format: "%06d", tampers ? (value + 1) % 1_000_000 : value)
                #expect(try body.text("name") == "iPhone" && body.text("kind") == "phone")
                return try reply(["claim": Base64URL.encode(Data(repeating: 4, count: 16)), "code": code, "nonce": Base64URL.encode(nonce), "expires_ms": start])
            }
            #expect(request.path == "/v1/pair/claim/\(Base64URL.encode(Data(repeating: 4, count: 16)))")
            let poll = polls.withLock { polls in
                polls += 1
                return polls
            }
            if poll == 2 { throw TransportFailure.interrupted }
            if poll < 4 { return try reply(["state": "waiting"]) }
            switch end {
            case .never: return try reply(["state": "waiting"])
            case .denied: return try reply(["state": "denied"])
            case .expired: return try reply(["state": "expired"])
            case .unknown: return try reply(["state": "perhaps"])
            case .approved:
                return try reply([
                    "state": "approved", "device": Sample.device.hex, "hub": Sample.host.hex,
                    "addresses": ["https://10.0.0.7:7444"], "hosts": [["host": Sample.host.hex, "name": "pro-dev"]],
                ])
            }
        }

        private func reply(_ body: [String: Any]) throws -> HubReply {
            HubReply(status: 200, body: try JSONSerialization.data(withJSONObject: body.merging(["v": 1]) { $1 }))
        }
    }

    private func pair(_ hub: PairingHub) async throws -> (PairedHub, [String]) {
        let link = try PairingLink("https://100.64.0.1:7444/pair#t=\(Self.token)&fp=\(Self.print)")
        let keys = try keys()
        let shown = Mutex<[String]>([])
        let flow = PairingFlow(transport: hub, pace: time.pace)
        let paired = try await time.run { try await flow.pair(link, as: keys) { digits in shown.withLock { $0.append(digits) } } }
        return (paired, shown.withLock { $0 })
    }

    @Test func anApprovedDeviceKnowsItsHub() async throws {
        let (paired, digits) = try await pair(PairingHub(.approved))
        #expect(digits.count == 1 && digits[0].utf8.count == 6)
        #expect(paired.hub == Sample.host && paired.device == Sample.device)
        // The scanned address works, so it stays although the hub lists another.
        #expect(paired.addresses.ordered == ["https://100.64.0.1:7444", "https://10.0.0.7:7444"])
        #expect(try JSONDecoder().decode(PairedHub.self, from: JSONEncoder().encode(paired)) == paired)
    }

    @Test func everyOtherEndHasItsReason() async throws {
        let ends: [(PairingHub, PairingFlow.Failure)] = [
            (PairingHub(.denied), .denied), (PairingHub(.expired), .expired), (PairingHub(.never), .expired),
            (PairingHub(.unknown), .refused(status: 200)), (PairingHub(.approved, tampers: true), .tampered),
            (PairingHub(.approved, refuses: (409, "pairing_used")), .used),
            (PairingHub(.approved, refuses: (410, "pairing_expired")), .expired),
            (PairingHub(.approved, refuses: (400, "malformed")), .refused(status: 400)),
            (PairingHub(.approved, refuses: (503, "busy")), .unreachable),
        ]
        for (hub, failure) in ends {
            await #expect(throws: failure) { try await pair(hub) }
            #expect(failure.message.hasSuffix("。"))
        }
        #expect(time.now < .seconds(300))
    }
}
