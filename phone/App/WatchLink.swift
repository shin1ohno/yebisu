import BellKit
import UIKit
import WatchConnectivity

/// The iPhone's end of the watch app. It carries messages and decides nothing: the
/// watch signs its answers itself, and the host checks them.
///
/// The watch wakes this app in the background, so everything but enrolling works
/// without a window. WatchConnectivity calls from a thread of its own.
final class WatchLink: NSObject, WCSessionDelegate, Sendable {
    static let shared = WatchLink()

    /// How long the watch waits for news of the hub before it gets what this phone
    /// knows already. It asks again by itself.
    private static let patience: Duration = .seconds(4)

    /// Called once at launch, with or without a window. The message that started the
    /// app waits for it.
    func start() {
        guard WCSession.isSupported() else { return }
        WCSession.default.delegate = self
        WCSession.default.activate()
    }

    func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: (any Error)?) {}

    func sessionDidBecomeInactive(_ session: WCSession) {}

    /// The owner put on another watch.
    func sessionDidDeactivate(_ session: WCSession) { session.activate() }

    func session(_ session: WCSession, didReceiveMessageData messageData: Data, replyHandler: @escaping (Data) -> Void) {
        let handler = ReplyHandler(send: replyHandler)
        Task {
            await BackgroundTime.during("watch") {
                let reply = await Self.reply(to: messageData)
                // An empty reply counts as one that nobody can read, never as a result.
                handler.send((try? WatchWire.encode(reply)) ?? Data())
            }
        }
    }

    private static func reply(to message: Data) async -> WatchReply {
        guard let request = try? WatchWire.request(from: message) else { return .refused(.unreadable) }
        let session: HubSession
        switch await Bell.shared.current() {
        case let .paired(paired): session = paired
        case .none: return .refused(.notPaired)
        case .locked: return .refused(.needsPhone)
        }
        switch request {
        case .refresh: return await questions(session)
        case let .answer(envelope):
            return .answered(WatchResult(await AnswerService.carry(envelope), for: envelope.question))
        case let .enrol(name, everyday, seal):
            guard let watch = try? WatchKeys(name: name, everyday: everyday, seal: seal) else { return .refused(.unreadable) }
            return await enrol(watch, session)
        }
    }

    private static func questions(_ session: HubSession) async -> WatchReply {
        // Behind the scenes the app sleeps between two messages, and its connections
        // may not have survived that.
        if await !isInFront() { await Bell.shared.networkChanged() }
        let seen = await session.look(within: patience)
        guard seen.status != .notPaired else { return .refused(.notPaired) }
        let nowMs = Pace.system.wallMs()
        return .questions(WatchQuestions(
            seen.inbox, of: session.paired.hub, hubNowMs: seen.clock?.hubMs(atDevice: nowMs) ?? nowMs
        ))
    }

    @MainActor
    private static func isInFront() -> Bool { UIApplication.shared.applicationState == .active }

    // MARK: Enrolment

    /// Vouches for a watch with this phone's presence key. Only an open app can ask
    /// the person for it.
    private static func enrol(_ watch: WatchKeys, _ session: HubSession) async -> WatchReply {
        guard await isInFront() else { return .refused(.needsPhone) }
        guard await agrees(to: watch.name) else { return .refused(.declined) }
        do {
            let welcome = try await session.client.enrol(watch)
            return .enrolled(device: welcome.device, hub: session.paired.hub)
        } catch is SigningFailure {
            return .refused(.declined)
        } catch HubClient.Failure.notPaired {
            return .refused(.notPaired)
        } catch {
            return .refused(.failed)
        }
    }

    /// The question on the screen. A watch that asks again meanwhile gets the same
    /// answer.
    @MainActor private static var question: Task<Bool, Never>?

    /// Face ID alone would not do: it passes as soon as the owner looks at the phone,
    /// which nobody would take for a decision.
    @MainActor
    private static func agrees(to name: String) async -> Bool {
        if let question { return await question.value }
        let asked = Task { await ask(name) }
        question = asked
        defer { question = nil }
        return await asked.value
    }

    @MainActor
    private static func ask(_ name: String) async -> Bool {
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        guard var top = windows.first(where: \.isKeyWindow)?.rootViewController else { return false }
        while let next = top.presentedViewController { top = next }
        return await withCheckedContinuation { answer in
            let alert = UIAlertController(
                title: Strings.enrolWatch, message: Strings.enrolWatchMessage(name), preferredStyle: .alert
            )
            alert.addAction(UIAlertAction(title: Strings.doNotEnrol, style: .cancel) { _ in answer.resume(returning: false) })
            alert.addAction(UIAlertAction(title: Strings.enrol, style: .default) { _ in answer.resume(returning: true) })
            top.present(alert, animated: true)
        }
    }
}

/// WatchConnectivity's reply block, called once from the task that has the reply.
private struct ReplyHandler: @unchecked Sendable {
    let send: (Data) -> Void
}
