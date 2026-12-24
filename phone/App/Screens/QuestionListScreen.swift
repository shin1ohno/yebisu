import BellKit
import SwiftUI

/// The questions of all hosts, waiting ones first, then recent results. A
/// placeholder; part SCREENS writes it.
///
/// `state.inbox.open` and `.ended` are in the order to show, `state.inbox.hosts`
/// has every agent, and `state.status` and `state.inbox.ageMs(hubNowMs:)` say how
/// old all of it is.
struct QuestionListScreen: View {
    @Environment(AppState.self) private var state

    var body: some View {
        List(state.inbox.open) { item in
            NavigationLink(value: AppState.Route.question(item.question)) {
                Text(item.card?.title ?? item.brief?.title ?? "")
            }
        }
        .overlay {
            if state.inbox.open.isEmpty {
                ContentUnavailableView(
                    state.pairing == .none ? Strings.notPaired : Strings.noQuestions, systemImage: "bell"
                )
            }
        }
        .refreshable { await state.refresh() }
        .navigationTitle(Strings.questions)
    }
}
