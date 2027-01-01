import ObjectiveC
import XCTest

/// Bounds the one wait that a miscounted animation makes endless (class C-anim in docs/ci-simulator.md).
///
/// Before and after every event XCTest waits until the app's run loop is idle and until its own count of
/// running UIView animations is zero. When UIKit interrupts a keyboard animation as it begins, the start
/// can be reported twice and the stop once; the count then stays above zero until the app's process
/// ends, and each event takes 120 s.
///
/// The guard keeps XCTest's waits and changes only how long the animation half may last: `firstLimit`,
/// and, once that ran out with no word that the animations ended, `stuckLimit` for that process. Each
/// process it caught prints one `QA-IDLE-STUCK {json}` line; resend_budget.py shows it as a warning on the
/// job and fails a job with more of them than UIKit's fault explains, so an animation of the app's own
/// that runs on every screen still fails. The run loop half keeps XCTest's 60 s.
///
/// XCTest has no public setting for this wait. The names below are checked before use, and
/// QAAxLogicTests.testTheIdleGuardIsInstalled fails when an Xcode update changes one of them.
enum QAIdleGuard {
    static let firstLimit: TimeInterval = 10
    /// The longest of some 9800 healthy event waits took 2.09 s (22 hosted jobs, December 2026), so a step in
    /// a caught process does not run earlier than it would in a healthy one.
    static let stuckLimit: TimeInterval = 3

    /// What this XCTest lacks or declares differently, or nil once the guard is in place. Installs it on first use.
    static let missing: String? = {
        let missing = install()
        print("QA-IDLE-GUARD \(missing.map { "not installed: \($0)" } ?? "installed")")
        return missing
    }()

    /// The app processes whose first wait, the launch's, is over.
    private static var launched: Set<Int32> = []
    private static var stuck: Set<Int32> = []
    /// How many app processes it caught so far. Only a new process gets rid of the miscount.
    static var caught: Int { stuck.count }

    private typealias Wait = @convention(c) (NSObject, Selector, Bool, Bool, Bool) -> Void
    private typealias ProcessID = @convention(c) (NSObject, Selector) -> Int32
    private typealias Finished = @convention(c) (NSObject, Selector) -> Bool
    private typealias GetTimeout = @convention(c) () -> Double
    private typealias SetTimeout = @convention(c) (Double) -> Void

    private static func install() -> String? {
        let wait = NSSelectorFromString("waitForQuiescenceIncludingAnimationsIdle:usingActivity:isPreEvent:")
        let processID = NSSelectorFromString("processID")
        let finished = NSSelectorFromString("animationsHaveFinished")
        guard let type = NSClassFromString("XCUIApplicationProcess") else { return "no class XCUIApplicationProcess" }
        for (selector, encoding) in [(wait, "v28@0:8B16B20B24"), (processID, "i16@0:8"), (finished, "B16@0:8")] {
            guard let method = class_getInstanceMethod(type, selector) else { return "no method \(selector)" }
            let found = method_getTypeEncoding(method).map { String(cString: $0) } ?? "nothing"
            guard found == encoding else { return "\(selector) is encoded \(found), not \(encoding)" }
        }
        guard let waitMethod = class_getInstanceMethod(type, wait),
              let processIDMethod = class_getInstanceMethod(type, processID),
              let finishedMethod = class_getInstanceMethod(type, finished) else { return "a method went away" }
        let anyImage = UnsafeMutableRawPointer(bitPattern: -2)  // RTLD_DEFAULT
        guard let getSymbol = dlsym(anyImage, "_XCTApplicationStateTimeout") else { return "no _XCTApplicationStateTimeout" }
        guard let setSymbol = dlsym(anyImage, "_XCTSetApplicationStateTimeout") else { return "no _XCTSetApplicationStateTimeout" }

        let original = unsafeBitCast(method_getImplementation(waitMethod), to: Wait.self)
        let pid = unsafeBitCast(method_getImplementation(processIDMethod), to: ProcessID.self)
        let animationsFinished = unsafeBitCast(method_getImplementation(finishedMethod), to: Finished.self)
        let timeout = unsafeBitCast(getSymbol, to: GetTimeout.self)
        let setTimeout = unsafeBitCast(setSymbol, to: SetTimeout.self)

        let bounded: @convention(block) (NSObject, Bool, Bool, Bool) -> Void = { process, animations, activity, preEvent in
            let id = pid(process, processID)
            guard animations, !launched.insert(id).inserted else {
                return original(process, wait, animations, activity, preEvent)
            }
            let before = timeout()
            var started = Date()
            original(process, wait, false, activity, preEvent)
            // The run loop never got idle: XCTest logged that and goes on, and asking again would only repeat it.
            if Date().timeIntervalSince(started) >= before { return }
            let limit = stuck.contains(id) ? stuckLimit : firstLimit
            setTimeout(limit)
            started = Date()
            original(process, wait, true, false, preEvent)
            let waited = Date().timeIntervalSince(started)
            setTimeout(before)
            if waited < limit || stuck.contains(id) { return }
            // A reply that came late, for example after the host stood still, is not a stuck count.
            let late = animationsFinished(process, finished)
            if !late { stuck.insert(id) }
            print(String(format: "QA-IDLE-%@ {\"pid\": %d, \"pre_event\": %@, \"waited\": %.1f}",
                         late ? "LATE" : "STUCK", id, preEvent ? "true" : "false", waited))
        }
        let replacement = imp_implementationWithBlock(bounded)
        method_setImplementation(waitMethod, replacement)
        return method_getImplementation(waitMethod) == replacement ? nil : "\(wait) was not replaced"
    }
}
