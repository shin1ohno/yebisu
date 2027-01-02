import BellKit
import SwiftUI

/// A field for the person's own words, with the normal keyboard: every input method
/// and the system's dictation work in it.
///
/// Only the button sends. The return key belongs to the input method and to new
/// lines, and nothing here changes the text while it is written: that would end an
/// unfinished conversion.
struct WordsField: View {
    let card: Card
    let prompt: String
    let needsPerson: Bool
    let isReady: Bool
    let press: @MainActor (AnswerContent) -> Void
    @Environment(Drafts.self) private var drafts
    @FocusState private var isFocused: Bool

    var body: some View {
        let form = drafts.form(for: card)
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .bottom, spacing: 8) {
                TextField(prompt, text: words, axis: .vertical)
                    .lineLimit(1...6)
                    .focused($isFocused)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .background(.fill.tertiary, in: .rect(cornerRadius: 12))
                    .accessibilityIdentifier(QA.words)
                if !form.words.isEmpty {
                    Button(Strings.clearWords, systemImage: "xmark.circle.fill") { words.wrappedValue = "" }
                        .labelStyle(.iconOnly)
                        .foregroundStyle(.secondary)
                        .frame(minWidth: 44, minHeight: 44)
                        .accessibilityIdentifier(QA.clearWords)
                }
            }
            if !form.words.isEmpty {
                if case .failure(.text(_, .tooLong)) = form.inWords {
                    Text(verbatim: AnswerReport(.unsendable(.tooLong)).body).font(.footnote).foregroundStyle(.red)
                }
                Button { send(form) } label: {
                    Label(Strings.send, systemImage: needsPerson ? "lock.fill" : "paperplane.fill").frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .disabled(!isReady || content(form) == nil)
                .accessibilityIdentifier(QA.sendWords)
            }
        }
    }

    private var words: Binding<String> {
        Binding(
            get: { @MainActor in drafts.form(for: card).words },
            set: { @MainActor text in
                var form = drafts.form(for: card)
                form.words = text
                drafts.keep(form)
            }
        )
    }

    private func content(_ form: AnswerForm) -> AnswerContent? {
        if case let .success(content) = form.inWords { content } else { nil }
    }

    private func send(_ form: AnswerForm) {
        guard let content = content(form) else { return }
        isFocused = false
        press(content)
    }
}

/// The options of a question with one part. One tap answers.
struct OptionButtons: View {
    let card: Card
    let options: [OptionList.Option]
    let press: @MainActor (AnswerContent) -> Void
    @Environment(Drafts.self) private var drafts

    var body: some View {
        VStack(spacing: 10) {
            ForEach(options) { option in
                Button {
                    if let content = card.answer(picking: option.id) { press(content) }
                } label: {
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(verbatim: option.choice.label).font(.body.weight(.semibold))
                            if !option.explanation.isEmpty {
                                Text(verbatim: option.explanation).font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        if option.choice.need == .presence {
                            Image(systemName: "lock.fill").foregroundStyle(.secondary).accessibilityHidden(true)
                        }
                    }
                    .padding(.vertical, 4)
                }
                .buttonStyle(.bordered)
                .controlSize(.large)
                .accessibilityHint(Text(verbatim: option.choice.need == .presence ? Strings.presenceHint : ""))
                .accessibilityIdentifier(QA.choice(option.id))
            }
        }
        // A tap would drop the words that are written in the field.
        .disabled(!drafts.form(for: card).words.isEmpty)
    }
}

/// The parts of a question that has several, or that takes several picks. The
/// button below the page sends them together.
struct FormParts: View {
    let card: Card
    @Environment(Drafts.self) private var drafts

    var body: some View {
        let form = drafts.form(for: card)
        VStack(alignment: .leading, spacing: 24) {
            ForEach(Array(card.parts.enumerated()), id: \.offset) { index, part in
                VStack(alignment: .leading, spacing: 10) {
                    if !part.header.isEmpty {
                        Text(verbatim: part.header).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                    }
                    Text(verbatim: part.text).font(.body.weight(.medium)).accessibilityAddTraits(.isHeader)
                    if part.multi { Text(verbatim: Strings.severalPicks).font(.footnote).foregroundStyle(.secondary) }
                    ForEach(part.choices) { choice in
                        PickRow(choice: choice, isPicked: form.isPicked(choice.id, in: index), isMulti: part.multi) {
                            change { $0.toggle(choice.id, in: index) }
                        }
                    }
                    if part.custom {
                        TextField(Strings.ownWords, text: text(of: index), axis: .vertical)
                            .lineLimit(1...6)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 10)
                            .background(.fill.tertiary, in: .rect(cornerRadius: 12))
                    }
                }
            }
        }
        // Words for the question as a whole take the place of all parts.
        .disabled(card.reply != .none && !form.reply.isEmpty)
    }

    private func text(of part: Int) -> Binding<String> {
        Binding(
            get: { @MainActor in drafts.form(for: card).text(of: part) },
            set: { @MainActor text in change { $0.write(text, in: part) } }
        )
    }

    private func change(_ edit: (inout AnswerForm) -> Void) {
        var form = drafts.form(for: card)
        edit(&form)
        drafts.keep(form)
    }
}

private struct PickRow: View {
    let choice: CardChoice
    let isPicked: Bool
    let isMulti: Bool
    let toggle: @MainActor () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: symbol).foregroundStyle(isPicked ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                    .accessibilityHidden(true)
                Text(verbatim: choice.label).multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(12)
            .background(.fill.quaternary, in: .rect(cornerRadius: 12))
            .contentShape(.rect(cornerRadius: 12))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isPicked ? .isSelected : [])
        .accessibilityIdentifier(QA.choice(choice.id))
    }

    /// Round where one answer counts, square where several do.
    private var symbol: String {
        switch (isMulti, isPicked) {
        case (false, false): "circle"
        case (false, true): "largecircle.fill.circle"
        case (true, false): "square"
        case (true, true): "checkmark.square.fill"
        }
    }
}
