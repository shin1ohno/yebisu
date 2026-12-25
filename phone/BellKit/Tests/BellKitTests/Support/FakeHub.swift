import Foundation
import Synchronization
@testable import BellKit

/// A hub behind a network that does what a test wants. Its host decides like the
/// real one: the first answer to an open question counts, and a repeated request
/// gets its first result.
final class FakeHub: HubTransport {
    enum Path: Sendable {
        /// Delivers after this time and replies after the same time again.
        case works(Duration)
        case refuses
        /// Never answers, and stops when it is cancelled.
        case silent
        /// Never answers and does not notice that it was cancelled.
        case deaf
        /// The request arrives, the reply is lost.
        case losesReply(Duration)
        /// Another computer answers there.
        case stranger
        case status(Int, String, Duration)
        /// iOS cancels the first tries by itself.
        case cancelsFirst(Int)
    }

    struct State {
        var paths: [String: [Path]] = [:]
        var tries: [String: Int] = [:]
        var bodies: Set<Data> = []
        var attempts: [(address: String, at: Duration)] = []
        var decided: [RequestId: Outcome] = [:]
        var open: Set<QuestionId> = [byte(1)]
        var applied: [RequestId] = []
        var hostUnreachable = false
    }

    let time: VirtualTime
    let state = Mutex(State())

    /// Each address goes through its list of paths, one per try; the last one
    /// repeats.
    init(_ time: VirtualTime, _ paths: [String: [Path]]) {
        self.time = time
        state.withLock { $0.paths = paths }
    }

    func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        let path = state.withLock { state -> Path in
            let paths = state.paths[address] ?? [.refuses]
            let number = state.tries[address, default: 0]
            state.tries[address] = number + 1
            state.attempts.append((address, time.now))
            if let body = request.body { state.bodies.insert(body) }
            if case let .cancelsFirst(count) = paths[0] {
                return number < count ? paths[0] : .works(.milliseconds(20))
            }
            return paths[min(number, paths.count - 1)]
        }
        switch path {
        case .refuses: throw TransportFailure.notConnected
        case .stranger: throw TransportFailure.wrongHub
        case .cancelsFirst: throw TransportFailure.cancelledBySystem
        case .silent:
            try await time.sleep(.seconds(100_000))
            throw TransportFailure.interrupted
        case .deaf:
            await Task { try? await time.sleep(.seconds(90)) }.value
            throw TransportFailure.interrupted
        case let .works(delay):
            try await time.sleep(delay)
            let reply = try decide(request)
            try await time.sleep(delay)
            return reply
        case let .losesReply(delay):
            try await time.sleep(delay)
            _ = try decide(request)
            throw TransportFailure.interrupted
        case let .status(status, word, delay):
            try await time.sleep(delay)
            return HubReply(status: status, body: Data(#"{"v":1,"error":"\#(word)"}"#.utf8))
        }
    }

    private func decide(_ request: HubRequest) throws -> HubReply {
        guard request.path == "/v1/answer", let body = request.body else { return HubReply(status: 404, body: Data()) }
        let envelope = try AnswerEnvelope.decode(body)
        let outcome = state.withLock { state -> Outcome in
            if state.hostUnreachable { return .hostUnreachable }
            if let known = state.decided[envelope.request] { return known }
            let outcome: Outcome = state.open.remove(envelope.question) == nil ? .closed(.answered) : .applied
            if outcome == .applied { state.applied.append(envelope.request) }
            state.decided[envelope.request] = outcome
            return outcome
        }
        return try HubReply(status: 200, body: Self.reply(envelope, outcome))
    }

    static func reply(_ envelope: AnswerEnvelope, _ outcome: Outcome) throws -> Data {
        var reply = try Vectors.object(JSONEncoder().encode(outcome))
        reply.merge(["v": 1, "request": envelope.request.hex, "question": envelope.question.hex, "now_ms": start]) { $1 }
        return try JSONSerialization.data(withJSONObject: reply)
    }
}
