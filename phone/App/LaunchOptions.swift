import BellKit
import Foundation

/// The launch arguments of UI tests and of a developer's Simulator. Release
/// builds know none.
///
/// - `-sample SCENE` shows fixed data (`SampleScene`) and never uses a network.
/// - `-pairLink URL` pairs at once, because the Simulator has no camera.
struct LaunchOptions {
    var scene: SampleScene?
    var pairLink: String?

    static let current: Self = {
        #if DEBUG
        let arguments = UserDefaults.standard
        return Self(
            scene: arguments.string(forKey: "sample").flatMap(SampleScene.init(rawValue:)),
            pairLink: arguments.string(forKey: "pairLink")
        )
        #else
        return Self()
        #endif
    }()
}
