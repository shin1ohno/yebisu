import BellKit
import Foundation

/// What the pages read from the hub.
extension AppState {
    /// The hub's time now, as far as this device can tell. Ages and expiry are
    /// counted with it.
    var hubNowMs: UInt64 {
        let nowMs = Pace.system.wallMs()
        return clock?.hubMs(atDevice: nowMs) ?? nowMs
    }

    /// Asks the hub now, for a list that the person pulls down.
    func refresh() async {
        guard let session = await Bell.shared.current().session else { return }
        await session.refresh()
        try? await Task.sleep(for: .milliseconds(600))
    }

    /// Makes one of the calls in `HubAPI`, for example
    /// `try await state.call(HubAPI.evidence(for: card))`. Show an error with
    /// `Strings.problem`.
    func call<Value: Sendable>(_ call: HubCall<Value>) async throws -> Value {
        try await Bell.shared.session().client.call(call)
    }

    /// Lets this app type into terminals until the returned time is over. iOS asks
    /// for Face ID, Touch ID or the code.
    func elevate() async throws -> Elevation {
        try await Bell.shared.session().client.elevate()
    }

    /// Pairs the owner's watch, whose public keys came over the watch link. iOS
    /// asks for Face ID, Touch ID or the code.
    func enrol(_ watch: WatchKeys) async throws -> Welcome {
        try await Bell.shared.session().client.enrol(watch)
    }

    // MARK: New devices

    /// This device and its hub, as far as there is one.
    var ownDevice: DeviceId? { if case let .paired(hub) = pairing { hub.device } else { nil } }
    var hub: HostId? { if case let .paired(hub) = pairing { hub.hub } else { nil } }

    /// Asks which devices wait until a known one vouches for them. When the hub
    /// cannot say, the last answer stays.
    func loadWaitingDevices() async {
        guard let session = await Bell.shared.current().session,
              let devices = try? await session.client.waitingDevices(), session.paired.device == ownDevice
        else { return }
        waitingDevices = devices
        comparison.take(devices, hub: session.paired.hub)
    }

    /// Vouches for a new device with the keys that the person has compared. iOS asks
    /// for Face ID, Touch ID or the code.
    func endorse(_ row: DeviceComparison.Row) async throws {
        let device = try comparison.compared(row)
        try await Bell.shared.session().client.endorse(device, shown: row.digits)
        comparison.finish(row)
    }

    /// The agent that asked a question, for the way to its terminal.
    func agent(asking question: QuestionId) -> (host: FleetHost, agent: Agent)? {
        for host in inbox.hosts {
            if let agent = host.agents.first(where: { $0.questions.contains(question) }) { return (host, agent) }
        }
        return nil
    }

    // MARK: Delivery

    /// Whether questions reach this device, and what is wrong when they do not.
    struct Delivery: Hashable {
        var permissions: NoticePermissions
        /// Apple gave this device a token for notices, and one that starts the
        /// Live Activity.
        var hasAlertToken: Bool
        var hasActivityToken: Bool
        /// When the hub took exactly these tokens.
        var registered: Date?
        /// Why the last registration failed, in words.
        var problem: String?
        var lastPush: Date?
        /// From the hub to this device, in milliseconds.
        var lastPushDelayMs: UInt64?
        /// Whether the last push could be opened.
        var lastPushOpened: Bool
        /// What the hub has not heard yet about this device's notices.
        var receiptsWaiting: Int
    }

    func loadDelivery() async {
        guard let stores = try? await Bell.shared.stores() else { return }
        let clock = clock
        let registration: PushRegistration?
        var problem: String?
        if scene != nil, case let .paired(hub) = pairing {
            registration = stores.hub.registration(of: hub.device)
        } else {
            registration = await Bell.shared.tokens.registration
            problem = await Bell.shared.tokens.problem.map(Strings.problem)
        }
        let permissions = scene == nil ? await NoticePermissions.current() : .sample
        // Away from the main actor, because it reads files.
        let (last, waiting) = await Task.detached { (stores.questions.lastPush(), stores.receipts.waiting) }.value
        delivery = Delivery(
            permissions: permissions, hasAlertToken: registration?.tokens.alert != nil,
            hasActivityToken: registration?.tokens.activityStart != nil,
            registered: registration?.registeredMs.map(Self.date), problem: problem, lastPush: last.map { Self.date($0.atMs) },
            lastPushDelayMs: last?.delayMs(clock), lastPushOpened: last?.sentMs != nil, receiptsWaiting: waiting
        )
    }

    private static func date(_ ms: UInt64) -> Date { Date(timeIntervalSince1970: Double(ms) / 1_000) }
}
