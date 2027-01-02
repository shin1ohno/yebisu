import Foundation

/// What let a press through. The code that receives the press states it; the
/// rules for what it is worth are here and nowhere else.
public enum Gate: Hashable, Sendable {
    /// Nothing. An action that also works on a locked phone.
    case none
    /// The system asked for Face ID, Touch ID or the code when the device was
    /// locked: an action marked `.authenticationRequired`, an activity button
    /// that requires authentication, or the open app.
    case unlockedDevice
    /// The watch app found the watch on a wrist and unlocked.
    case unlockedWatch

    /// Presence is never proved by a gate. It has a key of its own.
    public var proves: TrustLevel {
        switch self {
        case .none: .locked
        case .unlockedDevice, .unlockedWatch: .unlocked
        }
    }
}

/// This device's signing keys, usually in its Secure Enclave.
public protocol AnswerSigner: Sendable {
    var device: DeviceId { get }
    /// False on a watch.
    var hasPresenceKey: Bool { get }
    /// 64 bytes `r || s`, ECDSA P-256 with SHA-256. `presence` uses the presence
    /// key, for which the system asks the person each time; the other levels use
    /// the everyday key.
    func sign(_ message: Data, level: TrustLevel) async throws -> Data
}

public enum SigningFailure: Error, Hashable, Sendable {
    /// The card does not offer this answer.
    case misfit(Misfit)
    /// The press came from a device that may have been locked.
    case needsUnlock
    /// Only the open app may give this answer, because it needs presence.
    case needsApp
    /// What would be allowed was not shown in full.
    case needsEvidence
    /// The Live Activity had shown the question for less than a second.
    case justChanged
    /// The person did not pass Face ID, Touch ID or the code.
    case declined
    /// The key cannot be used now, for example before the first unlock.
    case keyUnavailable
}

/// The complete text behind a card. It exists only when it is what the card's
/// hash covers.
public struct Evidence: Hashable, Sendable {
    public let hash: EvidenceHash
    public let text: String

    public init(_ text: String, for card: Card) throws {
        hash = try EvidenceHash(bytes: Framed.sha256(Data(text.utf8)))
        guard hash == card.evidence else { throw BellError.digest }
        self.text = text
    }
}

/// Turns what a person chose into a signed envelope, once per press.
public struct AnswerSigning: Sendable {
    private let signer: any AnswerSigner

    public init(signer: any AnswerSigner) {
        self.signer = signer
    }

    /// Signs `content` as the answer to exactly the card that was shown.
    ///
    /// The envelope claims the least level that the answer needs, so a press
    /// never vouches for more than it must. A choice that lets an agent do
    /// something dangerous is signed only in the open app, and only after the
    /// complete text was loaded: `evidence` is that text.
    public func sign(
        _ content: AnswerContent, for card: Card, on surface: Surface, gate: Gate,
        evidence: Evidence? = nil, request: RequestId = .random(), nowMs: UInt64
    ) async throws(SigningFailure) -> AnswerEnvelope {
        let level = try Self.level(of: content, for: card, on: surface, gate: gate, evidence: evidence)
        guard level < .presence || signer.hasPresenceKey else { throw .needsApp }
        var envelope = AnswerEnvelope(
            device: signer.device, level: level, question: card.question, host: card.host, digest: card.digest,
            answers: content.answers, reply: content.reply, request: request, sentMs: nowMs,
            surface: surface.rawValue, signature: ""
        )
        guard (try? envelope.check()) != nil else { throw .misfit(.notOffered) }
        let signature: Data
        do {
            signature = try await signer.sign(envelope.signedBytes, level: level)
        } catch let failure as SigningFailure {
            throw failure
        } catch {
            throw .keyUnavailable
        }
        guard signature.count == 64 else { throw .keyUnavailable }
        envelope.signature = Base64URL.encode(signature)
        return envelope
    }

    /// The level to claim, or why this answer may not be given here.
    public static func level(
        of content: AnswerContent, for card: Card, on surface: Surface, gate: Gate, evidence: Evidence? = nil
    ) throws(SigningFailure) -> TrustLevel {
        let need: TrustLevel
        do { need = try content.need(for: card) } catch { throw .misfit(error) }
        switch need {
        case .locked: return .locked
        case .unlocked:
            guard gate.proves >= .unlocked else { throw .needsUnlock }
            return .unlocked
        case .presence:
            guard surface == .app, gate.proves >= .unlocked else { throw .needsApp }
            if content.allowsSomething(in: card), evidence?.hash != card.evidence { throw .needsEvidence }
            return .presence
        }
    }
}

extension AnswerContent {
    /// Whether a picked choice lets the agent do something.
    public func allowsSomething(in card: Card) -> Bool {
        let picked = Set(answers.flatMap(\.choices))
        return card.choices.contains { $0.effect.allows && picked.contains($0.id) }
    }
}
