import Foundation

/// The folder that the app, the notification extension and the widgets share,
/// and everything in it. All of it is readable after the first unlock, because a
/// push arrives and a notice is answered while the device is locked.
public struct BellStores: Sendable {
    public let hub: HubStore
    public let questions: QuestionStore
    /// What this device saw and when, until the hub has it.
    public let receipts: ReceiptJournal
    /// Which questions are known to have ended.
    public let ledger: QuestionLedger
    /// Since when the Live Activity shows its question.
    public let sight: ActivitySight
    /// What Apple gave this app. `forget` leaves it: the next hub needs it too.
    public let tokens: TokenStore

    private let root: URL
    private static let contents = ["questions", "receipts", "ledger", "activity"]

    public init(folder root: URL) throws {
        self.root = root
        let folder = { (name: String) in root.appendingPathComponent(name) }
        hub = try HubStore(folder: folder("hub"))
        questions = try QuestionStore(folder: folder("questions"))
        receipts = try ReceiptJournal(folder: folder("receipts"))
        ledger = try QuestionLedger(folder: folder("ledger"))
        sight = try ActivitySight(folder: folder("activity"))
        tokens = try TokenStore(folder: folder("tokens"))
    }

    /// Forgets what nobody can ask about any more. The app calls it when it
    /// starts, never the extension, whose time is short.
    public func prune(now: Date) {
        ledger.prune(now: now)
        questions.prune(now: now)
        receipts.prune(nowMs: UInt64(max(0, now.timeIntervalSince1970 * 1_000)))
    }

    /// Removes the pairing and everything that belonged to it: the next hub must
    /// not get receipts or questions of the last one.
    public func forget() throws {
        try hub.forget()
        for name in Self.contents { empty(root.appendingPathComponent(name)) }
    }

    /// Removes the files and keeps the folders, which other processes may use.
    private func empty(_ folder: URL) {
        let files = FileManager.default
        for name in (try? files.contentsOfDirectory(atPath: folder.path)) ?? [] {
            let item = folder.appendingPathComponent(name)
            var isFolder: ObjCBool = false
            guard files.fileExists(atPath: item.path, isDirectory: &isFolder) else { continue }
            if isFolder.boolValue { empty(item) } else { try? files.removeItem(at: item) }
        }
    }
}
