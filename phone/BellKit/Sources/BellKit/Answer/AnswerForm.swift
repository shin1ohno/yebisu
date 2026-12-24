/// What a person has filled in so far, for a card with several parts, several
/// picks or words of their own. The app and the watch app show it.
public struct AnswerForm: Hashable, Sendable {
    public enum Problem: Error, Hashable, Sendable {
        /// This part has no answer yet.
        case unanswered(part: Int)
        /// The text of this part, or the reply when `nil`, cannot be sent.
        case text(part: Int?, ReplyText.Problem)
    }

    public let card: Card
    private var picked: [Set<String>]
    private var texts: [String]
    /// Free text for the question as a whole. It takes the place of the parts.
    public var reply = ""

    public init(card: Card) {
        self.card = card
        picked = Array(repeating: [], count: card.parts.count)
        texts = Array(repeating: "", count: card.parts.count)
    }

    public func isPicked(_ choice: CardChoice.ID, in part: Int) -> Bool {
        picked.indices.contains(part) && picked[part].contains(choice)
    }

    public func text(of part: Int) -> String {
        texts.indices.contains(part) ? texts[part] : ""
    }

    /// Picks a choice, or takes it back. Where only one answer counts, it
    /// replaces the other ones, the person's own words included.
    public mutating func toggle(_ choice: CardChoice.ID, in part: Int) {
        guard card.parts.indices.contains(part), card.parts[part].choices.contains(where: { $0.id == choice })
        else { return }
        if picked[part].contains(choice) {
            picked[part].remove(choice)
        } else if card.parts[part].multi {
            picked[part].insert(choice)
        } else {
            picked[part] = [choice]
            texts[part] = ""
        }
    }

    public mutating func write(_ text: String, in part: Int) {
        guard card.parts.indices.contains(part), card.parts[part].custom else { return }
        texts[part] = text
        if !card.parts[part].multi, !text.isEmpty { picked[part] = [] }
    }

    /// The answer as it stands, with the choices in the card's order.
    public var content: Result<AnswerContent, Problem> {
        if card.reply != .none, !reply.isEmpty {
            return ReplyText.prepare(reply).map { AnswerContent(reply: $0) }.mapError { .text(part: nil, $0) }
        }
        var answers: [PartAnswer] = []
        for (index, part) in card.parts.enumerated() {
            var answer = PartAnswer(choices: part.choices.map(\.id).filter(picked[index].contains))
            if !texts[index].isEmpty {
                switch ReplyText.prepare(texts[index]) {
                case let .success(text): answer.text = text
                // Blank text beside a pick is no answer and no mistake.
                case .failure(.empty) where !answer.choices.isEmpty: break
                case let .failure(problem): return .failure(.text(part: index, problem))
                }
            }
            guard !answer.choices.isEmpty || answer.text != nil else { return .failure(.unanswered(part: index)) }
            answers.append(answer)
        }
        guard !answers.isEmpty else { return .failure(.unanswered(part: 0)) }
        return .success(AnswerContent(answers: answers))
    }
}
