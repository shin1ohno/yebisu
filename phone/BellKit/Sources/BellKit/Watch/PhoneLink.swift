import Foundation
import Synchronization

/// Why a message to the iPhone brought no reply.
public enum PhoneLinkFailure: Error, Hashable, Sendable {
    /// It never left the watch.
    case notSent
    /// It may have arrived.
    case noReply
}

/// The way from the watch app to the iPhone app.
///
/// A message is delivered at once or not at all. An implementation must never keep
/// one for later: an answer that arrives minutes after the press is an answer
/// nobody remembers giving. It returns soon after its task is cancelled.
public protocol PhoneLink: Sendable {
    func send(_ message: Data) async throws(PhoneLinkFailure) -> Data
}

/// Waits for one of several callbacks. The first one counts, and a cancelled
/// waiter stops at once, whether or not a callback ever comes.
public final class FirstReply: Sendable {
    public typealias Answer = Result<Data, PhoneLinkFailure>

    private enum State {
        case empty
        case waiting(CheckedContinuation<Answer, Never>)
        case answered(Answer)
        case over
    }

    private let state = Mutex(State.empty)

    public init() {}

    public func resolve(_ answer: Answer) {
        let waiter = state.withLock { state -> CheckedContinuation<Answer, Never>? in
            switch state {
            case .empty: state = .answered(answer)
            case let .waiting(waiter):
                state = .over
                return waiter
            case .answered, .over: break
            }
            return nil
        }
        waiter?.resume(returning: answer)
    }

    /// Call it once.
    public func wait() async throws(PhoneLinkFailure) -> Data {
        let answer = await withTaskCancellationHandler {
            await withCheckedContinuation { waiter in
                let answer = state.withLock { state -> Answer? in
                    if case let .answered(answer) = state {
                        state = .over
                        return answer
                    }
                    state = .waiting(waiter)
                    return nil
                }
                if let answer { waiter.resume(returning: answer) }
            }
        } onCancel: {
            resolve(.failure(.noReply))
        }
        return try answer.get()
    }
}
