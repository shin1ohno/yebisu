import BellKit
import LocalAuthentication

/// Whether the owner wears this watch.
enum Wrist {
    /// Asks watchOS before an answer that needs an unlocked device. It passes only
    /// when the watch has a passcode, was unlocked, and has not left the wrist since.
    /// The person sees nothing of it.
    static func gate() async -> Gate {
        #if targetEnvironment(simulator)
        // The Simulator has no wrist.
        return .unlockedWatch
        #else
        let passed = try? await LAContext().evaluatePolicy(
            .deviceOwnerAuthenticationWithWristDetection, localizedReason: Strings.wristReason
        )
        return passed == true ? .unlockedWatch : .none
        #endif
    }
}
