import BellKit
import Network
import SwiftUI

/// The paired hub, as the app reaches it.
private struct AppHub: TerminalHub {
    let state: AppState

    func call<Value: Sendable>(_ call: HubCall<Value>) async throws -> Value { try await state.call(call) }
    func elevate() async throws -> Elevation { try await state.elevate() }
}

/// The terminal of an agent, to read and, after Face ID, to type into.
///
/// It opens read-only. Nothing here changes the size of the host's terminal or
/// scrolls it, so looking disturbs nobody. When the agent has a question that a
/// device can answer, the way to its page is shown first: an answer from there is
/// signed and reaches that question only.
struct TerminalScreen: View {
    let host: HostId
    let agent: Agent
    @Environment(AppState.self) private var state
    @Environment(\.scenePhase) private var phase
    @State private var session: TermSession?
    /// Goes up when the network changes or the person tries again.
    @State private var tries = 0

    /// What the running poll was started for.
    private struct Following: Equatable {
        let isReady: Bool
        let isInFront: Bool
        let tries: Int
    }

    var body: some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(TermColor.background))
            .safeAreaInset(edge: .top, spacing: 0) { notices }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if let session, session.screen != nil, !session.link.isOver { TermTypingBar(session: session) }
            }
            .environment(\.colorScheme, .dark)
            .toolbarColorScheme(.dark, for: .navigationBar)
            .navigationTitle([current.place, current.name].filter { !$0.isEmpty }.joined(separator: " · "))
            .navigationSubtitle(state.inbox.hosts.first { $0.host == host }?.name ?? "")
            .navigationBarTitleDisplayMode(.inline)
            .onAppear { if session == nil { session = TermSession(agent.id, on: host, hub: AppHub(state: state)) } }
            .onDisappear { session?.typing.lock() }
            .onChange(of: phase) { _, phase in
                // Whoever takes the phone next must prove presence again.
                if phase == .background { session?.typing.lock() }
            }
            .task(id: following) {
                guard following.isInFront else { return }
                await session?.follow()
            }
            .task { await followNetwork() }
    }

    private var following: Following {
        Following(isReady: session != nil, isInFront: phase != .background, tries: tries)
    }

    /// The agent as the hub knows it now.
    private var current: Agent {
        state.inbox.hosts.first { $0.host == host }?.agents.first { $0.id == agent.id } ?? agent
    }

    /// A poll that waits on a dead connection would notice it only at its end.
    private func followNetwork() async {
        guard state.scene == nil else { return }
        var isFirst = true
        for await _ in NWPathMonitor() {
            if !isFirst {
                // `AppState` hears of it too, and lets the hub be looked for again.
                try? await Task.sleep(for: .milliseconds(200))
                guard !Task.isCancelled else { return }
                tries += 1
            }
            isFirst = false
        }
    }

    // MARK: Parts

    @ViewBuilder private var content: some View {
        if let session, let screen = session.screen {
            TermScreenView(screen: screen)
                .opacity(session.link.isOld ? 0.55 : 1)
        } else if let session, let error = session.link.error {
            ContentUnavailableView {
                Label(Strings.noTerminal, systemImage: "exclamationmark.triangle")
            } description: {
                Text(verbatim: session.link.isOver ? Strings.terminalOver(error) : Strings.problem(error))
            } actions: {
                Button(Strings.tryAgain) { tries += 1 }
            }
        } else {
            ProgressView()
        }
    }

    @ViewBuilder private var notices: some View {
        VStack(spacing: 0) {
            if let session, session.screen != nil, let error = session.link.error {
                strip(
                    session.link.isOver ? Strings.terminalOver(error) : Strings.oldScreen(error), image: "wifi.exclamationmark",
                    button: Strings.tryAgain
                ) { tries += 1 }
                .accessibilityIdentifier("terminal.old")
            }
            if let item = questions.first {
                strip(Strings.openQuestions(questions.count), image: "bell", button: Strings.showQuestion) {
                    state.show(.question(item.question))
                }
                .accessibilityIdentifier("terminal.question")
            }
            if session?.screen?.cut == true {
                strip(Strings.cutScreen, image: "scissors")
                    .accessibilityIdentifier("terminal.cut")
            }
        }
    }

    /// Open questions of this agent that a device can answer.
    private var questions: [QuestionInbox.Item] {
        let asked = Set(current.questions)
        return state.inbox.open.filter { asked.contains($0.question) && $0.isAnswerable }
    }

    private func strip(
        _ text: String, image: String, button: String? = nil, action: @escaping @MainActor () -> Void = {}
    ) -> some View {
        HStack(spacing: 8) {
            Label(text, systemImage: image).font(.footnote).frame(maxWidth: .infinity, alignment: .leading)
            if let button { Button(button, action: action).font(.footnote.weight(.semibold)).buttonStyle(.bordered) }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.bar)
    }
}

extension TermSession.Link {
    fileprivate var error: (any Error)? {
        switch self {
        case let .trouble(error), let .over(error): error
        case .connecting, .live: nil
        }
    }

    /// Nothing more will come.
    fileprivate var isOver: Bool {
        if case .over = self { true } else { false }
    }

    /// The screen may have changed since. A first look after a pause is too short
    /// to be shown.
    fileprivate var isOld: Bool { error != nil }
}
