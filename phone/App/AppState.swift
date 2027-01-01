import BellKit
import Network
import SwiftUI
import UIKit
import os

/// Everything the screens show, and everything they can ask for. Get it with
/// `@Environment(AppState.self)`.
///
/// It decides nothing: BellKit does. It copies the newest state of the hub for
/// SwiftUI and passes the person's wishes on.
@MainActor
@Observable
final class AppState {
    enum Pairing: Hashable {
        /// Not looked yet; the first moment after launch.
        case unknown
        /// The keys cannot be read before the first unlock after a restart.
        case locked
        case none
        case paired(PairedHub)
        /// The hub does not know this device any more. Only pairing again helps.
        case lost
    }

    /// Where a running pairing stands.
    enum PairingStep: Hashable {
        case idle
        case connecting
        /// Six digits the person compares and confirms at the host.
        case digits(String)
        case failed(String)
    }

    /// A page that something outside the screens wants to see: a notice, a link or
    /// a sample scene.
    enum Route: Hashable {
        case questions
        case question(QuestionId)
        case changes(QuestionId)
        case terminal(host: HostId, agent: Agent)
        case pairing
        case settings
        case delivery
        case devices
    }

    /// A new device is rare, and the hub does not announce it with its state.
    private static let newcomersPause: Duration = .seconds(60)

    private(set) var pairing: Pairing = .unknown
    private(set) var pairingStep: PairingStep = .idle

    /// All questions, with their hosts and agents.
    private(set) var inbox = QuestionInbox()
    private(set) var status: HubFeed.Status = .connecting
    /// States of the app and its connection only, never what a question says.
    @ObservationIgnored private let log = Logger(subsystem: "com.shin1ohno.yebisu.phone", category: "app")
    private(set) var clock: ClockSample?
    /// How the answers given in this app ended, since it was started.
    private(set) var reports: [QuestionId: AnswerReport] = [:]
    /// What `loadDelivery` found.
    var delivery: Delivery?
    /// New devices that some hosts do not accept yet (`loadWaitingDevices`).
    var waitingDevices: [WaitingDevice] = []
    /// The same devices as the person compares them, which the hub cannot change.
    var comparison = DeviceComparison()

    /// The page to go to. `RootScreen` follows it and sets it back to `nil`.
    var route: Route?
    /// The question on the screen now, whose notice needs no banner.
    private(set) var visible: QuestionId?

    /// The sample that is shown instead of a hub.
    let scene: SampleScene?

    private var isActive = false
    /// The last step of coming and going. Steps never overlap.
    private var step: Task<Void, Never>?
    private var follower: Task<Void, Never>?
    private var paths: Task<Void, Never>?
    /// Asks for new devices while the app is in front.
    private var newcomers: Task<Void, Never>?
    private var pairingTask: Task<Void, Never>?
    private var pendingLink: String?
    private var hasRouted = false

    init(_ options: LaunchOptions) {
        scene = options.scene
        pendingLink = options.pairLink
        guard let scene else { return }
        then {
            // Without its ground the sample would stand on the real one.
            guard let ground = try? Ground.sample(scene) else { preconditionFailure("no sample") }
            await Bell.shared.stand(on: ground)
        }
    }

    // MARK: Coming and going

    /// The app is in front.
    func activate() {
        guard !isActive else { return }
        isActive = true
        then { [weak self] in
            await self?.look()
            await Bell.shared.activate()
        }
        newcomers = Task { [weak self] in
            while !Task.isCancelled, let self {
                if case .paired = pairing, status == .online { await loadWaitingDevices() }
                // Before the hub is found there is nothing to ask, but soon after.
                try? await Task.sleep(for: status == .online ? Self.newcomersPause : .seconds(1))
            }
        }
        guard scene == nil else { return }
        paths = Task {
            var isFirst = true
            for await _ in NWPathMonitor() {
                // The first one only says how things are.
                if !isFirst { await Bell.shared.networkChanged() }
                isFirst = false
            }
        }
    }

    func deactivate() {
        guard isActive else { return }
        isActive = false
        newcomers?.cancel()
        newcomers = nil
        paths?.cancel()
        paths = nil
        then { await Bell.shared.deactivate() }
    }

    private func then(_ work: @escaping @Sendable () async -> Void) {
        let last = step
        step = Task {
            await last?.value
            await work()
        }
    }

    /// Finds the paired hub and follows it.
    private func look() async {
        switch await Bell.shared.current() {
        case .none: pairing = .none
        case .locked: pairing = .locked
        case let .paired(session): await follow(session)
        }
        if let link = pendingLink {
            pendingLink = nil
            route = .pairing
            pair(link)
        } else if scene == .pairing {
            route = .pairing
        }
    }

