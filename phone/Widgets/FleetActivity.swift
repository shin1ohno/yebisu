import ActivityKit
import BellKit
import SwiftUI
import WidgetKit

/// The Live Activity: every host's agents in numbers, and the question that has
/// waited longest. It is an overview. A question arrives as a notice, and an
/// activity that is late or gone costs nothing.
struct FleetActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: FleetAttributes.self) { context in
            let fleet = FleetView.now(context)
            FleetBanner(fleet: fleet).widgetURL(fleet.link)
        } dynamicIsland: { context in
            let fleet = FleetView.now(context)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    Count(fleet.counts.waiting, of: .waiting).padding(.leading, 4)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Count(fleet.counts.working, of: .working).padding(.trailing, 4)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    FleetSubject(fleet: fleet, place: .island)
                }
            } compactLeading: {
                Count(fleet.counts.waiting, of: .waiting)
            } compactTrailing: {
                Count(fleet.counts.working, of: .working)
            } minimal: {
                Count(minimal: fleet.counts)
            }
            .widgetURL(fleet.link)
            .keylineTint(fleet.counts.waiting > 0 ? AgentGroup.waiting.color : nil)
        }
        // The watch's Smart Stack and CarPlay.
        .supplementalActivityFamilies([.small])
    }
}

extension FleetView {
    /// What to draw now. It also works in the process that draws on a locked phone,
    /// which can read the files of the App Group but not the keychain.
    static func now(_ context: ActivityViewContext<FleetAttributes>) -> Self {
        let stores = try? AppGroup.stores()
        let paired = try? stores?.hub.load()
        let clock = paired.flatMap { stores?.hub.clock(for: $0.device) }
        return .of(
            context.state, keys: SealKeys.all(), isStale: context.isStale,
            hubNowMs: clock?.hubMs(atDevice: Pace.system.wallMs()),
            ended: { question in
                if case .ended = stores?.ledger.standing(of: question) { true } else { false }
            }
        )
    }

    /// The page that a tap opens.
    var link: URL? {
        if case let .card(card) = subject { AppLink.question(card.question).url } else { AppLink.questions.url }
    }
}

/// The activity on the Lock Screen, and in the small size on the watch.
private struct FleetBanner: View {
    let fleet: FleetView
    @Environment(\.activityFamily) private var family

    var body: some View {
        switch family {
        case .small: FleetGlance(fleet: fleet)
        default: FleetSubject(fleet: fleet, place: .lockScreen).padding(14)
        }
    }
}

/// The watch's Smart Stack: who waits, and for what. No buttons: CarPlay shows the
/// same picture, there is no room for the whole text, and a tap opens the watch
/// app, which has both.
private struct FleetGlance: View {
    let fleet: FleetView
    @Environment(\.redactionReasons) private var redactions

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            FleetCountsLine(fleet: fleet)
            if let text, !redactions.contains(.privacy) {
                Text(verbatim: text.title).font(.headline).lineLimit(1).privacySensitive()
                Text(verbatim: text.origin).font(.caption2).foregroundStyle(.secondary).lineLimit(1).privacySensitive()
            } else {
                Text(fleet.counts.waiting > 0 ? Strings.openForMore : Strings.nobodyWaits).font(.caption).lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(8)
    }

    private var text: CardText? {
        switch fleet.subject {
        case let .card(card): CardText(card)
        case let .brief(brief): CardText(brief)
        case .numbers: nil
        }
    }
}
