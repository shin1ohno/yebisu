import BellKit
import os
import UIKit
import UserNotifications

/// What iOS tells the app, with or without a window.
///
/// A press on a notice starts the app in the background. The way from here to the
/// host goes through `AnswerService` and touches nothing of the user interface.
@MainActor
final class AppDelegate: NSObject, UIApplicationDelegate, @preconcurrency UNUserNotificationCenterDelegate {
    private let log = Logger(subsystem: "com.shin1ohno.yebisu.phone", category: "app")

    /// For the screens. Made when the first window or a tap on a notice needs it.
    private(set) lazy var state = AppState(LaunchOptions.current)

    func application(
        _ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        // Before this method returns, or iOS drops the press that started the app.
        UNUserNotificationCenter.current().delegate = self
        guard LaunchOptions.current.scene == nil else { return true }
        NoticeBoard.register()
        if let token = LaunchOptions.current.pushToken {
            Task { await Bell.shared.tokens.take(alert: token) }
        } else {
            // Without a question to the person: only showing notices needs consent.
            application.registerForRemoteNotifications()
        }
        // Here and not in a screen: an activity that a push started gives its
        // token to an app without a window.
        ActivityKeeper.shared.start()
        WatchLink.shared.start()
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        Task { await Bell.shared.tokens.take(alert: deviceToken) }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error) {
        log.error("No push token: \((error as NSError).code, privacy: .public)")
    }

    /// A push for the app itself. It is taken like any other, and the app uses the
    /// moment to look at everything: Apple may have dropped earlier pushes.
    func application(
        _ application: UIApplication, didReceiveRemoteNotification userInfo: [AnyHashable: Any]
    ) async -> UIBackgroundFetchResult {
        let push = SealedAlert(userInfo: userInfo)
        guard let session = await Bell.shared.current().session else { return .noData }
        await session.take(push)
        let seen = await session.look(within: .seconds(8))
        try? await session.uploadReceipts()
        return seen.status == .online ? .newData : .failed
    }

    // MARK: Notices

    /// A push that arrives while the app is open. Its question is taken into the
    /// list; the notice is shown too, unless that very question is on the screen.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        let ticket = NoticeTicket(userInfo: notification.request.content.userInfo)
        await Bell.shared.current().session?.takePushes()
        if let question = ticket.question, state.visible == question { return [] }
        return [.banner, .list, .sound, .badge]
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let content = response.notification.request.content
        let ticket = NoticeTicket(userInfo: content.userInfo)
        let press = NoticePress.read(
            action: response.actionIdentifier, category: content.categoryIdentifier, ticket: ticket,
            text: (response as? UNTextInputNotificationResponse)?.userText
        )
        switch press {
        case let .answer(answer, card, gate):
            await AnswerService.answer(AnswerDesk.Press(answer, for: card, on: .notice, gate: gate, push: ticket.push))
        case let .open(question):
            // A press that cannot be read asks for the app too, but iOS opens the
            // app only for these two. The others would seem to have worked.
            if [NoticePress.tapIdentifier, NoticeAction.open.rawValue].contains(response.actionIdentifier) {
                state.show(question.map { .question($0) } ?? .questions)
            } else if let question {
                await NoticeBoard.post(AnswerReport(.unsigned(.needsApp)), about: question)
            }
        case .cleared:
            guard let push = ticket.push else { return }
            await Bell.shared.current().session?.didClear(push, question: ticket.question)
        case let .unsendable(problem):
            await AnswerService.refuse(problem, question: ticket.question)
        }
    }
}
