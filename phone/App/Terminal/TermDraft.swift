import BellKit
import Observation
import SwiftUI
import UIKit

/// The text a person writes before it goes to a terminal, with the phone's own
/// keyboard, so that Japanese can be composed and read first.
@MainActor
@Observable
final class TermDraft: NSObject, UITextViewDelegate {
    private(set) var text = ""
    private(set) var isWriting = false
    /// A text is on its way. A second press must not type it twice.
    private(set) var isLeaving = false
    @ObservationIgnored fileprivate weak var view: UITextView?

    var isBlank: Bool { text.allSatisfy(\.isWhitespace) }

    func toggleKeyboard() {
        if isWriting { view?.resignFirstResponder() } else { view?.becomeFirstResponder() }
    }

    /// Hands the text to the terminal and forgets it once the host has taken it.
    func leave(into typing: TermTyping) {
        guard !isLeaving else { return }
        // Takes what is still being converted, as the person sees it.
        view?.unmarkText()
        if let view { text = view.text }
        let sent = text
        isLeaving = true
        Task {
            if await typing.enter(sent), text.hasPrefix(sent) {
                // More may have been written meanwhile.
                show(String(text.dropFirst(sent.count)))
            }
            isLeaving = false
        }
    }

    private func show(_ text: String) {
        self.text = text
        view?.text = text
    }

    func textViewDidChange(_ textView: UITextView) { text = textView.text }
    func textViewDidBeginEditing(_ textView: UITextView) { isWriting = true }
    func textViewDidEndEditing(_ textView: UITextView) { isWriting = false }
}

/// The field for a `TermDraft`. SwiftUI's own field turns "--" into a dash and
/// straight quotes into curly ones, which breaks a command, and cannot be told not
/// to.
struct TermDraftField: UIViewRepresentable {
    let draft: TermDraft
    /// The text of `draft`. It is only here to have the field measured again.
    let text: String

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.text = draft.text
        view.delegate = draft
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.backgroundColor = .clear
        view.textContainerInset = UIEdgeInsets(top: 9, left: 6, bottom: 9, right: 6)
        view.autocapitalizationType = .none
        view.autocorrectionType = .no
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.accessibilityLabel = Strings.writeLabel
        view.accessibilityIdentifier = "terminal.text"
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        draft.view = view
        return view
    }

    /// The field holds the text; setting it would break off a conversion.
    func updateUIView(_ view: UITextView, context: Context) { view.invalidateIntrinsicContentSize() }

    static func dismantleUIView(_ view: UITextView, coordinator: ()) {
        view.resignFirstResponder()
    }

    /// As high as its text, up to about four lines.
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        let height = uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let line = uiView.font?.lineHeight ?? 20
        return CGSize(width: width, height: min(height, line * 4 + 18))
    }
}
