/// What can be pressed for a card in one place.
///
/// Three rules hold everywhere: the first button never lets an agent do
/// something, because a double tap on the watch runs it; a choice that needs
/// presence is offered only by the app; and a lasting permission is never
/// offered outside the app.
public struct Offers: Hashable, Sendable {
    public enum Button: Hashable, Sendable {
        case choice(CardChoice)
        /// Free text that answers the question.
        case reply(need: TrustLevel)
        /// Opens the app, where more is possible.
        case open

        /// Whether it lets the agent do something.
        public var allows: Bool {
            if case let .choice(choice) = self { choice.effect.allows } else { false }
        }
    }

    /// Why less can be pressed than the card asks for.
    public enum Note: Hashable, Sendable {
        /// Only the terminal can answer this question.
        case terminalOnly
        /// Allowing this needs the app.
        case allowInApp
        /// The app can answer it, this place cannot.
        case answerInApp
    }

    public let buttons: [Button]
    /// The answer needs an `AnswerForm`: several parts, or several picks.
    public let form: Bool
    public let note: Note?

    public static func of(_ card: Card, on surface: Surface) -> Self {
        guard card.isAnswerable else { return Self(buttons: [.open], form: false, note: .terminalOnly) }
        switch surface {
        case .notice, .activity: return quick(card, reply: surface == .notice, most: surface == .notice ? 4 : 3)
        case .watchApp: return full(card, most: .unlocked, open: true)
        case .app: return full(card, most: .presence, open: false)
        }
    }

    /// One press and done, for places without room for a form.
    private static func quick(_ card: Card, reply: Bool, most: Int) -> Self {
        let words: [Button] = reply ? card.replyNeed.flatMap { $0 <= .unlocked ? [.reply(need: $0)] : nil } ?? [] : []
        let open = Self(buttons: [.open], form: false, note: .answerInApp)
        switch card.kind {
        case .approval, .plan:
            guard let permission = Permission(card), permission.deny.need == .locked else { return open }
            guard permission.allow.need <= .unlocked else {
                return Self(buttons: words + [.open, .choice(permission.deny)], form: false, note: .allowInApp)
            }
            let first: [Button] = reply ? (words.isEmpty ? [.open] : words) : []
            let both: [Button] = reply
                ? [.choice(permission.allow), .choice(permission.deny)]
                : [.choice(permission.deny), .choice(permission.allow)]
            return Self(buttons: first + both, form: false, note: nil)
        case .choice:
            guard let picks = card.quickPicks, picks.count <= most else { return open }
            let first: [Button] = reply ? (words.isEmpty ? [.open] : words) : []
            return Self(buttons: first + picks.map(Button.choice), form: false, note: nil)
        case .text:
            return words.isEmpty ? open : Self(buttons: words, form: false, note: nil)
        }
    }

    private static func full(_ card: Card, most: TrustLevel, open: Bool) -> Self {
        let choices = card.choices.filter { $0.need <= most && (most == .presence || $0.effect != .allowMore) }
        let safe = choices.filter { !$0.effect.allows }.map(Button.choice)
        let once = choices.filter { $0.effect == .allow }.map(Button.choice)
        let lasting = choices.filter { $0.effect == .allowMore }.map(Button.choice)
        let words: [Button] = card.replyNeed.flatMap { $0 <= most ? [.reply(need: $0)] : nil } ?? []
        var buttons = safe + once + lasting + words
        let hidden = card.choices.count > choices.count
        if hidden && open { buttons.append(.open) }
        // A card that offers nothing but permissions still starts with a way out.
        if buttons.first?.allows ?? true { buttons.insert(.open, at: 0) }
        let allowsElsewhere = card.choices.contains { $0.effect.allows && $0.need > most }
        return Self(
            buttons: buttons,
            form: card.parts.count > 1 || card.parts.contains(where: \.multi),
            note: hidden ? (allowsElsewhere ? .allowInApp : .answerInApp) : nil
        )
    }
}

/// The one choice that allows and the one that denies.
struct Permission {
    let allow: CardChoice
    let deny: CardChoice

    /// `nil` unless the card has exactly one of each, so that "allow" and
    /// "deny" can only mean those. A lasting permission beside them stays out.
    init?(_ card: Card) {
        guard card.parts.count == 1, !card.parts[0].multi else { return nil }
        let choices = card.parts[0].choices
        let allowing = choices.filter { $0.effect == .allow }
        let denying = choices.filter { $0.effect == .deny }
        guard allowing.count == 1, denying.count == 1, !choices.contains(where: { $0.effect == .pick }) else { return nil }
        allow = allowing[0]
        deny = denying[0]
    }
}

extension Card {
    /// Whether any device could answer it. Otherwise only a terminal can.
    public var isAnswerable: Bool {
        reply != .none || parts.contains { $0.custom || !$0.choices.isEmpty }
    }

    /// What free text for this question must prove; `nil` when none is taken.
    var replyNeed: TrustLevel? {
        if let need = reply.level { return need }
        return parts.count == 1 && parts[0].custom ? .unlocked : nil
    }

    /// Free text as an answer to this card.
    public func answer(inWords text: String) -> AnswerContent? {
        if reply != .none { return AnswerContent(reply: text) }
        guard parts.count == 1, parts[0].custom else { return nil }
        return AnswerContent(answers: [PartAnswer(text: text)])
    }

    /// One pick as the whole answer.
    public func answer(picking choice: CardChoice.ID) -> AnswerContent? {
        guard parts.count == 1, parts[0].choices.contains(where: { $0.id == choice }) else { return nil }
        return AnswerContent(answers: [PartAnswer(choices: [choice])])
    }

    /// The options that may be numbered in a notice: one part, one pick, 2 to 4
    /// options, and none that needs more than a person who holds the device.
    var quickPicks: [CardChoice]? {
        guard kind == .choice, parts.count == 1, !parts[0].multi else { return nil }
        let choices = parts[0].choices
        guard (2...4).contains(choices.count), choices.allSatisfy({ $0.effect == .pick && $0.need == .locked })
        else { return nil }
        return choices
    }
}
