/// The words of a notice. Everything an agent wrote stands in quotes of layout
/// only: iOS draws it as plain text, and nothing in it becomes a link or a button.
enum NoticeText {
    static let coverTitle = "yebisu"
    static let coverBody = "エージェントが待っています"
    /// For a push that was sent to be silent: nobody waits because of it.
    static let quietCoverBody = "エージェントの状態が変わりました"

    static func title(_ card: Card) -> String { title(card.kind, card.title) }

    private static func title(_ kind: Card.Kind, _ title: String) -> String {
        let label = switch kind {
        case .approval: "許可の確認"
        case .choice: "質問"
        case .plan: "計画の確認"
        case .text: "返信待ち"
        }
        return title.isEmpty || title == label ? label : "\(label): \(title)"
    }

    /// Who asks, and where.
    static func subtitle(agent: String, place: String, hostName: String) -> String {
        [agent, place, hostName].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    static func body(_ card: Card, category: NoticeCategory) -> String {
        var lines: [String] = []
        switch category {
        case .pick2, .pick3, .pick4, .pick2NoReply, .pick3NoReply, .pick4NoReply:
            lines = [card.parts.first?.text ?? "", options(card)]
        default:
            // The question comes first: it carries the warning about a dangerous
            // call, which a long command could push out of sight.
            for part in card.parts {
                lines.append(part.header.isEmpty || card.parts.count == 1 ? part.text : "【\(part.header)】\(part.text)")
            }
            lines.append(card.body)
            if category == .open, card.kind == .choice, card.body.isEmpty { lines.append(labels(card.choices)) }
        }
        lines.append(hint(card))
        return lines.filter { !$0.isEmpty }.map(SafeText.withoutGaps).joined(separator: "\n")
    }

    /// The options by number, as the actions count them.
    ///
    /// The card's body lists them with their explanations, but it is the agent's
    /// text: it is used only when it numbers exactly these options in this
    /// order. Otherwise the person could read "2" beside one option and pick
    /// another.
    static func options(_ card: Card) -> String {
        let choices = card.parts.first?.choices ?? []
        return numbersExactly(card.body, choices) ? card.body : labels(choices)
    }

    static func labels(_ choices: [CardChoice]) -> String {
        choices.enumerated().map { "\($0.offset + 1). \($0.element.label)" }.joined(separator: "\n")
    }

    /// The rest of the body may be a long question in full, so it must leave the
    /// numbers of the buttons alone as well.
    private static func numbersExactly(_ body: String, _ choices: [CardChoice]) -> Bool {
        var listed = 0
        for line in body.unicodeScalars.split(separator: "\n").map({ String($0) }) {
            if listed < choices.count {
                let option = "\(listed + 1). \(choices[listed].label)"
                if line.utf8.elementsEqual(option.utf8) || line.utf8.starts(with: "\(option): ".utf8) {
                    listed += 1
                    continue
                }
            }
            guard !startsWithNumber(line), ButtonNumbers.areClear(choices, under: line) else { return false }
        }
        return listed == choices.count && !choices.isEmpty
    }

    /// Anything a hurried eye could take for the number of an option: digits of
    /// any script, also in brackets, circles or behind a dash.
    private static func startsWithNumber(_ line: String) -> Bool {
        let first = line.unicodeScalars.first { $0.properties.isAlphabetic || $0.properties.numericType != nil }
        return first?.properties.numericType != nil
    }

    private static func hint(_ card: Card) -> String {
        switch Offers.of(card, on: .notice).note {
        case .terminalOnly: "端末で回答してください。"
        case .allowInApp: "許可するにはアプリを開いてください。"
        case .answerInApp: "アプリで回答してください。"
        case nil: ""
        }
    }

    static func ended(_ reason: ClosedReason) -> String {
        switch reason {
        case .answered: "回答済み"
        case .answeredAtTerminal: "端末で回答済み"
        case .expired: "回答の期限が切れました"
        case .withdrawn, .unknownQuestion: "質問は終了しました"
        }
    }
}
