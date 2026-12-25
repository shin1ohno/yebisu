import UIKit

/// Records when UIKit hands a press event to the responder chain, so a text callback can be placed inside
/// or after that hand-over.
final class ProbeApplication: UIApplication {
    override func sendEvent(_ event: UIEvent) {
        if Recorder.shared.traceLoop, let touch = event.allTouches?.first {
            Recorder.shared.write(
                "sendEvent.touch",
                ["phase": touch.phase.rawValue, "timestamp": (touch.timestamp * 1000).rounded()], quiet: true)
        }
        guard event.type == .presses else { return super.sendEvent(event) }
        Recorder.shared.inside("sendEvent") { super.sendEvent(event) }
        Recorder.shared.write("sendEvent.return")
    }
}

final class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        observeKeyboard()
        return true
    }

    func application(
        _ application: UIApplication, configurationForConnecting session: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = SceneDelegate.self
        return configuration
    }

    private func observeKeyboard() {
        let center = NotificationCenter.default
        for name in [
            UIResponder.keyboardWillShowNotification, UIResponder.keyboardDidShowNotification,
            UIResponder.keyboardWillHideNotification, UIResponder.keyboardDidHideNotification,
        ] {
            _ = center.addObserver(forName: name, object: nil, queue: nil) { note in
                let end = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect) ?? .zero
                let frame = [end.minX, end.minY, end.width, end.height].map { Double($0) }
                MainActor.assumeIsolated {
                    Recorder.shared.write("notification", ["name": name.rawValue, "frame": frame])
                }
            }
        }
        _ = center.addObserver(
            forName: UITextInputMode.currentInputModeDidChangeNotification, object: nil, queue: nil
        ) { note in
            let mode = note.object as? UITextInputMode
            MainActor.assumeIsolated {
                Recorder.shared.write(
                    "notification", ["name": "currentInputModeDidChange", "object": InputModes.describe(mode)])
            }
        }
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(
        _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
    ) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        let controller = ProbeController()
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
        ControlServer.shared.start(controller)
    }

    func sceneDidBecomeActive(_ scene: UIScene) { Recorder.shared.write("scene.active") }
    func sceneWillResignActive(_ scene: UIScene) { Recorder.shared.write("scene.inactive") }
}

/// The input sources, by language and by the identifier that AppleKeyboards holds.
@MainActor
enum InputModes {
    static func identifier(_ mode: UITextInputMode?) -> String? {
        guard let mode, mode.responds(to: NSSelectorFromString("identifier")) else { return nil }
        return mode.value(forKey: "identifier") as? String
    }

    static func describe(_ mode: UITextInputMode?) -> [String: Any] {
        ["language": mode?.primaryLanguage ?? NSNull(), "identifier": identifier(mode) ?? NSNull()]
    }

    /// The first active source whose language or identifier starts with `prefix`.
    static func find(_ prefix: String) -> UITextInputMode? {
        UITextInputMode.activeInputModes.first {
            ($0.primaryLanguage ?? "").hasPrefix(prefix) || (identifier($0) ?? "").hasPrefix(prefix)
        }
    }
}
