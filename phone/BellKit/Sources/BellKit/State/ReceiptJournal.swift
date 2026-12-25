import Foundation

/// The receipts this device still owes the hub, one file per push and event.
///
/// They are half of the one-by-one comparison of the owner's week, so none may
/// be lost to a crash and none may be counted twice: a file is written before
/// anything else happens, stays until the hub has acknowledged exactly its
/// content, and the first time an event happened is the one that is kept. One
/// that the hub refuses is put aside and counted, never deleted.
public struct ReceiptJournal: Sendable {
    /// Weeks of heavy use without reaching the hub.
    static let maxFiles = 4_096
    /// How long an extension may run. A receipt that is unfinished for longer
    /// belongs to one that was ended, and is reported as it stands.
    static let unfinishedMs: UInt64 = 60_000
    private static let maxFile = 1_024
    private static let refusedMark = ".refused"

    private struct Entry: Codable {
        var receipt: Receipt
        /// False between the arrival of a push and the attempt to open it.
        var finished: Bool
    }

    private let folder: Folder

    public init(folder: URL) throws {
        self.folder = try Folder(folder)
    }

    /// The extension's first act: the push arrived.
    public func begin(_ push: PushId, at nowMs: UInt64) throws {
        let receipt = Receipt(push: push, question: nil, event: .received, atMs: nowMs, opened: false, surface: .extension)
        try add(Entry(receipt: receipt, finished: false))
    }

    /// The push was opened, or could not be. The time of arrival stays.
    public func finish(_ push: PushId, question: QuestionId?, opened: Bool, at nowMs: UInt64) throws {
        let name = Self.name(push, .received)
        let begun = folder.read(name, limit: Self.maxFile).flatMap { try? JSONDecoder().decode(Entry.self, from: $0) }
        guard begun?.finished != true else { return }
        let receipt = Receipt(
            push: push, question: question, event: .received, atMs: begun?.receipt.atMs ?? nowMs,
            opened: opened, surface: .extension
        )
        try folder.write(BoundedJSON.encode(Entry(receipt: receipt, finished: true)), to: name)
    }

    /// The app showed a card, or the person pressed or cleared a notice.
    public func note(
        _ event: Receipt.Event, push: PushId, question: QuestionId?, surface: Receipt.Surface, at nowMs: UInt64
    ) throws {
        let receipt = Receipt(
            push: push, question: question, event: event, atMs: nowMs, opened: question != nil, surface: surface
        )
        try add(Entry(receipt: receipt, finished: true))
    }

    /// Receipts waiting for the hub.
    public var waiting: Int { folder.names().count { !Self.isRefused($0) } }

    /// Receipts the hub would not take. Each of them is missing in its record, so
    /// the app should say so.
    public var refused: Int { folder.names().count(where: Self.isRefused) }

    /// Offers the refused receipts again, because the app or the hub was updated.
    public func offerRefusedAgain() {
        for name in folder.names() where Self.isRefused(name) {
            folder.rename(name, to: String(name.dropLast(Self.refusedMark.count)))
        }
    }

    /// The oldest receipts, signed and ready to send; `nil` when there are none.
    /// Those of the batches in `skipping` are left out.
    public func batch(
        hub: HostId, device: DeviceId, clock: ClockSample, nowMs: UInt64, limit: Int = ReceiptBatch.limit,
        skipping: [ReceiptBatch] = [], sign: (Data) async throws -> Data
    ) async throws -> ReceiptBatch? {
        let skipped = Set(skipping.flatMap(\.files).map(\.name))
        let ready = read(nowMs: nowMs).filter { !skipped.contains($0.name) }.prefix(max(1, min(limit, ReceiptBatch.limit)))
        guard !ready.isEmpty else { return nil }
        return try await ReceiptBatch(
            ready.map(\.receipt), files: ready.map { ($0.name, $0.content) }, hub: hub, device: device,
            clock: clock, sign: sign
        )
    }

    /// The hub has them in its record. A file that changed meanwhile stays.
    public func acknowledge(_ batch: ReceiptBatch) {
        for (name, content) in batch.files where folder.read(name, limit: Self.maxFile) == content {
            folder.remove(name)
        }
    }

    /// The hub took other receipts and will not take these.
    func putAside(_ batch: ReceiptBatch) {
        for (name, content) in batch.files where folder.read(name, limit: Self.maxFile) == content {
            let aside = name + Self.refusedMark
            // Apple may deliver a push twice, and then its receipt comes again.
            if folder.exists(aside) { folder.remove(name) } else { folder.rename(name, to: aside) }
        }
    }

    /// Keeps the folder bounded: refused receipts go first, then the oldest.
    /// Returns how many went.
    @discardableResult
    public func prune(nowMs: UInt64) -> Int {
        let names = folder.names()
        guard names.count > Self.maxFiles else { return 0 }
        let byAge = names.filter(Self.isRefused) + read(nowMs: .max).map(\.name)
        let extra = byAge.prefix(max(0, byAge.count - Self.maxFiles))
        for name in extra { folder.remove(name) }
        return extra.count
    }

    private func add(_ entry: Entry) throws {
        let name = Self.name(entry.receipt.push, entry.receipt.event)
        guard !folder.exists(name) else { return }
        try folder.write(BoundedJSON.encode(entry), to: name)
    }

    /// All receipts that may be sent, oldest first.
    private func read(nowMs: UInt64) -> [(name: String, content: Data, receipt: Receipt)] {
        var ready: [(name: String, content: Data, receipt: Receipt)] = []
        for name in folder.names() where !Self.isRefused(name) {
            let content = folder.read(name, limit: Self.maxFile) ?? Data()
            if let entry = try? JSONDecoder().decode(Entry.self, from: content),
               Self.name(entry.receipt.push, entry.receipt.event) == name {
                // A receipt from the future was written before the clock was set
                // back, and must not wait until that time comes again. One that is
                // only a little ahead was begun after `nowMs` was read.
                let atMs = entry.receipt.atMs
                let distance = nowMs >= atMs ? nowMs - atMs : atMs - nowMs
                if entry.finished || distance >= Self.unfinishedMs { ready.append((name, content, entry.receipt)) }
            } else if let receipt = recovered(name) {
                ready.append((name, content, receipt))
            } else {
                folder.remove(name)
            }
        }
        return ready.sorted { ($0.receipt.atMs, $0.name) < ($1.receipt.atMs, $1.name) }
    }

    /// A file whose content was lost, as after a power cut, still says by its
    /// name and time which push arrived when.
    private func recovered(_ name: String) -> Receipt? {
        let fields = name.split(separator: ".")
        guard fields.count == 2, let push = try? PushId(hex: String(fields[0])),
              let event = Receipt.Event(rawValue: String(fields[1])), let written = folder.written(name)
        else { return nil }
        let atMs = UInt64(max(0, written.timeIntervalSince1970 * 1_000))
        // Whatever the watch app noticed has no file here.
        return Receipt(
            push: push, question: nil, event: event, atMs: atMs, opened: false, surface: event == .received ? .extension : .app
        )
    }

    private static func isRefused(_ name: String) -> Bool { name.hasSuffix(refusedMark) }

    private static func name(_ push: PushId, _ event: Receipt.Event) -> String {
        "\(push.hex).\(event.rawValue)"
    }
}
