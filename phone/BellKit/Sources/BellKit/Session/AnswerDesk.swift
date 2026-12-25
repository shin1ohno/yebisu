/// The one place an answer leaves this device from, whether the person pressed a
/// notice, an activity, a screen, or a watch that hands its envelope over.
///
/// It takes one press at a time for each question, keeps the list of questions
/// informed, and writes the receipt. What an answer must prove, how often it is
/// sent and what the end means are decided by `AnswerSigning`, `AnswerSender` and
/// the host.
public actor AnswerDesk {
    public struct Press: Hashable, Sendable {
        public let content: AnswerContent
        /// The card exactly as the person saw it.
        public let card: Card
        public let surface: Surface
        public let gate: Gate
        /// The complete text, when it was shown. An answer that lets an agent do
        /// something dangerous is refused without it.
        public let evidence: Evidence?
        /// The push whose notice was pressed, when it was a notice.
        public let push: PushId?
        /// When it was pressed, for a button of the Live Activity. Without it such a
        /// press is refused.
        public let activity: ActivityPress?

        public init(
            _ content: AnswerContent, for card: Card, on surface: Surface, gate: Gate, evidence: Evidence? = nil,
            push: PushId? = nil, activity: ActivityPress? = nil
        ) {
            self.content = content
            self.card = card
            self.surface = surface
            self.gate = gate
            self.evidence = evidence
            self.push = push
            self.activity = activity
        }
    }

    private let client: HubClient
    private let feed: HubFeed
    private let sender: AnswerSender
    private let signing: AnswerSigning
    private let stores: BellStores
    private let pace: Pace
    private var pressed: [QuestionId: Task<AnswerReport, Never>] = [:]
    private var carried: [RequestId: Task<AnswerReport, Never>] = [:]
    /// Envelopes that may have arrived. Only these may be sent for their
    /// questions again. They hold the person's words, so they stay in memory.
    private var undecided: [QuestionId: AnswerEnvelope] = [:]

    init(
        client: HubClient, feed: HubFeed, sender: AnswerSender, signer: any AnswerSigner, stores: BellStores, pace: Pace
    ) {
        self.client = client
        self.feed = feed
        self.sender = sender
        signing = AnswerSigning(signer: signer)
        self.stores = stores
        self.pace = pace
    }

    /// Signs and sends what the person chose, and returns how it ended, at the
    /// latest `AnswerSender.limit` after it was signed.
    ///
    /// While a press is on its way, another one for the same question sends
    /// nothing and learns the end of the first: only one can count, and it would
    /// be a matter of luck which.
    public func answer(_ press: Press) async -> AnswerReport {
        if press.surface == .activity {
            let known = await client.clock
            let clock = known ?? stores.hub.clock(for: client.device)
            guard press.activity?.isSettled(for: press.card.question, clock: clock) == true else {
                return AnswerReport(.unsigned(.justChanged))
            }
        }
        return await alone(press.card.question) { await $0.send(press) }
    }

    /// Asks once more what became of an answer whose end nobody knows, by sending
    /// the same envelope again. `nil` when there is none.
    public func sendAgain(_ question: QuestionId) async -> AnswerReport? {
        guard let envelope = undecided[question] else { return nil }
        return await alone(question) { await $0.bring(envelope) }
    }

    /// Whether `sendAgain` could learn more.
    public func maySendAgain(_ question: QuestionId) -> Bool { undecided[question] != nil }

    /// Brings an envelope that the owner's watch signed to the hub, unchanged.
    /// The watch may hand over the same one twice.
    public func carry(_ envelope: AnswerEnvelope) async -> AnswerReport {
        if let running = carried[envelope.request] { return await running.value }
        let task = Task { await bring(envelope) }
        carried[envelope.request] = task
        defer { carried[envelope.request] = nil }
        return await task.value
    }

    private func alone(
        _ question: QuestionId, _ work: @escaping @Sendable (AnswerDesk) async -> AnswerReport
    ) async -> AnswerReport {
        if let running = pressed[question] { return await running.value }
        // A task of its own: a screen that goes away must not stop an answer
        // that is half sent.
        let task = Task { await work(self) }
        pressed[question] = task
        defer { pressed[question] = nil }
        return await task.value
    }

    private func send(_ press: Press) async -> AnswerReport {
        let question = press.card.question
        let atMs = pace.wallMs()
        let level = try? AnswerSigning.level(
            of: press.content, for: press.card, on: press.surface, gate: press.gate, evidence: press.evidence
        )
        // Before anything is sent, so that an answer that never arrives still
        // leaves a trace. With presence the person may yet decline.
        if let level, level < .presence { await note(press, atMs: atMs) }
        await feed.sending(question)
        let sent = await sender.answer(
            press.content, for: press.card, on: press.surface, gate: press.gate, evidence: press.evidence,
            signing: signing, to: await client.addresses
        )
        if level == .presence, sent.envelope != nil { await note(press, atMs: atMs) }
        await close(question, sent.envelope, sent.report, at: sent.answered)
        return sent.report
    }

    private func bring(_ envelope: AnswerEnvelope) async -> AnswerReport {
        await feed.sending(envelope.question)
        let (report, address) = await sender.send(envelope, to: await client.addresses)
        await close(envelope.question, envelope, report, at: address)
        return report
    }

    /// Everybody on this device learns how it ended.
    private func close(
        _ question: QuestionId, _ envelope: AnswerEnvelope?, _ report: AnswerReport, at address: String?
    ) async {
        undecided[question] = report.end == .undecided ? envelope : nil
        if case let .decided(outcome) = report.end, let reason = outcome.endsQuestion {
            try? stores.ledger.noteEnded(question, reason)
        }
        await feed.took(report, for: question)
        if let address { await client.answered(at: address) }
    }

    private func note(_ press: Press, atMs: UInt64) async {
        let question = press.card.question
        let known = await feed.item(question)?.push
        guard let push = press.push ?? known else { return }
        try? stores.receipts.note(
            .pressed, push: push, question: question, surface: Receipt.Surface(handling: press.surface), at: atMs
        )
    }
}
