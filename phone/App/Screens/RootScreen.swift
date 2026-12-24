import BellKit
import SwiftUI

/// The first screen of the app, on the iPhone and the iPad.
///
/// A placeholder of the frame; part SCREENS replaces its body and keeps two
/// duties: it goes to `AppState.route` and sets that back to `nil`, and it shows
/// the pairing page while there is no hub.
struct RootScreen: View {
    @Environment(AppState.self) private var state
    @State private var path: [AppState.Route] = []

    var body: some View {
        NavigationStack(path: $path) {
            QuestionListScreen()
                .navigationDestination(for: AppState.Route.self) { route in
                    switch route {
                    case .questions: QuestionListScreen()
                    case let .question(question): QuestionScreen(question: question)
                    case let .changes(question): ChangesScreen(question: question)
                    case let .terminal(host, agent): TerminalScreen(host: host, agent: agent)
                    case .pairing: PairingScreen()
                    case .settings: SettingsScreen()
                    case .delivery: DeliveryScreen()
                    }
                }
        }
        .onChange(of: state.route, initial: true) { _, route in
            guard let route else { return }
            path = route == .questions ? [] : [route]
            state.route = nil
        }
    }
}
