import SwiftUI

/// Whether questions reach this device. A placeholder; part SCREENS writes it.
///
/// `state.loadDelivery()` fills `state.delivery`.
struct DeliveryScreen: View {
    @Environment(AppState.self) private var state

    var body: some View {
        List {
            if let push = state.delivery?.lastPush { Text(push, style: .relative) }
        }
        .task { await state.loadDelivery() }
    }
}
