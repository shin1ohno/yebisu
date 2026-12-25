import BellKit
import SwiftUI

/// The questions of all hosts, waiting ones first, then every agent, then what
/// became of recent questions.
struct QuestionListScreen: View {
    /// The page beside the list; `nil` where a row pushes its page.
    private let selection: Binding<AppState.Route?>?
    @Environment(AppState.self) private var state
    /// Whether connecting has lasted long enough to mention.
    @State private var isSlow = false

    init(selection: Binding<AppState.Route?>? = nil) {
        self.selection = selection
    }

    var body: some View {
        list
            .listStyle(.insetGrouped)
            .refreshable {
                await state.refresh()
                await state.loadWaitingDevices()
            }
            .navigationTitle(Strings.questions)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(Strings.settings, systemImage: "gearshape") { state.show(.settings) }
                        .accessibilityIdentifier(QA.settings)
                }
            }
            .task(id: state.status) {
                isSlow = false
                try? await Task.sleep(for: .milliseconds(1_500))
                isSlow = !Task.isCancelled
            }
    }

    @ViewBuilder private var list: some View {
        if let selection {
            List(selection: selection) { rows }
        } else {
            List { rows }
        }
    }

    @ViewBuilder private var rows: some View {
        FeedNoticeRow(isSlow: isSlow)
        if !state.waitingDevices.isEmpty {
            Section {
                WaitingDevicesLabel().opens(.devices, beside: selection != nil)
                    .accessibilityIdentifier(QA.waitingDevices)
            }
        }
        waiting
        ForEach(state.inbox.hosts) { host in agents(of: host) }
        let ended = state.inbox.ended.prefix(10)
        if !ended.isEmpty {
            Section(Strings.recentResults) {
                ForEach(ended) { item in
                    QuestionRow(item: item).opens(.question(item.question), beside: selection != nil)
                        .accessibilityIdentifier(QA.question(item.question.hex))
                }
            }
        }
    }

    private var waiting: some View {
        Section(Strings.waitingQuestions) {
            let open = state.inbox.open
            ForEach(open) { item in
                QuestionRow(item: item).opens(.question(item.question), beside: selection != nil)
                    .accessibilityIdentifier(QA.question(item.question.hex))
            }
            if let empty = EmptyList(state.inbox, status: state.status, isSlow: isSlow) {
                Text(verbatim: Strings.empty(empty)).foregroundStyle(.secondary)
            }
        }
    }

    private func agents(of host: FleetHost) -> some View {
        Section {
            ForEach(host.ranked) { agent in
                if agent.terminal, host.reachable {
                    AgentRow(agent: agent).opens(.terminal(host: host.host, agent: agent), beside: selection != nil)
                } else {
                    AgentRow(agent: agent)
                }
            }
            if host.agents.isEmpty {
                Text(verbatim: Strings.noAgents).foregroundStyle(.secondary)
            }
        } header: {
            HostHeader(host: host)
        }
    }
}

extension View {
    /// Makes a row that shows `route`: beside the list as its selection, or pushed
    /// over it. A link in a list with a selection could do both at once.
    @ViewBuilder fileprivate func opens(_ route: AppState.Route, beside: Bool) -> some View {
        if beside {
            tag(route)
        } else {
            NavigationLink(value: route) { self }
        }
    }
}

/// Why the list may be old or incomplete, at its top.
private struct FeedNoticeRow: View {
    let isSlow: Bool
    @Environment(AppState.self) private var state

    var body: some View {
        if let notice, isDue(notice) {
            Section {
                // The age of the list grows while nothing arrives.
                TimelineView(.everyMinute) { _ in row(self.notice ?? notice) }
            }
        }
    }

    private var notice: FeedNotice? { FeedNotice(state.inbox, status: state.status, hubNowMs: state.hubNowMs) }

    private func row(_ notice: FeedNotice) -> some View {
        let words = Strings.notice(notice)
        return Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: words.title).font(.subheadline.weight(.semibold))
                if !words.detail.isEmpty {
                    Text(verbatim: words.detail).font(.footnote).foregroundStyle(.secondary)
                }
            }
        } icon: {
            if case .connecting = notice {
                ProgressView()
            } else {
                Image(systemName: symbol(notice)).foregroundStyle(.orange)
            }
        }
        .accessibilityElement(children: .combine)
    }

    /// The hub is usually found before anybody could read that it is looked for.
    private func isDue(_ notice: FeedNotice) -> Bool {
        if case .connecting = notice { isSlow } else { true }
    }

    private func symbol(_ notice: FeedNotice) -> String {
        switch notice {
        case .notPaired: "iphone.slash"
        case .offline, .connecting: "wifi.slash"
        case .refused, .missing, .tooMany: "exclamationmark.triangle"
        }
    }
}
