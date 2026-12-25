import ObjectiveC
import XCTest

/// Not a test of anything: it stays in the Simulator and types what run.py asks for over 127.0.0.1, through
/// XCUITest's hardware key events and through touches on the software keyboard. run.py holds every scenario.
final class TyperServer: XCTestCase {
    private var issues: [String] = []
    private lazy var app = XCUIApplication()
    private lazy var springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")

    override func record(_ issue: XCTIssue) {
        issues.append(issue.compactDescription)
        print("TYPER ISSUE \(issue.compactDescription)")
    }

    func testServe() {
        continueAfterFailure = true
        print("TYPER QUIESCENCE \(Self.skipQuiescence() ?? "skipped")")
        let port = UInt16(ProcessInfo.processInfo.environment["PROBE_TYPER_PORT"] ?? "") ?? 47002
        print("TYPER SERVING \(port)")
        let end = LineServer(port: port) { self.answer($0) }.run()
        print("TYPER END \(end)")
    }

    private func answer(_ line: String) -> String? {
        guard let command = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any],
              let name = command["cmd"] as? String
        else { return "{\"error\": \"not a command\"}" }
        if name == "quit" { return nil }
        issues = []
        let started = Date()
        var reply = perform(name, command)
        reply["seconds"] = Date().timeIntervalSince(started)
        if !issues.isEmpty { reply["issues"] = issues }
        guard let data = try? JSONSerialization.data(withJSONObject: reply) else { return "{\"error\": \"answer\"}" }
        return String(decoding: data, as: UTF8.self)
    }

    private func perform(_ name: String, _ command: [String: Any]) -> [String: Any] {
        let point = CGVector(dx: command["x"] as? Double ?? 0, dy: command["y"] as? Double ?? 0)
        switch name {
        case "hello":
            return ["hello": true]
        case "launch":
            app.launchEnvironment = command["env"] as? [String: String] ?? [:]
            app.launch()
            return ["state": app.state.rawValue]
        case "terminate":
            app.terminate()
            return ["state": app.state.rawValue]
        case "key":
            let modifiers = Self.modifiers(command["mods"] as? [String] ?? [])
            app.typeKey(Self.key(command["key"] as? String ?? ""), modifierFlags: modifiers)
            return [:]
        case "text":
            app.typeText(command["text"] as? String ?? "")
            return [:]
        case "tap":
            app.coordinate(withNormalizedOffset: .zero).withOffset(point).tap()
            return [:]
        case "screentap":
            // Not through the app, whose main thread may sleep.
            return RawTouch.tap(CGPoint(x: point.dx, y: point.dy)).map { ["problem": $0] } ?? [:]
        case "slowtap":
            springboard.coordinate(withNormalizedOffset: .zero).withOffset(point).tap()
            return [:]
        case "press":
            app.coordinate(withNormalizedOffset: .zero).withOffset(point)
                .press(forDuration: command["hold"] as? Double ?? 1)
            return [:]
        case "tree":
            return tree(keyboardOnly: command["keyboard"] as? Bool ?? false)
        default:
            return ["error": "unknown command \(name)"]
        }
    }

    /// Every element with a label, an identifier or a value, flat.
    private func tree(keyboardOnly: Bool) -> [String: Any] {
        let element: XCUIElement = keyboardOnly ? app.keyboards.firstMatch : app
        guard element.exists else { return ["elements": [[String: Any]](), "exists": false] }
        do {
            var found: [[String: Any]] = []
            try collect(element.snapshot(), into: &found)
            return ["elements": found, "exists": true]
        } catch {
            return ["error": "\(error)"]
        }
    }

    private func collect(_ element: XCUIElementSnapshot, into found: inout [[String: Any]]) {
        let value = element.value.map { "\($0)" } ?? ""
        if !element.label.isEmpty || !element.identifier.isEmpty || !value.isEmpty {
            let frame = element.frame
            found.append([
                "type": element.elementType.rawValue, "label": element.label, "id": element.identifier,
                "value": value, "frame": [frame.minX, frame.minY, frame.width, frame.height].map { Double($0) },
            ])
        }
        for child in element.children { collect(child, into: &found) }
    }

    private static func modifiers(_ names: [String]) -> XCUIElement.KeyModifierFlags {
        var flags: XCUIElement.KeyModifierFlags = []
        for name in names {
            switch name {
            case "control": flags.insert(.control)
            case "option": flags.insert(.option)
            case "shift": flags.insert(.shift)
            case "command": flags.insert(.command)
            case "caps": flags.insert(.capsLock)
            default: break
            }
        }
        return flags
    }

    private static func key(_ name: String) -> String {
        let keys: [String: XCUIKeyboardKey] = [
            "return": .return, "escape": .escape, "delete": .delete, "tab": .tab, "space": .space,
            "up": .upArrow, "down": .downArrow, "left": .leftArrow, "right": .rightArrow,
            "shift": .shift, "caps": .capsLock, "control": .control,
        ]
        return keys[name]?.rawValue ?? name
    }

    /// run.py waits for the app itself, over the app's own socket. XCTest's wait for idle around each event would
    /// only add time, and an interrupted keyboard animation makes it take two minutes for every event
    /// (docs/ci-simulator.md, class C-anim). Returns what is missing, or nil once the wait is gone.
    private static func skipQuiescence() -> String? {
        let selector = NSSelectorFromString("waitForQuiescenceIncludingAnimationsIdle:usingActivity:isPreEvent:")
        guard let type = NSClassFromString("XCUIApplicationProcess") else { return "no XCUIApplicationProcess" }
        guard let method = class_getInstanceMethod(type, selector) else { return "no \(selector)" }
        let encoding = method_getTypeEncoding(method).map { String(cString: $0) } ?? "nothing"
        guard encoding == "v28@0:8B16B20B24" else { return "\(selector) is \(encoding)" }
        let nothing: @convention(block) (NSObject, Bool, Bool, Bool) -> Void = { _, _, _, _ in }
        method_setImplementation(method, imp_implementationWithBlock(nothing))
        return nil
    }
}
