import BellKit
import SwiftUI

/// The terminal of an agent, to read and, after Face ID, to type into. A
/// placeholder; part TERMINAL writes it.
///
/// `state.call(HubAPI.screen(of:on:since:wait:))` reads it and waits for the next
/// change, `state.elevate()` and `HubAPI.input(_:to:on:request:)` type.
struct TerminalScreen: View {
    let host: HostId
    let agent: Agent
    @Environment(AppState.self) private var state
    @State private var screen: TermScreen?

    var body: some View {
        ScrollView([.horizontal, .vertical]) {
            Text(screen?.plainText ?? "").font(.system(.caption, design: .monospaced))
        }
        .navigationTitle(Strings.terminal)
        .task { screen = try? await state.call(HubAPI.screen(of: agent.id, on: host)) }
    }
}
