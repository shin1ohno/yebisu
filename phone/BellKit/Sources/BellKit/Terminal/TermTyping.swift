import Foundation
import Observation

/// What a terminal needs of its hub. `HubClient` is one, and so is whatever the
/// app puts before it.
public protocol TerminalHub: Sendable {
    func call<Value: Sendable>(_ call: HubCall<Value>) async throws -> Value
    /// Proves that a person is there, for a few minutes of typing.
    func elevate() async throws -> Elevation
}

extension HubClient: TerminalHub {}

/// Types into one terminal for the person who looks at it, in the order of the
/// presses and one request at a time.
///
/// None of it is an answer: keys reach whatever has the focus when they arrive,
/// and nothing checks which question that is. So this errs on the side of not
/// typing. It starts locked, types only while the person sees the present screen,
/// never repeats a request, and never types what had to wait: a key belongs to
/// the screen it was pressed for. When one input fails, all that were pressed
/// after it are dropped, because an Enter without the arrow before it would
/// confirm something else.
///
/// The queue with its gathering of keys follows the fork's `TermTyping`.
@MainActor
@Observable
public final class TermTyping {
    public enum Access: Hashable, Sendable {
        case locked
        /// The system asks for Face ID, Touch ID or the code.
        case asking
        case open
    }

    public enum Problem: Sendable {
        /// Nothing was typed, for this reason.
        case failed(any Error)
        /// Something was sent, and nobody knows whether it was typed.
        case unanswered
        /// It waited too long for the input before it and was not sent.
        case late
        /// More was pressed than can wait.
        case full
        /// The text is longer than `TermInput.maxMessage`.
        case tooLong
        /// The time for typing is over.
        case expired
    }

    /// The longest one request may take, with finding the hub again.
    static let limit: Duration = .seconds(6)
    /// The longest an input may wait for the one before it.
    static let patience: Duration = .seconds(3)
    /// Between a text and the key after it. A program that does not know pastes
    /// would otherwise read an Enter as a line of the text; Herdr waits as long.
    static let settling: Duration = .milliseconds(300)
    /// Requests that may wait.
    static let room = 16
    /// Typing ends this much before the hub ends it.
    static let margin: Duration = .seconds(15)
    /// The hub gives five minutes. A hub that says more is not believed.
    static let longest: Duration = .seconds(300)

    public private(set) var access = Access.locked
    /// What went wrong last. The next input that works clears it.
    public private(set) var problem: Problem?
    /// An input is on its way.
    public private(set) var isSending = false
    /// The screen on the display is the present one. `TermSession` knows.
    var isLive = false
    /// Called when the lock moves, because an open one needs a closer look at the
    /// screen.
    @ObservationIgnored var lockMoved: (@MainActor () -> Void)?

    /// Whether a press does anything now.
    public var canType: Bool { access == .open && isLive }

    private struct Input {
        var send: TermInput.Send
        /// When its first key was pressed.
        let at: Duration
        /// Told whether the host took it.
        let done: (@MainActor (Bool) -> Void)?
    }

    private let agent: Agent.ID
    private let host: HostId
    private let hub: any TerminalHub
    private let pace: Pace
    private var queue: [Input] = []
    /// Until when the last text settles.
    private var settled: Duration = .zero
    /// Goes up whenever the lock moves, so that a late Face ID opens nothing.
    private var turn = 0
    private var until: Duration = .zero
    private var clock: Task<Void, Never>?

    init(_ agent: Agent.ID, on host: HostId, hub: any TerminalHub, pace: Pace) {
        self.agent = agent
        self.host = host
        self.hub = hub
        self.pace = pace
    }

    // MARK: The lock

    /// Asks the person to prove that they are there. Typing is open until the time
    /// is over or `lock` is called.
    public func unlock() async {
        guard access == .locked, isLive else { return }
        access = .asking
        problem = nil
        turn += 1
        lockMoved?()
        let turn = turn
        do {
            let elevation = try await hub.elevate()
            guard turn == self.turn else { return }
            let lasts = min(elevation.lasts, Self.longest) - Self.margin
            guard lasts > .zero else { return end(.expired) }
            access = .open
            until = pace.elapsed() + lasts
            let pace = pace
            clock = Task { [weak self] in
                try? await pace.sleep(lasts)
                guard !Task.isCancelled, let self, turn == self.turn else { return }
                self.end(.expired)
            }
        } catch {
            guard turn == self.turn else { return }
            end(.failed(error))
        }
    }

