import UIKit

/// A custom text view with the callbacks herdr-uikit's GPUITextInputView has: UIKeyInput, UITextInput, all four
/// press methods and insertDictationResult. It draws its own text and records every callback.
final class ProbeTextView: UIView, UITextInput {
    /// What the view does with a hardware key that types a character.
    enum Consume: String {
        /// Every press goes on to UIKit.
        case off
        /// The view inserts the character itself and UIKit never sees the press.
        case all
        /// As `all`, but only while the input language has no composition (not ja, ko, zh).
        case latin
        /// Return, Escape, arrows and Command keys end what UIKit is composing: the view drains UIKit, hands all
        /// text over, tells UIKit and keeps the key. The software Return is `insertText("\n")`; UIKit is told of
        /// that one in the next main queue turn.
        case ends
        /// While text is marked, as `ends` for every key that types no character: Tab, Delete, Control keys and
        /// function keys too. A dead key's accent becomes plain text that way.
        case endsAll
        /// The view keeps Command keys, as the app's own shortcuts, and does nothing itself (hook `kept`).
        case shortcut
        /// The core's way with a dead key: it goes to UIKit, but its accent stays outside the document and
        /// `markedTextRange` is nil. The next key is typed from its own `characters`; a main-queue block then
        /// tells UIKit once.
        case accent
        /// As `accent`, but the view drains and tells in that key's press.
        case accentNow
        /// The view keeps a dead key and does nothing with it.
        case dead

        var holdsAccent: Bool { self == .accent || self == .accentNow }
    }

    /// What the view does when UIKit marks a word once more that was just committed, before any other key.
    enum Echo: String {
        case takes, drops
        /// Drops it, and tells UIKit in the next main queue turn that its text is not there.
        case dropsAndTells
    }

    let number: Int
    var document: ProbeDocument
    var echo = Echo.takes
    /// The word whose composition ended last, until the next press.
    private var committed: String?
    var keep = Keep.all
    /// What a host would show: text that left the document, less what a Delete without text before it took.
    private var host = ""
    var consume = Consume.off
    /// Overrides `textInputMode` until the view got the language; nil leaves UIKit's answer alone.
    var wantedMode: String?
    /// Runs what the scenario armed for `hook`.
    var hook: ((String) -> Void)?
    /// The accent of a dead key that UIKit marked, while `consume` holds it outside the document.
    private var accent: String?
    /// Presses that this view kept from UIKit; their releases are kept too.
    private var consumed: Set<Int> = []
    private var recorder: Recorder { Recorder.shared }

    weak var inputDelegate: UITextInputDelegate?
    var markedTextStyle: [NSAttributedString.Key: Any]?

    init(number: Int, document: ProbeDocument, frame: CGRect) {
        self.number = number
        self.document = document
        super.init(frame: frame)
        backgroundColor = .secondarySystemBackground
        contentMode = .redraw
        accessibilityIdentifier = "probe.text.\(number)"
    }

    required init?(coder: NSCoder) { nil }

    var summary: [String: Any] {
        [
            "view": number, "first": isFirstResponder, "window": window != nil, "doc": document.id,
            "text": document.text as String, "marked": pair(document.marked), "selection": pair(document.selection),
            "view_language": super.textInputMode?.primaryLanguage ?? NSNull(),
            "delegate": inputDelegate != nil, "visible": host + (document.text as String),
        ]
    }

    /// Records a callback that may change the text: the marked range before and after, and who called.
    func mutation(_ name: String, _ fields: [String: Any], _ body: () -> Void) {
        var fields = fields
        fields["marked_before"] = pair(document.marked)
        recorder.inside(name, body)
        setNeedsDisplay()
        recorder.write(name, fields, calls: true)
        handOver(after: name, inserted: name == "insertText" ? fields["string"] as? String : nil)
        hook?(name)
    }

    /// Text that `keep` does not keep leaves the document, as if sent to a host.
    private func handOver(after name: String, inserted: String?) {
        guard document.marked == nil else { return }
        let (length, told) = keep.leaving(document.text, inserted: inserted)
        guard length > 0 else { return }
        leave(length, after: name)
        guard told else { return }
        DispatchQueue.main.async { [weak self] in self?.tell("act.told") }
    }

