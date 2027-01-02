import BellKit
import Foundation
import Observation
import os
import WatchKit

/// What the pages of the watch app show, and what they can ask for. BellKit's
/// `WatchDesk` decides what a silent iPhone means for an answer.
@MainActor
@Observable
final class WatchModel {
    /// How long the page of a question may take to open by itself.
    private static let patience: TimeInterval = 15

    struct Ended: Identifiable {
        let result: WatchResult
        var id: QuestionId { result.question }
    }

    /// The newest list from the iPhone, and when it was asked for.
    private(set) var questions: WatchQuestions?
    private var askedAt = Date.distantPast
    /// Why the last question to the iPhone brought nothing.
    private(set) var problem: WatchDesk.Problem?

    /// Who this watch is at the hub. Without it the iPhone shows it nothing.
    private(set) var pairing: WatchPairing?
    /// Whether `pairing` has been read. Until then nobody is asked to enrol.
    private var isLoaded = false
    /// The iPhone said that the hub does not know this watch, or not any more.
    private var isUnknown = false
    /// Why this watch is not enrolled yet, while its page is open.
    private(set) var enrolmentProblem: WatchDesk.Problem?
    var showsEnrolment = false

    /// The question whose answer is on its way.
    private(set) var sending: QuestionId?
    /// How the last answer ended, until the person has closed that page.
    var ended: Ended? {
        // The list is on the screen again, perhaps with a single question left.
        didSet { if ended == nil, oldValue != nil { Task { await refresh() } } }
    }
    /// The question on the screen.
    var path: [Card] = [] {
        didSet { for card in oldValue where !path.contains(card) { opening.closed(card.question) } }
    }

    /// Which question opens without a tap.
    @ObservationIgnored private var opening = WatchOpening()

    /// A question that a notice named and that the list does not have yet.
    @ObservationIgnored private var wanted: QuestionId?
    /// When a question was opened from a notice. A list from before may miss it.
    @ObservationIgnored private var openedAt: [QuestionId: Date] = [:]
    @ObservationIgnored private var loading: Task<Void, Never>?
    @ObservationIgnored private let log = Logger(subsystem: "com.shin1ohno.yebisu.phone", category: "watch")
    @ObservationIgnored private let sample: SampleScene?
    @ObservationIgnored private let phone: PhoneSession?
    @ObservationIgnored private let desk: WatchDesk
    /// Made once, so that a second attempt finds the same watch at the hub.
    @ObservationIgnored private var newKeys: NewKeys?

    init() {
        #if DEBUG
        // As in the iPhone app: `-sample SCENE` shows fixed data without an iPhone.
        let scene = UserDefaults.standard.string(forKey: "sample").flatMap(SampleScene.init(rawValue:))
        if let scene, let hub = try? SampleHub(scene) {
            (sample, phone) = (scene, nil)
            desk = WatchDesk(link: SamplePhone(hub))
            return
        }
        #endif
        let phone = PhoneSession()
        (sample, self.phone) = (nil, phone)
        desk = WatchDesk(link: phone)
    }

    /// Once, at launch.
    func start() {
        if let sample {
            (pairing, isLoaded) = (sample.isPaired ? SamplePhone.pairing : nil, true)
            return
        }
        loading = Task { (pairing, isLoaded) = (await WatchKeyring.load(), true) }
        guard let changes = phone?.changes else { return }
        Task { for await _ in changes { await refresh() } }
    }

    // MARK: Questions

    /// Keeps the list new while the app is in front.
    func follow() async {
        opening.appeared()
        while !Task.isCancelled {
            await refresh()
            // Somebody has to do something before an enrolment, and each try wakes the iPhone.
            let isCalm = problem == nil || problem == .refused(.notEnrolled)
            try? await Task.sleep(for: .seconds(isCalm ? 10 : 3))
        }
    }

    func refresh() async {
        await loading?.value
        let (now, pairing) = (Date(), pairing)
        do {
            let news = try await desk.questions(from: pairing?.hub, signer: pairing.map { signer($0) })
            guard now >= askedAt else { return }
            (questions, askedAt, problem, isUnknown) = (news, now, nil, false)
            openWanted(news)
            openOnly(news)
        } catch {
            // Closing the app ends the question too, and that is no problem.
            // Enrolled in the meantime: what was said of the watch before is over.
            guard !Task.isCancelled, pairing == self.pairing else { return }
            problem = error
            // The owner has removed this watch or its iPhone, perhaps because it is lost.
            // The keys stay: should the hub know the watch after all, the next list brings
            // everything back.
            guard [.refused(.notEnrolled), .refused(.notPaired)].contains(error) else { return }
            (questions, path, wanted, isUnknown) = (nil, [], nil, error == .refused(.notEnrolled))
        }
    }

    private func signer(_ pairing: WatchPairing) -> any AnswerSigner {
        sample == nil ? DeviceSigner(device: pairing.device) : SampleHub.signer()
    }

    /// Opens a question from a notice. The notice carries the card when it can be
    /// answered, so there is nothing to wait for.
    func open(_ question: QuestionId?, card: Card?) {
        guard let question else {
            path = []
            return
        }
        openedAt[question] = Date()
        if let card { path = [card] } else { (path, wanted) = ([], question) }
        Task { await refresh() }
    }

