import BellKit
import SwiftUI
import WidgetKit

struct WaitingView: View {
    let picture: WaitingEntry.Picture
    @Environment(\.widgetFamily) private var family

    var body: some View {
        switch picture {
        case let .known(summary):
            switch family {
            case .accessoryCircular: WaitingCircle(count: summary.waiting)
            case .accessoryRectangular: WaitingLines(summary: summary)
            case .accessoryInline: Label(Self.line(summary.waiting), systemImage: "bell")
            case .systemMedium:
                HStack(alignment: .top, spacing: 14) {
                    WaitingNumber(summary: summary).frame(width: 92, alignment: .leading)
                    WaitingList(summary: summary)
                }
            default: WaitingNumber(summary: summary)
            }
        case .notPaired: message(Strings.notPaired)
        case .locked: message(Strings.locked)
        }
    }

    static func line(_ waiting: Int) -> String { waiting > 0 ? Strings.waiting(waiting) : Strings.quiet }

    @ViewBuilder
    private func message(_ text: String) -> some View {
        switch family {
        case .accessoryCircular: Image(systemName: "bell.slash").accessibilityLabel(text)
        case .accessoryInline: Text(text)
        default: Text(text).font(.caption).foregroundStyle(.secondary)
        }
    }
}

private struct WaitingCircle: View {
    let count: Int

    var body: some View {
        ZStack {
            AccessoryWidgetBackground()
            VStack(spacing: 0) {
                Image(systemName: count > 0 ? "bell.fill" : "bell").font(.caption2)
                Text(verbatim: "\(count)").font(.title2.weight(.bold)).monospacedDigit().widgetAccentable()
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(WaitingView.line(count))
    }
}

/// The Lock Screen's wide place. The number is for everybody; what is asked is
/// hidden when the owner wants that on a locked phone.
private struct WaitingLines: View {
    let summary: WaitingSummary

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(WaitingView.line(summary.waiting)).font(.headline).widgetAccentable()
            if let first = summary.rows.first {
                Text(verbatim: first.title).font(.caption).lineLimit(1).privacySensitive()
                Text(verbatim: first.origin).font(.caption2).foregroundStyle(.secondary).lineLimit(1).privacySensitive()
            } else if let heard = summary.heard {
                Strings.age(heard).font(.caption2).foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct WaitingNumber: View {
    let summary: WaitingSummary

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Image(systemName: summary.waiting > 0 ? "bell.fill" : "bell")
                .foregroundStyle(summary.waiting > 0 ? Color.orange : Color.secondary)
            Text(verbatim: "\(summary.waiting)").font(.system(size: 40, weight: .bold, design: .rounded)).monospacedDigit()
            Text(Strings.unit).font(.caption)
            Spacer(minLength: 0)
            // A hub that is dead looks like one with nothing to say. The age shows it.
            if let heard = summary.heard {
                Strings.age(heard).font(.caption2).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.7)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

private struct WaitingList: View {
    let summary: WaitingSummary

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if summary.waiting == 0 { Text(Strings.nobodyWaits).font(.caption).foregroundStyle(.secondary) }
            ForEach(summary.rows.prefix(3)) { row in
                if let url = AppLink.question(row.id).url { Link(destination: url) { WaitingRow(row: row) } }
            }
            if summary.waiting > 3 {
                Text(verbatim: Strings.more(summary.waiting - 3)).font(.caption2).foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct WaitingRow: View {
    let row: WaitingSummary.Row

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: row.title).font(.caption.weight(.medium)).lineLimit(1)
            Text(verbatim: row.hostUnreachable ? "\(row.origin) · \(Strings.hostUnreachable)" : row.origin)
                .font(.caption2).foregroundStyle(.secondary).lineLimit(1)
        }
        .privacySensitive()
    }
}
