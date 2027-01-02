import BellKit
import SwiftUI

/// Agents by what they do, with one color and one symbol everywhere.
enum AgentGroup {
    case waiting, working, finished

    var color: Color {
        switch self {
        case .waiting: .orange
        case .working: .green
        case .finished: .secondary
        }
    }

    var symbol: String {
        switch self {
        case .waiting: "bell.fill"
        case .working: "gearshape.fill"
        case .finished: "checkmark"
        }
    }

    func label(_ count: Int) -> String {
        switch self {
        case .waiting: Strings.waiting(count)
        case .working: Strings.working(count)
        case .finished: Strings.finished(count)
        }
    }
}

/// A symbol and a number. A group with nobody in it steps back.
struct Count: View {
    private let count: Int
    private let group: AgentGroup

    init(_ count: Int, of group: AgentGroup) {
        self.count = count
        self.group = group
    }

    /// For the place with room for one of them.
    init(minimal counts: FleetCounts) {
        self = counts.waiting > 0 ? Self(counts.waiting, of: .waiting) : Self(counts.working, of: .working)
    }

    var body: some View {
        HStack(spacing: 3) {
            Image(systemName: group.symbol).font(.caption2)
            Text(verbatim: "\(count)").font(.caption.weight(.semibold)).monospacedDigit()
        }
        .foregroundStyle(count > 0 ? group.color : Color.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(group.label(count))
    }
}

/// All numbers in words, or that they are out of date.
struct FleetCountsLine: View {
    let fleet: FleetView

    var body: some View {
        HStack(spacing: 10) {
            word(fleet.counts.waiting, .waiting)
            word(fleet.counts.working, .working)
            if !fleet.isStale { word(fleet.counts.finished, .finished) }
            Spacer(minLength: 0)
            if fleet.isStale {
                Label(Strings.stale, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.yellow)
            }
        }
        .font(.caption.weight(.semibold))
        .lineLimit(1)
        .minimumScaleFactor(0.7)
    }

    private func word(_ count: Int, _ group: AgentGroup) -> some View {
        Text(verbatim: group.label(count)).monospacedDigit().foregroundStyle(count > 0 ? group.color : Color.secondary)
    }
}

/// The hosts, when nobody asks for anything.
struct FleetHosts: View {
    let detail: FleetDetail
    /// Rows there is room for.
    private static let most = 3

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(Array(detail.hosts.prefix(Self.most).enumerated()), id: \.offset) { _, host in
                HStack(spacing: 8) {
                    if host.reachable {
                        Text(verbatim: host.name).lineLimit(1)
                        Spacer(minLength: 4)
                        Count(host.waiting, of: .waiting)
                        Count(host.working, of: .working)
                    } else {
                        Text(verbatim: Strings.unreachable(host.name)).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                .privacySensitive()
            }
            if more > 0 { Text(verbatim: Strings.moreHosts(more)).foregroundStyle(.secondary) }
        }
        .font(.caption)
    }

    private var more: Int { detail.moreHosts + max(0, detail.hosts.count - Self.most) }
}
