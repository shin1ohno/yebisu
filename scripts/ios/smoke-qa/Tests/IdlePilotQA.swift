import ObjectiveC
import XCTest

/// Pilot (never merged). XCTest waits for the app's animations before and after every event, and one
/// lost stop inside UIKit makes each of those waits last 60 s. This gives the animation half a limit;
/// when it is reached, the rest of that app process goes on without it. The event loop half keeps
/// XCTest's own limit.
enum QAIdleGuard {
    static let limit = 10.0
    private(set) static var stuck = Set<Int32>()
    private static var seen = Set<Int32>()

    /// nil when installed, else the private name this Xcode no longer has.
    static func install() -> String? {
        typealias Wait = @convention(c) (NSObject, Selector, Bool, Bool, Bool) -> Void
        typealias Pid = @convention(c) (NSObject, Selector) -> Int32
        typealias Get = @convention(c) () -> Double
        typealias Put = @convention(c) (Double) -> Void
        let wait = NSSelectorFromString("waitForQuiescenceIncludingAnimationsIdle:usingActivity:isPreEvent:")
        let pid = NSSelectorFromString("processID")
        let finished = NSSelectorFromString("animationsHaveFinished")
        let bundle = NSSelectorFromString("bundleID")
        guard let type = NSClassFromString("XCUIApplicationProcess") else { return "XCUIApplicationProcess" }
        guard let method = class_getInstanceMethod(type, wait) else { return "\(wait)" }
        let encoding = method_getTypeEncoding(method).map { String(cString: $0) } ?? ""
        guard encoding == "v28@0:8B16B20B24" else { return "\(wait) encoded \(encoding)" }
        guard let pidMethod = class_getInstanceMethod(type, pid) else { return "processID" }
        guard let finishedMethod = class_getInstanceMethod(type, finished),
              method_getTypeEncoding(finishedMethod).map({ String(cString: $0) }) == "B16@0:8" else { return "animationsHaveFinished" }
        guard class_getInstanceMethod(type, bundle) != nil else { return "bundleID" }
        let all = UnsafeMutableRawPointer(bitPattern: -2)
        guard let get = dlsym(all, "_XCTApplicationStateTimeout") else { return "_XCTApplicationStateTimeout" }
        guard let put = dlsym(all, "_XCTSetApplicationStateTimeout") else { return "_XCTSetApplicationStateTimeout" }
        let original = unsafeBitCast(method_getImplementation(method), to: Wait.self)
        let processID = unsafeBitCast(method_getImplementation(pidMethod), to: Pid.self)
        typealias Ask = @convention(c) (NSObject, Selector) -> Bool
        let animationsFinished = unsafeBitCast(method_getImplementation(finishedMethod), to: Ask.self)
        let timeout = unsafeBitCast(get, to: Get.self)
        let setTimeout = unsafeBitCast(put, to: Put.self)
        let block: @convention(block) (NSObject, Bool, Bool, Bool) -> Void = { process, animations, activity, pre in
            let id = processID(process, pid)
            guard animations, seen.contains(id) else {
                seen.insert(id)
                return original(process, wait, animations, activity, pre)
            }
            original(process, wait, false, activity, pre)
            guard !stuck.contains(id) else { return }
            let before = timeout()
            setTimeout(limit)
            let start = Date()
            original(process, wait, true, false, pre)
            let took = Date().timeIntervalSince(start)
            setTimeout(before)
            guard took >= limit - 0.5 else { return }
            let done = animationsFinished(process, finished)
            let name = process.perform(bundle)?.takeUnretainedValue() as? String ?? "?"
            if !done { stuck.insert(id) }
            print("QA-IDLE-\(done ? "SLOW" : "STUCK") {\"bundle\":\"\(name)\",\"pid\":\(id),\"pre\":\(pre),\"waited\":\(took)}")
        }
        method_setImplementation(method, imp_implementationWithBlock(block))
        return nil
    }
}

final class IdlePilotQA: XCTestCase {
    private var app: XCUIApplication!
    private var qa: QAAx!
    private let environment = ProcessInfo.processInfo.environment
    /// XCTest's own failures (classes L and T-reap on a slow host): counted here, never the end of a block.
    private var issues: [String] = []

    override func record(_ issue: XCTIssue) {
        issues.append(issue.compactDescription)
        report(["kind": "issue", "text": String(issue.compactDescription.prefix(200))])
    }

    private enum PilotError: Error { case launch }

    private func endApp() {
        let before = issues.count
        app.terminate()
        let pids = issues[before...].flatMap { TerminateWait.pids(in: $0, bundle: "com.shin1ohno.yebisu") }
        guard !pids.isEmpty else { return }
        _ = TerminateWait.wait { self.app.state != .notRunning || pids.contains(where: TerminateWait.processExists) }
    }

