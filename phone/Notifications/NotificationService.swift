import BellKit
import Foundation
import UserNotifications

/// Opens a sealed push and shows the question, while the app is closed and the
/// phone may be locked.
///
/// The shortest version of the frame; part NOTICES finishes it: receipts to the
/// hub (`ExtensionHub.uploadReceipts`) and older notices of the same question.
/// The order matters and is BellKit's: the receipt first, then the text.
///
/// iOS calls both methods one after another from its own queue.
final class NotificationService: UNNotificationServiceExtension {
    private var handler: ((UNNotificationContent) -> Void)?
    private var cover: UNMutableNotificationContent?

    override func didReceive(
        _ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        let push = SealedAlert(userInfo: request.content.userInfo)
        let content = (request.content.mutableCopy() as? UNMutableNotificationContent) ?? UNMutableNotificationContent()
        content.show(.cover(push: push.push))
        (handler, cover) = (contentHandler, content)

        let nowMs = Pace.system.wallMs()
        if let stores = try? AppGroup.stores() {
            let clock = (try? stores.hub.load()).flatMap { stores.hub.clock(for: $0.device) }
            let delivery = NoticeDelivery(journal: stores.receipts, ledger: stores.ledger)
            let (shown, alert) = delivery.receive(push, keys: SealKeys.all(), nowMs: nowMs, clock: clock)
            content.show(shown)
            try? stores.questions.add(push, opened: alert, atMs: nowMs)
        }
        handOver()
    }

    /// The time is over: show what there is.
    override func serviceExtensionTimeWillExpire() { handOver() }

    private func handOver() {
        guard let handler, let cover else { return }
        (self.handler, self.cover) = (nil, nil)
        handler(cover)
    }
}
