#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
@testable import BellKit

let start: UInt64 = 1_798_104_297_000

enum Sample {
    static let host: HostId = byte(0xA1)
    static let device: DeviceId = byte(0xD1)

    static func choice(_ id: String, _ effect: CardChoice.Effect, _ need: TrustLevel = .locked, label: String? = nil) -> CardChoice {
        CardChoice(id: id, label: label ?? "選択 \(id)", effect: effect, need: need)
    }

    static func card(
        _ question: UInt8 = 1, kind: Card.Kind = .approval, title: String = "Bash", body: String = "git push",
        bodyCut: Bool = false, parts: [CardPart]? = nil, reply: ReplyNeed = .unlocked, host: HostId = host,
        askedMs: UInt64 = start, evidence: String = "git push origin main"
    ) throws -> Card {
        try Card(
            question: byte(question), host: host, hostName: "pro-dev", agent: "claude", place: "yebisu", kind: kind,
            title: title, body: body, bodyCut: bodyCut, parts: parts ?? [permission()], reply: reply,
            evidence: EvidenceHash(bytes: Framed.sha256(Data(evidence.utf8))), askedMs: askedMs,
            expiresMs: askedMs + 86_400_000
        )
    }

    static func permission(_ allow: TrustLevel = .unlocked, deny: TrustLevel = .locked, more: Bool = false) -> CardPart {
        let lasting = more ? [choice("c3", .allowMore, .presence, label: "今後も許可")] : []
        return CardPart(
            text: "このコマンドを実行しますか？",
            choices: [choice("c1", .allow, allow, label: "許可"), choice("c2", .deny, deny, label: "拒否")] + lasting
        )
    }

    static func picks(_ count: Int, multi: Bool = false, custom: Bool = true, need: TrustLevel = .locked) -> CardPart {
        CardPart(
            header: "保存先", text: "どれを使いますか？", multi: multi, custom: custom,
            choices: (0..<count).map { choice("c\($0 + 1)", .pick, need, label: "案\($0 + 1)") }
        )
    }

    static func alert(_ content: PushAlert.Content, _ question: UInt8 = 1, seq: UInt64 = 1, open: Int = 1, nowMs: UInt64 = start) -> PushAlert {
        PushAlert(push: byte(UInt8(truncatingIfNeeded: seq)), seq: seq, question: byte(question), content: content, open: open, nowMs: nowMs)
    }

    static func state(
        _ cards: [Card], rev: UInt64 = 1, nowMs: UInt64 = start, reachable: Bool = true, recent: [RecentQuestion] = [], cut: Bool = false
    ) -> HubState {
        let host = FleetHost(host: host, name: "pro-dev", epoch: byte(7), reachable: reachable, agents: [])
        return HubState(rev: rev, nowMs: nowMs, cards: cards, hosts: [host], recent: recent, cut: cut)
    }
}

/// Keys that lie in memory, as in the Simulator.
struct SoftwareSigner: AnswerSigner {
    var device = Sample.device
    var everyday = P256.Signing.PrivateKey()
    var presence: P256.Signing.PrivateKey? = P256.Signing.PrivateKey()

    var hasPresenceKey: Bool { presence != nil }

    func sign(_ message: Data, level: TrustLevel) async throws -> Data {
        guard let key = level == .presence ? presence : everyday else { throw SigningFailure.keyUnavailable }
        return try key.signature(for: message).rawRepresentation
    }

    func verifies(_ envelope: AnswerEnvelope) throws -> Bool {
        guard let raw = Base64URL.decode(envelope.signature), let key = envelope.level == .presence ? presence : everyday
        else { return false }
        return key.publicKey.isValidSignature(try P256.Signing.ECDSASignature(rawRepresentation: raw), for: envelope.signedBytes)
    }
}

/// Seals as a hub does.
func seal(_ plain: Data, to device: P256.KeyAgreement.PublicKey, purpose: Seal.Purpose = .alert) throws -> String {
    let once = P256.KeyAgreement.PrivateKey()
    let point = once.publicKey.x963Representation
    let info = Data(purpose.rawValue.utf8)
    let key = try once.sharedSecretFromKeyAgreement(with: device).hkdfDerivedSymmetricKey(
        using: SHA256.self, salt: point + device.x963Representation, sharedInfo: info, outputByteCount: 32
    )
    let box = try AES.GCM.seal(plain, using: key, authenticating: info)
    return Base64URL.encode(point + Data(box.nonce) + box.ciphertext + box.tag)
}

/// The plaintext of an alert, as the hub writes it.
func plaintext(_ alert: PushAlert) throws -> Data {
    struct Plain: Encodable {
        let v = 1
        let push: PushId
        let seq: UInt64
        let type: String
        let card: Card?
        let brief: Brief?
        let question: QuestionId
        let result: ClosedReason?
        let open: Int
        let now_ms: UInt64
    }
    let (type, card, brief, result): (String, Card?, Brief?, ClosedReason?) = switch alert.content {
    case let .ask(card): ("ask", card, nil, nil)
    case let .askBriefly(brief): ("ask", nil, brief, nil)
    case let .gone(reason, about): ("gone", nil, about, reason)
    }
    return try BoundedJSON.encode(Plain(
        push: alert.push, seq: alert.seq, type: type, card: card, brief: brief, question: alert.question,
        result: result, open: alert.open, now_ms: alert.nowMs
    ))
}

/// An empty folder that is gone after the test.
final class Scratch: Sendable {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("bellkit-\(UUID().uuidString)")
    deinit { try? FileManager.default.removeItem(at: url) }
}
