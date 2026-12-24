import BellKit
import UserNotifications

/// The notices of this app as the person sees them. iOS never removes one by
/// itself, and a push that replaces one may not arrive, so the app tidies up
/// whenever it runs.
enum NoticeBoard {
    /// Registers the fixed categories, so a notice never waits for its buttons.
    static func register() {
        UNUserNotificationCenter.current().setNotificationCategories(Set(NoticeCategory.allCases.map(category)))
    }

    private static func category(_ category: NoticeCategory) -> UNNotificationCategory {
        UNNotificationCategory(
            identifier: category.rawValue,
            actions: category.actions.map { action($0, needsUnlock: category.needsUnlock($0)) },
            intentIdentifiers: [],
            hiddenPreviewsBodyPlaceholder: NoticeCategory.hiddenPreviewPlaceholder,
            options: category.reportsClearing ? [.customDismissAction] : []
        )
    }

    private static func action(_ action: NoticeAction, needsUnlock: Bool) -> UNNotificationAction {
        var options: UNNotificationActionOptions = []
        if needsUnlock { options.insert(.authenticationRequired) }
        if action.isDestructive { options.insert(.destructive) }
        if action.opensApp { options.insert(.foreground) }
        guard action.takesText else {
            return UNNotificationAction(identifier: action.rawValue, title: action.title, options: options)
        }
        return UNTextInputNotificationAction(
            identifier: action.rawValue, title: action.title, options: options,
            textInputButtonTitle: NoticeAction.textButton, textInputPlaceholder: NoticeAction.textPlaceholder
        )
    }

    /// Tells how a press ended that nobody could see. BellKit decides whether
    /// that is needed: when the agent took the answer, it is not.
    static func post(_ report: AnswerReport, about question: QuestionId) async {
        guard let (id, shown) = NoticeContent.result(report, for: question) else { return }
        let content = UNMutableNotificationContent()
        content.show(shown)
        try? await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
    }

    /// Removes the notices of questions that have ended and puts the number of
    /// open ones on the app's icon.
    static func follow(_ inbox: QuestionInbox) async {
        let ended = Set(inbox.ended.map(\.question))
        await clear { ended.contains($0) }
        try? await UNUserNotificationCenter.current().setBadgeCount(inbox.open.count)
    }

    static func clearAll() async {
        let center = UNUserNotificationCenter.current()
        center.removeAllDeliveredNotifications()
        try? await center.setBadgeCount(0)
    }

    /// A result says more than that its question has ended, so it stays.
    private static func clear(_ isOver: (QuestionId) -> Bool) async {
        let center = UNUserNotificationCenter.current()
        let over = await center.deliveredNotifications().map(\.request).filter { request in
            guard !request.identifier.hasPrefix(NoticeContent.resultPrefix),
                  let question = NoticeTicket(userInfo: request.content.userInfo).question
            else { return false }
            return isOver(question)
        }
        guard !over.isEmpty else { return }
        center.removeDeliveredNotifications(withIdentifiers: over.map(\.identifier))
    }
}