    private func leave(_ length: Int, after name: String) {
        let sent = document.text.substring(to: length)
        host += sent
        document.dropFront(length)
        recorder.write("sent", ["string": sent, "after": name, "on": number])
    }

    private func tell(_ name: String) {
        recorder.inside(name) {
            inputDelegate?.textWillChange(self)
            inputDelegate?.textDidChange(self)
        }
        recorder.write(name, ["on": number])
    }

    /// `Consume.ends`: whatever UIKit still holds comes first, then the text is final, then the key is spent.
    private func end(_ key: UIKey) {
        tell("act.drain")
        finish()
        tell("act.told")
        host += "<\(key.keyCode.rawValue)>"
    }

    /// The text of the document is final and leaves it.
    func finish() {
        remember()
        document.marked = nil
        if document.text.length > 0 { leave(document.text.length, after: "end") }
    }

    private func remember() {
        if let marked = document.marked { committed = document.text.substring(with: marked) }
    }

    // MARK: Responder

    override var canBecomeFirstResponder: Bool { true }

    override func becomeFirstResponder() -> Bool {
        recorder.write("becomeFirstResponder")
        let became = recorder.inside("becomeFirstResponder") { super.becomeFirstResponder() }
        recorder.write("becomeFirstResponder.return", ["result": became])
        return became
    }

    override func resignFirstResponder() -> Bool {
        recorder.write("resignFirstResponder", calls: true)
        let resigned = recorder.inside("resignFirstResponder") { super.resignFirstResponder() }
        recorder.write("resignFirstResponder.return", ["result": resigned])
        return resigned
    }

    override var textInputMode: UITextInputMode? {
        if let wantedMode, let mode = InputModes.find(wantedMode) { return mode }
        return super.textInputMode
    }

    override func willMove(toWindow window: UIWindow?) {
        if window == nil { recorder.write("leavesWindow", ["leaving": number]) }
        super.willMove(toWindow: window)
    }

