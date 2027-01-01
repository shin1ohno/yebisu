import BellKit
import Foundation
import os
import WidgetKit

/// The app's one connection with its hub.
///
/// It exists without any user interface: iOS starts the app in the background for
/// a press on a notice, an activity button or a watch, and there are only seconds
/// then. Nothing is read or opened before somebody asks for it.
actor Bell {
    static let shared = Bell()

    enum Hub: Sendable {
        /// No hub is paired, or its keys are gone.
        case none
        /// There is one, but its keys cannot be read before the first unlock.
        case locked
        case paired(HubSession)

        var session: HubSession? {
            if case let .paired(session) = self { session } else { nil }
        }
    }

    enum Failure: Error {
        case notPaired
        case locked
    }

    private let log = Logger(subsystem: "com.shin1ohno.yebisu.phone", category: "bell")
    /// Where this device's push tokens go.
    nonisolated let tokens = PushRegistrar(environment: PushEnvironment.current)
    private var ground: Ground?
    private var opening: Task<Hub, Never>?
    private var hub: Hub?
    private var followers: [Task<Void, Never>] = []
    /// The connections of polls and calls, to be dropped when they may be dead.
    private var transport: (any HubTransport)?
    private var hasTidied = false
    /// Addresses that iOS has seen a connection to since the app started.
    private var touched: Set<String> = []

    /// Replaces the real ground, before anything else is asked. For the sample
    /// mode only.
    func stand(on ground: Ground) { self.ground = ground }

    func stores() throws -> BellStores { try standing().stores }

    private func standing() throws -> Ground {
        if let ground { return ground }
        let real = try Ground.real()
        ground = real
        return real
    }

    /// Remembers a token of Apple, also over a restart, before any hub is asked for.
    /// `TokenPost` sends it.
    func note(_ news: PushNews) async {
        if let stores = try? stores() { await tokens.keep(in: stores.tokens) }
        await tokens.note(news)
    }

    /// The paired hub. The first call opens it, without using the network.
    func current() async -> Hub {
        if let hub { return hub }
        if let opening { return await opening.value }
        let task = Task { await open() }
        opening = task
        let found = await task.value
        opening = nil
        // `locked` is only true for now.
        if case .locked = found { return found }
        if hub == nil { hub = found }
        return hub ?? found
    }

    /// The session with the paired hub, or why there is none.
    func session() async throws(Failure) -> HubSession {
        switch await current() {
        case let .paired(session): return session
        case .none: throw .notPaired
        case .locked: throw .locked
        }
    }

    private func open() async -> Hub {
        do {
            let ground = try standing()
            guard let paired = try ground.stores.hub.load() else { return .none }
            // Files that came from another device have no keys here. They stay until
            // the next pairing: nothing is worth the risk of unpairing by mistake.
            guard try ground.hasKeys(paired.device) else { return .none }
            return .paired(await open(paired, on: ground))
        } catch {
            log.error("The pairing cannot be read now: \(String(describing: type(of: error)), privacy: .public)")
            return .locked
        }
    }

    private func open(_ paired: PairedHub, on ground: Ground) async -> HubSession {
        let transport = ground.transport(paired.fingerprint, .kept)
        self.transport = transport
        let session = await HubSession.open(
            paired, signer: ground.signer(paired.device), transport: transport,
            answering: ground.transport(paired.fingerprint, .fresh), stores: ground.stores, keys: ground.sealKeys
        )
        if !ground.isSample {
            await tokens.keep(in: ground.stores.tokens)
            await tokens.use(session.client, store: ground.stores.hub)
            // Not awaited: a press may be waiting for this session.
            Task { await tokens.registerNew() }
            follow(session)
        }
        return session
    }

    /// Notices of ended questions go, and the number on the icon follows, also
    /// while the app is closed.
    private func follow(_ session: HubSession) {
        followers.append(Task {
            var shown: Set<QuestionId>?
            for await state in await session.snapshots() {
                guard state.status != .notPaired else { return await wasRemoved(session) }
                let open = Set(state.inbox.open.map(\.question))
                guard open != shown else { continue }
                shown = open
                await NoticeBoard.follow(state.inbox)
                WidgetCenter.shared.reloadAllTimelines()
            }
        })
    }

    // MARK: The app in front

    /// The app came to the front: follow the hub, and catch up on everything that
    /// a closed app cannot do. Returns as soon as the hub is followed.
    func activate() async {
        guard let ground = try? standing(), let session = await current().session else { return }
        await session.activate()
        guard !ground.isSample else { return }
        // Not awaited: the person may leave the app before all of this is done.
        Task { await catchUp(session, ground.stores) }
    }

    private func catchUp(_ session: HubSession, _ stores: BellStores) async {
        await touchAddresses(session)
        try? await session.uploadReceipts()
        // The hub may have dropped a token that Apple refused once.
        await tokens.register()
        guard !hasTidied else { return }
        hasTidied = true
        stores.prune(now: Date())
        SealKeys.mirror()
    }

    /// The app left the front. Its connections will not survive its sleep.
    func deactivate() async {
        await hub?.session?.deactivate()
        (transport as? PinnedTransport)?.dropConnections()
    }

    func networkChanged() async {
        (transport as? PinnedTransport)?.dropConnections()
        await hub?.session?.refresh(networkChanged: true)
    }

    /// Connects once to every address of the hub while the app is open. iOS asks
    /// for the local network only then, and refuses it to an app in the
    /// background that was never allowed. A phone that reached its hub through a
    /// VPN would otherwise learn at home, from a press on a notice, that it may
    /// not.
    private func touchAddresses(_ session: HubSession) async {
        let new = await session.client.addresses.filter { touched.insert($0).inserted }
        guard let transport, !new.isEmpty else { return }
        await withTaskGroup(of: Void.self) { group in
            for address in new { group.addTask { _ = try? await transport.send(HubAPI.ping.request, to: address) } }
        }
    }

    // MARK: Pairing

    /// Pairs this device with the hub of a scanned code. `digits` gets the six
    /// digits that the person compares at the hub.
    func pair(
        _ link: PairingLink, name: String, kind: DeviceKind, digits: @escaping @Sendable (String) async -> Void
    ) async throws -> HubSession {
        let ground = try standing()
        let keys = try KeyRing.make()
        let transport = ground.transport(link.fingerprint, .kept)
        // The person may have to allow the local network first.
        guard await Reach.wait(for: link.address, over: transport) else { throw PairingFlow.Failure.unreachable }
        let paired = try await PairingFlow(transport: transport).pair(
            link, as: keys.announced(name: name, kind: kind), digits: digits
        )
        // The new pairing counts from the moment its file is written; until then
        // the last one stays whole.
        try ground.saveKeys(keys, paired.hub, paired.device)
        await leave()
        try ground.stores.forget()
        try ground.stores.hub.pair(paired)
        ground.keepKeys(paired.device)
        hub = nil
        return try await session()
    }

    /// Unpairs. The hub is told first; when it cannot be reached, the owner has to
    /// remove the device there, and this returns false.
    func unpair() async throws -> Bool {
        let ground = try standing()
        var told = false
        if let session = await current().session {
            told = (try? await session.client.call(HubAPI.unpair)) != nil
        }
        await leave()
        try ground.stores.forget()
        ground.keepKeys(nil)
        if !ground.isSample { await NoticeBoard.clearAll() }
        return told
    }

    /// The owner removed this device at the hub, perhaps because somebody else has it
    /// now. Nothing of the hub's may stay to be read: not the questions on disk, on the
    /// Lock Screen, in the widgets and in the notices, and not the keys. They go first,
    /// so that the extension cannot open what Apple still brings.
    ///
    /// A changed app does not do this. It is for whoever picks up the phone.
    private func wasRemoved(_ session: HubSession) async {
        // Paired again meanwhile: these keys belong to the new pairing.
        guard let ground = try? standing(), hub?.session === session else { return }
        log.notice("the hub has removed this device")
        ground.keepKeys(nil)
        await leave()
        try? ground.stores.forget()
        await NoticeBoard.clearAll()
        WidgetCenter.shared.reloadAllTimelines()
        await ActivityKeeper.shared.endAll()
    }

    /// Asks the hub whether this device is still paired, and deletes what
    /// `wasRemoved` names if it is not. Returns when that is done.
    func lookForRemoval() async {
        guard let session = hub?.session else { return }
        let seen = await session.look(within: .seconds(4))
        if seen.status == .notPaired { await wasRemoved(session) }
    }

    /// Ends the session. Whoever asks from now on finds no hub, so nobody opens a
    /// second session on the same files.
    private func leave() async {
        let last = hub?.session
        hub = Hub.none
        for follower in followers { follower.cancel() }
        followers = []
        transport = nil
        await last?.close()
        await tokens.use(nil, store: nil)
    }
}

/// Which of Apple's two push services this build belongs to.
enum PushEnvironment {
    static let current: PushTokens.Environment = {
        #if targetEnvironment(simulator)
        return .development
        #else
        let file = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision")
        return PushTokens.Environment(profile: file.flatMap { try? Data(contentsOf: $0) })
        #endif
    }()
}