    /// The step that stalled L61 in 4 of 13 runs: a secondary click opens the edit menu, Escape is a
    /// hardware key, the software keyboard rises again, and a tap at the top edge closes the menu.
    func testCycles() throws {
        continueAfterFailure = true
        let variant = environment["IDLE_PILOT_VARIANT"] ?? "baseline"
        let guarded = variant.hasSuffix("runner")
        if guarded {
            let missing = QAIdleGuard.install()
            print("PILOT GUARD \(missing ?? "installed")")
            if missing != nil { return }
        }
        let seconds = Double(environment["IDLE_PILOT_SECONDS"] ?? "") ?? 120
        var end = Date().addingTimeInterval(seconds + 90)
        var launches = 0, failures = 0
        while Date() < end, failures < 4 {
            launches += 1
            let took: Double
            do { took = try launch() } catch {
                failures += 1
                report(["kind": "launch-failed", "launch": launches, "error": "\(error)"])
                continue
            }
            if launches - failures == 1 { end = Date().addingTimeInterval(seconds) }
            report(["kind": "launch", "launch": launches, "took": took, "stalled": took >= 50])
            for number in 1...4 where Date() < end {
                let result = runCycle(launches, number, stopWhenStalled: !guarded)
                report(result)
                if result["stalled"] as? Bool == true, !guarded { break }
            }
            endApp()
        }
        report(["kind": "done", "launches": launches, "failures": failures])
    }

    private func timed(_ action: () -> Void) -> Double {
        let start = Date()
        action()
        return (Date().timeIntervalSince(start) * 1000).rounded() / 1000
    }

    /// One cycle. A stalled event takes two minutes, so without the guard the cycle ends at the first one.
    private func runCycle(_ launch: Int, _ number: Int, stopWhenStalled: Bool) -> [String: Any] {
        guard let state = qa.read(), let terminal = state.windowFrame(QAIds.terminalInput) else {
            return ["kind": "cycle", "launch": launch, "cycle": number, "error": "no terminal frame", "stalled": false]
        }
        let point = CGPoint(x: terminal.midX, y: terminal.minY + min(terminal.height, 900) * 0.4)
        let before = issues.count
        var clicks: [Double] = [], shown = false
        var fields: [String: Any] = ["kind": "cycle", "launch": launch, "cycle": number, "pid": state.launch, "keyboard": state.keyboard]
        let stalled = { (seconds: Double) -> Bool in seconds >= 50 }
        while clicks.count < 2, !shown {
            clicks.append(timed { coordinate(point).rightClick() })
            fields["clicks"] = clicks
            if stopWhenStalled, stalled(clicks[clicks.count - 1]) {
                return fields.merging(["at": "click", "stalled": true]) { $1 }
            }
            shown = pasteMenu.waitForExistence(timeout: 5)
        }
        fields["menu"] = shown
        let escape = timed { app.typeKey(XCUIKeyboardKey.escape, modifierFlags: []) }
        fields["escape"] = escape
        if stopWhenStalled, stalled(escape) { return fields.merging(["at": "escape", "stalled": true]) { $1 } }
        fields["escape_closed"] = pasteMenu.waitForNonExistence(timeout: 3)
        let tap = timed { coordinate(CGPoint(x: point.x, y: 4)).tap() }
        fields["tap"] = tap
        if stopWhenStalled, stalled(tap) { return fields.merging(["at": "tap", "stalled": true]) { $1 } }
        fields["tap_closed"] = pasteMenu.waitForNonExistence(timeout: 3)
        let id = Int32(state.launch)
        let long = ([escape, tap] + clicks).max() ?? 0
        fields["keyboard_after"] = qa.read()?.keyboard ?? -1
        fields["stuck"] = QAIdleGuard.stuck.contains(id)
        fields["stalled"] = stalled(long)
        fields["issues"] = issues.count - before
        return fields
    }

    private func launch() throws -> Double {
        app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        endApp()
        for name in ["YEBISU_TERMINAL_QA", "YEBISU_BOARD_QA", "YEBISU_SMOKE_OBSERVE", "YEBISU_QA_AX", "YEBISU_QA_AX_FRAMES"] {
            app.launchEnvironment[name] = "1"
        }
        if let mode = environment["IDLE_PILOT_MODE"], !mode.isEmpty {
            app.launchEnvironment["YEBISU_IDLE_PILOT_MODE"] = mode
            app.launchEnvironment["YEBISU_IDLE_PILOT_DYLIB"] = environment["IDLE_PILOT_DYLIB"] ?? ""
        }
        XCUIDevice.shared.orientation = .portrait
        let before = issues.count
        let took = timed { app.launch() }
        guard issues.count == before else { throw PilotError.launch }
        qa = QAAx(app, useWindowFrames: true)
        try qa.waitState("the qa-alpha terminal is connected", timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && $0.isNull("sheet")
                && $0.string("host") == "qa-alpha" && $0.active && $0.windowFrame(QAIds.terminalInput) != nil
        }
        try qa.waitState("terminal input ready", timeout: 30) { $0.string("input_pane") != nil }
        return took
    }

    private func coordinate(_ point: CGPoint) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: point.x, dy: point.y))
    }

    private var pasteMenu: XCUIElement {
        let type = NSPredicate(format: "elementType == %d OR elementType == %d",
                               Int(XCUIElement.ElementType.menuItem.rawValue), Int(XCUIElement.ElementType.button.rawValue))
        let paste = NSPredicate(format: "label == %@ AND identifier != %@", "Paste", "assistantPaste:forEvent:")
        return app.descendants(matching: .any).matching(NSCompoundPredicate(andPredicateWithSubpredicates: [type, paste])).firstMatch
    }

    private func report(_ fields: [String: Any]) {
        if let data = try? JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys]),
           let line = String(data: data, encoding: .utf8) {
            print("PILOT \(line)")
        }
    }
}
