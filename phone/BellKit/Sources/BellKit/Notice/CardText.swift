/// The words of a question for places that draw it in parts: the Live Activity,
/// the widgets and the watch. A notice gets the same words as one text.
///
/// What an agent wrote stays plain text here too. Give it to `Text(verbatim:)`.
public struct CardText: Hashable, Sendable {
    /// What kind of question it is, and about what.
    public let title: String
    /// Who asks, and where.
    public let origin: String
    /// What is asked; empty for a question of which only the start is known.
    public let question: String
    /// The command, the plan, or the options with their explanations.
    public let body: String

    public init(_ card: Card) {
        title = NoticeText.title(card)
        origin = NoticeText.subtitle(agent: card.agent, place: card.place, hostName: card.hostName)
        question = SafeText.withoutGaps(NoticeText.questions(card).joined(separator: "\n"))
        body = SafeText.withoutGaps(card.body)
    }

    public init(_ brief: Brief) {
        title = brief.title.isEmpty ? NoticeText.coverBody : brief.title
        origin = NoticeText.subtitle(agent: brief.agent, place: brief.place, hostName: brief.hostName)
        question = ""
        body = SafeText.withoutGaps(brief.body)
    }
}

extension Offers.Note {
    /// What to do instead, for a place on the iPhone or iPad outside the app.
    public var message: String {
        switch self {
        case .terminalOnly: "端末で回答してください。"
        case .allowInApp: "許可するにはアプリを開いてください。"
        case .answerInApp: "アプリで回答してください。"
        }
    }
}
