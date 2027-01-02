import UIKit
import UserNotifications

/// What the owner allows this app to show, as far as iOS tells.
struct NoticePermissions: Hashable, Sendable {
    enum Alerts: Hashable, Sendable {
        /// Never asked.
        case notAsked
        case denied
        case allowed
    }

    enum Previews: Hashable, Sendable {
        /// The question can be read on the Lock Screen.
        case always
        /// Only after Face ID or the code.
        case whenUnlocked
        case never
    }

    var alerts: Alerts
    /// Notices pass a Focus and are not held back for a summary.
    var timeSensitive: Bool
    var lockScreen: Bool
    var previews: Previews
    /// iOS collects this app's notices into a summary at fixed times.
    var summary: Bool

    static let sample = Self(alerts: .allowed, timeSensitive: true, lockScreen: true, previews: .whenUnlocked, summary: false)

    nonisolated static func current() async -> Self {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        let alerts: Alerts = switch settings.authorizationStatus {
        case .notDetermined: .notAsked
        case .denied: .denied
        default: settings.alertSetting == .disabled ? .denied : .allowed
        }
        let previews: Previews = switch settings.showPreviewsSetting {
        case .always: .always
        case .whenAuthenticated: .whenUnlocked
        default: .never
        }
        return Self(
            alerts: alerts, timeSensitive: settings.timeSensitiveSetting == .enabled,
            lockScreen: settings.lockScreenSetting == .enabled, previews: previews,
            summary: settings.scheduledDeliverySetting == .enabled
        )
    }

    /// Asks the person, once in the life of the app; iOS remembers the answer.
    /// Returns whether notices may be shown.
    @discardableResult
    nonisolated static func ask() async -> Bool {
        let center = UNUserNotificationCenter.current()
        return (try? await center.requestAuthorization(options: [.alert, .badge, .sound])) ?? false
    }

    /// The page of this app in the system's settings.
    @MainActor
    static func openSettings() {
        guard let url = URL(string: UIApplication.openNotificationSettingsURLString) else { return }
        UIApplication.shared.open(url)
    }
}
