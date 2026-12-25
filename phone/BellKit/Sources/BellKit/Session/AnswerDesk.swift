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

    /// How a press or a question about one ended, and the answer it was about.
    private struct Done {
        let report: AnswerReport
        let content: AnswerContent
        let digest: CardDigest

        init(_ report: AnswerReport, _ press: Press) {
            self.report = report
            (content, digest) = (press.content, press.card.digest)
        }

        init(_ report: AnswerReport, _ envelope: AnswerEnvelope) {
            self.report = report
            (content, digest) = (envelope.content, envelope.digest)
        }
    }

    private let client: HubClient
    private let feed: HubFeed
    private let sender: AnswerSender
    private let signing: AnswerSigning
    private let stores: BellStores
    private let pace: Pace
    private var pressed: [QuestionId: Task<Done, Never>] = [:]
    private var carried: [RequestId: Task<AnswerReport, Never>] = [:]
    /// Envelopes that may have arrived, oldest first: this phone's own, and the
    /// watch's. Only these may be sent for their questions again. They hold the
    /// person's words, so they stay in memory.
    private var unknown: [QuestionId: [AnswerEnvelope]] = [:]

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
    /// be a matter of luck which. Whoever pressed something else than what counted
    /// must hear of it.
    public func answer(_ press: Press) async -> AnswerReport {
        let (question, card) = (press.card.question, press.card)
        if press.surface == .activity {
            let known = await client.clock
            let clock = known ?? stores.hub.clock(for: client.device)
            guard press.activity?.isSettled(for: question, clock: clock) == true else {
                return AnswerReport(.unsigned(.justChanged))
            }
        }
        guard let running = pressed[question] else { return await alone(question) { await $0.send(press) } }
        let first = await running.value
        let isSameCard = first.digest == card.digest
        guard first.report.tone == .success, !isSameCard || first.content != press.content else { return first.report }
        return AnswerReport(.outrun(by: isSameCard ? card.button(for: first.content) : nil))
    }

    /// Asks once more what became of an answer whose end nobody knows, by sending
    /// the same envelope again. `nil` when there is none.
    public func sendAgain(_ question: QuestionId) async -> AnswerReport? {
        await forgetDisproved(question)
        guard let envelopes = unknown[question], !envelopes.isEmpty else { return nil }
        return await alone(question) { await $0.ask(about: envelopes) }
    }

    /// Whether `sendAgain` could learn more.
    public func maySendAgain(_ question: QuestionId) -> Bool { unknown[question] != nil }

    /// Brings an envelope that the owner's watch signed to the hub, unchanged.
    /// The watch may hand over the same one twice.
    public func carry(_ envelope: AnswerEnvelope) async -> AnswerReport {
        if let running = carried[envelope.request] { return await running.value }
        let task = Task {
            await forgetDisproved(envelope.question)
            return await bring(envelope)
        }
        carried[envelope.request] = task
        defer { carried[envelope.request] = nil }
        return await task.value
    }

    private func alone(
        _ question: QuestionId, _ work: @escaping @Sendable (AnswerDesk) async -> Done
    ) async -> AnswerReport {
        if let running = pressed[question] { return await running.value.report }
        // A task of its own: a screen that goes away must not stop an answer
        // that is half sent.
        let task = Task { await work(self) }
        pressed[question] = task
        defer { pressed[question] = nil }
        return await task.value.report
    }

    private func send(_ press: Press) async -> Done {
        let question = press.card.question
        if await isUndecided(question) {
            // The first answer may have been applied, and a second one would then be
            // told that another device was faster. The same press asks about the first.
            let same = unknown[question]?.last { $0.content == press.content && $0.digest == press.card.digest }
            if let same { return Done(await bring(same), same) }
            // Something else was pressed, or the envelope went with its process. The
            // first one is not sent for it: it may not have arrived, and would count
            // now against the person's last word.
            await feed.look()
            guard await isListed(question) else { return Done(AnswerReport(.undecided), press) }
        }
        // Whatever was sent before did not arrive, and must not be sent any more.
        unknown[question] = nil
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
        return Done(await close(question, sent.envelope, sent.report, at: sent.answered), press)
    }

    private func bring(_ envelope: AnswerEnvelope) async -> AnswerReport {
        await feed.sending(envelope.question)
        let (report, address) = await sender.send(envelope, to: await client.addresses)
        return await close(envelope.question, envelope, report, at: address)
    }

    /// The newest goes first: it is the person's last word, and it counts now if none
    /// has arrived. When it came too late, an older one may be the reason, and sending
    /// that again only tells how it ended.
    private func ask(about envelopes: [AnswerEnvelope]) async -> Done {
        var done: Done?
        for envelope in envelopes.reversed() {
            let report = await bring(envelope)
            if let done, !report.settlesCopies { return done }
            let now = Done(report, envelope)
            guard case .decided(.closed) = report.end else { return now }
            // Nothing new when that one was too late as well.
            done = done ?? now
        }
        return done ?? Done(AnswerReport(.undecided), envelopes[0])
    }

    // MARK: Unknown ends

    /// Whether an answer from this device may have been applied, as far as anybody
    /// here knows.
    private func isUndecided(_ question: QuestionId) async -> Bool {
        if await feed.item(question)?.standing == .undecided { return true }
        guard unknown[question] != nil else { return false }
        return await !isListed(question)
    }

    /// Whether the hub has listed the question since the last answer to it ended.
    private func isListed(_ question: QuestionId) async -> Bool {
        switch await feed.item(question)?.standing {
        case .open, .hostUnreachable, .incomplete: true
        case .sending, .undecided, .ended, nil: false
        }
    }

    private func forgetDisproved(_ question: QuestionId) async {
        if unknown[question] != nil, await isListed(question) { unknown[question] = nil }
    }

    /// Everybody on this device learns how it ended. Returns what the person may be
    /// told: a try that got nowhere takes nothing back that was unknown before it.
    private func close(
        _ question: QuestionId, _ envelope: AnswerEnvelope?, _ report: AnswerReport, at address: String?
    ) async -> AnswerReport {
        let before = unknown[question] ?? []
        let others = before.filter { $0.request != envelope?.request }
        let isRepeated = others.count < before.count
        let provesNothing = isRepeated ? !report.settlesCopies : report.gotNowhere && !others.isEmpty
        let told = provesNothing ? AnswerReport(.undecided) : report
        if case let .decided(outcome) = told.end, let reason = outcome.endsQuestion {
            unknown[question] = nil
            try? stores.ledger.noteEnded(question, reason)
        } else if told.end != .undecided {
            unknown[question] = others.isEmpty ? nil : others
        } else if !provesNothing, let envelope {
            unknown[question] = before + [envelope]
        }
        await feed.took(unknown[question] == nil ? told : AnswerReport(.undecided), for: question)
        if let address { await client.answered(at: address) }
        return told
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
