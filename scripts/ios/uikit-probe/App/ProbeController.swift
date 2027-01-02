import UIKit

/// Owns the text views and documents, and carries out what a scenario asks for.
final class ProbeController: UIViewController {
    private struct Armed {
        let hook: String
        /// How often the hook still passes before the action runs.
        var skip: Int
        let action: String
        let when: String
    }

    private var views: [ProbeTextView] = []
    private var documents: [ProbeDocument] = []
    private var armed: [Armed] = []
    /// UIKit's own field, while a scenario types into that instead (`@native`).
    private var native: NativeField?
    private var viewCount = 0
    private var recorder: Recorder { Recorder.shared }

    /// The view that has, or should have, the keyboard.
    private var current: ProbeTextView? { views.last }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        let pad = TapPad(frame: CGRect(x: 40, y: 320, width: 800, height: 120))
        pad.touched = { [weak self] in self?.fire("touch") }
        view.addSubview(pad)
        UIApplicationLanguage.launched = true
    }

    // Presses the text view let through, or that came while no text view was first responder.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        recorder.write("controller.pressesBegan", ["presses": presses.map(ProbeTextView.describe)])
        super.pressesBegan(presses, with: event)
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        recorder.write("controller.pressesEnded", ["presses": presses.map(ProbeTextView.describe)])
        super.pressesEnded(presses, with: event)
    }

    override var keyCommands: [UIKeyCommand]? {
        [UIKeyCommand(input: "k", modifierFlags: .command, action: #selector(keyCommand(_:)))]
    }

    @objc private func keyCommand(_ sender: UIKeyCommand) {
        recorder.write("keyCommand", ["input": sender.input ?? ""], calls: true)
    }

    // MARK: Commands of the control socket, on the main thread

    func perform(_ command: [String: Any]) -> [String: Any] {
        switch command["cmd"] as? String {
        case "scenario":
            begin(command)
        case "act":
            guard act(command["name"] as? String ?? "") else { return ["error": "unknown action"] }
        case "arm":
            // `pressBegan.after#3` is the third press from now.
            let hook = (command["hook"] as? String ?? "").split(separator: "#").map(String.init)
            armed.append(
                Armed(
                    hook: hook.first ?? "", skip: (hook.count > 1 ? Int(hook[1]) ?? 1 : 1) - 1,
                    action: command["name"] as? String ?? "", when: command["when"] as? String ?? "inline"))
        case "note":
            recorder.write("note", ["note": command["text"] ?? ""], quiet: true)
        case "want":
            current?.wantedMode = command["mode"] as? String
        case "consume":
            current?.consume = ProbeTextView.Consume(rawValue: command["mode"] as? String ?? "") ?? .off
        case "echo":
            current?.echo = ProbeTextView.Echo(rawValue: command["mode"] as? String ?? "") ?? .takes
        case "native":
            takeNative()
        case "keep":
            current?.keep = Keep(command["mode"] as? String ?? "")
        case "stall":
            // Keys that come meanwhile wait in the system, so that several are pending at once.
            let seconds = (command["ms"] as? Double ?? 0) / 1000
            DispatchQueue.main.async { Thread.sleep(forTimeInterval: seconds) }
        case "trace":
            recorder.traceLoop = true
        case "queries":
            recorder.logQueries = command["on"] as? Bool ?? false
        case "modes":
            return ["modes": UITextInputMode.activeInputModes.map { InputModes.describe($0) }]
        case "state":
            break
        default:
            return ["error": "unknown command"]
        }
        return state()
    }

    private func state() -> [String: Any] {
        var state: [String: Any] = current?.summary ?? [:]
        state["seq"] = recorder.seq
        state["idle_ms"] = (ProcessInfo.processInfo.systemUptime - recorder.lastEvent) * 1000
        state["path"] = recorder.path
        state["app_language"] = UIApplicationLanguage.current ?? NSNull()
        state["mode"] = InputModes.describe(current?.textInputMode)
        state["armed"] = armed.map(\.hook)
        if let native { state["mode"] = InputModes.describe(native.textInputMode) }
        state["documents"] = documents.map { ["id": $0.id, "text": $0.text as String] as [String: Any] }
        return state
    }

    /// A new view with an empty document, as first responder, in the wanted input mode.
    private func begin(_ command: [String: Any]) {
        armed = []
        recorder.begin(command["name"] as? String ?? "?")
        let old = views
        documents = [ProbeDocument(id: 1)]
        let fresh = addView(documents[0])
        fresh.wantedMode = command["mode"] as? String
        _ = fresh.becomeFirstResponder()
        old.forEach { $0.removeFromSuperview() }
        views = [fresh]
        native?.removeFromSuperview()
        native = nil
        recorder.view = fresh
        recorder.write("scenario.ready", ["mode": InputModes.describe(fresh.textInputMode)])
    }

    /// UIKit's own field takes the keyboard from the custom view, in the input source that is in use.
    private func takeNative() {
        let field = NativeField(frame: CGRect(x: 40, y: 80, width: 800, height: 60))
        field.wantedMode = InputModes.identifier(current?.textInputMode)
        field.hook = { [weak self] name in self?.fire(name) }
        view.addSubview(field)
        native = field
        _ = field.becomeFirstResponder()
        field.write("native.ready")
        field.wantedMode = nil
    }

    private func addView(_ document: ProbeDocument) -> ProbeTextView {
        viewCount += 1
        let fresh = ProbeTextView(
            number: viewCount, document: document, frame: CGRect(x: 40, y: 80, width: 800, height: 200))
        fresh.hook = { [weak self] name in self?.fire(name) }
        view.addSubview(fresh)
        views.append(fresh)
        return fresh
    }

    private func fire(_ hook: String) {
        guard let index = armed.firstIndex(where: { $0.hook == hook }) else { return }
        if armed[index].skip > 0 {
            armed[index].skip -= 1
            return
        }
        let next = armed.remove(at: index)
        switch next.when {
        case "async": DispatchQueue.main.async { [weak self] in _ = self?.act(next.action) }
        case "delay0": perform(#selector(delayedAction(_:)), with: next.action as NSString, afterDelay: 0)
        case let late where late.hasPrefix("after."):
            let seconds = (Double(late.dropFirst("after.".count)) ?? 0) / 1000
            DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [weak self] in _ = self?.act(next.action) }
        default: _ = act(next.action)
        }
    }

    @objc private func delayedAction(_ name: NSString) { _ = act(name as String) }

    // MARK: Actions

    /// `<what>[.<how UIKit is told>]`.
    private func act(_ name: String) -> Bool {
        guard let current else { return false }
        let parts = name.split(separator: ".").map(String.init)
        guard let what = parts.first else { return false }
        let how = parts.count > 1 ? parts[1] : "silent"
        recorder.write("act", ["action": name])
        defer { recorder.write("act.return", ["action": name]) }
        return recorder.inside("act") {
            switch what {
            case "clear": told(current, how) { current.document.reset(to: "") }
            case "replace": told(current, how) { current.document.reset(to: "XYZ") }
            case "unmark": told(current, how) { current.document.marked = nil }
            case "nothing": told(current, how) {}
            case "drain": drain(current, how)
            case "place": told(current, how) { self.nextPlace(current) }
            case "empty": told(current, how) { self.nextPlace(current, text: "") }
            case "stall": Thread.sleep(forTimeInterval: (Double(how) ?? 0) / 1000)
            case "leave":
                // The core's own order: drain, hand everything over, change the place and tell.
                drain(current)
                telling(current) {
                    current.finish()
                    self.nextPlace(current)
                }
            case "terminal":
                // From a field to a terminal: an empty document that keeps the open syllable only.
                told(current, how) {
                    self.nextPlace(current, text: "")
                    current.keep = .syllable
                }
            case "resign": _ = current.resignFirstResponder()
            case "become": _ = current.becomeFirstResponder()
            case "reload": current.reloadInputViews()
            case "resignBecome":
                _ = current.resignFirstResponder()
                _ = current.becomeFirstResponder()
            case "placeResign":
                self.nextPlace(current)
                _ = current.resignFirstResponder()
                _ = current.becomeFirstResponder()
            case "resignPlace":
                _ = current.resignFirstResponder()
                self.nextPlace(current)
                _ = current.becomeFirstResponder()
            case "swap": self.swap(current, how)
            case "language": current.wantedMode = parts.count > 1 ? parts[1] : nil
            default: return false
            }
            return true
        }
    }

    /// Runs `change` and tells UIKit about it in the way `how` says.
    private func told(_ view: ProbeTextView, _ how: String, _ change: @escaping () -> Void) {
        let delegate = view.inputDelegate
        switch how {
        case "text": telling(view, change)
        case "selection":
            delegate?.selectionWillChange(view)
            change()
            delegate?.selectionDidChange(view)
        case "both":
            delegate?.textWillChange(view)
            delegate?.selectionWillChange(view)
            change()
            delegate?.selectionDidChange(view)
            delegate?.textDidChange(view)
        case "late":
            change()
            tellLater(view, 0)
        case "twice":
            drain(view)
            telling(view, change)
        case "hop":
            // The change itself waits for the next main queue turn.
            drain(view)
            DispatchQueue.main.async { [weak self] in self?.telling(view, change) }
        case "hopTell":
            drain(view)
            change()
            tellLater(view, 0)
        case "waitTell":
            drain(view)
            change()
            tellLater(view, 0.5)
        case "again":
            telling(view, change)
            tellLater(view, 0)
        case "againLate":
            // Once more after UIKit's delayed candidate refresh had time to come.
            telling(view, change)
            tellLater(view, 0.7)
        default:
            change()
        }
        view.setNeedsDisplay()
    }

    private func telling(_ view: ProbeTextView, _ change: () -> Void) {
        view.inputDelegate?.textWillChange(view)
        change()
        view.inputDelegate?.textDidChange(view)
        view.setNeedsDisplay()
        recorder.write("act.changed")
    }

    /// Tells UIKit of a change that did not happen: it hands over the text of all keys it still holds.
    private func drain(_ view: ProbeTextView, _ how: String = "text") {
        let delegate = view.inputDelegate
        switch how {
        case "willText": delegate?.textWillChange(view)
        case "willSelection": delegate?.selectionWillChange(view)
        case "selection":
            delegate?.selectionWillChange(view)
            delegate?.selectionDidChange(view)
        case "two":
            for number in 1...2 {
                delegate?.textWillChange(view)
                delegate?.textDidChange(view)
                recorder.write("act.told", ["note": "tell \(number)"])
            }
        default:
            delegate?.textWillChange(view)
            delegate?.textDidChange(view)
        }
        recorder.write("act.drained")
    }

    private func tellLater(_ view: ProbeTextView, _ seconds: Double) {
        let tell = {
            Recorder.shared.inside("act.late") {
                view.inputDelegate?.textWillChange(view)
                view.inputDelegate?.textDidChange(view)
            }
            Recorder.shared.write("act.late")
        }
        if seconds == 0 {
            DispatchQueue.main.async(execute: tell)
        } else {
            DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: tell)
        }
    }

    /// The same view answers from another document, which has other text and no marked range.
    private func nextPlace(_ view: ProbeTextView, text: String? = nil) {
        let next = ProbeDocument(id: documents.count + 1)
        next.reset(to: text ?? "p\(next.id):")
        documents.append(next)
        view.document = next
    }

    /// A new view instance takes the old one's place, with a new document.
    private func swap(_ old: ProbeTextView, _ how: String) {
        let next = ProbeDocument(id: documents.count + 1)
        documents.append(next)
        switch how {
        case "resign":
            _ = old.resignFirstResponder()
            let fresh = addView(next)
            _ = fresh.becomeFirstResponder()
            old.removeFromSuperview()
        case "remove":
            old.removeFromSuperview()
            _ = addView(next).becomeFirstResponder()
        case "keep":
            // The old view stays in the window behind the new one.
            _ = addView(next).becomeFirstResponder()
        default:
            let fresh = addView(next)
            _ = fresh.becomeFirstResponder()
            old.removeFromSuperview()
        }
        // Keep the old view alive: a release of a held key may still come to it.
        recorder.view = views.last
    }
}
