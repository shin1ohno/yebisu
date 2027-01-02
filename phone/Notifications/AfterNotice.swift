import BellKit
import Foundation
import Synchronization
import WidgetKit

/// What the extension still does once the person can see the notice. All of it can
/// be lost without harm: the app does the same whenever it runs.
enum AfterNotice {
    /// The hub answers in well under a second, or it cannot be reached.
    private static let limit: Duration = .seconds(4)

    /// `identifier` is the notice that was just handed over.
    static func run(_ stores: BellStores, shown identifier: String, about question: QuestionId?) {
        WidgetCenter.shared.reloadAllTimelines()
        let running = Mutex<Task<Void, Never>?>(nil)
        // iOS may suspend this process as soon as it has the notice. This asks for
        // the time that is left, and iOS calls again when it is over. The block runs
        // on a thread of its own and must stay until the work is done.
        ProcessInfo.processInfo.performExpiringActivity(withReason: "receipts") { isOver in
            guard !isOver else {
                running.withLock { $0?.cancel() }
                return
            }
            let done = DispatchSemaphore(value: 0)
            let task = Task {
                await tidy(stores, shown: identifier, about: question)
                await ExtensionHub.uploadReceipts(stores, within: limit)
                done.signal()
            }
            running.withLock { $0 = task }
            done.wait()
        }
    }

    /// Takes away what the new notice made outdated: other notices of the same
    /// question, and those of questions whose end is known. iOS itself replaces only
    /// a notice with the same identifier.
    private static func tidy(_ stores: BellStores, shown identifier: String, about question: QuestionId?) async {
        let ended = stores.ledger.ended()
        await DeliveredNotices.remove(except: identifier) { $0 == question || ended[$0] != nil }
    }
}
