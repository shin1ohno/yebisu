import BellKit
import SwiftUI

/// Several questions, or one that takes several options: filled in first, sent
/// with one press.
struct PartsForm: View {
    let card: Card
    @Environment(WatchModel.self) private var model
    @State private var form: AnswerForm
    @State private var problem: String?

    init(card: Card) {
        self.card = card
        _form = State(initialValue: AnswerForm(card: card))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(card.parts.enumerated()), id: \.offset) { index, part in
                if !part.header.isEmpty { Text(verbatim: part.header).font(.caption2).foregroundStyle(.secondary) }
                Text(verbatim: part.text).font(.body)
                if part.multi { Text(Strings.severalAllowed).font(.caption2).foregroundStyle(.secondary) }
                ForEach(part.choices) { choice in option(choice, in: index) }
                if part.custom { ownWords(for: index) }
            }
            if let problem { Text(problem).font(.caption2).foregroundStyle(.orange) }
            Button(Strings.send, action: send)
                .buttonStyle(.borderedProminent)
                .disabled(model.sending != nil)
                .accessibilityIdentifier("form-send")
        }
    }

    private func option(_ choice: CardChoice, in part: Int) -> some View {
        let isPicked = form.isPicked(choice.id, in: part)
        return Button { form.toggle(choice.id, in: part) } label: {
            HStack(alignment: .firstTextBaseline) {
                Image(systemName: isPicked ? "checkmark.circle.fill" : "circle")
                Text(verbatim: choice.label).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .accessibilityAddTraits(isPicked ? .isSelected : [])
        .accessibilityIdentifier("option-\(choice.id)")
    }

    @ViewBuilder
    private func ownWords(for part: Int) -> some View {
        let words = form.text(of: part)
        if !words.isEmpty { Text(verbatim: words).font(.footnote) }
        TextFieldLink(prompt: Text(Strings.replyPrompt)) {
            Label(words.isEmpty ? Strings.ownWords : Strings.rewrite, systemImage: "mic")
        } onSubmit: { form.write($0, in: part) }
    }

    private func send() {
        switch form.content(for: card) {
        case nil:
            // Filled in for the question that stood here before.
            form = AnswerForm(card: card)
            problem = Strings.unanswered
        case let .success(content):
            problem = nil
            model.answer(content, to: card)
        case .failure(.unanswered): problem = Strings.unanswered
        case let .failure(.text(_, text)): problem = Strings.problem(text)
        }
    }
}
