import ObjectiveC
import UIKit
import XCTest

/// Not a test of anything: the hands and eyes of run.py inside the Simulator. It stays there, touches what it is told
/// to touch and reads what accessibility shows, over 127.0.0.1. Keys do not come from here (uikit-probe/hid/simkeys.m).
final class Hands: XCTestCase {
    private var issues: [String] = []
    private var app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
    private lazy var springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")

    override func record(_ issue: XCTIssue) {
        issues.append(issue.compactDescription)
        print("HANDS ISSUE \(issue.compactDescription)")
    }

    func testServe() {
        continueAfterFailure = true
        print("HANDS QUIESCENCE \(Self.skipQuiescence() ?? "skipped")")
        let port = UInt16(ProcessInfo.processInfo.environment["HANDS_PORT"] ?? "") ?? 47012
        print("HANDS SERVING \(port)")
        print("HANDS END \(LineServer(port: port) { self.answer($0) }.run())")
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
        switch name {
        case "hello":
            return ["hello": true]
        case "launch":
            XCUIDevice.shared.orientation = .landscapeLeft
            app.launchEnvironment = command["env"] as? [String: String] ?? [:]
            app.launch()
            return ["state": app.state.rawValue]
        case "terminate":
            app.terminate()
            return ["state": app.state.rawValue]
        case "app":
            return ["state": app.state.rawValue]
        case "activate":
            app.activate()
            return ["state": app.state.rawValue]
        case "home":
            XCUIDevice.shared.press(.home)
            return [:]
        case "turn":
            let now = XCUIDevice.shared.orientation
            XCUIDevice.shared.orientation = now == .portrait ? .landscapeLeft : .portrait
            return ["portrait": now != .portrait]
        case "state":
            // One element, one query: the app is typing meanwhile.
            let element = app.descendants(matching: .any).matching(identifier: "qa.state").firstMatch
            guard element.exists else { return ["qa": NSNull()] }
            return ["qa": element.value as? String ?? ""]
        case "tap":
            point(command).tap()
            return [:]
        case "double-tap":
            point(command).doubleTap()
            return [:]
        case "press":
            point(command).press(forDuration: command["hold"] as? Double ?? 1)
            return [:]
        case "pasteboard":
            UIPasteboard.general.string = command["text"] as? String ?? ""
            return [:]
        case "allow":
            // The question the system asks over the app, for example before it hands over another app's copy.
            let labels = command["labels"] as? [String] ?? []
            let end = Date().addingTimeInterval(command["limit"] as? Double ?? 1.5)
            repeat {
                for root in [springboard, app] {
                    let alert = root.alerts.firstMatch
                    guard alert.exists else { continue }
                    for label in labels where alert.buttons[label].exists {
                        alert.buttons[label].tap()
                        return ["answered": label]
                    }
                    return ["answered": "", "alert": alert.label]
                }
            } while Date() < end
            return ["answered": NSNull()]
        case "tree":
            return tree(command["springboard"] as? Bool == true ? springboard : app,
                        keyboardOnly: command["keyboard"] as? Bool ?? false)
        default:
            return ["error": "unknown command \(name)"]
        }
    }

    private func point(_ command: [String: Any]) -> XCUICoordinate {
        let place = CGVector(dx: command["x"] as? Double ?? 0, dy: command["y"] as? Double ?? 0)
        return app.coordinate(withNormalizedOffset: .zero).withOffset(place)
    }

    /// Every element with a label, an identifier or a value, flat.
    private func tree(_ root: XCUIApplication, keyboardOnly: Bool) -> [String: Any] {
        let element: XCUIElement = keyboardOnly ? root.keyboards.firstMatch : root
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
        let type = element.elementType
        let field = type == .textField || type == .searchField || type == .textView || type == .secureTextField
        if field || !element.label.isEmpty || !element.identifier.isEmpty || !value.isEmpty {
            let frame = element.frame
            found.append([
                "type": type.rawValue, "field": field, "label": element.label, "id": element.identifier,
                "value": value, "placeholder": element.placeholderValue ?? "", "focus": element.hasFocus,
                "frame": [frame.minX, frame.minY, frame.width, frame.height].map { Double($0) },
            ])
        }
        for child in element.children { collect(child, into: &found) }
    }

    /// run.py waits for the app itself. XCTest's own wait for idle around each event would only add time, and an
    /// animation that never ends makes it take minutes (docs/ci-simulator.md, class C-anim). Returns what is missing,
    /// or nil once the wait is gone.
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