    /// Opens what a notice named, as soon as the iPhone has its card. Whoever has
    /// gone elsewhere meanwhile is left alone.
    private func openWanted(_ news: WatchQuestions) {
        guard let wanted, let since = openedAt[wanted] else { return }
        let entry = news.entries.first { $0.id == wanted }
        if let entry, path.isEmpty { path = [entry.card] }
        if entry != nil || Date().timeIntervalSince(since) > Self.patience { self.wanted = nil }
    }

    /// Opens the only question that waits, unless the person is busy with something
    /// else or has just left it.
    private func openOnly(_ news: WatchQuestions) {
        guard path.isEmpty, wanted == nil, sending == nil, ended == nil, !showsEnrolment, !needsEnrolment,
              let card = opening.only(in: news)
        else { return }
        path = [card]
    }

    enum Standing {
        case open, hostUnreachable, over
    }

    /// Whether `card` still waits, as far as the iPhone's last list says.
    func standing(of card: Card) -> Standing {
        guard let questions, askedAt > openedAt[card.question] ?? .distantPast else { return .open }
        if let entry = questions.entries.first(where: { $0.id == card.question }) {
            return entry.hostUnreachable ? .hostUnreachable : .open
        }
        // A list that left some out says nothing about this one.
        return questions.more > 0 ? .open : .over
    }

    // MARK: Enrolment

    /// The keys of this watch belong to one hub. The iPhone may have another by now.
    var needsEnrolment: Bool {
        guard let pairing else { return isLoaded }
        return isUnknown || questions.map { $0.hub != pairing.hub } ?? false
    }

    /// Has the iPhone vouch for this watch. It waits until the owner has opened the
    /// iPhone app, and ends with the page that called it.
    func enrol() async {
        enrolmentProblem = nil
        while !Task.isCancelled {
            do {
                let keys = try await makeKeys()
                let name = WKInterfaceDevice.current().name
                let pairing = try await desk.enrol(try keys.announced(name: name, kind: .watch))
                if sample == nil { try await WatchKeyring.save(keys, for: pairing) }
                (self.pairing, newKeys, showsEnrolment, isUnknown) = (pairing, nil, false, false)
                WKInterfaceDevice.current().play(.success)
                Task { await refresh() }
                return
            } catch let problem as WatchDesk.Problem {
                guard !Task.isCancelled else { return }
                enrolmentProblem = problem
                // Everything else waits for a tap.
                guard problem == .refused(.needsPhone) else { return }
                try? await Task.sleep(for: .seconds(2))
            } catch {
                log.error("No keys: \(String(describing: type(of: error)), privacy: .public)")
                enrolmentProblem = .refused(.unreadable)
                return
            }
        }
    }

    private func makeKeys() async throws -> NewKeys {
        if let newKeys { return newKeys }
        // The Secure Enclave takes its time, and not the time of the screen.
        let keys = try await Task.detached { try KeyRing.make() }.value
        newKeys = keys
        return keys
    }

    // MARK: Answers

    func answer(_ content: AnswerContent?, to card: Card) {
        guard sending == nil, let content else { return }
        sending = card.question
        Task {
            // A press on a notice may have started the app just now.
            await loading?.value
            guard let pairing else {
                (sending, showsEnrolment) = (nil, true)
                return
            }
            // Refusing works on any watch, so nothing may stand in its way.
            let gate: Gate = (try? content.need(for: card)) == .locked ? .none : await Wrist.gate()
            show(await desk.answer(content, to: card, gate: gate, signer: signer(pairing)))
        }
    }

    /// Asks how an answer ended whose reply was lost.
    func askAgain(_ question: QuestionId) {
        guard sending == nil else { return }
        sending = question
        Task {
            if let result = await desk.askAgain(question) { show(result) } else { sending = nil }
        }
    }

    func refuse(_ problem: ReplyText.Problem, question: QuestionId?) {
        guard let question else { return }
        show(WatchResult(AnswerReport(.unsendable(problem)), for: question))
    }

    private func show(_ result: WatchResult) {
        sending = nil
        ended = Ended(result: result)
        WKInterfaceDevice.current().play(result.succeeded ? .success : .failure)
        // The hub does not know these keys any more.
        if result.needsEnrolment { pairing = nil }
        // Back to the list, unless the same question can be answered again.
        if !result.mayAnswerAgain { path = [] }
        Task { await refresh() }
    }
}

/// The keys and the name of this watch, away from the main thread.
private enum WatchKeyring {
    static func load() async -> WatchPairing? {
        await Task.detached {
            // Files that came from another watch have no keys here.
            guard let pairing = try? store().load(), (try? KeyRing.hasKeys(for: pairing.device)) == true else { return nil }
            return pairing
        }.value
    }

    static func save(_ keys: NewKeys, for pairing: WatchPairing) async throws {
        try await Task.detached {
            // The keys first: with its file the watch counts as enrolled.
            try KeyRing.save(keys, hub: pairing.hub, device: pairing.device)
            try store().save(pairing)
            KeyRing.keep(only: pairing.device)
        }.value
    }

    private static func store() throws -> WatchPairingStore { try WatchPairingStore(folder: AppGroup.folder()) }
}
