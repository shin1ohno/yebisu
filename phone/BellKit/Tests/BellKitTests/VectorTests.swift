#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

/// Bytes on which the host and this package must agree.
struct VectorTests {
    @Test func cardsHaveTheHostsBytesAndDigest() throws {
        let cases = try Vectors.shared("card").list("cases")
        #expect(cases.count >= 4)
        for one in cases {
            let name = try one.text("name")
            let card = try BoundedJSON.decode(Card.self, from: one.json("card"))
            #expect(try card.digestBytes == one.hex("framed_hex"), "\(name)")
            #expect(try card.digest.hex == one.text("digest"))
            // What is written again reads as the same card.
            #expect(try BoundedJSON.decode(Card.self, from: BoundedJSON.encode(card)) == card)
        }
    }

    @Test func cardsTheHostRefusesAreRefusedHere() throws {
        let refused = try Vectors.shared("card").list("refused")
        #expect(refused.count >= 5)
        let errors: [String: BellError] = [
            "the digest does not match the card": .digest,
            "unsupported version": .version,
            "title contains characters that are not allowed": .characters("title"),
            "label contains characters that are not allowed": .characters("label"),
            "need is inconsistent": .shape("need"),
        ]
        for one in refused {
            let why = try one.text("why")
            let error = try #require(errors[why], "\(why)")
            #expect(throws: error) { try BoundedJSON.decode(Card.self, from: one.json("card")) }
        }
    }

    @Test func answersAreSignedOverTheHostsBytes() throws {
        let file = try Vectors.shared("answer")
        let keys = try file.object("keys")
        let everyday = try P256.Signing.PrivateKey(rawRepresentation: keys.object("everyday").key())
        let presence = try P256.Signing.PrivateKey(rawRepresentation: keys.object("presence").key())
        #expect(try Base64URL.encode(everyday.publicKey.x963Representation) == keys.object("everyday").text("public"))
        let signer = SoftwareSigner(everyday: everyday, presence: presence)
        for one in try file.list("cases") {
            let name = try one.text("name")
            let envelope = try AnswerEnvelope.decode(one.json("answer"))
            #expect(try envelope.signedBytes == one.hex("framed_hex"), "\(name)")
            #expect(try signer.verifies(envelope))
            #expect(try AnswerEnvelope.decode(envelope.encoded()) == envelope)
        }
        for one in try file.list("refused") {
            let name = try one.text("name")
            #expect(try !signer.verifies(AnswerEnvelope.decode(one.json("answer"))), "\(name)")
        }
    }

