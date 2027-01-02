/// Tries the hub's addresses at nearly the same time and takes the first that
/// works, because a phone cannot know which network it is in: a dead address
/// tried alone would use up the seconds the owner has.
///
/// Taken out of the fork's `ComputerLink.race()`, with three changes: the next
/// address starts as soon as the one before has failed, the race may go on by
/// trying each address again, and it ends at its deadline even when an attempt
/// ignores that it was cancelled.
public struct OriginRace: Sendable {
    /// The head start of each address over the next.
    public static let stagger: Duration = .milliseconds(250)

    public enum Rounds: Hashable, Sendable {
        /// Every address once.
        case one
        /// Every address again and again, each at its own pace: a while after it
        /// failed, and also beside an attempt that has been silent for this long,
        /// because a connection may be dead without anybody noticing. Only for
        /// requests that may be repeated.
        case until(silence: Duration)
    }

    public enum Result<Value: Sendable>: Sendable {
        case won(address: String, value: Value)
        /// Every attempt failed.
        case lost([Failure])
        /// The deadline came first; `silent` attempts had not ended.
        case timedOut([Failure], silent: Int)
    }

    public struct Failure: Sendable {
        public let address: String
        public let error: any Error
    }

    private enum Event<Value: Sendable>: Sendable {
        case won(String, Value)
        /// The attempt with this number at the address with this index.
        case failed(Int, attempt: Int, any Error)
        /// The next address has waited long enough for the ones before.
        case next(Int)
        /// The attempt has been silent for too long, unless it has ended.
        case silent(Int, attempt: Int)
        /// The pause after that attempt is over.
        case again(Int, after: Int)
        case deadline
    }

    /// One address in the race.
    private struct Lane {
        /// Attempts so far. Only the newest one leads to another, so an address
        /// never has two of them planned.
        var attempts = 0
        var failures = 0
        /// Whether the newest attempt has ended.
        var ended = false
    }

    /// Failures kept, so that a long race with many attempts stays small.
    private static let maxFailures = 32
    /// The wait after an address has failed, growing.
    private static let pauses: [Duration] = [.milliseconds(500), .seconds(1), .seconds(2), .seconds(3)]

    private let pace: Pace

    public init(pace: Pace = .system) {
        self.pace = pace
    }

    public func run<Value: Sendable>(
        _ addresses: [String], within limit: Duration, rounds: Rounds = .one,
        attempt: @escaping @Sendable (String) async throws -> Value
    ) async -> Result<Value> {
        guard !addresses.isEmpty else { return .lost([]) }
        let (events, sink) = AsyncStream.makeStream(of: Event<Value>.self)
        let pace = pace
        let end = pace.elapsed() + limit
        var tasks: [Task<Void, Never>] = []
        // Tasks of their own rather than a group: a group waits for its slowest
        // child, and then the deadline would mean nothing.
        func wait(_ duration: Duration, then event: Event<Value>) {
            tasks.append(Task {
                guard (try? await pace.sleep(duration)) != nil else { return }
                sink.yield(event)
            })
        }
        defer {
            for task in tasks { task.cancel() }
            sink.finish()
        }

        var failures: [Failure] = []
        var running = 0
        var lanes = Array(repeating: Lane(), count: addresses.count)
        /// Addresses that have been tried at all.
        var opened = 0
        func start(_ index: Int) {
            lanes[index].attempts += 1
            lanes[index].ended = false
            running += 1
            let (address, number) = (addresses[index], lanes[index].attempts)
            tasks.append(Task {
                do {
                    sink.yield(.won(address, try await attempt(address)))
                } catch {
                    sink.yield(.failed(index, attempt: number, error))
                }
            })
            if case let .until(silence) = rounds { wait(silence, then: .silent(index, attempt: number)) }
        }
        /// Tries the next address for the first time and plans the one after it.
        func open() {
            start(opened)
            opened += 1
            if opened < addresses.count { wait(Self.stagger, then: .next(opened)) }
        }

        wait(limit, then: .deadline)
        open()
        return await withTaskCancellationHandler {
            for await event in events {
                // A device that slept finds all its timers overdue at once, in
                // any order. Nothing may start any more then.
                let over = pace.elapsed() >= end
                switch event {
                case let .won(address, value):
                    // Also when it is late: what has happened is worth knowing.
                    return .won(address: address, value: value)
                case let .failed(index, number, error):
                    running -= 1
                    failures.append(Failure(address: addresses[index], error: error))
                    if failures.count > Self.maxFailures { failures.removeFirst() }
                    guard !over else { break }
                    if opened < addresses.count { open() }
                    if case .until = rounds {
                        guard number == lanes[index].attempts else { break }
                        lanes[index].ended = true
                        let pause = Self.pauses[min(lanes[index].failures, Self.pauses.count - 1)]
                        lanes[index].failures += 1
                        wait(pause, then: .again(index, after: number))
                    } else if running == 0 {
                        return .lost(failures)
                    }
                case let .next(index):
                    if !over, index == opened { open() }
                case let .silent(index, number):
                    if !over, number == lanes[index].attempts, !lanes[index].ended { start(index) }
                case let .again(index, number):
                    if !over, number == lanes[index].attempts { start(index) }
                case .deadline:
                    return .timedOut(failures, silent: running)
                }
                if over { return .timedOut(failures, silent: running) }
            }
            return .timedOut(failures, silent: running)
        } onCancel: {
            sink.finish()
        }
    }
}
