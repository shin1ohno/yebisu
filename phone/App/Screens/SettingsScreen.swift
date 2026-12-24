import SwiftUI

/// The paired hub, the watch, what iOS allows, and unpairing. A placeholder; part
/// SCREENS writes it.
///
/// `NoticePermissions.current()` has the settings of iOS, `state.unpair()`
/// unpairs.
struct SettingsScreen: View {
    @Environment(AppState.self) private var state

    var body: some View {
        List {
            if case let .paired(hub) = state.pairing {
                Text(hub.addresses.ordered.first ?? "")
            }
        }
    }
}