    @Test func sealedTextOpensOnlyWithItsKeyAndPurpose() throws {
        let file = try Vectors.shared("seal")
        let key = try SoftwareSealKey(
            hub: Sample.host, key: P256.KeyAgreement.PrivateKey(rawRepresentation: file.object("device").key())
        )
        for one in try file.list("cases") {
            let purpose = try #require(Seal.Purpose(rawValue: one.text("info")))
            let plain = try Seal.open(one.text("sealed"), purpose: purpose, with: key)
            #expect(try String(decoding: plain, as: UTF8.self) == one.text("plaintext"))
            let other = SoftwareSealKey(hub: Sample.host, key: .init())
            #expect(throws: BellError.open) { try Seal.open(one.text("sealed"), purpose: purpose, with: other) }
        }
        for one in try file.list("refused") {
            let name = try one.text("name")
            let purpose = try #require(Seal.Purpose(rawValue: one.text("info")))
            #expect(throws: BellError.open, "\(name)") {
                try Seal.open(one.text("sealed"), purpose: purpose, with: key)
            }
        }
    }

    @Test func wholePushesOpenAndShowSomethingTrue() throws {
        let file = try Vectors.shared("notice")
        let key = try SoftwareSealKey(
            hub: Sample.host, key: P256.KeyAgreement.PrivateKey(rawRepresentation: file.object("device").key())
        )
        var categories: Set<NoticeCategory> = []
        var activities = 0
        for one in try file.list("cases") {
            let name = try one.text("name")
            let payload = try Vectors.object(Data(one.text("body").utf8))
            guard try one.text("push_type") == "alert" else {
                let state = try payload.object("aps").json("content-state")
                let content = try JSONDecoder().decode(FleetContent.self, from: state)
                let view = FleetView.of(content, keys: [key], isStale: false)
                #expect(view.detail != nil, "\(name)")
                #expect(view.buttons.first.map(\.allows) != true)
                activities += 1
                continue
            }
            let push = SealedAlert(userInfo: payload)
            #expect(push.push != nil)
            let opened = try push.open(with: [key])
            let plain = try Seal.open(#require(push.sealed), purpose: .alert, with: key)
            #expect(try String(decoding: plain, as: UTF8.self) == one.text("plaintext"))
            let folder = Scratch()
            let delivery = try NoticeDelivery(
                journal: ReceiptJournal(folder: folder.url.appendingPathComponent("receipts")),
                ledger: QuestionLedger(folder: folder.url.appendingPathComponent("ledger"))
            )
            let (content, alert) = delivery.receive(push, keys: [key], nowMs: start)
            #expect(alert == opened.alert)
            #expect(content.category != .cover)
            categories.insert(content.category)
        }
        #expect(activities >= 1)
        #expect(categories.contains(.gone))
        #expect(categories.count >= 2, "\(categories)")
    }

    @Test func receiptsAreSignedOverTheBytesAsSent() async throws {
        let file = try Vectors.shared("receipt")
        let key = try P256.Signing.PrivateKey(rawRepresentation: file.object("everyday").key())
        let hub = try HostId(hex: file.text("hub"))
        let device = try DeviceId(hex: file.text("device"))
        for one in try file.list("cases") {
            let list = Data(try one.text("receipts_json").utf8)
            #expect(try Hex.encode(Framed.sha256(list)) == one.text("content_hex"))
            #expect(try ReceiptBatch.signedBytes(hub: hub, device: device, list: list) == one.hex("framed_hex"))
            // The host's own list, sent by this package, is signed and read back.
            let receipts = try JSONDecoder().decode([Receipt].self, from: list)
            let sample = ClockSample(sentMs: 1_798_104_300_000, hubMs: 1_798_104_298_520, roundTripMs: 41)
            let batch = try await ReceiptBatch(receipts, files: [], hub: hub, device: device, clock: sample) {
                try key.signature(for: $0).rawRepresentation
            }
            let sent = try Vectors.object(batch.body)
            #expect(try JSONDecoder().decode([Receipt].self, from: sent.json("receipts")) == receipts)
            #expect(try sent.text("device") == device.hex)
            let text = String(decoding: batch.body, as: UTF8.self)
            let from = try #require(text.range(of: #""receipts":"#)?.upperBound)
            let to = try #require(text.range(of: #","clock":"#)?.lowerBound)
            let raw = Data(text[from..<to].utf8)
            let signature = try P256.Signing.ECDSASignature(
                rawRepresentation: #require(Base64URL.decode(sent.text("signature")))
            )
            #expect(key.publicKey.isValidSignature(
                signature, for: ReceiptBatch.signedBytes(hub: hub, device: device, list: raw)
            ))
            #expect(sample.offsetMs == -1_500 && sample.errorMs == 21)
        }
    }

    @Test func sessionsAreProvedOverTheHostsBytes() throws {
        let file = try Vectors.shared("session")
        let session = try file.object("session")
        let bytes = try SessionProof.signIn.signedBytes(
            hub: HostId(hex: file.text("hub")), device: DeviceId(hex: session.text("device")), nonce: file.hex("nonce_hex")
        )
        #expect(try bytes == session.hex("framed_hex"))
    }

    @Test func thePairingDigitsAreTheHosts() throws {
        let file = try Vectors.object(Vectors.api("digits"))
        let signing = { (byte: UInt8) in try P256.Signing.PrivateKey(rawRepresentation: Data(repeating: byte, count: 32)).publicKey }
        let seal = try P256.KeyAgreement.PrivateKey(rawRepresentation: Data(repeating: 3, count: 32)).publicKey
        for (kind, presence) in [(DeviceKind.phone, try signing(2)), (.watch, nil)] as [(DeviceKind, P256.Signing.PublicKey?)] {
            let keys = try DeviceKeys(name: "iPhone", kind: kind, everyday: signing(1), presence: presence, seal: seal)
            let digits = PairingCode.digits(token: Data(repeating: 9, count: 32), keys: keys, nonce: Data(repeating: 8, count: 32))
            #expect(try digits == file.text(kind.rawValue))
        }
    }

    @Test func textIsCleanedAndCutLikeOnTheHost() throws {
        let file = try Vectors.object(Vectors.api("text"))
        for one in try file.list("cases") {
            let limit = try #require(one["limit"] as? Int)
            let raw = try one.text("text")
            let clean = SafeText.clean(raw)
            #expect(try clean.utf8.elementsEqual(one.text("clean").utf8))
            #expect(try SafeText.cut(clean, limit: limit).utf8.elementsEqual(one.text("cut").utf8))
            #expect(try SafeText.line(raw, limit: limit).utf8.elementsEqual(one.text("line").utf8))
        }
        let ranges = try #require(file["not_plain"] as? [[Int]])
        var refused = Set(ranges.flatMap { UInt32($0[0])...UInt32($0[1]) })
        for code in UInt32(0)...0x10FFFF {
            guard let scalar = Unicode.Scalar(code) else { continue }
            if SafeText.isPlain(scalar) == refused.contains(code) { Issue.record("U+\(String(code, radix: 16))") }
            refused.remove(code)
        }
    }

    private struct RandomCases: Decodable {
        struct Case: Decodable {
            let card: Card
            let answers: [Verdict]
        }

        struct Verdict: Decodable {
            let answer: AnswerEnvelope
            let misfit: String?
            let signed_sha256: String
        }

        let cases: [Case]
    }

    @Test func theHostsVerdictOnRandomAnswersIsOurs() throws {
        let words: [String: Misfit] = [
            "changed": .changed, "not_offered": .notOffered, "needs_more_trust": .needsMoreTrust,
        ]
        var seen: [Misfit?: Int] = [:]
        for one in try JSONDecoder().decode(RandomCases.self, from: Vectors.api("random")).cases {
            for answer in one.answers {
                #expect(Hex.encode(Framed.sha256(answer.answer.signedBytes)) == answer.signed_sha256)
                #expect(throws: Never.self) { try answer.answer.check() }
                let verdict = answer.answer.misfit(for: one.card)
                let host = answer.misfit.flatMap { words[$0] }
                // An answer with two faults: the host names the first it meets,
                // this package an impossible choice before a missing trust.
                #expect(verdict == host || (verdict == .notOffered && host == .needsMoreTrust))
                #expect((verdict == nil) == (host == nil))
                seen[verdict, default: 0] += 1
            }
        }
        #expect(seen.count == 4 && seen.values.allSatisfy { $0 >= 20 }, "\(seen)")
    }
}
