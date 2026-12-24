import Foundation

/// Time, replaceable in tests. Waiting and deadlines use a clock that nobody
/// sets and that goes on while the device sleeps. The wall clock is only
/// reported, in receipts and envelopes.
public struct Pace: Sendable {
    /// Time since some fixed moment; it never goes back.
    public var elapsed: @Sendable () -> Duration
    /// Throws when the task is cancelled.
    public var sleep: @Sendable (Duration) async throws -> Void
    /// Milliseconds since 1970, as this device believes.
    public var wallMs: @Sendable () -> UInt64

    public init(
        elapsed: @escaping @Sendable () -> Duration,
        sleep: @escaping @Sendable (Duration) async throws -> Void,
        wallMs: @escaping @Sendable () -> UInt64
    ) {
        self.elapsed = elapsed
        self.sleep = sleep
        self.wallMs = wallMs
    }

    public static let system: Self = {
        let start = ContinuousClock.now
        return Self(
            elapsed: { ContinuousClock.now - start },
            sleep: { try await Task.sleep(for: $0, clock: .continuous) },
            wallMs: { UInt64(max(0, Date().timeIntervalSince1970 * 1_000)) }
        )
    }()
}

extension Duration {
    /// Whole milliseconds, never negative.
    var milliseconds: UInt64 {
        let (seconds, attoseconds) = components
        guard seconds >= 0, attoseconds >= 0 else { return 0 }
        return UInt64(seconds) * 1_000 + UInt64(attoseconds / 1_000_000_000_000_000)
    }
}
