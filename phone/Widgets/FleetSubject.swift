// `Button(intent:)` exists only where both are imported.
import AppIntents
import BellKit
import SwiftUI

/// The question that has waited longest with its buttons, or the numbers and hosts
/// when there is none.
struct FleetSubject: View {
    /// Where the activity is drawn at length. iOS cuts whatever is higher than 160
    /// points, margins included.
    enum Place {
        case lockScreen
        /// Below the camera. The numbers stand beside the camera already.
        case island

        /// A question gets exactly this, so that it can be measured whether all of it
        /// fits.
        var height: CGFloat { self == .lockScreen ? 132 : 96 }
        var cutLines: Int { self == .lockScreen ? 3 : 1 }
    }

    let fleet: FleetView
    let since: ActivitySight.Since?
    let place: Place
    @Environment(\.redactionReasons) private var redactions

    var body: some View {
        // iOS hides private text on a locked phone when the owner wants that. Buttons
        // without their question must not stay behind.
        if redactions.contains(.privacy) {
            numbers
        } else {
            switch fleet.subject {
            case let .card(card): FleetQuestion(text: CardText(card), card: card, fleet: fleet, since: since, place: place)
            case let .brief(brief): FleetQuestion(text: CardText(brief), card: nil, fleet: fleet, since: nil, place: place)
            case .numbers: numbers
            }
        }
    }

    private var numbers: some View {
        VStack(alignment: .leading, spacing: 6) {
            if place == .lockScreen { FleetCountsLine(fleet: fleet) }
            if fleet.counts.waiting == 0, let detail = fleet.detail, !detail.hosts.isEmpty {
                FleetHosts(detail: detail)
            } else {
                Text(fleet.counts.waiting > 0 ? Strings.openForMore : Strings.nobodyWaits)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A question. Buttons that pick or allow are there only beside its whole text: an
/// activity cannot be scrolled, and an answer covers everything the card says.
private struct FleetQuestion: View {
    let text: CardText
    /// `nil` when only the start of the question is known.
    let card: Card?
    let fleet: FleetView
    let since: ActivitySight.Since?
    let place: FleetSubject.Place

    var body: some View {
        // The first one that fits. A text that stands here in full has no line limit,
        // so one that is too long makes its version too high.
        ViewThatFits(in: .vertical) {
            if let card { whole(card) }
            cut
        }
        .frame(height: place.height, alignment: .top)
        .privacySensitive()
    }

    private func whole(_ card: Card) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            head
            Text(verbatim: text.title).font(.subheadline.weight(.semibold))
            if !text.question.isEmpty { Text(verbatim: text.question).font(.caption) }
            if !text.body.isEmpty { Text(verbatim: text.body).font(.footnote.monospaced()) }
            if let note = fleet.note { Text(note.message).font(.caption2).foregroundStyle(.secondary) }
            AnswerButtons(buttons: fleet.buttons, card: card, since: since)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var cut: some View {
        VStack(alignment: .leading, spacing: 3) {
            head.lineLimit(1)
            Text(verbatim: text.title).font(.subheadline.weight(.semibold)).lineLimit(1)
            Text(verbatim: [text.question, text.body].filter { !$0.isEmpty }.joined(separator: "\n"))
                .font(.footnote)
                .lineLimit(place.cutLines)
            AnswerButtons(buttons: fleet.buttonsBesideCutText + [.open], card: card, since: since)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var head: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: text.origin).foregroundStyle(.secondary)
            Spacer(minLength: 0)
            if fleet.isStale {
                Text(Strings.stale).foregroundStyle(.yellow)
            } else if place == .lockScreen {
                Count(fleet.counts.waiting, of: .waiting)
                Count(fleet.counts.working, of: .working)
            }
        }
        .font(.caption2)
    }
}

/// Answers that need no app. iOS asks for Face ID or the code first when the phone
/// is locked, and runs them in the app without opening it (`AnswerIntent`).
private struct AnswerButtons: View {
    let buttons: [Offers.Button]
    let card: Card?
    let since: ActivitySight.Since?

    var body: some View {
        if !buttons.isEmpty {
            // Side by side when every label fits on one line; else below each other,
            // where a long label may take more lines. None is ever cut: two options
            // may differ only in their last word.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { all.lineLimit(1) }
                VStack(spacing: 4) { all }
            }
            .controlSize(.small)
        }
    }

    private var all: some View {
        ForEach(Array(buttons.enumerated()), id: \.offset) { _, button in
            switch button {
            case let .choice(choice):
                if let card, let since, let intent = AnswerIntent(choice, for: card, since: since) {
                    Button(intent: intent) { label(choice.label) }
                        .buttonStyle(.borderedProminent)
                        .tint(choice.effect.allows ? Color.orange : Color.gray)
                }
            case .open:
                if let url = page.url {
                    Link(destination: url) { label(Strings.open) }.foregroundStyle(.orange)
                }
            // An activity has no place for words.
            case .reply: EmptyView()
            }
        }
    }

    private var page: AppLink { card.map { .question($0.question) } ?? .questions }

    private func label(_ text: String) -> some View {
        Text(verbatim: text).font(.subheadline.weight(.semibold)).frame(maxWidth: .infinity)
    }
}
