import BellKit
import SwiftUI

/// Under a terminal: the lock, and behind it the text field and the keys.
///
/// It says all the time that keys go to the terminal. They are no answer: nothing
/// signs them, and nothing checks which question they reach.
struct TermTypingBar: View {
    let session: TermSession
    @State private var draft = TermDraft()

    private var typing: TermTyping { session.typing }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if typing.access == .open {
                heading
                composer
                TermKeyRows(typing: typing)
            } else {
                locked
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 8)
        // Under the keyboard too, whose corners are round.
        .background { Rectangle().fill(.bar).ignoresSafeArea() }
        .sensoryFeedback(.warning, trigger: typing.access) { _, access in access == .open }
    }

    @ViewBuilder private var problem: some View {
        if let problem = typing.problem {
            Label(Strings.typing(problem), systemImage: "exclamationmark.triangle.fill")
                .font(.footnote)
                .foregroundStyle(.orange)
                .accessibilityIdentifier("terminal.problem")
        }
    }

    @ViewBuilder private var locked: some View {
        problem
        Text(Strings.readOnly).font(.footnote).foregroundStyle(.secondary)
        Button {
            Task { await typing.unlock() }
        } label: {
            Label(Strings.unlockTyping, systemImage: "lock").frame(maxWidth: .infinity)
        }
        .buttonStyle(.bordered)
        .controlSize(.large)
        .disabled(!session.isLive || typing.access == .asking)
        .accessibilityIdentifier("terminal.unlock")
    }

    @ViewBuilder private var heading: some View {
        HStack(spacing: 8) {
            Label(Strings.typingOpen, systemImage: "keyboard").font(.footnote.weight(.semibold))
            Spacer(minLength: 0)
            if typing.isSending { ProgressView().accessibilityLabel(Strings.typingOnItsWay) }
            Button(Strings.lockTyping) { typing.lock() }
                .font(.footnote.weight(.semibold))
                .buttonStyle(.bordered)
                .accessibilityIdentifier("terminal.lock")
        }
        .foregroundStyle(.orange)
        .tint(.orange)
        problem
    }

    private var composer: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TermDraftField(draft: draft, text: draft.text)
                .overlay(alignment: .topLeading) {
                    if draft.text.isEmpty {
                        Text(Strings.writePlaceholder)
                            .foregroundStyle(.tertiary)
                            .padding(.horizontal, 11)
                            .padding(.vertical, 9)
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                }
                .background(.fill.tertiary, in: .rect(cornerRadius: 10))
            Button(Strings.write) { draft.leave(into: typing) }
                .buttonStyle(.borderedProminent)
                .disabled(draft.isBlank || draft.isLeaving || !typing.canType)
                .accessibilityHint(Strings.writeHint)
                .accessibilityIdentifier("terminal.write")
            Button {
                draft.toggleKeyboard()
            } label: {
                Image(systemName: draft.isWriting ? "keyboard.chevron.compact.down" : "keyboard")
            }
            .buttonStyle(.bordered)
            .accessibilityLabel(draft.isWriting ? Strings.hideKeyboard : Strings.showKeyboard)
        }
    }
}
