import Foundation

/// Keeps the list of questions current while the app is open: one long poll
/// after another, and a race for a working address after every failure. It is the
/// only owner of the `QuestionInbox`; everybody else gets the newest copy.
///
/// The reconnecting follows the fork's `ComputerLink`; the socket is a long poll
/// here, because the hub always sends its whole state.
public actor HubFeed {
    public enum Status: Hashable, Sendable {
        case connecting
        case online
        /// Nothing answered. It goes on trying.
        case offline
        /// The hub does not know this device. It has stopped.
        case notPaired
    }

    public struct Snapshot: Sendable {
        public let inbox: QuestionInbox
        public let status: Status
        public let clock: ClockSample?
    }

    /// The longest wait between two attempts.
    static let longestPause: Duration = .seconds(30)
    /// How long a word about the watches counts: as long as a poll without news, and
    /// some more. The hub ends the poll when one of them was removed.
    static let wordCounts: Duration = HubAPI.longestWait + .seconds(15)
    /// The least time between two polls, however much news there is.
    private static let quickest: Duration = .milliseconds(250)

    /// The newest state only: whoever reads slowly skips the ones between.
    public nonisolated let snapshots: AsyncStream<Snapshot>
    private let publish: AsyncStream<Snapshot>.Continuation
    private let client: HubClient
    private let pace: Pace
    private var inbox: QuestionInbox
    private var status = Status.connecting
    private var runner: Task<Void, Never>?
    /// The poll or the pause that runs now.
    private var current: Task<HubState?, any Error>?
    private var failures = 0
    private var clock: ClockSample?
    /// What the hub said last about this phone's watches, and when.
    private var told: (watches: [EnrolledWatch], at: Duration)?
    /// The number of the request that brought it. What an older request brings later
    /// may still name a watch that was removed meanwhile.
    private var toldAsked: UInt64 = 0

    public init(client: HubClient, inbox: QuestionInbox = QuestionInbox(), pace: Pace = .system) {
        self.client = client
        self.inbox = inbox
        self.pace = pace
        (snapshots, publish) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(1))
    }

    deinit { publish.finish() }

    /// Starts polling; does nothing while it runs.
    public func start() {
        guard runner == nil else { return }
        status = .connecting
        failures = 0
        show()
        runner = Task { await run() }
    }

    /// Stops polling, for the background. The inbox stays.
    public func stop() {
        runner?.cancel()
        runner = nil
        current?.cancel()
        current = nil
    }

    /// Asks the hub now: the network changed, a push arrived or the person pulled
    /// the list down.
    public func refresh(networkChanged: Bool = false) async {
        if networkChanged { await client.networkChanged() }
        failures = 0
        current?.cancel()
    }

    /// Asks for the state once, beside the polling or without it. Returns when it is
    /// taken, or after `limit`.
    func look(within limit: Duration = .seconds(5)) async {
        let number = inbox.ask()
        let (client, pace) = (client, pace)
        let state = await withTaskGroup(of: HubState?.self) { group in
            group.addTask { try? await client.call(HubAPI.state()) }
            group.addTask {
                try? await pace.sleep(limit)
                return nil
            }
            let first = await group.next() ?? nil
            group.cancelAll()
            return first
        }
        // Removed meanwhile: what was on its way then must not fill the list again.
        guard let state, status != .notPaired else { return }
        inbox.take(state, askedAt: number)
        note(state, askedAt: number)
        clock = await client.clock
        show()
    }

    // MARK: Watches

    /// The watches of this phone that are paired, as far as the hub has said so
    /// lately.
    var watches: [EnrolledWatch]? {
        guard let told, pace.elapsed() - told.at <= Self.wordCounts else { return nil }
        return told.watches
    }

    /// The hub has just taken this watch. A state that is on its way may not have it.
    func enrolled(_ watch: EnrolledWatch) {
        let others = (watches ?? []).filter { $0.device != watch.device }
        told = (others + [watch], pace.elapsed())
        toldAsked = inbox.ask()
        current?.cancel()
    }

    private func note(_ state: HubState, askedAt number: UInt64) {
        guard number > toldAsked else { return }
        toldAsked = number
        told = state.watches.map { ($0, pace.elapsed()) }
    }

    /// Apple brings questions also when the hub is out of reach. Whoever read along
    /// until then may have been removed since, so the word about the watches is over.
    public func take(_ alert: PushAlert) {
        inbox.take(alert)
        // A state that is on its way may be older than the push.
        (told, toldAsked) = (nil, inbox.ask())
        show()
    }

    public func sending(_ question: QuestionId) {
        inbox.sending(question)
        show()
    }

    public func took(_ report: AnswerReport, for question: QuestionId) {
        inbox.took(report, for: question)
        show()
    }

    public func item(_ question: QuestionId) -> QuestionInbox.Item? { inbox.item(question) }

    /// The newest state, for a reader that does not follow `snapshots`.
    public var snapshot: Snapshot { Snapshot(inbox: inbox, status: status, clock: clock) }

    private func show() {
        publish.yield(snapshot)
    }

    private func run() async {
        while !Task.isCancelled {
            let number = inbox.ask()
            let call = HubAPI.state(since: inbox.rev, wait: status == .online ? HubAPI.longestWait : .zero)
            let (client, started, known) = (client, pace.elapsed(), inbox.rev)
            let poll = Task<HubState?, any Error> { try await client.call(call) }
            current = poll
            do {
                guard let state = try await poll.value, !Task.isCancelled else { return }
                inbox.take(state, askedAt: number)
                note(state, askedAt: number)
                failures = 0
                let took = pace.elapsed() - started
                // A hub that answers at once without news does not hold polls.
                let idle = status == .online && state.rev == known
                status = .online
                clock = await client.clock
                show()
                if took < Self.quickest { await pause(idle ? .seconds(1) : Self.quickest - took) }
            } catch HubClient.Failure.notPaired {
                guard !Task.isCancelled else { return }
                // `start` may be tried again, for example after a new pairing.
                runner = nil
                status = .notPaired
                (told, toldAsked) = (nil, 0)
                // The owner removed this device. Its questions are for nobody who holds
                // it now, and the empty list takes the place of the one on disk.
                inbox = QuestionInbox()
                show()
                return
            } catch {
                guard !Task.isCancelled else { return }
                // Cancelled by `refresh`, not by the network.
                if poll.isCancelled { continue }
                status = .offline
                show()
                await pause(Self.pause(after: failures))
                failures += 1
            }
        }
    }

    /// Waits, unless `refresh` ends it early.
    private func pause(_ duration: Duration) async {
        let pace = pace
        let wait = Task<HubState?, any Error> {
            try await pace.sleep(duration)
            return nil
        }
        current = wait
        _ = try? await wait.value
    }

    /// 1, 1.5, 2.25 ... seconds, up to `longestPause`.
    static func pause(after failures: Int) -> Duration {
        var pause = Duration.seconds(1)
        for _ in 0..<min(failures, 20) { pause = min(pause * 3 / 2, longestPause) }
        return pause
    }
}
