import BellKit
import Foundation
import UserNotifications

extension UNMutableNotificationContent {
    /// Becomes what BellKit decided to show, for a push in the extension and for
    /// a notice the app makes itself. The sealed part goes away with `userInfo`.
    func show(_ content: NoticeContent) {
        title = content.title
        subtitle = content.subtitle
        body = content.body
        categoryIdentifier = content.category.rawValue
        threadIdentifier = NoticeContent.thread
        userInfo = content.userInfo
        sound = content.sound ? .default : nil
        interruptionLevel = switch content.urgency {
        case .timeSensitive: .timeSensitive
        case .passive: .passive
        }
        if let badge = content.badge { self.badge = NSNumber(value: badge) }
    }
}
