import BellKit
import Foundation

/// The launch arguments of UI tests and of a developer's Simulator. Release
/// builds know none.
///
/// - `-sample SCENE` shows fixed data (`SampleScene`) and never uses a network.
/// - `-pairLink URL` pairs at once, because the Simulator has no camera.
/// - `-pushToken BASE64` stands in for Apple's token: a test's own push service gets
///   the pushes then, also where a Simulator has none of its own (`HostTests`).
struct LaunchOptions {
    var scene: SampleScene?
    var pairLink: String?
    var pushToken: Data?

    static let current: Self = {
        #if DEBUG
        let arguments = UserDefaults.standard
        return Self(
            scene: arguments.string(forKey: "sample").flatMap(SampleScene.init(rawValue:)),
            pairLink: arguments.string(forKey: "pairLink"),
            pushToken: arguments.string(forKey: "pushToken").flatMap { Data(base64Encoded: $0) }
        )
        #else
        return Self()
        #endif
    }()
}
