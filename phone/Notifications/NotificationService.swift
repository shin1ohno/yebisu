import BellKit
import Foundation
import UserNotifications

/// Opens a sealed push and shows the question, while the app is closed and the
/// phone may be locked.
///
/// The order is BellKit's (`NoticeDelivery`): the receipt first, because iOS may
/// end this process at any moment, then the seal, the digest and the push's place
/// among the others, then the text. Only when the notice is handed over does
/// anything use the network.
final class NotificationService: UNNotificationServiceExtension {
    /// iOS says that the time is over on another thread.
    private let lock = NSLock()
    private var handler: ((UNNotificationContent) -> Void)?
    /// True for every push and says nothing. Shown when nothing better is ready.
    private var cover: UNNotificationContent?

    override func didReceive(
        _ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        let push = SealedAlert(userInfo: request.content.userInfo)
        let cover = Self.content(.cover(push: push.push), for: request)
        lock.withLock { (handler, self.cover) = (contentHandler, cover) }

        guard let stores = try? AppGroup.stores() else { return handOver() }
        let nowMs = Pace.system.wallMs()
        // Before even the keys are read. `receive` finishes the same receipt.
        if let number = push.push { try? stores.receipts.begin(number, at: nowMs) }
        let clock = (try? stores.hub.load()).flatMap { stores.hub.clock(for: $0.device) }
        let delivery = NoticeDelivery(journal: stores.receipts, ledger: stores.ledger)
        let (shown, alert) = delivery.receive(push, keys: SealKeys.all(), nowMs: nowMs, clock: clock)
        // The app finds the question in its list even if nobody touches the notice.
        try? stores.questions.add(push, opened: alert, atMs: nowMs)
        handOver(Self.content(shown, for: request))
        AfterNotice.run(stores, shown: request.identifier, about: alert?.question)
    }

    override func serviceExtensionTimeWillExpire() { handOver() }

    /// Gives iOS what to show, once.
    private func handOver(_ content: UNNotificationContent? = nil) {
        let (handler, cover) = lock.withLock {
            defer { (self.handler, self.cover) = (nil, nil) }
            return (self.handler, self.cover)
        }
        guard let handler, let content = content ?? cover else { return }
        handler(content)
    }

    private static func content(_ shown: NoticeContent, for request: UNNotificationRequest) -> UNNotificationContent {
        let content = (request.content.mutableCopy() as? UNMutableNotificationContent) ?? UNMutableNotificationContent()
        content.show(shown)
        return content
    }
}
