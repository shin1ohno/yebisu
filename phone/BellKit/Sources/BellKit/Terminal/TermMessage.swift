import Foundation

extension TermInput {
    /// The most bytes of one message, four full requests.
    public static let maxMessage = 16 * 1024
    /// The most a host types at once (`crates/yebisu-bell/src/origin/typing.rs`).
    /// It is less than what the hub lets through.
    static let maxPiece = 4_096

    /// A text the person wrote with the phone's keyboard, for a terminal. It
    /// arrives as a paste, so Japanese stays whole and a program that knows pastes
    /// takes a line feed as text. Nothing here presses Enter: the person does,
    /// after reading what stands in the terminal.
    ///
    /// Characters a host refuses would lose the whole text. A tab becomes spaces,
    /// and what is invisible is left out, so a joined emoji arrives in its parts.
    /// Empty when there is nothing to type or more than `maxMessage`.
    public static func message(_ text: String) -> [Send] {
        var plain = String.UnicodeScalarView()
        var afterReturn = false
        for scalar in text.unicodeScalars {
            defer { afterReturn = scalar == "\r" }
            switch scalar {
            case "\n" where afterReturn: continue
            case "\n", "\r": plain.append("\n")
            case "\t": plain.append(contentsOf: "    ".unicodeScalars)
            default: if SafeText.isPlain(scalar) { plain.append(scalar) }
            }
        }
        // A program that does not know pastes would take it for Enter.
        while plain.last == "\n" { plain.removeLast() }
        let message = String(plain)
        guard message.utf8.count <= maxMessage, message.contains(where: { !$0.isWhitespace }) else { return [] }
        var pieces: [String] = []
        var piece = ""
        for character in message {
            if !piece.isEmpty, piece.utf8.count + character.utf8.count > maxPiece {
                pieces.append(piece)
                piece = ""
            }
            piece.append(character)
        }
        return (pieces + [piece]).map(Send.paste)
    }
}
