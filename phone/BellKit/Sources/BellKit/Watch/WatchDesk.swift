import Foundation

/// Everything the watch app does through the iPhone, without any user interface.
///
/// The watch has no way of its own to a hub. It signs an answer with its own key
/// and hands the envelope to the phone, which can carry it and nothing else. What
/// a lost reply means is decided here: an answer that may have arrived is never
/// replaced by a second one, only asked about with the same bytes.
public actor WatchDesk {
    /// The phone tries for `AnswerSender.limit`, and iOS may have to start its app
    /// first. Whoever gives up earlier would call an answer lost that still counts.
    static let patience: Duration = AnswerSender.limit + .seconds(7)
    /// For the list, which can be asked for again.
    static let quick: Duration = .seconds(10)
    /// The owner has to look at the phone and confirm.
    static let enrolment: Duration = .seconds(90)

    /// Why the phone gave nothing.
    public enum Problem: Error, Hashable, Sendable {
        case phoneUnreachable
        /// This watch cannot say who it is.
        case keyUnavailable
        case refused(WatchRefusal)

        public var title: String {
            switch self {
            case .phoneUnreachable: "iPhoneに接続できません"
            case .keyUnavailable: "Apple Watchの鍵を使えません"
            case .refused(.notPaired): "ペアリングされていません"
            case .refused(.notEnrolled): "登録が必要です"
            case .refused(.needsPhone): "iPhoneで続けてください"
            case .refused(.declined): "登録しませんでした"
            case .refused(.failed): "ホストを確認できません"
            case .refused(.unreadable): "通信できません"
            }
        }

        public var message: String {
            switch self {
            case .phoneUnreachable: "iPhoneを近くに置いて、もう一度試してください。"
            case .keyUnavailable: "一度ロックを解除してから、もう一度試してください。"
            case let .refused(refusal): refusal.message
            }
        }
    }

    private struct Unknown {
        let envelope: AnswerEnvelope
        /// The number of the last message before its end was given up.
        let at: Int
    }

    private let link: any PhoneLink
    private let pace: Pace
    /// Counts messages, to tell what was asked before something from what was
    /// asked after it.
    private(set) var sent = 0
    private var running: [QuestionId: Task<WatchResult, Never>] = [:]
    /// Answers that may have arrived. They hold the person's words, so they stay in
    /// memory.
    private var unknown: [QuestionId: Unknown] = [:]

    public init(link: any PhoneLink, pace: Pace = .system) {
        self.link = link
        self.pace = pace
    }

    // MARK: Questions

    /// The open questions, as the phone knows them now. `signer` has the keys with which
    /// this watch was enrolled at `hub`; without them the phone says only what to do.
    public func questions(
        from hub: HostId?, signer: (any AnswerSigner)?
    ) async throws(Problem) -> WatchQuestions {
        var request = WatchRequest.refresh
        if let hub, let signer {
            guard let proof = try? await WatchProof.signed(by: signer, for: hub, nowMs: pace.wallMs())
            else { throw .keyUnavailable }
            request = .refreshAs(proof)
        }
        sent += 1
        let number = sent
        switch await exchange(request, within: Self.quick) {
        case let .success(.questions(questions)):
            // The phone keeps an answer of unknown end off its list until the hub
            // still names the question. WatchConnectivity delivers in order, so a
            // list asked for later cannot have overtaken the envelope.
            for entry in questions.entries where (unknown[entry.id]?.at ?? .max) < number { unknown[entry.id] = nil }
            return questions
        case let .success(.refused(refusal)): throw .refused(refusal)
        case .success: throw .refused(.unreadable)
        case .failure: throw .phoneUnreachable
        }
    }

    // MARK: Enrolment

    /// Has the phone vouch for this watch. Repeat it with the same keys: the hub
    /// then finds the watch again when only the reply was lost.
    public func enrol(_ keys: DeviceKeys) async throws(Problem) -> WatchPairing {
        sent += 1
        let request = WatchRequest.enrol(
            name: keys.name, everyday: Base64URL.encode(keys.everyday.x963Representation),
            seal: Base64URL.encode(keys.seal.x963Representation)
        )
        switch await exchange(request, within: Self.enrolment) {
        case let .success(.enrolled(device, hub)): return WatchPairing(hub: hub, device: device)
        case let .success(.refused(refusal)): throw .refused(refusal)
        case .success: throw .refused(.unreadable)
        case .failure: throw .phoneUnreachable
        }
    }

    // MARK: Answers

    /// Signs what the person chose and has the phone bring it to the hub. While one
    /// answer is on its way, another one for the same question sends nothing and
    /// learns the end of the first.
    public func answer(
        _ content: AnswerContent, to card: Card, gate: Gate, signer: any AnswerSigner
    ) async -> WatchResult {
        let question = card.question
        if let task = running[question] { return await task.value }
        // The first answer may have been applied. A new one could be the second.
        guard unknown[question] == nil else { return WatchResult(AnswerReport(.undecided), for: question) }
        return await alone(question) { await $0.sign(content, card, gate, signer) }
    }

    /// Asks once more how an answer ended, by handing over the same envelope. `nil`
    /// when there is none to ask about.
    public func askAgain(_ question: QuestionId) async -> WatchResult? {
        if let task = running[question] { return await task.value }
        guard let envelope = unknown[question]?.envelope else { return nil }
        return await alone(question) { await $0.bring(envelope, isFirst: false) }
    }

    private func alone(
        _ question: QuestionId, _ work: @escaping @Sendable (WatchDesk) async -> WatchResult
    ) async -> WatchResult {
        // A task of its own: a screen that goes away must not stop an answer that
        // is half sent.
        let task = Task { await work(self) }
        running[question] = task
        defer { running[question] = nil }
        return await task.value
    }

    private func sign(
        _ content: AnswerContent, _ card: Card, _ gate: Gate, _ signer: any AnswerSigner
    ) async -> WatchResult {
        let signing = AnswerSigning(signer: signer)
        do {
            let envelope = try await signing.sign(content, for: card, on: .watchApp, gate: gate, nowMs: pace.wallMs())
            return await bring(envelope, isFirst: true)
        } catch SigningFailure.needsUnlock {
            return WatchResult(notSent: Self.wrist, for: card.question)
        } catch SigningFailure.needsApp {
            return WatchResult(notSent: "この回答はiPhoneのアプリで行ってください。", for: card.question)
        } catch SigningFailure.keyUnavailable {
            return WatchResult(notSent: "このApple Watchの鍵を使えません。一度ロックを解除してください。", for: card.question)
        } catch {
            return WatchResult(AnswerReport(.unsigned(error)), for: card.question)
        }
    }

    /// Wrist detection fails without a passcode too, and nothing says which it was.
    private static let wrist = "Apple Watchを手首に着け、ロックを解除してください。パスコードの設定も必要です。"

    private func bring(_ envelope: AnswerEnvelope, isFirst: Bool) async -> WatchResult {
        let question = envelope.question
        sent += 1
        var result: WatchResult = switch await exchange(.answer(envelope), within: Self.patience) {
        case let .success(.answered(result)) where result.question == question: result
        case let .success(.refused(refusal)): WatchResult(notSent: refusal.message, for: question)
        case .failure(.notSent): WatchResult(notSent: Problem.phoneUnreachable.message, for: question)
        // A reply that nobody can read says nothing about the answer.
        case .success, .failure(.noReply): WatchResult(AnswerReport(.undecided), for: question)
        }
        // A second try that got nowhere says nothing about the first.
        if !isFirst, result.mayAnswerAgain { result = WatchResult(AnswerReport(.undecided), for: question) }
        unknown[question] = result.mayAskAgain ? Unknown(envelope: envelope, at: sent) : nil
        return result
    }

    // MARK: Messages

    /// One message and its reply, which is `nil` when it cannot be read: then the
    /// phone may have done what it was asked for all the same.
    private func exchange(
        _ request: WatchRequest, within limit: Duration
    ) async -> Result<WatchReply?, PhoneLinkFailure> {
        guard let message = try? WatchWire.encode(request) else { return .failure(.notSent) }
        let (link, pace) = (link, pace)
        let reply = await withTaskGroup(of: Result<Data, PhoneLinkFailure>.self) { group in
            group.addTask {
                do throws(PhoneLinkFailure) { return .success(try await link.send(message)) } catch { return .failure(error) }
            }
            group.addTask {
                try? await pace.sleep(limit)
                return .failure(.noReply)
            }
            let first = await group.next() ?? .failure(.noReply)
            group.cancelAll()
            return first
        }
        return reply.map { try? WatchWire.reply(from: $0) }
    }
}
