/// Tries the hub's addresses at nearly the same time and takes the first that
/// works, because a phone cannot know which network it is in: a dead address
/// tried alone would use up the seconds the owner has.
///
/// Taken out of the fork's `ComputerLink.race()`, with three changes: the next
/// address starts as soon as the one before has failed, the race may go on in
/// rounds, and it ends at its deadline even when an attempt ignores that it was
/// cancelled.
public struct OriginRace: Sendable {
    /// The head start of each address over the next.
    public static let stagger: Duration = .milliseconds(250)

    public enum Rounds: Hashable, Sendable {
        /// Every address once.
        case one
        /// Again when every attempt has failed, and also beside attempts that
        /// have been silent for this long: a connection may be dead without
        /// anybody noticing. Only for requests that may be repeated.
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
        case failed(String, any Error)
        /// Time to start the attempt with this number, if nobody has yet.
        case next(Int)
        case deadline
    }

    /// Failures kept, so that a long race over many rounds stays small.
    private static let maxFailures = 32
    /// The wait after a round in which everything failed, growing.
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
        var tasks: [Task<Void, Never>] = []
        // Tasks of their own rather than a group: a group waits for its slowest
        // child, and then the deadline would mean nothing.
        func wait(_ duration: Duration, then event: Event<Value>) {
            tasks.append(Task {
                guard (try? await pace.sleep(duration)) != nil else { return }
                sink.yield(event)
            })
        }
        func start(_ number: Int) {
            let address = addresses[number % addresses.count]
            tasks.append(Task {
                do {
                    sink.yield(.won(address, try await attempt(address)))
                } catch {
                    sink.yield(.failed(address, error))
                }
            })
        }
        defer {
            for task in tasks { task.cancel() }
            sink.finish()
        }

        wait(limit, then: .deadline)
        var failures: [Failure] = []
        var started = 0
        var running = 0
        var emptyRounds = 0
        /// Starts the next attempt and plans the one after it.
        func advance() {
            start(started)
            started += 1
            running += 1
            if started % addresses.count != 0 {
                wait(Self.stagger, then: .next(started))
            } else if case let .until(silence) = rounds {
                wait(silence, then: .next(started))
            }
        }

        advance()
        return await withTaskCancellationHandler {
            for await event in events {
                switch event {
                case let .won(address, value):
                    return .won(address: address, value: value)
                case .deadline:
                    return .timedOut(failures, silent: running)
                case let .next(number):
                    if number == started { advance() }
                case let .failed(address, error):
                    running -= 1
                    failures.append(Failure(address: address, error: error))
                    if failures.count > Self.maxFailures { failures.removeFirst() }
                    if started % addresses.count != 0 {
                        advance()
                    } else if running == 0 {
                        guard case .until = rounds else { return .lost(failures) }
                        wait(Self.pauses[min(emptyRounds, Self.pauses.count - 1)], then: .next(started))
                        emptyRounds += 1
                    }
                }
            }
            return .timedOut(failures, silent: running)
        } onCancel: {
            sink.finish()
        }
    }
}
