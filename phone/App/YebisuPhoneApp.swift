import SwiftUI

/// Questions of the agents on the owner's hosts, on the iPhone and the iPad.
///
/// iOS also starts this app without a window, for a press on a notice or on the
/// Live Activity. `AppDelegate` handles that; the state for the screens is made
/// when a window appears, and not before.
@main
struct YebisuPhoneApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    init() { _ = Launch.atMs }

    var body: some Scene {
        WindowGroup { Front(delegate: delegate) }
    }
}

private struct Front: View {
    let delegate: AppDelegate
    @Environment(\.scenePhase) private var phase

    var body: some View {
        RootScreen()
            .environment(delegate.state)
            .onOpenURL { delegate.state.open($0) }
            .onChange(of: phase, initial: true) { _, phase in
                switch phase {
                case .active: delegate.state.activate()
                case .background: delegate.state.deactivate()
                default: break
                }
            }
    }
}