    // MARK: Presses

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        route(presses, "pressesBegan", "pressBegan") { super.pressesBegan($0, with: event) }
    }

    override func pressesChanged(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        route(presses, "pressesChanged", "pressChanged") { super.pressesChanged($0, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        route(presses, "pressesEnded", "pressEnded") { super.pressesEnded($0, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        route(presses, "pressesCancelled", "pressCancelled") { super.pressesCancelled($0, with: event) }
    }

    private func route(
        _ presses: Set<UIPress>, _ selector: String, _ hookName: String, _ forward: (Set<UIPress>) -> Void
    ) {
        let described = presses.map(Self.describe)
        // `on` is this view, whichever view the recorder follows now.
        recorder.write(
            selector, ["presses": described, "count": presses.count, "on": number], calls: recorder.traceLoop)
        let label = described.compactMap { $0["usage"] as? Int }.map(String.init).joined(separator: "+")
        markers("\(hookName) \(label)")
        hook?(hookName + ".before")
        let began = selector == "pressesBegan"
        if began { committed = nil }
        let kept = presses.filter { began ? keeps($0) : consumed.contains($0.key?.keyCode.rawValue ?? -1) }
        for press in kept {
            guard let key = press.key else { continue }
            if began {
                consumed.insert(key.keyCode.rawValue)
                if consume == .ends || consume == .endsAll {
                    end(key)
                    continue
                }
                if consume.holdsAccent {
                    typeHeld(key)
                    continue
                }
                if consume == .shortcut || consume == .dead {
                    recorder.write("kept", ["on": number])
                    hook?("kept")
                    continue
                }
                document.insert(key.characters)
                setNeedsDisplay()
                recorder.write("consumed", ["characters": key.characters, "on": number])
            } else if selector != "pressesChanged" {
                consumed.remove(key.keyCode.rawValue)
            }
        }
        let rest = presses.subtracting(kept)
        if !rest.isEmpty {
            recorder.inside(selector) { forward(rest) }
        }
        recorder.write(selector + ".return", ["on": number, "forwarded": rest.count])
        hook?(hookName + ".after")
    }

    /// HID usages of Return, Escape and the arrows.
    private static let endKeys: Set<Int> = [40, 41, 79, 80, 81, 82]

    /// HID usages of the keys that type no character: Return to Tab, F1 to F12, Insert to the arrows.
    private static func typesNothing(_ usage: Int) -> Bool {
        (40...43).contains(usage) || (58...69).contains(usage) || (73...82).contains(usage)
    }

    /// The key after a dead key, typed from its press; a key without a character leaves the accent as text.
    private func typeHeld(_ key: UIKey) {
        let typed = Self.typesNothing(key.keyCode.rawValue) ? accent ?? "" : key.characters
        accent = nil
        document.insert(typed)
        setNeedsDisplay()
        recorder.write("consumed", ["characters": key.characters, "typed": typed, "on": number])
        if consume == .accentNow {
            tell("act.drain")
            tell("act.told")
        } else {
            DispatchQueue.main.async { [weak self] in self?.tell("act.told") }
        }
    }

    private func keeps(_ press: UIPress) -> Bool {
        if consume.holdsAccent || consume == .dead {
            guard let key = press.key, !(224...231).contains(key.keyCode.rawValue) else { return false }
            if consume.holdsAccent { return accent != nil }
            return key.characters.isEmpty && !key.charactersIgnoringModifiers.isEmpty
        }
        if [.ends, .endsAll, .shortcut].contains(consume) {
            guard let key = press.key, !(224...231).contains(key.keyCode.rawValue) else { return false }
            let command = key.modifierFlags.contains(.command)
            switch consume {
            case .shortcut: return command
            case .ends: return Self.endKeys.contains(key.keyCode.rawValue) || command
            default:
                return document.marked != nil
                    && (Self.typesNothing(key.keyCode.rawValue) || command || key.modifierFlags.contains(.control))
            }
        }
        guard consume != .off, let key = press.key, !key.characters.isEmpty,
              key.modifierFlags.isDisjoint(with: [.command, .control]),
              key.characters.unicodeScalars.allSatisfy({ $0.value >= 0x20 && $0.value != 0x7F && $0.value < 0xF700 }),
              document.marked == nil
        else { return false }
        guard consume == .latin else { return true }
        let language = super.textInputMode?.primaryLanguage ?? ""
        return !["ja", "ko", "zh", "yue"].contains { language.hasPrefix($0) }
    }

    static func describe(_ press: UIPress) -> [String: Any] {
        guard let key = press.key else { return ["type": press.type.rawValue, "phase": press.phase.rawValue] }
        return [
            "usage": key.keyCode.rawValue, "characters": key.characters,
            "scalars": key.characters.unicodeScalars.map { String($0.value, radix: 16) },
            "unmodified": key.charactersIgnoringModifiers, "modifiers": key.modifierFlags.rawValue,
            "phase": press.phase.rawValue, "timestamp": (press.timestamp * 1000).rounded(),
        ]
    }

    /// One line each when the main queue, a timer of delay 0 and a second main queue turn come round, so that
    /// the file shows whether a press's text came before or after them.
    private func markers(_ label: String) {
        DispatchQueue.main.async {
            Recorder.shared.write("marker", ["kind": "async", "of": label], quiet: true)
            DispatchQueue.main.async {
                Recorder.shared.write("marker", ["kind": "async2", "of": label], quiet: true)
            }
        }
        perform(#selector(delayed(_:)), with: label as NSString, afterDelay: 0)
        // UIKit's keyboard tasks run by the same means.
        performSelector(onMainThread: #selector(performed(_:)), with: label as NSString, waitUntilDone: false)
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) {
            MainActor.assumeIsolated {
                Recorder.shared.write("marker", ["kind": "block", "of": label], quiet: true)
            }
        }
    }

    @objc private func performed(_ label: NSString) {
        recorder.write("marker", ["kind": "performed", "of": label as String], quiet: true)
    }

    @objc private func delayed(_ label: NSString) {
        recorder.write("marker", ["kind": "delay0", "of": label as String], quiet: true)
    }

    // MARK: Edit commands

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        [#selector(copy(_:)), #selector(cut(_:)), #selector(paste(_:)), #selector(selectAll(_:))].contains(action)
    }

    override func paste(_ sender: Any?) { recorder.write("paste:", ["on": number], calls: true) }
    override func copy(_ sender: Any?) { recorder.write("copy:", ["on": number], calls: true) }
    override func cut(_ sender: Any?) { recorder.write("cut:", ["on": number], calls: true) }
    override func selectAll(_ sender: Any?) { recorder.write("selectAll:", ["on": number], calls: true) }

    // MARK: UIKeyInput

    var hasText: Bool {
        recorder.query("hasText")
        return true
    }

    func insertText(_ text: String) {
        if consume == .ends, text == "\n" {
            recorder.write("insertText.kept", ["string": text, "on": number], calls: true)
            finish()
            host += "<40>"
            DispatchQueue.main.async { [weak self] in self?.tell("act.told") }
            return
        }
        mutation("insertText", ["string": text, "on": number]) { document.insert(text) }
    }

    func deleteBackward() {
        // Without text before the cursor the key goes to the host, which deletes one character.
        let host = document.text.length == 0
        mutation("deleteBackward", ["on": number, "host": host]) { document.deleteBackward() }
        if host, !self.host.isEmpty { self.host.removeLast() }
    }

    // MARK: UITextInput, changes

    func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        let string = markedText ?? ""
        if echo != .takes, !string.isEmpty, string == committed {
            recorder.write("setMarkedText.dropped", ["string": string, "on": number], calls: true)
            guard echo == .dropsAndTells else { return }
            DispatchQueue.main.async { [weak self] in self?.tell("act.told") }
            return
        }
        mutation(
            "setMarkedText",
            ["string": string, "nil": markedText == nil, "selected": pair(selectedRange), "on": number]
        ) {
            if consume.holdsAccent {
                accent = string.isEmpty ? nil : string
            } else {
                document.mark(string, selected: selectedRange)
            }
        }
    }

    func unmarkText() {
        remember()
        mutation("unmarkText", ["on": number]) { document.marked = nil }
    }

    func replace(_ range: UITextRange, withText text: String) {
        guard let range = range as? ProbeRange else { return }
        mutation("replaceRange", ["string": text, "range": pair(range.range), "on": number]) {
            document.replace(range.range, with: text)
            document.marked = nil
        }
    }

    var selectedTextRange: UITextRange? {
        get {
            recorder.query("selectedTextRange", "\(document.selection)")
            return ProbeRange(document.selection)
        }
        set {
            let range = (newValue as? ProbeRange)?.range
            mutation("setSelectedTextRange", ["range": pair(range), "on": number]) {
                if let range { document.selection = document.clamp(range) }
            }
        }
    }

    func insertDictationResult(_ dictationResult: [UIDictationPhrase]) {
        let string = dictationResult.map(\.text).joined()
        mutation("insertDictationResult", ["string": string, "on": number]) { document.insert(string) }
    }

    // MARK: UITextInput, questions

    var markedTextRange: UITextRange? {
        recorder.query("markedTextRange", "\(String(describing: document.marked))")
        return document.marked.map(ProbeRange.init)
    }

    func text(in range: UITextRange) -> String? {
        guard let range = (range as? ProbeRange)?.range else { return nil }
        let string = document.text.substring(with: document.clamp(range))
        recorder.query("textInRange", "\(range) \(string)")
        return string
    }

    var beginningOfDocument: UITextPosition { ProbePosition(0) }

    var endOfDocument: UITextPosition {
        recorder.query("endOfDocument", "\(document.text.length)")
        return ProbePosition(document.text.length)
    }

    var tokenizer: UITextInputTokenizer { UITextInputStringTokenizer(textInput: self) }

    func textRange(from start: UITextPosition, to end: UITextPosition) -> UITextRange? {
        guard let start = (start as? ProbePosition)?.offset, let end = (end as? ProbePosition)?.offset else { return nil }
        return ProbeRange(NSRange(location: min(start, end), length: abs(end - start)))
    }

    func position(from position: UITextPosition, offset: Int) -> UITextPosition? {
        guard let from = (position as? ProbePosition)?.offset else { return nil }
        let target = from + offset
        return (0...document.text.length).contains(target) ? ProbePosition(target) : nil
    }

    func position(
        from position: UITextPosition, in direction: UITextLayoutDirection, offset: Int
    ) -> UITextPosition? {
        switch direction {
        case .left, .up: return self.position(from: position, offset: -offset)
        default: return self.position(from: position, offset: offset)
        }
    }

    func compare(_ position: UITextPosition, to other: UITextPosition) -> ComparisonResult {
        let left = (position as? ProbePosition)?.offset ?? 0
        let right = (other as? ProbePosition)?.offset ?? 0
        return left < right ? .orderedAscending : left > right ? .orderedDescending : .orderedSame
    }

    func offset(from: UITextPosition, to end: UITextPosition) -> Int {
        ((end as? ProbePosition)?.offset ?? 0) - ((from as? ProbePosition)?.offset ?? 0)
    }

    func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection) -> UITextPosition? {
        direction == .left || direction == .up ? range.start : range.end
    }

    func characterRange(
        byExtending position: UITextPosition, in direction: UITextLayoutDirection
    ) -> UITextRange? {
        guard let other = self.position(from: position, in: direction, offset: 1) else { return nil }
        return textRange(from: position, to: other)
    }

    func baseWritingDirection(
        for position: UITextPosition, in direction: UITextStorageDirection
    ) -> NSWritingDirection { .leftToRight }

    func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}

    // MARK: Geometry: every UTF-16 unit is 20 points wide, on one line

    private static let cell = CGSize(width: 20, height: 30)

    func firstRect(for range: UITextRange) -> CGRect {
        let range = (range as? ProbeRange)?.range ?? NSRange(location: 0, length: 0)
        recorder.query("firstRectForRange", "\(range)")
        return CGRect(
            x: CGFloat(range.location) * Self.cell.width, y: 0,
            width: max(CGFloat(range.length), 1) * Self.cell.width, height: Self.cell.height)
    }

    func caretRect(for position: UITextPosition) -> CGRect {
        let offset = (position as? ProbePosition)?.offset ?? 0
        recorder.query("caretRectForPosition", "\(offset)")
        return CGRect(x: CGFloat(offset) * Self.cell.width, y: 0, width: 2, height: Self.cell.height)
    }

    func selectionRects(for range: UITextRange) -> [UITextSelectionRect] { [] }

    func closestPosition(to point: CGPoint) -> UITextPosition? {
        ProbePosition(min(max(Int(point.x / Self.cell.width), 0), document.text.length))
    }

    func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? {
        closestPosition(to: point)
    }

    func characterRange(at point: CGPoint) -> UITextRange? {
        closestPosition(to: point).flatMap { characterRange(byExtending: $0, in: .right) }
    }

    override func draw(_ rect: CGRect) {
        let whole = document.text as String
        let attributed = NSMutableAttributedString(
            string: whole, attributes: [.font: UIFont.systemFont(ofSize: 20), .foregroundColor: UIColor.label])
        if let marked = document.marked {
            attributed.addAttribute(
                .underlineStyle, value: NSUnderlineStyle.single.rawValue, range: document.clamp(marked))
        }
        attributed.draw(in: bounds)
    }

    // MARK: Traits: no text assistance, as the terminal asks for

    var autocapitalizationType: UITextAutocapitalizationType = .none
    var autocorrectionType: UITextAutocorrectionType = .no
    var spellCheckingType: UITextSpellCheckingType = .no
    var inlinePredictionType: UITextInlinePredictionType = .no
    var smartQuotesType: UITextSmartQuotesType = .no
    var smartDashesType: UITextSmartDashesType = .no
    var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
    var returnKeyType: UIReturnKeyType = .default
}
