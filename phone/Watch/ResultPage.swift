import BellKit
import SwiftUI

/// How an answer ended. It fills the screen until the person closes it: nobody
/// should have to guess whether the agent goes on.
struct ResultPage: View {
    let result: WatchResult
    @Environment(WatchModel.self) private var model
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                Image(systemName: symbol).font(.largeTitle).foregroundStyle(color).accessibilityHidden(true)
                Text(result.title).font(.headline).accessibilityIdentifier("result")
                Text(result.body).font(.footnote).foregroundStyle(.secondary)
                if model.sending == result.question {
                    ProgressView()
                } else {
                    if result.mayAskAgain { Button(Strings.askAgain) { model.askAgain(result.question) } }
                    Button(Strings.close) { dismiss() }
                        // The one thing a double tap does in this app: it answers nothing.
                        .handGestureShortcut(.primaryAction)
                        .accessibilityIdentifier("result-close")
                }
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
        }
    }

    private var symbol: String {
        if result.succeeded { return "checkmark.circle.fill" }
        return result.mayAskAgain ? "questionmark.circle.fill" : "exclamationmark.circle.fill"
    }

    private var color: Color { result.succeeded ? .green : .orange }
}
