import BellKit
import SwiftUI

/// One question in full, and everything the watch may answer. What needs Face ID is
/// not offered: BellKit leaves it out.
struct QuestionPage: View {
    let card: Card
    @Environment(WatchModel.self) private var model
    /// Whether the page has been there long enough for a press to be meant for it.
    @State private var isSettled = false

    var body: some View {
        let text = CardText(card)
        let offers = Offers.of(card, on: .watchApp)
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                Text(verbatim: text.title).font(.headline)
                Text(verbatim: text.origin).font(.caption2).foregroundStyle(.secondary)
                // The form shows each question above its own options.
                if !offers.form, !text.question.isEmpty { Text(verbatim: text.question).font(.body) }
                if !text.body.isEmpty {
                    Text(verbatim: text.body).font(card.kind == .approval ? .footnote.monospaced() : .footnote)
                }
                if card.bodyCut { Text(Strings.bodyCut).font(.caption2).foregroundStyle(.secondary) }
                answers(offers)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .privacySensitive()
        }
        .navigationTitle(Strings.title)
        .task(id: card.digest) {
            isSettled = false
            try? await Task.sleep(for: WatchOpening.settling)
            isSettled = !Task.isCancelled
        }
    }

    @ViewBuilder
    private func answers(_ offers: Offers) -> some View {
        switch model.standing(of: card) {
        case .over: Text(Strings.over).foregroundStyle(.secondary).accessibilityIdentifier("over")
        case .hostUnreachable: Text(Strings.hostUnreachable).foregroundStyle(.orange)
        case .open:
            if model.sending == card.question {
                HStack(spacing: 8) {
                    ProgressView().frame(width: 24, height: 24)
                    Text(Strings.sending)
                }
                .accessibilityIdentifier("sending")
            } else {
                Group {
                    if offers.form { PartsForm(card: card) } else { ChoiceButtons(card: card, buttons: offers.wristButtons) }
                    if offers.buttons.contains(where: \.isReply) { ReplyField(card: card) }
                }
                .disabled(!isSettled)
            }
            if let note = offers.note { Text(Strings.note(note)).font(.caption2).foregroundStyle(.secondary) }
        }
    }
}

private extension Offers.Button {
    var isReply: Bool { if case .reply = self { true } else { false } }
}

/// One press is the whole answer. The label is never cut: two options may differ
/// only in their last word.
///
/// A double tap must not answer: it is a movement of the hand and no decision. None
/// of these is marked as its target (`handGestureShortcut`), and the first of them
/// never allows anything.
private struct ChoiceButtons: View {
    let card: Card
    let buttons: [Offers.WristButton]
    @Environment(WatchModel.self) private var model

    var body: some View {
        ForEach(Array(buttons.enumerated()), id: \.offset) { _, button in
            switch button {
            case .back:
                Button { model.path = [] } label: { Text(Strings.back).frame(maxWidth: .infinity) }
                    .accessibilityIdentifier("back-to-list")
            case let .choice(choice):
                Button { model.answer(card.answer(picking: choice.id), to: card) } label: {
                    Text(verbatim: choice.label).frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .tint(choice.color)
                .disabled(model.sending != nil)
                .handGestureShortcut(.primaryAction, isEnabled: false)
                .accessibilityIdentifier("choice-\(choice.id)")
            }
        }
    }
}

private extension CardChoice {
    var color: Color {
        switch effect {
        case .allow, .allowMore: .green
        case .deny: .red
        case .pick: .blue
        }
    }
}

/// Words for the whole question. What was dictated is shown once more before it is
/// sent, because it may have been understood wrongly.
private struct ReplyField: View {
    let card: Card
    @Environment(WatchModel.self) private var model
    @State private var words = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if words.isEmpty {
                field(Strings.reply)
            } else {
                Text(verbatim: words).font(.body).accessibilityIdentifier("reply-text")
                switch ReplyText.prepare(words) {
                case let .success(reply):
                    Button(Strings.send) { model.answer(card.answer(inWords: reply), to: card) }
                        .buttonStyle(.borderedProminent)
                        .disabled(model.sending != nil)
                        .accessibilityIdentifier("reply-send")
                case let .failure(problem):
                    Text(Strings.problem(problem)).font(.caption2).foregroundStyle(.orange)
                }
                field(Strings.rewrite)
            }
        }
    }

    private func field(_ label: String) -> some View {
        TextFieldLink(prompt: Text(Strings.replyPrompt)) {
            Label(label, systemImage: "mic").frame(maxWidth: .infinity)
        } onSubmit: { words = $0 }
        .accessibilityIdentifier("reply")
    }
}
