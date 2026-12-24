/// What a person chose or wrote, before it is signed.
public struct AnswerContent: Hashable, Sendable {
    public let answers: [PartAnswer]
    public let reply: String?

    public init(answers: [PartAnswer] = [], reply: String? = nil) {
        self.answers = answers
        self.reply = reply
    }

    /// The least level this answer must prove for `card`. Throws when the card
    /// does not offer it. These are the rules of the host's `Answer::fits`.
    public func need(for card: Card) throws(Misfit) -> TrustLevel {
        if reply != nil {
            guard answers.isEmpty, let need = card.reply.level else { throw .notOffered }
            return need
        }
        guard !card.parts.isEmpty, answers.count == card.parts.count else { throw .notOffered }
        var need = TrustLevel.locked
        for (answer, part) in zip(answers, card.parts) {
            need = max(need, try Self.need(of: answer, to: part, in: card))
        }
        return need
    }

    private static func need(of answer: PartAnswer, to part: CardPart, in card: Card) throws(Misfit) -> TrustLevel {
        let count = answer.choices.count + (answer.text == nil ? 0 : 1)
        guard count == 1 || (count > 1 && part.multi) else { throw .notOffered }
        guard Set(answer.choices).count == answer.choices.count else { throw .notOffered }
        var need = TrustLevel.locked
        for id in answer.choices {
            guard let choice = part.choices.first(where: { $0.id == id }) else { throw .notOffered }
            need = max(need, choice.need)
        }
        if answer.text != nil {
            guard part.custom else { throw .notOffered }
            // A person's own words can ask for anything, like a reply.
            need = max(need, card.reply.level ?? .unlocked, .unlocked)
        }
        return need
    }
}
