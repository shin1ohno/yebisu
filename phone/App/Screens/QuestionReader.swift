import BellKit
import Observation

/// Fetches what the page of one question needs beyond the list: the card, when the
/// list has only the start of it, and the complete text behind the card.
@MainActor
@Observable
final class QuestionReader {
    /// Where the complete text stands.
    enum Whole: Equatable {
        case waiting
        case loading
        case ready(Evidence)
        case failed(String)
    }

    private(set) var lookup = QuestionPage.Lookup.none
    private(set) var whole = Whole.waiting
    /// What the page draws: the complete text, and until it is there the card's.
    private(set) var text: ShownText?
    /// Counts the texts, so that a page knows a new one from the one before.
    private(set) var textNumber = 0
    /// Whether the end of `text` has been on the screen.
    private(set) var hasSeenEnd = false
    private var digest: CardDigest?
    /// Counts the attempts. A page that asks again cancels the attempt before, which
    /// may end later than the new one.
    private var attempt = 0

    /// The complete text, once the person has seen all of it.
    func seen(for card: Card) -> Evidence? {
        guard case let .ready(evidence) = whole, hasSeenEnd, card.digest == digest else { return nil }
        return evidence
    }

    /// The end of the text with this number came on the screen.
    func didSeeEnd(ofText number: Int) {
        if number == textNumber { hasSeenEnd = true }
    }

    /// Loads what is missing for the question. Call it again when the hub can be
    /// reached again, or when the card has changed.
    func load(_ question: QuestionId, card listed: Card?, isOver: Bool, from state: AppState) async {
        var card = listed
        if card == nil, !isOver { card = await find(question, state) }
        guard let card else { return }
        if digest != card.digest {
            digest = card.digest
            attempt += 1
            whole = .waiting
            show(ShownText(card.body))
        }
        if case .ready = whole { return }
        if let evidence = card.wholeText {
            whole = .ready(evidence)
        } else if !isOver {
            await loadWhole(of: card, state)
        }
    }

    private func find(_ question: QuestionId, _ state: AppState) async -> Card? {
        if case let .found(card) = lookup { return card }
        do {
            let card = try await state.call(HubAPI.card(question))
            lookup = .found(card)
            return card
        } catch let refusal as HubRefusal where refusal.word == "not_found" {
            lookup = .over
        } catch {
            if !Task.isCancelled { lookup = .failed }
        }
        return nil
    }

    private func loadWhole(of card: Card, _ state: AppState) async {
        attempt += 1
        let number = attempt
        whole = .loading
        do {
            let evidence = try await state.call(HubAPI.evidence(for: card))
            // Half a megabyte takes a moment to read into lines.
            let shown = await Task.detached(priority: .userInitiated) { ShownText(evidence.text) }.value
            guard number == attempt else { return }
            whole = .ready(evidence)
            show(shown)
        } catch {
            guard number == attempt else { return }
            // The page has gone; that is no failure.
            whole = Task.isCancelled ? .waiting : .failed(Strings.problem(error))
        }
    }

    private func show(_ shown: ShownText) {
        text = shown
        textNumber += 1
        hasSeenEnd = false
    }
}
