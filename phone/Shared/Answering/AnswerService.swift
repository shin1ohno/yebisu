import BellKit
import UIKit

/// The one way an answer leaves this device: from a notice, an activity button,
/// the watch link and the app's own screens.
///
/// BellKit signs once, tries all addresses, gives up after 15 seconds and knows
/// what the end means. This adds what needs iOS: time to finish in the
/// background, and a notice when the person cannot see how it ended.
enum AnswerService {
    /// Answers for the person who pressed. Returns when it is decided.
    @discardableResult
    static func answer(_ press: AnswerDesk.Press) async -> AnswerReport {
        await BackgroundTime.during("answer") {
            let report = await onHub { await $0.answers.answer(press) }
            await tell(report, about: press.card.question, pressedOn: press.surface)
            await updateActivity(report, press.card.question)
            // Behind a closed app this is the last chance for days. A person who
            // looks at the screen waits for the result, not for this.
            if press.surface != .app {
                await lookForRemoval(after: report)
                await sendReceipts()
            }
            return report
        }
    }

    /// The words of a reply that cannot be sent. Nothing left the device.
    static func refuse(_ problem: ReplyText.Problem, question: QuestionId?) async {
        guard let question else { return }
        await tell(AnswerReport(.unsendable(problem)), about: question, pressedOn: .notice)
    }

    /// Brings an envelope that the owner's watch signed to the hub. The report
    /// goes back to the watch, which shows it.
    static func carry(_ envelope: AnswerEnvelope) async -> AnswerReport {
        await BackgroundTime.during("watch answer") {
            let report = await onHub { await $0.answers.carry(envelope) }
            await updateActivity(report, envelope.question)
            await lookForRemoval(after: report)
            return report
        }
    }

    /// Asks what became of an answer whose end nobody knows, with the same
    /// envelope. `nil` when there is nothing to ask about.
    static func askAgain(_ question: QuestionId) async -> AnswerReport? {
        guard let session = await Bell.shared.current().session else { return nil }
        return await BackgroundTime.during("ask again") { await session.answers.sendAgain(question) }
    }

    private static func onHub(_ work: @Sendable (HubSession) async -> AnswerReport) async -> AnswerReport {
        switch await Bell.shared.current() {
        case let .paired(session): await work(session)
        // The words of an answer that the host refused for the same reason.
        case .none: AnswerReport(.decided(.unauthorized))
        case .locked: AnswerReport(.unsigned(.keyUnavailable))
        }
    }

    private static func tell(_ report: AnswerReport, about question: QuestionId, pressedOn surface: Surface) async {
        let isUnseen = switch surface {
        case .notice, .activity: true
        // The screen shows it, unless the person has left the app meanwhile.
        case .app: await UIApplication.shared.applicationState == .background
        case .watchApp: false
        }
        if isUnseen { await NoticeBoard.post(report, about: question) }
    }

    private static func updateActivity(_ report: AnswerReport, _ question: QuestionId) async {
        guard case let .decided(outcome) = report.end, outcome.endsQuestion != nil else { return }
        await ActivityKeeper.remove(question)
    }

    /// An answer that nobody accepts may mean that this device was removed. Behind a
    /// closed app nothing else would ask the hub, and its questions would stay here.
    /// The word alone deletes nothing: another host says it also of a device that it
    /// has not accepted yet.
    private static func lookForRemoval(after report: AnswerReport) async {
        if report.end == .decided(.unauthorized) { await Bell.shared.lookForRemoval() }
    }

    private static func sendReceipts() async {
        guard let session = await Bell.shared.current().session else { return }
        await withTaskGroup(of: Void.self) { group in
            group.addTask { try? await session.uploadReceipts() }
            group.addTask { try? await Task.sleep(for: .seconds(4)) }
            await group.next()
            group.cancelAll()
        }
    }
}

/// When this process of the app began. `YebisuPhoneApp` asks for it first of all.
enum Launch {
    static let atMs = Pace.system.wallMs()
}

/// Keeps iOS from stopping the app while something important is on its way.
@MainActor
final class BackgroundTime {
    private var id = UIBackgroundTaskIdentifier.invalid

    private init(_ name: String) {
        id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in self?.end() }
    }

    private func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }

    static func during<T: Sendable>(_ name: String, _ work: @Sendable () async -> T) async -> T {
        let time = BackgroundTime(name)
        defer { time.end() }
        return await work()
    }
}
