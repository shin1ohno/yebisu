import BellKit
import SwiftUI

/// The first screen of the app: the list and its pages, side by side where there is
/// room, or the pairing page while there is no hub.
///
/// One path describes both layouts, so a window that changes its size keeps its
/// page. Other parts of the app go to a page through `AppState.route`.
struct RootScreen: View {
    @Environment(AppState.self) private var state
    @Environment(\.horizontalSizeClass) private var width
    /// The page beside the list comes first, then what was opened from it.
    @State private var path: [AppState.Route] = []
    @State private var columns = NavigationSplitViewVisibility.all
    @State private var drafts = Drafts()

    var body: some View {
        content
            .environment(drafts)
            .onChange(of: state.route, initial: true) { _, route in follow(route) }
            .onChange(of: state.pairing) { _, pairing in
                if case .paired = pairing {
                    path.removeAll { $0 == .pairing }
                } else {
                    path = []
                }
            }
            .alert(Strings.unpaired, isPresented: hasMessage) {
                Button(Strings.ok) {}
            } message: {
                Text(verbatim: drafts.message ?? "")
            }
    }

    @ViewBuilder private var content: some View {
        switch state.pairing {
        case .unknown: ProgressView()
        case .locked: ContentUnavailableView(Strings.locked, systemImage: "lock.iphone")
        case .none, .lost: NavigationStack { PairingScreen() }
        case .paired: if width == .regular { columnsLayout } else { stackLayout }
        }
    }

    private var stackLayout: some View {
        NavigationStack(path: $path) {
            QuestionListScreen()
                .navigationDestination(for: AppState.Route.self) { page($0) }
        }
    }

    private var columnsLayout: some View {
        NavigationSplitView(columnVisibility: $columns) {
            QuestionListScreen(selection: beside)
                .navigationSplitViewColumnWidth(min: 300, ideal: 360, max: 460)
        } detail: {
            NavigationStack(path: deeper) {
                Group {
                    if let first = path.first {
                        page(first)
                    } else {
                        ContentUnavailableView(Strings.pickQuestion, systemImage: "bell")
                    }
                }
                .navigationDestination(for: AppState.Route.self) { page($0) }
            }
        }
        .navigationSplitViewStyle(.balanced)
    }

    /// The identity keeps what belongs to one question, such as its loaded text,
    /// away from the next one shown in the same place.
    @ViewBuilder private func page(_ route: AppState.Route) -> some View {
        switch route {
        case .questions: QuestionListScreen()
        case let .question(question): QuestionScreen(question: question).id(question)
        case let .changes(question): ChangesScreen(question: question).id(question)
        case let .terminal(host, agent): TerminalScreen(host: host, agent: agent).id(route)
        case .pairing: PairingScreen()
        case .settings: SettingsScreen()
        case .delivery: DeliveryScreen()
        case .devices: DevicesScreen()
        }
    }

    private var beside: Binding<AppState.Route?> {
        Binding(
            get: { @MainActor in path.first },
            // A row that leaves the list must not take its page away.
            set: { @MainActor route in if let route { path = [route] } }
        )
    }

    private var deeper: Binding<[AppState.Route]> {
        Binding(
            get: { @MainActor in Array(path.dropFirst()) },
            set: { @MainActor in path = Array(path.prefix(1)) + $0 }
        )
    }

    private var hasMessage: Binding<Bool> {
        Binding(
            get: { @MainActor in drafts.message != nil },
            set: { @MainActor isShown in if !isShown { drafts.message = nil } }
        )
    }

    private func follow(_ route: AppState.Route?) {
        guard let route else { return }
        state.route = nil
        switch (route, state.pairing) {
        case (.questions, _): path = []
        // Without a hub that page is there already.
        case (.pairing, .none), (.pairing, .lost): path = []
        default: path = [route]
        }
    }
}
