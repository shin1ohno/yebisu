import Foundation

/// The questions this device knows, kept while the app is closed.
///
/// The app is the only writer of the inbox. The notification extension, of which
/// two may run at once, adds every push as a file of its own, still sealed.
/// Whoever reads puts both together, so nothing is lost when the app never saw a
/// push, and no writer can undo what another one wrote.
public struct QuestionStore: Sendable {
    /// The push that arrived last, for the page that shows whether they do.
    public struct LastPush: Codable, Hashable, Sendable {
        /// This device's clock when it arrived.
        public let atMs: UInt64
        /// The hub's clock when it was sent; `nil` when it could not be opened.
        public let sentMs: UInt64?

        public init(atMs: UInt64, sentMs: UInt64?) {
            self.atMs = atMs
            self.sentMs = sentMs
        }

        /// How long Apple took. Without a comparison of the clocks nobody knows.
        public func delayMs(_ clock: ClockSample?) -> UInt64? {
            guard let clock, let sentMs else { return nil }
            let arrived = clock.hubMs(atDevice: atMs)
            return arrived > sentMs ? arrived - sentMs : 0
        }
    }

    /// Longer than any question is open.
    static let keep: TimeInterval = 8 * 24 * 60 * 60
    static let maxPushes = 256
    private static let inboxFile = "inbox.json"
    private static let lastFile = "last-push.json"

    private let folder: Folder
    private let pushes: Folder

    public init(folder: URL) throws {
        self.folder = try Folder(folder)
        pushes = try Folder(folder.appendingPathComponent("pushes"))
    }

    // MARK: The notification extension

    /// Keeps a push for the app. `alert` is what it said, when it could be opened;
    /// a push nobody can open is only noted as the last one.
    public func add(_ push: SealedAlert, opened alert: PushAlert?, atMs: UInt64) throws {
        try? note(LastPush(atMs: atMs, sentMs: alert?.nowMs))
        guard let alert, let sealed = push.sealed else { return }
        try pushes.write(Data(sealed.utf8), to: alert.push.hex)
    }

    func note(_ last: LastPush) throws {
        try folder.write(BoundedJSON.encode(last), to: Self.lastFile)
    }

    // MARK: Every reader

    /// All questions as this device knows them now.
    public func current(keys: [any SealKey]) -> QuestionInbox {
        // The pushes first: the app saves an inbox before it removes their files,
        // so whatever is gone by now is in the inbox that is read next.
        let alerts = waiting(keys: keys)
        var inbox = saved()
        for alert in alerts where inbox.item(alert.question)?.push != alert.push { inbox.take(alert) }
        return inbox
    }

    public func lastPush() -> LastPush? {
        folder.read(Self.lastFile, limit: BoundedJSON.body).flatMap { try? BoundedJSON.decode(LastPush.self, from: $0) }
    }

    // MARK: The app

    /// The inbox as the app saved it last. A damaged file is an empty inbox: the
    /// hub has everything.
    public func saved() -> QuestionInbox {
        folder.read(Self.inboxFile, limit: QuestionInbox.maxFile)
            .flatMap { try? QuestionInbox.restored(from: $0) } ?? QuestionInbox()
    }

    public func save(_ inbox: QuestionInbox) throws {
        try folder.write(inbox.saved(), to: Self.inboxFile)
    }

    /// Pushes the app has not taken yet, in the order the hub sent them. One that
    /// no key opens is left out and stays, because the key may be readable later.
    public func waiting(keys: [any SealKey]) -> [PushAlert] {
        pushes.names().compactMap { name in
            guard let push = try? PushId(hex: name), let sealed = pushes.read(name, limit: Seal.maxText) else { return nil }
            let alert = SealedAlert(push: push, sealed: String(decoding: sealed, as: UTF8.self))
            return try? alert.open(with: keys).alert
        }.sorted { ($0.seq, $0.push) < ($1.seq, $1.push) }
    }

    /// Forgets pushes whose content is in the saved inbox.
    public func discard(_ taken: some Sequence<PushId>) {
        for push in taken { pushes.remove(push.hex) }
    }

    /// Keeps the folder bounded. The app calls it, never the extension.
    public func prune(now: Date) {
        let byAge = pushes.names()
            .map { (name: $0, written: pushes.written($0) ?? .distantPast) }
            .sorted { ($0.written, $0.name) > ($1.written, $1.name) }
        for (index, push) in byAge.enumerated()
        where index >= Self.maxPushes || now.timeIntervalSince(push.written) > Self.keep {
            pushes.remove(push.name)
        }
    }
}
