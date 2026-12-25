import Foundation
import Synchronization
import Testing
@testable import BellKit

/// Counts what goes to a sample hub, and holds or breaks it when a test wants.
final class Tap: HubTransport {
    struct State {
        var paths: [String] = []
        var answers: [Data] = []
        var hold: Duration = .zero
        var failure: TransportFailure?
        /// What breaks never comes to the hub. Without it only the reply is lost.
        var losesRequests = false
        /// Takes the place of the hub's reply to an answer.
        var answer: HubReply?
    }

    let hub: SampleHub
    let time: VirtualTime
    let state = Mutex(State())

    init(_ hub: SampleHub, _ time: VirtualTime) { (self.hub, self.time) = (hub, time) }

    func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        let now = state.withLock { state in
            state.paths.append(String(request.path.prefix { $0 != "?" }))
            if request.path == "/v1/answer", let body = request.body { state.answers.append(body) }
            return state
        }
        try await time.sleep(now.hold)
        let arrives = now.failure == nil || (now.failure != .notConnected && !now.losesRequests)
        let reply = arrives ? try await hub.send(request, to: address) : nil
        if let failure = now.failure { throw failure }
        if request.path == "/v1/answer", let answer = now.answer { return answer }
        return try #require(reply)
    }

    func count(_ path: String) -> Int { state.withLock { $0.paths.count { $0 == path } } }
}
