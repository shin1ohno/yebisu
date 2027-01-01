import Foundation
import Synchronization
@testable import BellKit

/// An iPhone behind a link that does what a test wants. Its hub decides like the
/// real one: a repeated request gets its first result.
final class FakePhone: PhoneLink {
    enum Path: Sendable {
        /// Delivers after this time and replies after the same time again.
        case works(Duration)
        case unreachable
        /// The message arrives, the reply does not. It ends only when cancelled.
        case losesReply
        /// The message arrives, and the reply is something else.
        case says(WatchReply)
        case garbage
    }

    struct State {
        var paths: [Path]
        var arrived: [Data] = []
        var decided: [RequestId: Outcome] = [:]
        var open: [Card] = []
    }

    let time: VirtualTime
    let state: Mutex<State>

    /// Goes through the list of paths, one per message; the last one repeats.
    init(_ time: VirtualTime, _ paths: Path..., open: [Card] = []) {
        self.time = time
        state = Mutex(State(paths: paths, open: open))
    }

    var arrived: [Data] { state.withLock { $0.arrived } }

    func send(_ message: Data) async throws(PhoneLinkFailure) -> Data {
        let path = state.withLock { $0.paths.count > 1 ? $0.paths.removeFirst() : $0.paths[0] }
        do {
            switch path {
            case .unreachable: throw PhoneLinkFailure.notSent
            case let .works(delay):
                try await time.sleep(delay)
                let reply = try take(message)
                try await time.sleep(delay)
                return try WatchWire.encode(reply)
            case .losesReply:
                _ = try take(message)
                try await time.sleep(.seconds(100_000))
                throw PhoneLinkFailure.noReply
            case let .says(reply):
                _ = try take(message)
                return try WatchWire.encode(reply)
            case .garbage:
                _ = try take(message)
                return Data("?".utf8)
            }
        } catch {
            throw error as? PhoneLinkFailure ?? .noReply
        }
    }

    private func take(_ message: Data) throws -> WatchReply {
        let request = try WatchWire.request(from: message)
        return state.withLock { state in
            state.arrived.append(message)
            switch request {
            case .refresh: return .refused(.notEnrolled)
            case .refreshAs:
                var inbox = QuestionInbox()
                inbox.take(Sample.state(state.open), askedAt: inbox.ask())
                return .questions(WatchQuestions(inbox, of: Sample.host, hubNowMs: start))
            case .enrol: return .enrolled(device: Sample.device, hub: Sample.host)
            case let .answer(envelope):
                let outcome = state.decided[envelope.request] ?? (state.decided.isEmpty ? .applied : .closed(.answered))
                state.decided[envelope.request] = outcome
                return .answered(WatchResult(AnswerReport(.decided(outcome)), for: envelope.question))
            }
        }
    }
}
