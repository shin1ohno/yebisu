import Foundation

/// Since when the Live Activity shows the question it shows now, so that a press
/// meant for the one before is not taken for this one.
///
/// iOS replaces the picture without a word, and the new buttons may stand where
/// the old ones stood. The widget extension notes the moment when it draws, and
/// each button carries it: an app that iOS has just started for a press cannot
/// know what was on the screen before.
public struct ActivitySight: Sendable {
    public struct Since: Codable, Hashable, Sendable {
        public let question: QuestionId
        /// This device's clock when the question was drawn first.
        public let drawnMs: UInt64
        /// The hub's clock when it made the update that brought it (`now_ms`).
        public let madeMs: UInt64

        public init(question: QuestionId, drawnMs: UInt64, madeMs: UInt64) {
            self.question = question
            self.drawnMs = drawnMs
            self.madeMs = madeMs
        }
    }

    private static let file = "shown.json"
    private let folder: Folder

    public init(folder: URL) throws {
        self.folder = try Folder(folder)
    }

    /// Notes what the activity shows from now on; `nil` when that is no question.
    /// Only the widget extension calls it, at every drawing, so an update that
    /// brings new numbers leaves the moment as it was.
    ///
    /// When the file cannot be used every drawing counts as a change. That refuses
    /// a press now and then and never takes a wrong one.
    public func see(_ question: QuestionId?, madeMs: UInt64, nowMs: UInt64) -> Since? {
        guard let question else {
            folder.remove(Self.file)
            return nil
        }
        let known = folder.read(Self.file, limit: 1_024).flatMap { try? BoundedJSON.decode(Since.self, from: $0) }
        if let known, known.question == question { return known }
        let since = Since(question: question, drawnMs: nowMs, madeMs: madeMs)
        if let data = try? BoundedJSON.encode(since) { try? folder.write(data, to: Self.file) }
        return since
    }
}

/// A press on a button of the Live Activity, as far as its time matters.
public struct ActivityPress: Hashable, Sendable {
    /// A press so soon after the question changed was aimed at the one before
    /// (docs/bell-contract.md, "Live Activity").
    static let settling: Int64 = 1_000
    /// iOS starts a closed app for a press. Until its code runs, this much time has
    /// passed at least, and the rest is counted from the start of the app.
    static let starting: UInt64 = 500
    /// Whatever runs later than this after the start was not what started the app.
    static let startup: UInt64 = 10_000
    /// Two clocks never agree exactly. A greater difference in the wrong direction
    /// means that one was set, and then it says nothing.
    static let doubt: Int64 = 5_000

    /// What the button carried.
    public let since: ActivitySight.Since?
    /// This device's clock when iOS handed the press over, and when the app started.
    public let atMs: UInt64
    public let launchedMs: UInt64

    public init(since: ActivitySight.Since?, atMs: UInt64, launchedMs: UInt64) {
        self.since = since
        self.atMs = atMs
        self.launchedMs = launchedMs
    }

    /// Whether the person had seen this question for long enough to mean it.
    public func isSettled(for question: QuestionId, clock: ClockSample?) -> Bool {
        guard let since, since.question == question else { return false }
        // An app that started after the question was drawn may have been started by
        // this very press, which then came before the start.
        let isStarter = launchedMs > since.drawnMs && atMs >= launchedMs && atMs - launchedMs < Self.startup
        let pressedMs = isStarter ? launchedMs - min(launchedMs, Self.starting) : atMs
        guard Self.isOver(from: since.drawnMs, to: pressedMs) else { return false }
        return clock.map { Self.isOver(from: since.madeMs, to: $0.hubMs(atDevice: pressedMs)) } ?? true
    }

    private static func isOver(from: UInt64, to: UInt64) -> Bool {
        let passed = Int64(clamping: to) - Int64(clamping: from)
        return passed >= settling || passed < -doubt
    }
}
