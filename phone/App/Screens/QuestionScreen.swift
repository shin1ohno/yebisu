import BellKit
import SwiftUI

/// One question: what is asked, the complete evidence, and the way to answer. A
/// placeholder; part SCREENS writes it.
///
/// - `state.inbox.item(question)` is the question as it stands; its `standing`
///   decides whether anything can be pressed, `offers(on: .app)` what.
/// - `state.call(HubAPI.evidence(for: card))` loads the text that must be shown
///   before a dangerous permission, and `state.answer(_:to:evidence:)` sends.
/// - `AnswerForm` holds a half-filled answer.
/// - `state.reports[question]` says how the answer ended.
struct QuestionScreen: View {
    let question: QuestionId
    @Environment(AppState.self) private var state

    var body: some View {
        ScrollView {
            Text(state.inbox.item(question)?.card?.body ?? "")
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
        }
        .navigationTitle(state.inbox.item(question)?.card?.title ?? Strings.questions)
        .onAppear { state.didShow(question) }
        .onDisappear { state.didHide(question) }
    }
}
