import Foundation

/// What a notice carries, so that a press on it can be answered without asking
/// anybody: the card itself, whose digest is checked again when it is read back.
public struct NoticeTicket: Hashable, Sendable {
    public let push: PushId?
    public let question: QuestionId?
    /// Present only when the card can be answered from the notice.
    public let card: Card?

    private enum Key {
        static let push = "bell_push"
        static let question = "bell_question"
        static let card = "bell_card"
    }

    /// Reads the `userInfo` of a notice the extension wrote, or of a push it
    /// never got to.
    public init(userInfo: [AnyHashable: Any]) {
        push = ((userInfo[Key.push] ?? userInfo["push"]) as? String).flatMap { try? PushId(hex: $0) }
        let question = (userInfo[Key.question] as? String).flatMap { try? QuestionId(hex: $0) }
        let card = (userInfo[Key.card] as? String).flatMap { json in
            try? BoundedJSON.decode(Card.self, from: Data(json.utf8))
        }
        self.question = question
        self.card = card.flatMap { $0.question == question ? $0 : nil }
    }

    static func userInfo(push: PushId?, question: QuestionId? = nil, card: Card? = nil) -> [String: String] {
        var info: [String: String] = [:]
        info[Key.push] = push?.hex
        info[Key.question] = question?.hex
        if let card, let json = try? BoundedJSON.encode(card) {
            info[Key.card] = String(decoding: json, as: UTF8.self)
        }
        return info
    }
}

/// What a press on a notice means.
public enum NoticePress: Hashable, Sendable {
    /// Sign `content` for `card` with this gate, then send it.
    case answer(AnswerContent, card: Card, gate: Gate)
    /// Show this question in the app.
    case open(QuestionId?)
    /// The person cleared the notice.
    case cleared
    /// The words cannot be sent. Nothing left the device.
    case unsendable(ReplyText.Problem)

    /// The identifiers iOS uses for a tap on the notice itself and for clearing
    /// it (`UNNotificationDefaultActionIdentifier`, `...Dismiss...`).
    public static let tapIdentifier = "com.apple.UNNotificationDefaultActionIdentifier"
    public static let clearIdentifier = "com.apple.UNNotificationDismissActionIdentifier"

    /// Reads a press. `category` and `action` are the identifiers iOS reports.
    ///
    /// An action counts only when the notice's category has it and that category
    /// is the one this card gets. Everything unexpected opens the app, which
    /// asks the hub what is really open.
    public static func read(
        action identifier: String, category: String, ticket: NoticeTicket, text: String? = nil
    ) -> Self {
        if identifier == clearIdentifier { return .cleared }
        guard let action = NoticeAction(rawValue: identifier), action != .open,
              let category = NoticeCategory(rawValue: category), category.actions.contains(action),
              let card = ticket.card, NoticeCategory.of(card) == category
        else { return .open(ticket.question) }
        let gate = category.gate(for: action)
        let content: AnswerContent?
        switch action {
        case .reply:
            switch ReplyText.prepare(text ?? "") {
            case let .success(words): content = card.answer(inWords: words)
            case let .failure(problem): return .unsendable(problem)
            }
        case .allow: content = Permission(card).flatMap { card.answer(picking: $0.allow.id) }
        case .deny: content = (card.onlyDeny ?? Permission(card)?.deny).flatMap { card.answer(picking: $0.id) }
        default:
            let choices = card.quickPicks ?? []
            content = action.pick.flatMap { choices.indices.contains($0) ? card.answer(picking: choices[$0].id) : nil }
        }
        guard let content else { return .open(ticket.question) }
        return .answer(content, card: card, gate: gate)
    }
}
