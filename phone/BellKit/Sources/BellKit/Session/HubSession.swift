import Foundation

/// Everything the app does with its paired hub, without any user interface, so
/// that a press on a notice can use it while the app is closed.
///
/// A process opens one session for a pairing. It owns the feed, and with it the
/// inbox on disk.
public actor HubSession {
    public nonisolated let paired: PairedHub
    /// For calls that need a session: evidence, changes, terminals, input.
    public nonisolated let client: HubClient
    /// For every answer.
    public nonisolated let answers: AnswerDesk

    let feed: HubFeed
    private let stores: BellStores
    private let keys: @Sendable () -> [any SealKey]
    private let pace: Pace
    private var tasks: [Task<Void, Never>] = []

    private var newest: HubFeed.Snapshot
    /// The inbox and the clock as they are on disk.
    private var saved: QuestionInbox
    private var savedClock: ClockSample?
    private var watchers: [Int: AsyncStream<HubFeed.Snapshot>.Continuation] = [:]
    private var nextWatcher = 0
    /// Pushes the feed has, whose files may go once the inbox is saved.
    private var taken: Set<PushId> = []
    private var keeping: Task<Void, Never>?
    private var keepAgain = false

    private var active = false
    private var looks = 0
    private var closed = false

    /// Opens the session with what was known when the app ran last and with the
    /// pushes that arrived since. It does not touch the network.
    ///
    /// `answering` carries answers and `transport` everything else: an answer
    /// must not wait for a connection that died while the device slept.
    public static func open(
        _ paired: PairedHub, signer: any AnswerSigner, transport: any HubTransport, answering: any HubTransport,
        stores: BellStores, keys: @escaping @Sendable () -> [any SealKey], pace: Pace = .system
    ) async -> HubSession {
        let session = HubSession(
            paired, signer: signer, transport: transport, answering: answering, stores: stores, keys: keys, pace: pace
        )
        await session.begin()
        return session
    }

    private init(
        _ paired: PairedHub, signer: any AnswerSigner, transport: any HubTransport, answering: any HubTransport,
        stores: BellStores, keys: @escaping @Sendable () -> [any SealKey], pace: Pace
    ) {
        self.paired = paired
        self.stores = stores
        self.keys = keys
        self.pace = pace
        saved = stores.questions.saved()
        client = HubClient(paired, signer: signer, transport: transport, pace: pace)
        feed = HubFeed(client: client, inbox: saved, pace: pace)
        savedClock = stores.hub.clock(for: paired.device)
        newest = HubFeed.Snapshot(inbox: saved, status: .connecting, clock: savedClock)
        answers = AnswerDesk(
            client: client, feed: feed, sender: AnswerSender(transport: answering, pace: pace), signer: signer,
            stores: stores, pace: pace
        )
    }

    private func begin() async {
        let (stores, device) = (stores, paired.device)
        let (books, snapshots) = (client.books, feed.snapshots)
        tasks = [
            Task { for await book in books { try? stores.hub.save(book, for: device) } },
            Task { [weak self] in for await _ in snapshots { await self?.keep() } },
        ]
        await takePushes()
    }

    /// Ends everything, after this device was unpaired. What it knew is not
    /// written any more.
    public func close() async {
        // First, because `keep` may be running and checks it after every wait.
        closed = true
        active = false
        for task in tasks { task.cancel() }
        tasks = []
        for watcher in watchers.values { watcher.finish() }
        watchers = [:]
        await feed.stop()
    }

    // MARK: Following

    /// The questions now and after every change, for one reader. A slow reader
    /// skips the states between.
    public func snapshots() -> AsyncStream<HubFeed.Snapshot> {
        let (stream, watcher) = AsyncStream.makeStream(of: HubFeed.Snapshot.self, bufferingPolicy: .bufferingNewest(1))
        watcher.yield(newest)
        guard !closed else {
            watcher.finish()
            return stream
        }
        let number = nextWatcher
        nextWatcher += 1
        watchers[number] = watcher
        watcher.onTermination = { [weak self] _ in Task { await self?.leave(number) } }
        return stream
    }

    public var snapshot: HubFeed.Snapshot { newest }

    var wallMs: UInt64 { pace.wallMs() }

    /// The app came to the front: poll until `deactivate`.
    public func activate() async {
        active = true
        await takePushes()
        guard active, !closed else { return }
        await feed.start()
    }

    /// The app left the front. Nothing may poll in the background.
    public func deactivate() async {
        active = false
        if looks == 0 { await feed.stop() }
    }

    /// Asks the hub now instead of waiting for its news.
    public func refresh(networkChanged: Bool = false) async {
        await feed.refresh(networkChanged: networkChanged)
    }

    /// One look at the hub, for an app that runs behind the scenes. Returns what
    /// is known when the hub has answered, or after `limit`.
    public func look(within limit: Duration = .seconds(8)) async -> HubFeed.Snapshot {
        await takePushes()
        guard !closed else { return newest }
        if active {
            await feed.refresh()
            return newest
        }
        looks += 1
        let pace = pace
        let seen = newest.inbox.stateMs
        await feed.start()
        let states = snapshots()
        await withTaskGroup(of: Void.self) { group in
            group.addTask {
                for await state in states {
                    if state.status == .notPaired { return }
                    if state.status == .online, state.inbox.stateMs != seen { return }
                }
            }
            group.addTask { try? await pace.sleep(limit) }
            await group.next()
            group.cancelAll()
        }
        looks -= 1
        if !active, looks == 0 { await feed.stop() }
        return newest
    }

    /// Takes the pushes the extension has kept. Call it when one arrived.
    public func takePushes() async {
        let alerts = stores.questions.waiting(keys: keys()).filter { !taken.contains($0.push) }
        for alert in alerts { await feed.take(alert) }
        taken.formUnion(alerts.map(\.push))
        await keep()
    }

    /// Takes a push that reached the app itself. Returns what it said, when a key
    /// of this device opens it.
    @discardableResult
    public func take(_ push: SealedAlert) async -> PushAlert? {
        guard let alert = try? push.open(with: keys()).alert else { return nil }
        _ = try? stores.ledger.note(alert)
        await feed.take(alert)
        await keep()
        return alert
    }

    // MARK: Receipts

    /// The app displayed a question.
    public func didShow(_ question: QuestionId) async {
        guard let push = await feed.item(question)?.push else { return }
        try? stores.receipts.note(.shown, push: push, question: question, surface: .app, at: pace.wallMs())
    }

    /// The person cleared a notice.
    public func didClear(_ push: PushId, question: QuestionId?) {
        try? stores.receipts.note(.cleared, push: push, question: question, surface: .app, at: pace.wallMs())
    }

    /// Sends all receipts. They stay on this device until the hub has them.
    public func uploadReceipts() async throws {
        guard stores.receipts.waiting > 0 else { return }
        _ = try await client.upload(stores.receipts)
        if let clock = await client.clock { save(clock) }
    }

    // MARK: Keeping

    /// Saves the newest inbox and tells the watchers. When it returns, everything
    /// known before the call is on disk: iOS may stop the process right after.
    private func keep() async {
        if let keeping {
            keepAgain = true
            return await keeping.value
        }
        let run = Task { await save() }
        keeping = run
        await run.value
    }

    /// One run at a time, so an older inbox never replaces a newer one. What is
    /// asked for meanwhile follows at once.
    private func save() async {
        // Here and not in `keep`: nobody may join a run that has looked for the
        // last time.
        defer { keeping = nil }
        repeat {
            keepAgain = false
            // Read before the snapshot, which therefore has all of them.
            let done = taken
            let now = await feed.snapshot
            guard !closed else { return }
            newest = now
            if let clock = now.clock { save(clock) }
            do {
                if now.inbox != saved {
                    try stores.questions.save(now.inbox)
                    saved = now.inbox
                }
                stores.questions.discard(done)
                taken.subtract(done)
            } catch {
                // The files of the pushes stay, and the next change tries again.
            }
            // Last, so that whoever hears of it finds it on disk too.
            for watcher in watchers.values { watcher.yield(now) }
        } while keepAgain
    }

    private func save(_ clock: ClockSample) {
        guard clock != savedClock, !closed, (try? stores.hub.save(clock, for: paired.device)) != nil else { return }
        savedClock = clock
    }

    private func leave(_ number: Int) { watchers[number] = nil }
}
