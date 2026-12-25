import Foundation
import Synchronization
@testable import BellKit

/// A hub whose clock is right and which forgets a challenge after a minute, as
/// the host program does (`auth/session.rs`, `CHALLENGE_TTL_MS`).
final class StrictHub: HubTransport {
    struct State {
        var challenges: [String: Duration] = [:]
        var tokens: Set<String> = []
        var signIns = 0
        var batches: [Data] = []
        /// Batches that arrived, also those it refused.
        var uploads = 0
        var typed: Set<String> = []
        var cancelsInput = false
        var dead: Set<String> = []
        var refusesReceipts = false
        /// An older hub that does not know this event.
        var unknownEvent: Receipt.Event?
        var polls = 0
        var pings = 0
        var newsEveryTime = false
        /// Somebody has set the hub's clock.
        var aheadMs: UInt64 = 0
    }

    let time: VirtualTime
    let state = Mutex(State())

    init(_ time: VirtualTime) { self.time = time }

    var nowMs: UInt64 { start + time.now.milliseconds + state.withLock { $0.aheadMs } }

    func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        try await time.sleep(.milliseconds(5))
        if state.withLock({ $0.dead.contains(address) }) { throw TransportFailure.notConnected }
        let now = time.now
        let body = try request.body.map(Vectors.object) ?? [:]
        let path = String(request.path.split(separator: "?")[0])
        switch path {
        case "/v1/ping":
            state.withLock { $0.pings += 1 }
            return try reply(["hub": Sample.host.hex])
        case "/v1/session/challenge":
            let name = Base64URL.encode(RequestId.random().bytes)
            state.withLock { $0.challenges[name] = now }
            return try reply(["challenge": name, "nonce": Base64URL.encode(Data(repeating: 2, count: 32))])
        case "/v1/session":
            guard try proved(body, now) else { return refusal(401, "unauthorized") }
            let token = Base64URL.encode(RequestId.random().bytes)
            state.withLock {
                $0.signIns += 1
                $0.tokens.insert(token)
            }
            return try reply(["token": token, "expires_ms": nowMs + 43_200_000])
        case "/v1/receipts":
            let list = try JSONDecoder().decode([Receipt].self, from: body.json("receipts"))
            let refuses = state.withLock { state in
                state.uploads += 1
                return state.refusesReceipts || list.contains { $0.event == state.unknownEvent }
            }
            if refuses { return refusal(400, "malformed") }
            state.withLock { $0.batches.append(request.body ?? Data()) }
            return try reply([:])
        default: break
        }
        guard let bearer = request.bearer, state.withLock({ $0.tokens.contains(bearer) }) else {
            return refusal(401, "unauthorized")
        }
        switch path {
        case "/v1/elevate":
            return try proved(body, now) ? reply(["until_ms": nowMs + 300_000]) : refusal(401, "unauthorized")
        case "/v1/state":
            let rev = state.withLock { state in
                state.polls += 1
                return state.newsEveryTime ? state.polls : 1
            }
            return try reply(["rev": rev, "cards": [Any](), "hosts": [Any](), "recent": [Any]()])
        default:
            // As `http/terminal.rs`: a repeated number is refused, not typed again.
            let number = try body.text("request")
            let (new, cancelled) = state.withLock { state in
                defer { state.cancelsInput = false }
                return (state.typed.insert(number).inserted, state.cancelsInput)
            }
            if cancelled { throw TransportFailure.cancelledBySystem }
            return try new ? reply([:]) : refusal(409, "repeated")
        }
    }

    private func proved(_ body: [String: Any], _ now: Duration) throws -> Bool {
        let name = try body.text("challenge")
        guard let issued = state.withLock({ $0.challenges.removeValue(forKey: name) }) else { return false }
        return now - issued < .seconds(60)
    }

    private func reply(_ body: [String: Any]) throws -> HubReply {
        let whole = body.merging(["v": 1, "now_ms": nowMs]) { $1 }
        return HubReply(status: 200, body: try JSONSerialization.data(withJSONObject: whole))
    }

    private func refusal(_ status: Int, _ word: String) -> HubReply {
        HubReply(status: status, body: Data(#"{"v":1,"error":"\#(word)"}"#.utf8))
    }
}

/// Signs after a while: the prompt for Face ID waits for a person, and iOS may
/// suspend the app at any moment.
final class SlowSigner: AnswerSigner {
    let keys = SoftwareSigner()
    let time: VirtualTime
    let slow: TrustLevel
    /// How many signatures take so long.
    let left: Mutex<Int>

    init(time: VirtualTime, slow: TrustLevel, times: Int = 1) {
        self.time = time
        self.slow = slow
        left = Mutex(times)
    }

    var device: DeviceId { keys.device }
    var hasPresenceKey: Bool { true }

    func sign(_ message: Data, level: TrustLevel) async throws -> Data {
        let waits = level == slow && left.withLock { left in
            left -= 1
            return left >= 0
        }
        if waits { try await time.sleep(.seconds(70)) }
        return try await keys.sign(message, level: level)
    }
}

