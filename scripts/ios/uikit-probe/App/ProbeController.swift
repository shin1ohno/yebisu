import UIKit

/// Owns the text views and documents, and carries out what a scenario asks for.
final class ProbeController: UIViewController {
    private struct Armed {
        let hook: String
        let action: String
        let when: String
    }

    private var views: [ProbeTextView] = []
    private var documents: [ProbeDocument] = []
    private var armed: [Armed] = []
    private var viewCount = 0
    private var recorder: Recorder { Recorder.shared }

    /// The view that has, or should have, the keyboard.
    private var current: ProbeTextView? { views.last }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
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
            armed.append(
                Armed(
                    hook: command["hook"] as? String ?? "", action: command["name"] as? String ?? "",
                    when: command["when"] as? String ?? "inline"))
        case "note":
            recorder.write("note", ["note": command["text"] ?? ""], quiet: true)
        case "want":
            current?.wantedMode = command["mode"] as? String
        case "consume":
            current?.consume = ProbeTextView.Consume(rawValue: command["mode"] as? String ?? "") ?? .off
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
        recorder.view = fresh
        recorder.write("scenario.ready", ["mode": InputModes.describe(fresh.textInputMode)])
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
        let next = armed.remove(at: index)
        switch next.when {
        case "async": DispatchQueue.main.async { [weak self] in _ = self?.act(next.action) }
        case "delay0": perform(#selector(delayedAction(_:)), with: next.action as NSString, afterDelay: 0)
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
            case "place": told(current, how) { self.nextPlace(current) }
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
    private func told(_ view: ProbeTextView, _ how: String, _ change: () -> Void) {
        let delegate = view.inputDelegate
        switch how {
        case "text":
            delegate?.textWillChange(view)
            change()
            delegate?.textDidChange(view)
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
            DispatchQueue.main.async {
                Recorder.shared.inside("act.late") {
                    view.inputDelegate?.textWillChange(view)
                    view.inputDelegate?.textDidChange(view)
                }
                Recorder.shared.write("act.late")
            }
        default:
            change()
        }
        view.setNeedsDisplay()
    }

    /// The same view answers from another document, which has other text and no marked range.
    private func nextPlace(_ view: ProbeTextView) {
        let next = ProbeDocument(id: documents.count + 1)
        next.reset(to: "p\(next.id):")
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
