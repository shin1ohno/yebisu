import BellKit
import SwiftUI
import WidgetKit

/// How many questions wait, on the Home Screen and the Lock Screen.
struct WaitingWidget: Widget {
    /// Widgets that somebody has placed are found by this name.
    private static let kind = "com.shin1ohno.yebisu.phone.waiting"

    var body: some WidgetConfiguration {
        StaticConfiguration(kind: Self.kind, provider: WaitingProvider()) { entry in
            WaitingView(picture: entry.picture)
                .containerBackground(.fill.tertiary, for: .widget)
                .widgetURL(AppLink.questions.url)
        }
        .configurationDisplayName(Strings.widgetName)
        .description(Strings.widgetDescription)
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryCircular, .accessoryRectangular, .accessoryInline])
    }
}

struct WaitingEntry: TimelineEntry {
    enum Picture {
        case known(WaitingSummary)
        case notPaired
        /// Nothing can be read before the first unlock after a restart.
        case locked
    }

    let date: Date
    let picture: Picture
}

/// Draws what this device knows. The notification extension and the app ask for a
/// new picture whenever that changes. Only when the hub has been silent for a while
/// does the widget ask it, because the push that ended a question may be lost.
struct WaitingProvider: TimelineProvider {
    /// iOS allows a widget a few dozen pictures a day, and most of them belong to
    /// the pushes.
    private static let interval: TimeInterval = 60 * 60

    func placeholder(in context: Context) -> WaitingEntry { Self.sample }

    func getSnapshot(in context: Context, completion: @escaping @Sendable (WaitingEntry) -> Void) {
        guard !context.isPreview else { return completion(Self.sample) }
        Task { completion(await Self.entries(asking: false)[0]) }
    }

    func getTimeline(in context: Context, completion: @escaping @Sendable (Timeline<WaitingEntry>) -> Void) {
        Task {
            let entries = await Self.entries(asking: true)
            completion(Timeline(entries: entries, policy: .after(Date(timeIntervalSinceNow: Self.interval))))
        }
    }

    private static var sample: WaitingEntry {
        WaitingEntry(date: Date(), picture: .known(.sample(nowMs: Pace.system.wallMs())))
    }

    private static func entries(asking: Bool) async -> [WaitingEntry] {
        let nowMs = Pace.system.wallMs()
        guard let stores = try? AppGroup.stores() else { return [WaitingEntry(date: Date(), picture: .locked)] }
        let hub: PairedHub
        do {
            guard let paired = try stores.hub.load() else { return [WaitingEntry(date: Date(), picture: .notPaired)] }
            hub = paired
        } catch {
            return [WaitingEntry(date: Date(), picture: .locked)]
        }
        var inbox = stores.questions.current(keys: SealKeys.all())
        var clock = stores.hub.clock(for: hub.device)
        let last = stores.questions.lastPush()
        if asking, WaitingSummary.isOutdated(inbox, lastPush: last, clock: clock, nowMs: nowMs),
           let news = await ExtensionHub.look(stores, within: .seconds(8)) {
            inbox.take(news.state, askedAt: inbox.ask())
            clock = news.clock ?? clock
        }
        return WaitingSummary.timeline(inbox, lastPush: last, clock: clock, nowMs: Pace.system.wallMs())
            .map { WaitingEntry(date: $0.date, picture: .known($0.summary)) }
    }
}
