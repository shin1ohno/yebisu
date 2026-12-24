import Foundation

/// What a person wrote or dictated, made into text the host accepts.
public enum ReplyText {
    /// Bytes after UTF-8 encoding: about 660 Japanese characters.
    public static let limit = 2_000

    public enum Problem: Error, Equatable, Sendable {
        case empty
        case tooLong
    }

    /// Text in composed form (NFC), with line feeds as the only control
    /// character. Invisible characters are left out: the person could not see
    /// them, and the host refuses them. An emoji made of several joined ones
    /// falls apart into those. Text that is too long is an error and never cut,
    /// because half a sentence can say the opposite.
    public static func prepare(_ text: String) -> Result<String, Problem> {
        var kept = String.UnicodeScalarView()
        var afterReturn = false
        for scalar in text.unicodeScalars {
            defer { afterReturn = scalar == "\r" }
            switch scalar {
            case "\n" where afterReturn: continue
            case "\n", "\r", "\u{2028}", "\u{2029}": kept.append("\n")
            case "\t": kept.append(" ")
            default: if SafeText.isPlain(scalar) { kept.append(scalar) }
            }
        }
        let composed = String(kept).precomposedStringWithCanonicalMapping
        let written = trimmed(composed)
        guard !written.isEmpty else { return .failure(.empty) }
        guard written.utf8.count <= limit else { return .failure(.tooLong) }
        return .success(written)
    }

    /// The host's own check of a text in an answer.
    static func check(_ text: String) throws {
        guard text.utf8.count <= limit, !trimmed(text).isEmpty else { throw BellError.size("reply") }
        guard text.unicodeScalars.allSatisfy({ $0 == "\n" || SafeText.isPlain($0) }) else {
            throw BellError.characters("reply")
        }
    }

    private static func trimmed(_ text: String) -> String {
        let scalars = text.unicodeScalars
        guard let first = scalars.firstIndex(where: { !$0.properties.isWhitespace }),
              let last = scalars.lastIndex(where: { !$0.properties.isWhitespace })
        else { return "" }
        return String(scalars[first...last])
    }
}
