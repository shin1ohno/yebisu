import BellKit
import UserNotifications

/// The notices that the person can still see. iOS removes none by itself.
enum DeliveredNotices {
    /// Removes the notices of questions that are over, except the one with the
    /// identifier `kept`. A notice that tells how an answer ended says more than
    /// that its question is over, so it stays.
    static func remove(except kept: String? = nil, where isOver: (QuestionId) -> Bool) async {
        let center = UNUserNotificationCenter.current()
        let over = await center.deliveredNotifications().map(\.request).filter { request in
            guard request.identifier != kept, !request.identifier.hasPrefix(NoticeContent.resultPrefix),
                  let question = NoticeTicket(userInfo: request.content.userInfo).question
            else { return false }
            return isOver(question)
        }
        guard !over.isEmpty else { return }
        center.removeDeliveredNotifications(withIdentifiers: over.map(\.identifier))
    }
}
