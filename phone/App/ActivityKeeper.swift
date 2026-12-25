import ActivityKit
import BellKit
import Foundation

/// Looks after the one Live Activity of this device: it hands Apple's tokens to
/// the hub, which updates and ends the activity, and starts one while the app is
/// open.
///
/// iOS allows only a few starts a day and ends an activity after eight hours, so
/// a new one takes the place of an old one only when that is due.
@MainActor
final class ActivityKeeper {
    static let shared = ActivityKeeper()

    /// iOS ends an activity after eight hours; a younger one is left alone.
    private static let renewal: TimeInterval = 6 * 60 * 60
    /// Whoever removes the activity does not want it back at once.
    private static let respite: TimeInterval = 8 * 60 * 60
    /// As the hub marks its updates (docs/bell-contract.md, "Live Activity").
    private static let freshness: TimeInterval = 15 * 60

    private enum Key {
        static let id = "activity.id"
        static let since = "activity.since"
        static let dismissed = "activity.dismissed"
    }

    private let memory = UserDefaults.standard
    private var hasStarted = false
    private var hasFailed = false
    private var choice = ActivityChoice()

    /// Follows ActivityKit. Safe to call more than once.
    func start() {
        guard !hasStarted else { return }
        hasStarted = true
        // Nothing says that the updates repeat a token from before this launch.
        if let token = Activity<FleetAttributes>.pushToStartToken { TokenPost.hand(.activityStart(token)) }
        Task {
            for await token in Activity<FleetAttributes>.pushToStartTokenUpdates { TokenPost.hand(.activityStart(token)) }
        }
        // The one of the last run is over, and the hub must hear of it.
        if !choose() { TokenPost.hand(.activity(nil)) }
        Task {
            for await activity in Activity<FleetAttributes>.activityUpdates { choose(with: activity) }
        }
    }

    /// Follows the one activity that counts, and ends all others. Returns false when
    /// none counts.
    @discardableResult
    private func choose(with new: Activity<FleetAttributes>? = nil) -> Bool {
        var all = Activity<FleetAttributes>.activities
        if let new, !all.contains(where: { $0.id == new.id }) { all.append(new) }
        let running = all.map {
            ActivityChoice.Running(
                id: $0.id, seq: $0.content.state.seq, isOver: $0.activityState == .ended || $0.activityState == .dismissed
            )
        }
        let before = choice.current
        let id = choice.choose(among: running, last: memory.string(forKey: Key.id))
        guard let id, let activity = all.first(where: { $0.id == id }) else { return false }
        if id != before { follow(activity) }
        Task { await endOthers() }
        return true
    }

    /// Shows the fleet on the Lock Screen while agents work or wait. Only an app
    /// in front may start an activity.
    ///
    /// It starts with the numbers alone. The hub adds the sealed question with its
    /// first update.
    func show(_ counts: FleetCounts, of hub: HostId) {
        let now = Date()
        guard counts.waiting + counts.working > 0, !hasFailed,
              choice.current == nil || now.timeIntervalSince(date(Key.since)) > Self.renewal,
              now.timeIntervalSince(date(Key.dismissed)) > Self.respite,
              ActivityAuthorizationInfo().areActivitiesEnabled
        else { return }
        let state = FleetContent(seq: 0, waiting: counts.waiting, working: counts.working, finished: counts.finished)
        do {
            let activity = try Activity.request(
                attributes: FleetAttributes(hub: hub),
                content: ActivityContent(state: state, staleDate: now.addingTimeInterval(Self.freshness)),
                pushType: .token
            )
            choice.started(activity.id)
            follow(activity)
            Task { await endOthers() }
        } catch {
            // The budget is used up. The next launch may try again.
            hasFailed = true
        }
    }

    /// Ends every activity, after this device was unpaired.
    func endAll() async {
        for id in Activity<FleetAttributes>.activities.map(\.id) { await Self.end(id) }
    }

    /// Asks again before each one which counts: a push may have started another
    /// meanwhile.
    private func endOthers() async {
        for id in Activity<FleetAttributes>.activities.map(\.id) {
            guard let current = choice.current else { return }
            if id != current { await Self.end(id) }
        }
    }

    /// Takes a question that has ended off the activity at once. The hub's next push
    /// does the same, but it may need seconds, and until then the buttons would seem
    /// to wait for another press.
    nonisolated static func remove(_ question: QuestionId) async {
        let keys = SealKeys.all()
        for id in Activity<FleetAttributes>.activities.map(\.id) {
            guard let activity = Activity<FleetAttributes>.activities.first(where: { $0.id == id }) else { continue }
            let shown = activity.content
            guard let (state, date) = shown.state.without(question, keys: keys) else { continue }
            await activity.update(ActivityContent(state: state, staleDate: shown.staleDate), timestamp: date)
        }
    }

    /// Called once for each activity that counts.
    private func follow(_ activity: Activity<FleetAttributes>) {
        let id = activity.id
        if memory.string(forKey: Key.id) != id {
            memory.set(id, forKey: Key.id)
            memory.set(Date().timeIntervalSince1970, forKey: Key.since)
        }
        Task {
            if let token = activity.pushToken { take(token, of: id) }
            for await token in activity.pushTokenUpdates { take(token, of: id) }
        }
        Task {
            for await state in activity.activityStateUpdates where state == .ended || state == .dismissed {
                isOver(id, dismissed: state == .dismissed)
                return
            }
        }
    }

    private func take(_ token: Data, of id: String) {
        if id == choice.current { TokenPost.hand(.activity(token)) }
    }

    private func isOver(_ id: String, dismissed: Bool) {
        guard choice.ended(id) else { return }
        if dismissed { memory.set(Date().timeIntervalSince1970, forKey: Key.dismissed) }
        TokenPost.hand(.activity(nil))
    }

    private func date(_ key: String) -> Date { Date(timeIntervalSince1970: memory.double(forKey: key)) }

    /// By identifier and away from this actor: an activity that it holds cannot be
    /// handed to ActivityKit.
    private nonisolated static func end(_ id: String) async {
        await Activity<FleetAttributes>.activities.first { $0.id == id }?.end(nil, dismissalPolicy: .immediate)
    }
}
