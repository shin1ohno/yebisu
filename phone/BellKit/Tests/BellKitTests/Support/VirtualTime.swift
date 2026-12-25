import Foundation
import Synchronization
import Testing
@testable import BellKit

/// A clock that stands still while the code under test runs, and jumps to the
/// next moment somebody waits for once nothing moves any more. A 15 second
/// deadline takes milliseconds, on a slow machine too.
final class VirtualTime: Sendable {
    private struct Sleeper {
        let wake: Duration
        let resume: CheckedContinuation<Void, any Error>
    }

    private struct State {
        var now = Duration.zero
        /// How much of it the device slept.
        var frozen = Duration.zero
        var wallMs = start
        var next = 0
        var sleepers: [Int: Sleeper] = [:]
        var cancelled: Set<Int> = []
    }

    private let state = Mutex(State())

    var now: Duration { state.withLock { $0.now } }

    var pace: Pace {
        Pace(
            elapsed: { self.now },
            sleep: { try await self.sleep($0) },
            wallMs: { self.state.withLock { $0.wallMs + $0.now.milliseconds } }
        )
    }

    /// Sets the wall clock, which must not change what anybody waits for.
    func setWall(_ ms: UInt64) { state.withLock { $0.wallMs = ms } }

    /// The device sleeps: time passes and nobody notices. Everything that was due
    /// meanwhile is overdue afterwards.
    func freeze(for duration: Duration) {
        state.withLock { state in
            state.now += duration
            state.frozen += duration
        }
    }

    func sleep(_ duration: Duration) async throws {
        let id = state.withLock { state in
            state.next += 1
            return state.next
        }
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (resume: CheckedContinuation<Void, any Error>) in
                let cancelled = state.withLock { state in
                    if state.cancelled.remove(id) != nil { return true }
                    state.sleepers[id] = Sleeper(wake: state.now + max(.zero, duration), resume: resume)
                    return false
                }
                if cancelled { resume.resume(throwing: CancellationError()) }
            }
        } onCancel: {
            let sleeper = state.withLock { state in
                let sleeper = state.sleepers.removeValue(forKey: id)
                if sleeper == nil { state.cancelled.insert(id) }
                return sleeper
            }
            sleeper?.resume.resume(throwing: CancellationError())
        }
    }

    /// Runs `work` and lets time pass until it returns, at most for `limit` of
    /// the time in which the device was awake.
    func run<T: Sendable>(
        within limit: Duration = .seconds(3_600), _ work: @escaping @Sendable () async throws -> T
    ) async throws -> T {
        let done = Mutex(false)
        let task = Task {
            defer { done.withLock { $0 = true } }
            return try await work()
        }
        var idle = 0
        while !done.withLock({ $0 }) {
            await settle()
            if done.withLock({ $0 }) { break }
            idle = jump() ? 0 : idle + 1
            if idle > 200 || state.withLock({ $0.now - $0.frozen }) > limit {
                Issue.record("nothing happens any more at \(now)")
                task.cancel()
                break
            }
        }
        return try await task.value
    }

    /// Lets everything run that can: tasks of the lowest priority get their turn
    /// only when no other is ready.
    private func settle() async {
        for _ in 0..<12 {
            await withTaskGroup(of: Void.self) { group in
                for _ in 0..<4 { group.addTask(priority: .low) { await Task.yield() } }
            }
            // Tests of screens run there, all of them on one thread.
            await MainActor.run {}
            try? await Task.sleep(for: .milliseconds(1))
        }
    }

    private func jump() -> Bool {
        let due = state.withLock { state -> [Sleeper] in
            guard let wake = state.sleepers.values.map(\.wake).min() else { return [] }
            state.now = max(state.now, wake)
            let ids = state.sleepers.filter { $0.value.wake <= state.now }.keys
            return ids.sorted().compactMap { state.sleepers.removeValue(forKey: $0) }
        }
        for sleeper in due { sleeper.resume.resume() }
        return !due.isEmpty
    }
}
