/// Which question the watch app opens without a tap: the only one that waits. That
/// saves a tap between raising the wrist and the answer.
///
/// Whoever goes back wants the list, so a question that was left stays closed until
/// the app comes to the front again.
public struct WatchOpening: Sendable {
    /// After a page has appeared its buttons take no press for this long. It may have
    /// opened by itself, under a finger that was on its way to something else.
    public static let settling: Duration = .seconds(1)

    private var left: Set<QuestionId> = []

    public init() {}

    /// The app came to the front.
    public mutating func appeared() { left = [] }

    /// The page of this question was closed, by the person or after an answer.
    public mutating func closed(_ question: QuestionId) { left.insert(question) }

    /// The card to open now. The caller asks only while the list is on the screen and
    /// nothing else is going on.
    public func only(in questions: WatchQuestions) -> Card? {
        guard questions.more == 0, questions.entries.count == 1, let card = questions.entries.first?.card,
              !left.contains(card.question)
        else { return nil }
        return card
    }
}

extension Offers {
    /// What the watch draws, from top to bottom. It cannot open the iPhone's app, so
    /// `open` is no button there. Where that would put a choice that allows
    /// something first, a way back stands before it.
    public enum WristButton: Hashable, Sendable {
        case back
        case choice(CardChoice)
    }

    public var wristButtons: [WristButton] {
        let choices = buttons.compactMap { if case let .choice(choice) = $0 { WristButton.choice(choice) } else { nil } }
        if case let .choice(first) = choices.first, first.effect.allows { return [.back] + choices }
        return choices
    }
}
