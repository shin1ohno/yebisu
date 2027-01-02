import UIKit

/// UIKit's own text field with the same keys, as a baseline: a key that it loses is no fault of a custom view.
/// It records its presses and what it shows after every change; UIKit edits its text without a callback of ours.
final class NativeField: UITextField {
    var hook: ((String) -> Void)?
    /// Overrides `textInputMode` until the field has the language, as ProbeTextView does.
    var wantedMode: String?
    private var recorder: Recorder { Recorder.shared }

    override init(frame: CGRect) {
        super.init(frame: frame)
        borderStyle = .roundedRect
        autocorrectionType = .no
        autocapitalizationType = .none
        accessibilityIdentifier = "probe.native"
        addTarget(self, action: #selector(changed), for: .editingChanged)
    }

    required init?(coder: NSCoder) { nil }

    @objc private func changed() { write("native.changed") }

    func write(_ event: String) {
        let shown = text ?? ""
        var marked: Any = NSNull()
        if let range = markedTextRange {
            marked = [offset(from: beginningOfDocument, to: range.start), offset(from: range.start, to: range.end)]
        }
        recorder.write(event, ["text": shown, "marked": marked, "visible": shown, "string": shown], calls: true)
    }

    override var textInputMode: UITextInputMode? {
        if let wantedMode, let mode = InputModes.find(wantedMode) { return mode }
        return super.textInputMode
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        recorder.write("native.pressesBegan", ["presses": presses.map(ProbeTextView.describe)])
        hook?("pressBegan.before")
        recorder.inside("pressesBegan") { super.pressesBegan(presses, with: event) }
        hook?("pressBegan.after")
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        recorder.write("native.pressesEnded", ["presses": presses.map(ProbeTextView.describe)])
        recorder.inside("pressesEnded") { super.pressesEnded(presses, with: event) }
    }
}
