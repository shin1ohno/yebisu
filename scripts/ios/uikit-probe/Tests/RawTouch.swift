import ObjectiveC
import XCTest

/// A tap that goes straight to the daemon that makes events. `XCUICoordinate.tap()` first waits for the app, so
/// it cannot make a touch while the app's main thread sleeps. XCTest has no public way; every name is looked up,
/// and `tap` says which one is missing.
enum RawTouch {
    private typealias InitTouch = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Unmanaged<AnyObject>?
    private typealias AtOffset = @convention(c) (AnyObject, Selector, Double) -> Void
    private typealias InitRecord = @convention(c) (AnyObject, Selector, NSString, Int) -> Unmanaged<AnyObject>?
    private typealias AddPath = @convention(c) (AnyObject, Selector, AnyObject) -> Void
    private typealias Done = @convention(block) (Bool, NSError?) -> Void
    private typealias Synthesize = @convention(c) (AnyObject, Selector, AnyObject, Done) -> Void

    /// Nil when the event was made, or what went wrong.
    static func tap(_ point: CGPoint) -> String? {
        guard let path = made("XCPointerEventPath"), let record = made("XCSynthesizedEventRecord") else {
            return "no XCPointerEventPath or XCSynthesizedEventRecord"
        }
        let device = XCUIDevice.shared
        guard device.responds(to: NSSelectorFromString("eventSynthesizer")),
              let synthesizer = device.perform(NSSelectorFromString("eventSynthesizer"))?
                  .takeUnretainedValue() as? NSObject
        else { return "no eventSynthesizer; XCUIDevice has \(methods(of: device, containing: "ynthes"))" }

        let start = NSSelectorFromString("initForTouchAtPoint:offset:")
        let lift = NSSelectorFromString("liftUpAtOffset:")
        let name = NSSelectorFromString("initWithName:interfaceOrientation:")
        let add = NSSelectorFromString("addPointerEventPath:")
        let synthesize = NSSelectorFromString("synthesizeEvent:completion:")
        let needed: [(NSObject, Selector)] = [
            (path, start), (path, lift), (record, name), (record, add), (synthesizer, synthesize),
        ]
        for (object, selector) in needed where !object.responds(to: selector) {
            return "\(object.classForCoder) has no \(selector) but \(methods(of: object, containing: ""))"
        }
        guard let begin = imp(path, start, InitTouch.self), let end = imp(path, lift, AtOffset.self),
              let named = imp(record, name, InitRecord.self), let append = imp(record, add, AddPath.self),
              let send = imp(synthesizer, synthesize, Synthesize.self)
        else { return "a method has no implementation" }
        guard let touch = begin(path, start, point, 0)?.takeUnretainedValue(),
              let event = named(record, name, "tap" as NSString, 1)?.takeUnretainedValue()
        else { return "an initializer returned nil" }
        end(touch, lift, 0.05)
        append(event, add, touch)

        let done = DispatchSemaphore(value: 0)
        var problem: String?
        let finished: Done = { made, error in
            if !made { problem = error?.description ?? "not made" }
            done.signal()
        }
        send(synthesizer, synthesize, event, finished)
        return done.wait(timeout: .now() + 5) == .success ? problem : "no completion in 5 s"
    }

    /// `alloc`; the object stays alive for good, as a tap is rare and the initializers take it over.
    private static func made(_ name: String) -> NSObject? {
        guard let found = NSClassFromString(name) as? NSObject.Type else { return nil }
        return found.perform(NSSelectorFromString("alloc"))?.takeUnretainedValue() as? NSObject
    }

    private static func imp<F>(_ object: NSObject, _ selector: Selector, _ kind: F.Type) -> F? {
        guard let method = class_getMethodImplementation(object_getClass(object), selector) else { return nil }
        return unsafeBitCast(method, to: kind)
    }

    private static func methods(of object: NSObject, containing part: String) -> [String] {
        var count: UInt32 = 0
        guard let list = class_copyMethodList(object_getClass(object), &count) else { return [] }
        defer { free(list) }
        return (0..<Int(count)).map { NSStringFromSelector(method_getName(list[$0])) }
            .filter { part.isEmpty || $0.contains(part) }
    }
}
