import UIKit

/// Writes Documents/probe.jsonl, one JSON object per line, in the order things happened on the main thread.
///
/// Every line has `seq`, `t` (seconds, monotonic), `turn` (run loop iterations of the main thread) and `in`
/// (the UIKit entry points that are on the stack). `origin` names the run loop call-out that is running.
@MainActor
final class Recorder {
    static let shared = Recorder()

    private(set) var seq = 0
    private(set) var lastEvent = ProcessInfo.processInfo.systemUptime
    private(set) var scenario = "launch"
    private(set) var path = ""
    /// The view whose state each line carries.
    weak var view: ProbeTextView?
    var logQueries = false
    /// Writes a line for every run loop activity and the call stack of every press.
    var traceLoop = false

    private let started = ProcessInfo.processInfo.systemUptime
    private var turn = 0
    private var file: FileHandle?
    private var stack: [String] = []
    private var queries: [String: Int] = [:]
    private var callStacks: [String: Int] = [:]
    private var writing = false

    func start() {
        let documents = NSSearchPathForDirectoriesInDomains(.documentDirectory, .userDomainMask, true)[0]
        try? FileManager.default.createDirectory(atPath: documents, withIntermediateDirectories: true)
        path = documents + "/probe.jsonl"
        _ = FileManager.default.createFile(atPath: path, contents: nil)
        file = FileHandle(forWritingAtPath: path)
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.allActivities.rawValue, true, -10_000_000
        ) { [weak self] _, activity in MainActor.assumeIsolated { self?.passed(activity) } }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        write("launch", ["pid": Int(getpid()), "system": UIDevice.current.systemVersion])
    }

    private func passed(_ activity: CFRunLoopActivity) {
        if activity == .beforeTimers { turn += 1 }
        guard traceLoop else { return }
        let names: [(CFRunLoopActivity, String)] = [
            (.entry, "entry"), (.beforeTimers, "beforeTimers"), (.beforeSources, "beforeSources"),
            (.beforeWaiting, "beforeWaiting"), (.afterWaiting, "afterWaiting"), (.exit, "exit"),
        ]
        write("loop", ["activity": names.first { $0.0 == activity }?.1 ?? "\(activity.rawValue)"], quiet: true)
    }

    func begin(_ name: String) {
        scenario = name
        traceLoop = false
        logQueries = false
        queries = [:]
        write("scenario", ["name": name])
    }

    /// Runs `body` with `name` on the recorded stack.
    func inside<R>(_ name: String, _ body: () -> R) -> R {
        stack.append(name)
        defer { stack.removeLast() }
        return body()
    }

    /// Counts a query UIKit made; the next line carries the counts.
    func query(_ name: String, _ detail: @autoclosure () -> String = "") {
        if writing { return }
        queries[name, default: 0] += 1
        if logQueries { write("query", ["name": name, "detail": detail()], quiet: true) }
    }

    /// One line. `quiet` lines do not count as activity for `idle`.
    func write(_ event: String, _ fields: [String: Any] = [:], calls: Bool = false, quiet: Bool = false) {
        dispatchPrecondition(condition: .onQueue(.main))
        // Reading textInputMode below may ask the view questions of its own; those are not UIKit's.
        writing = true
        defer { writing = false }
        seq += 1
        let now = ProcessInfo.processInfo.systemUptime
        if !quiet { lastEvent = now }
        var line: [String: Any] = [
            "seq": seq, "t": (now - started) * 1000, "turn": turn, "event": event, "scenario": scenario,
            "in": stack, "app_language": UIApplicationLanguage.current ?? NSNull(),
        ]
        if !queries.isEmpty {
            line["queries"] = queries
            queries = [:]
        }
        if let view {
            line.merge(view.summary) { _, new in new }
        }
        if calls {
            let frames = Self.frames()
            line["origin"] = Self.origin(frames)
            line["calls"] = intern(frames)
        }
        line.merge(fields) { _, new in new }
        append(line)
    }

    private func append(_ line: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys]) else { return }
        file?.write(data + Data([0x0A]))
    }

    /// A number for this call stack; the frames themselves are written once.
    private func intern(_ frames: [String]) -> Int {
        let key = frames.joined(separator: "\n")
        if let known = callStacks[key] { return known }
        let number = callStacks.count + 1
        callStacks[key] = number
        append(["event": "calls", "calls": number, "frames": frames, "seq": seq])
        return number
    }

    private static func frames() -> [String] {
        Thread.callStackSymbols.dropFirst(3).map { symbol in
            // "4   UIKitCore   0x0000000185a3b1f0 -[UIKeyboardImpl insertText:] + 120"
            let words = symbol.split(separator: " ", omittingEmptySubsequences: true)
            guard words.count > 3 else { return symbol }
            var name = words[3...].joined(separator: " ")
            if let offset = name.range(of: " + ", options: .backwards) { name = String(name[..<offset.lowerBound]) }
            return "\(words[1]) \(name)"
        }
    }

    private static func origin(_ frames: [String]) -> String {
        let names = [
            ("SERVICING_THE_MAIN_DISPATCH_QUEUE", "main-queue"), ("A_SOURCE0_PERFORM", "source0"),
            ("A_SOURCE1_PERFORM", "source1"), ("CALLING_OUT_TO_A_TIMER", "timer"),
            ("CALLING_OUT_TO_AN_OBSERVER", "observer"), ("CALLING_OUT_TO_A_BLOCK", "block"),
        ]
        for frame in frames {
            for (part, name) in names where frame.contains(part) { return name }
        }
        return "unknown"
    }
}

@MainActor
enum UIApplicationLanguage {
    /// `UIApplication.shared.textInputMode`, asked of the application object as a responder.
    static var current: String? { launched ? UIApplication.shared.textInputMode?.primaryLanguage : nil }
    /// `UIApplication.shared` traps before UIApplicationMain made it.
    static var launched = false
}
