import BellKit
import SwiftUI

/// A question in the list: what is asked, by whom, and since when.
struct QuestionRow: View {
    let item: QuestionInbox.Item

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol).foregroundStyle(tint).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: heading).font(.headline).lineLimit(2)
                if !summary.isEmpty {
                    Text(verbatim: summary).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                }
                if let mark {
                    Text(verbatim: mark).font(.footnote.weight(.semibold)).foregroundStyle(.orange)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) {
                        asker
                        Spacer(minLength: 8)
                        age
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        asker
                        age
                    }
                }
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }

    private var asker: some View {
        Text(verbatim: item.card?.asker ?? item.brief?.asker ?? "")
            .font(.footnote).foregroundStyle(.secondary).lineLimit(1)
    }

    @ViewBuilder private var age: some View {
        if let card = item.card, !isOver { AgeText(sinceMs: card.askedMs) }
    }

    private var heading: String { item.card?.heading ?? item.brief?.heading ?? Strings.unknownQuestion }

    private var summary: String {
        if case let .ended(reason) = item.standing { return reason.words(about: item.card) }
        guard let card = item.card else { return item.brief?.body ?? "" }
        let text = card.kind == .choice ? card.parts.first?.text ?? card.body : card.body
        return SafeText.withoutGaps(text.isEmpty ? card.parts.first?.text ?? "" : text)
    }

    private var isOver: Bool { if case .ended = item.standing { true } else { false } }

    /// Why a press may not be possible, or needs more than one.
    private var mark: String? {
        switch item.standing {
        case .hostUnreachable: Strings.hostUnreachable
        case .sending: Strings.sendingMark
        case .undecided: Strings.undecidedMark
        case .incomplete, .ended: nil
        case .open:
            if item.card?.isHostNotice == true {
                nil
            } else if item.card?.isAnswerable == false {
                Strings.answerAtTerminal
            } else if item.card?.isGrave == true {
                Strings.needsPerson
            } else {
                nil
            }
        }
    }

    private var symbol: String {
        switch item.standing {
        case .ended(.answered), .ended(.answeredAtTerminal): return "checkmark.circle"
        case .ended: return "minus.circle"
        case .hostUnreachable: return "wifi.slash"
        case .sending: return "paperplane"
        case .undecided: return "questionmark.circle"
        case .open, .incomplete: break
        }
        return switch item.card?.kind {
        case .approval: item.card?.isGrave == true ? "exclamationmark.shield.fill" : "hand.raised.fill"
        case .plan: "list.bullet.clipboard.fill"
        case .text: item.card?.isHostNotice == true ? "exclamationmark.triangle.fill" : "text.bubble.fill"
        case .choice, nil: "questionmark.bubble.fill"
        }
    }

    private var tint: Color {
        switch item.standing {
        case .open, .incomplete: .orange
        default: .secondary
        }
    }
}

/// An agent of a host, with or without a question.
struct AgentRow: View {
    let agent: Agent

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol).foregroundStyle(tint).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: agent.place.isEmpty ? agent.name : "\(agent.name) · \(agent.place)").lineLimit(1)
                HStack(spacing: 8) {
                    Text(verbatim: agent.waitsAtTerminal ? Strings.answerAtTerminal : Strings.state(agent.state))
                        .foregroundStyle(agent.waitsAtTerminal ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                    AgeText(sinceMs: agent.sinceMs)
                }
                .font(.footnote)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var symbol: String {
        switch agent.state {
        case .waiting: "exclamationmark.circle.fill"
        case .finished: "checkmark.circle.fill"
        case .working: "ellipsis.circle.fill"
        case .idle, .unknown: "circle"
        }
    }

    private var tint: Color {
        switch agent.state {
        case .waiting: .orange
        case .finished: .green
        case .working: .blue
        case .idle, .unknown: .secondary
        }
    }
}

struct HostHeader: View {
    let host: FleetHost

    var body: some View {
        HStack(spacing: 8) {
            Text(verbatim: host.name)
            if !host.reachable {
                Label(Strings.hostUnreachable, systemImage: "wifi.slash").foregroundStyle(.orange)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// How long ago something was, by the hub's clock. It stays true while the screen
/// is open.
struct AgeText: View {
    let sinceMs: UInt64
    @Environment(AppState.self) private var state

    var body: some View {
        TimelineView(.everyMinute) { _ in
            let nowMs = state.hubNowMs
            Text(verbatim: Age.words(nowMs > sinceMs ? nowMs - sinceMs : 0))
                .font(.footnote).foregroundStyle(.secondary).fixedSize()
        }
    }
}
