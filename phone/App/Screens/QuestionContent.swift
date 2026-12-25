import BellKit
import SwiftUI

/// The question itself: its words, the text it is about, and for a question with
/// options the options.
struct QuestionContent: View {
    let card: Card
    let reader: QuestionReader
    /// Whether an answer can be given now.
    let isOpen: Bool
    /// Whether the buttons take presses yet.
    let isReady: Bool
    let press: @MainActor (AnswerContent) -> Void

    var body: some View {
        switch card.kind {
        case .approval, .plan:
            words
            if let text = reader.text {
                TextBlock(text: text, isCode: card.kind == .approval, number: reader.textNumber) { reader.didSeeEnd(ofText: $0) }
                if case .loading = reader.whole {
                    Label(Strings.loadingWhole, systemImage: "ellipsis").font(.footnote).foregroundStyle(.secondary)
                }
            }
        case .choice, .text:
            let list = OptionList(card)
            if needsForm {
                if !list.rest.isEmpty { TextBlock(text: ShownText(list.rest), isCode: false) }
                FormParts(card: card).disabled(!isOpen)
            } else {
                words
                if !list.rest.isEmpty { TextBlock(text: ShownText(list.rest), isCode: false) }
                OptionButtons(card: card, options: list.options, press: press).disabled(!isReady)
            }
            // The options stand above in full. What only this text has is, for
            // example, a preview of an option.
            if case .ready = reader.whole, card.wholeText == nil, let text = reader.text {
                DisclosureGroup(Strings.wholeText) { TextBlock(text: text, isCode: true).padding(.top, 8) }
            }
        }
    }

    private var needsForm: Bool { Offers.of(card, on: .app).form }

    /// The question comes first and carries the host's warning, if there is one.
    private var words: some View {
        ForEach(Array(card.parts.enumerated()), id: \.offset) { _, part in
            VStack(alignment: .leading, spacing: 6) {
                if !part.header.isEmpty {
                    Text(verbatim: part.header).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                }
                if card.isGrave {
                    Label(Strings.grave, systemImage: "exclamationmark.shield.fill")
                        .font(.subheadline.weight(.semibold)).foregroundStyle(.red)
                }
                Text(verbatim: part.text).font(.body.weight(.medium))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// An agent's text, drawn line by line. It is never markup, and nothing in it can
/// be pressed.
struct TextBlock: View {
    let text: ShownText
    /// Code keeps its columns, prose is easier to read without.
    let isCode: Bool
    /// Tells one text from the next in the same place.
    var number = 0
    /// Called when the end of the text is on the screen.
    var didSeeEnd: ((Int) -> Void)?

    var body: some View {
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(text.lines) { TextLine(line: $0) }
            Color.clear
                .frame(height: 2)
                .onScrollVisibilityChange { if $0 { didSeeEnd?(number) } }
                .accessibilityHidden(true)
                .id("end \(number)")
        }
        .font(isCode ? .system(.footnote, design: .monospaced) : .body)
        .padding(.vertical, 10)
        .background(.fill.quaternary, in: .rect(cornerRadius: 12))
    }
}

private struct TextLine: View {
    let line: ShownText.Line

    var body: some View {
        // Wrapped, never cut and never beyond the edge: the end of a long line is
        // where something dangerous could stand.
        Text(verbatim: shown)
            .foregroundStyle(isAside ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 1)
            .background(background)
            .accessibilityLabel(Text(verbatim: spoken))
    }

    private var shown: String {
        if case let .gap(count) = line.kind { return Strings.gap(count) }
        // An empty text would have no height.
        return line.text.isEmpty ? " " : line.text
    }

    private var spoken: String {
        guard !line.continues else { return shown }
        return switch line.kind {
        case .added: "\(Strings.addedLine): \(line.text.dropFirst())"
        case .removed: "\(Strings.removedLine): \(line.text.dropFirst())"
        case .plain, .file, .hunk, .gap: shown
        }
    }

    private var isAside: Bool {
        switch line.kind {
        case .file, .hunk, .gap: true
        case .plain, .added, .removed: false
        }
    }

    private var background: Color {
        switch line.kind {
        case .added: .green.opacity(0.2)
        case .removed: .red.opacity(0.2)
        case .hunk: .secondary.opacity(0.12)
        case .plain, .file, .gap: .clear
        }
    }
}