    private func follow(_ session: HubSession) async {
        // Paired again, or for the first time.
        guard pairing != .paired(session.paired) || follower == nil else { return }
        follower?.cancel()
        pairing = .paired(session.paired)
        let snapshots = await session.snapshots()
        follower = Task { [weak self] in
            for await snapshot in snapshots { self?.take(snapshot, from: session.paired) }
        }
    }

    private func take(_ snapshot: HubFeed.Snapshot, from hub: PairedHub) {
        guard !Task.isCancelled else { return }
        inbox = snapshot.inbox
        if status != snapshot.status { log.notice("the hub is \(String(describing: snapshot.status), privacy: .public)") }
        status = snapshot.status
        clock = snapshot.clock
        if status == .notPaired {
            // `Bell` removes the rest of it.
            emptyPages()
            pairing = .lost
            return
        }
        if status == .online, isActive, scene == nil { ActivityKeeper.shared.show(inbox.counts, of: hub.hub) }
        followScene()
    }

    /// Opens what a sample scene is about, once.
    private func followScene() {
        guard let scene, !hasRouted, scene == .offline || status == .online else { return }
        hasRouted = true
        switch scene {
        case .list, .empty, .pairing: break
        case .delivery: route = .delivery
        case .devices: route = .devices
        case .changes: route = scene.question.map { .changes($0) }
        case .terminal:
            let agents = inbox.hosts.flatMap { host in host.agents.map { (host.host, $0) } }
            route = agents.first { $0.1.terminal }.map { .terminal(host: $0, agent: $1) }
        default: route = scene.question.map { .question($0) }
        }
    }

    // MARK: Pages

    func show(_ route: Route) { self.route = route }

    /// A link of a widget or an activity.
    func open(_ url: URL) {
        switch AppLink(url) {
        case .questions: route = .questions
        case let .question(question): route = .question(question)
        case nil: break
        }
    }

    /// The person sees this question now. Call it from the page that shows a card
    /// in full, and `didHide` when it goes.
    func didShow(_ question: QuestionId) {
        visible = question
        Task { await Bell.shared.current().session?.didShow(question) }
    }

    func didHide(_ question: QuestionId) {
        if visible == question { visible = nil }
    }

    // MARK: Answers

    /// Signs and sends an answer to exactly this card, and returns how it ended.
    /// iOS asks for Face ID in between when the answer needs presence.
    ///
    /// `evidence` is the complete text, once the person has seen it. An answer
    /// that allows something dangerous needs it.
    @discardableResult
    func answer(_ content: AnswerContent, to card: Card, evidence: Evidence? = nil) async -> AnswerReport {
        reports[card.question] = nil
        // The open app is behind the lock of the device.
        let press = AnswerDesk.Press(content, for: card, on: .app, gate: .unlockedDevice, evidence: evidence)
        let report = await AnswerService.answer(press)
        reports[card.question] = report
        return report
    }

    /// Asks what became of an answer that ended with `undecided`. It can never
    /// answer a second time.
    func askAgain(_ question: QuestionId) async {
        if let report = await AnswerService.askAgain(question) { reports[question] = report }
    }

    // MARK: Pairing

    /// Pairs with the hub of a scanned or pasted code; follow `pairingStep`.
    func pair(_ text: String) {
        pairingTask?.cancel()
        pairingStep = .connecting
        pairingTask = Task {
            do {
                let link = try PairingLink(text)
                let isPad = UIDevice.current.userInterfaceIdiom == .pad
                let session = try await Bell.shared.pair(
                    link, name: UIDevice.current.name, kind: isPad ? .tablet : .phone
                ) { digits in await self.compare(digits) }
                follower = nil
                await follow(session)
                pairingStep = .idle
                (reports, waitingDevices, comparison) = ([:], [], DeviceComparison())
                // Before the question about notices, which may stay open for as long
                // as the person likes.
                if isActive { then { await Bell.shared.activate() } }
                if scene == nil {
                    log.notice("asks whether notices may be shown")
                    let may = await NoticePermissions.ask()
                    log.notice("notices may be shown: \(may)")
                }
            } catch {
                pairingStep = Task.isCancelled ? .idle : .failed(Strings.problem(error))
            }
        }
    }

    func cancelPairing() {
        pairingTask?.cancel()
        pairingTask = nil
        pairingStep = .idle
    }

    private func compare(_ digits: String) {
        guard !Task.isCancelled else { return }
        pairingStep = .digits(digits)
    }

    /// Nothing of the hub stays on the screen.
    private func emptyPages() {
        (inbox, reports, delivery, clock, waitingDevices) = (QuestionInbox(), [:], nil, nil, [])
        comparison = DeviceComparison()
    }

    /// Unpairs this device. Returns false when the hub could not be told: then the
    /// owner must also remove the device there. Throws when it is still paired.
    func unpair() async throws -> Bool {
        let told = try await Bell.shared.unpair()
        follower?.cancel()
        follower = nil
        emptyPages()
        pairing = .none
        if scene == nil { await ActivityKeeper.shared.endAll() }
        return told
    }
}
