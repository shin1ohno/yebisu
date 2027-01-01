import Foundation

/// An iPhone that exists only in the watch app, for a developer's Simulator and
/// for screenshots. The hub behind it is `SampleHub`, so everything above the link
/// runs as it does for the owner.
public struct SamplePhone: PhoneLink {
    private let hub: SampleHub

    public init(_ hub: SampleHub) {
        self.hub = hub
    }

    /// As the owner's watch after it was enrolled.
    public static let pairing = WatchPairing(hub: SampleWorld.hub, device: SampleWorld.device)

    public func send(_ message: Data) async throws(PhoneLinkFailure) -> Data {
        guard hub.scene != .offline else { throw .notSent }
        do {
            return try WatchWire.encode(try await reply(to: WatchWire.request(from: message)))
        } catch {
            throw .noReply
        }
    }

    private func reply(to request: WatchRequest) async throws -> WatchReply {
        switch request {
        case .refresh: return .refused(.notEnrolled)
        case .refreshAs:
            let call = HubAPI.state(since: nil, wait: .zero)
            let state = try call.value(of: try await hub.send(call.request, to: ""))
            var inbox = QuestionInbox()
            inbox.take(state, askedAt: inbox.ask())
            return .questions(WatchQuestions(inbox, of: SampleWorld.hub, hubNowMs: state.nowMs))
        case .enrol: return .enrolled(device: SampleWorld.device, hub: SampleWorld.hub)
        case let .answer(envelope):
            let call = try HubAPI.answer(envelope)
            let decision = try call.value(of: try await hub.send(call.request, to: ""))
            return .answered(WatchResult(AnswerReport(.decided(decision.outcome)), for: envelope.question))
        }
    }
}