    /// Ends typing: the person said so, left the terminal or left the app. What
    /// has not been sent never will be.
    public func lock() {
        end(nil)
    }

    private func end(_ problem: Problem?) {
        turn += 1
        clock?.cancel()
        clock = nil
        let moves = access != .locked
        access = .locked
        drop(problem)
        if moves { lockMoved?() }
    }

    // MARK: Input

    /// Presses a key of the key bar.
    public func press(_ key: TermKey) {
        guard key.special == nil else { return }
        add([.keys(key.keys)], done: nil)
    }

    /// Types a text without pressing Enter behind it. Returns whether the host
    /// took all of it; otherwise the person keeps the text.
    public func enter(_ text: String) async -> Bool {
        let pieces = TermInput.message(text)
        guard !pieces.isEmpty else {
            if text.utf8.count > TermInput.maxMessage { problem = .tooLong }
            return false
        }
        return await withCheckedContinuation { answer in
            add(pieces) { answer.resume(returning: $0) }
        }
    }

    private func add(_ sends: [TermInput.Send], done: (@MainActor (Bool) -> Void)?) {
        // The clock may have been late, when the device slept.
        if access == .open, pace.elapsed() >= until { end(.expired) }
        guard canType else {
            done?(false)
            return
        }
        // Keys pressed while a request is out go together in the next one.
        if done == nil, sends.count == 1, case let .keys(more) = sends[0], let last = queue.last, last.done == nil,
           case let .keys(waiting) = last.send, waiting.count + more.count <= TermInput.maxKeys {
            queue[queue.count - 1].send = .keys(waiting + more)
            return
        }
        guard queue.count + sends.count <= Self.room else {
            // Not only this one: what is pressed next may build on it.
            drop(.full)
            done?(false)
            return
        }
        let now = pace.elapsed()
        for (index, send) in sends.enumerated() {
            queue.append(Input(send: send, at: now, done: index == sends.count - 1 ? done : nil))
        }
        guard !isSending else { return }
        isSending = true
        Task { await drain() }
    }

    private func drain() async {
        while !queue.isEmpty {
            let next = queue.removeFirst()
            var problem: Problem?
            if pace.elapsed() - next.at > Self.patience {
                problem = .late
            } else {
                let rest = settled - pace.elapsed()
                if rest > .zero, case .keys = next.send { try? await pace.sleep(rest) }
                problem = await type(next.send)
                if case .paste = next.send { settled = pace.elapsed() + Self.settling }
            }
            next.done?(problem == nil)
            guard let problem else {
                // Unless it was the time that ran out meanwhile.
                if access == .open { self.problem = nil }
                continue
            }
            if case .expired = problem { end(.expired) } else { drop(problem) }
        }
        isSending = false
    }

    /// Sends one input. Returns what went wrong.
    private func type(_ send: TermInput.Send) async -> Problem? {
        do {
            let call = try HubAPI.input(send, to: agent, on: host, request: .random())
            let (hub, pace) = (hub, pace)
            let arrived = try await withThrowingTaskGroup(of: Bool.self) { group in
                group.addTask {
                    _ = try await hub.call(call)
                    return true
                }
                group.addTask {
                    try await pace.sleep(Self.limit)
                    return false
                }
                defer { group.cancelAll() }
                return try await group.next() ?? false
            }
            return arrived ? nil : .unanswered
        } catch let refusal as HubRefusal where refusal.word == "needs_presence" {
            return .expired
        } catch let refusal as HubRefusal where refusal.word == "repeated" {
            // iOS cancelled the request and it was sent again; the first one had
            // arrived all the same.
            return .unanswered
        } catch let refusal as HubRefusal where refusal.status >= 500 && refusal.status != 503 {
            // It broke on the way behind the hub.
            return .unanswered
        } catch TransportFailure.interrupted, TransportFailure.cancelledBySystem {
            return .unanswered
        } catch is CancellationError {
            return .unanswered
        } catch {
            return .failed(error)
        }
    }

    /// Forgets everything that waits.
    private func drop(_ problem: Problem?) {
        let dropped = queue
        queue = []
        self.problem = problem
        for input in dropped { input.done?(false) }
    }
}
