/// The options of a question with one part, each beside the agent's explanation.
///
/// The body of the card lists them by number, but it is the agent's text. An
/// explanation is taken from it only when it lists exactly these options in this
/// order. Otherwise the page shows the body as it is and the options by themselves.
public struct OptionList: Hashable, Sendable {
    public struct Option: Hashable, Sendable, Identifiable {
        public let choice: CardChoice
        /// Empty when the agent gave none, or when it cannot be told.
        public let explanation: String

        public var id: CardChoice.ID { choice.id }
    }

    public let options: [Option]
    /// What the body says beside the options.
    public let rest: String

    public init(_ card: Card) {
        let choices = card.parts.count == 1 ? card.parts[0].choices : []
        let lines = card.body.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false).map { String($0) }
        for start in lines.indices.dropLast(max(choices.count - 1, 0)) where !choices.isEmpty {
            let listed = lines[start..<start + choices.count]
            let found = zip(listed, choices).enumerated().compactMap { Self.explanation($1.0, number: $0 + 1, of: $1.1) }
            guard found.count == choices.count else { continue }
            options = zip(choices, found).map { Option(choice: $0, explanation: $1) }
            rest = (lines[..<start] + lines[(start + choices.count)...]).joined(separator: "\n")
            return
        }
        options = choices.map { Option(choice: $0, explanation: "") }
        rest = card.body
    }

    /// What follows the label, or `nil` when the line is not about this option.
    private static func explanation(_ line: String, number: Int, of choice: CardChoice) -> String? {
        let name = "\(number). \(choice.label)"
        // By bytes, because Swift calls different spellings of a letter equal.
        if line.utf8.elementsEqual(name.utf8) { return "" }
        let start = "\(name): "
        guard line.utf8.starts(with: start.utf8) else { return nil }
        return String(decoding: line.utf8.dropFirst(start.utf8.count), as: UTF8.self)
    }
}
