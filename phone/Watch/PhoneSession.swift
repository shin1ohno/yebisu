import BellKit
import Foundation
import WatchConnectivity

/// The iPhone app through WatchConnectivity, by the one way that delivers now or
/// not at all: `sendMessageData`. It wakes the iPhone app in the background. The
/// transfers that WatchConnectivity would keep for later are never used, and
/// nothing of a question is left in its files.
///
/// Its callbacks arrive on a thread of WatchConnectivity.
final class PhoneSession: NSObject, PhoneLink, WCSessionDelegate {
    /// Right after a launch the iPhone counts as unreachable for a moment.
    private static let patience: Duration = .seconds(3)

    /// Says when the iPhone comes and goes.
    let changes: AsyncStream<Void>
    private let change: AsyncStream<Void>.Continuation

    override init() {
        (changes, change) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(1))
        super.init()
        WCSession.default.delegate = self
        WCSession.default.activate()
    }

    func send(_ message: Data) async throws(PhoneLinkFailure) -> Data {
        guard await isReachable() else { throw .notSent }
        let reply = FirstReply()
        WCSession.default.sendMessageData(
            message, replyHandler: { reply.resolve(.success($0)) }, errorHandler: { reply.resolve(.failure(Self.failure($0))) }
        )
        return try await reply.wait()
    }

    private func isReachable() async -> Bool {
        let start = ContinuousClock.now
        while true {
            let session = WCSession.default
            if session.activationState == .activated, session.isReachable { return true }
            guard ContinuousClock.now - start < Self.patience, !Task.isCancelled else { return false }
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    /// Only these say for certain that nothing was delivered.
    private static func failure(_ error: any Error) -> PhoneLinkFailure {
        guard let error = error as? WCError else { return .noReply }
        switch error.code {
        case .notReachable, .sessionNotActivated, .sessionNotSupported, .sessionMissingDelegate, .sessionInactive,
             .deviceNotPaired, .companionAppNotInstalled, .invalidParameter, .payloadTooLarge, .payloadUnsupportedTypes:
            return .notSent
        default: return .noReply
        }
    }

    func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: (any Error)?) {
        change.yield()
    }

    func sessionReachabilityDidChange(_ session: WCSession) { change.yield() }
}
