import BellKit
import SwiftUI

/// What changed in the folder of the agent that asked. A placeholder; part
/// TERMINAL writes it.
///
/// `state.call(HubAPI.changes(question))` loads the files with their lines.
struct ChangesScreen: View {
    let question: QuestionId
    @Environment(AppState.self) private var state
    @State private var changes: ChangeList?

    var body: some View {
        List(changes?.files ?? []) { file in
            Text(file.path)
        }
        .navigationTitle(Strings.changes)
        .task { changes = try? await state.call(HubAPI.changes(question)) }
    }
}
