import BellKit
import SwiftUI
import UserNotifications
import WatchKit

/// Open questions on the wrist, answered with a tap or a dictated reply.
///
/// The iPhone's notices appear on the watch by themselves, and a press on one runs
/// on the iPhone. This app is for everything a notice has no room for. It signs
/// with keys of its own and sends the envelope through the iPhone.
@main
struct YebisuWatchApp: App {
    @WKApplicationDelegateAdaptor(WatchDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup { WatchRoot().environment(delegate.model) }
    }
}

@MainActor
final class WatchDelegate: NSObject, WKApplicationDelegate, @preconcurrency UNUserNotificationCenterDelegate {
    let model = WatchModel()

    func applicationDidFinishLaunching() {
        // Before this method returns, or watchOS drops the press that started the app.
        UNUserNotificationCenter.current().delegate = self
        model.start()
    }

    /// A tap on a mirrored notice, or its button アプリで開く: watchOS handles both
    /// where they were pressed. The other buttons run on the iPhone. Should watchOS
    /// hand one of them to this app after all, it is answered from here: a press must
    /// never vanish.
    ///
    /// This app draws no notice of its own (`WKNotificationScene`): with one, watchOS
    /// was seen to lose the text of a reply.
    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let content = response.notification.request.content
        let ticket = NoticeTicket(userInfo: content.userInfo)
        let press = NoticePress.read(
            action: response.actionIdentifier, category: content.categoryIdentifier, ticket: ticket,
            text: (response as? UNTextInputNotificationResponse)?.userText
        )
        switch press {
        // What let the press through is checked again on the wrist.
        case let .answer(answer, card, _): model.answer(answer, to: card)
        case let .open(question): model.open(question, card: ticket.card)
        case let .unsendable(problem): model.refuse(problem, question: ticket.question)
        case .cleared: break
        }
    }
}
