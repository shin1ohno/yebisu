import Foundation
import Synchronization
@testable import BellKit

/// A terminal behind a hub that does what a test wants. It holds a poll as a real
/// one does and writes down what was typed.
final class FakeTerminal: TerminalHub {
    enum Reply: Sendable {
        case works(Duration)
        case refuses(Int, String)
        case fails(TransportFailure)
        /// Never answers, and stops when it is cancelled.
        case silent
    }

    struct State {
        var rev: UInt64 = 1
        var text = "❯ "
        /// One per poll and per input; the last one repeats.
        var polls: [Reply] = [.works(.milliseconds(20))]
        var inputs: [Reply] = [.works(.milliseconds(20))]
        /// The hub answers polls at once, whatever they ask for.
        var isHasty = false
        var elevation: Duration = .seconds(300)
        var refusesElevation: SigningFailure?
        var elevationTakes: Duration = .milliseconds(500)
        var asked: [(at: Duration, wait: UInt64, timeout: Duration)] = []
        /// What arrived, and when.
        var typed: [(at: Duration, send: TermInput.Send)] = []
        var requests: [String] = []
        var elevations = 0
    }

    let time: VirtualTime
    let state = Mutex(State())

    init(_ time: VirtualTime) { self.time = time }

    var keys: [String] {
        state.withLock { state in
            state.typed.flatMap { typed -> [String] in
                switch typed.send {
                case let .keys(keys): keys
                case let .paste(text): [text]
                }
            }
        }
    }

    func change(to text: String) {
        state.withLock { state in
            state.rev += 1
            state.text = text
        }
    }

    func elevate() async throws -> Elevation {
        let (takes, refusal, lasts) = state.withLock { state in
            state.elevations += 1
            return (state.elevationTakes, state.refusesElevation, state.elevation)
        }
        try await time.sleep(takes)
        if let refusal { throw refusal }
        let json = #"{"now_ms":1000,"until_ms":\#(1_000 + lasts.milliseconds)}"#
        return try JSONDecoder().decode(Elevation.self, from: Data(json.utf8))
    }

    func call<Value: Sendable>(_ call: HubCall<Value>) async throws -> Value {
        try call.value(of: call.request.method == .get ? await poll(call.request) : await input(call.request))
    }

    private func poll(_ request: HubRequest) async throws -> HubReply {
        let (since, wait) = (Self.number("since", request.path), Self.number("wait", request.path) ?? 0)
        let reply = state.withLock { state -> Reply in
            state.asked.append((time.now, wait, request.timeout))
            return state.polls.count > 1 ? state.polls.removeFirst() : state.polls[0]
        }
        guard case let .works(delay) = reply else { return try await Self.refuse(reply, time) }
        try await time.sleep(delay)
        for _ in 0..<(wait * 4) {
            guard state.withLock({ $0.rev == since && !$0.isHasty }) else { break }
            try await time.sleep(.milliseconds(250))
        }
        let (rev, text) = state.withLock { ($0.rev, $0.text) }
        return HubReply(status: 200, body: Data(#"{"v":1,"rev":\#(rev),"columns":80,"rows":[[{"text":"\#(text)"}]],"now_ms":1}"#.utf8))
    }

    private func input(_ request: HubRequest) async throws -> HubReply {
        struct Body: Decodable {
            let keys: [String]?
            let text: String?
            let request: String
        }
        let body = try JSONDecoder().decode(Body.self, from: request.body ?? Data())
        let reply = state.withLock { state -> Reply in
            state.requests.append(body.request)
            return state.inputs.count > 1 ? state.inputs.removeFirst() : state.inputs[0]
        }
        guard case let .works(delay) = reply else { return try await Self.refuse(reply, time) }
        try await time.sleep(delay)
        state.withLock { $0.typed.append((time.now, body.keys.map(TermInput.Send.keys) ?? .paste(body.text ?? ""))) }
        return HubReply(status: 200, body: Data(#"{"v":1,"now_ms":1}"#.utf8))
    }

    private static func refuse(_ reply: Reply, _ time: VirtualTime) async throws -> HubReply {
        try await time.sleep(.milliseconds(10))
        switch reply {
        case let .refuses(status, word): return HubReply(status: status, body: Data(#"{"v":1,"error":"\#(word)"}"#.utf8))
        case let .fails(failure): throw failure
        case .silent, .works:
            try await time.sleep(.seconds(100_000))
            throw TransportFailure.interrupted
        }
    }

    private static func number(_ name: String, _ path: String) -> UInt64? {
        path.split(separator: "?").last?.split(separator: "&").first { $0.hasPrefix("\(name)=") }
            .flatMap { UInt64($0.dropFirst(name.count + 1)) }
    }
}
