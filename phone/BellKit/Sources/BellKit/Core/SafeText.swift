import Foundation

/// Text from an agent, a host or a person. The rules are those of the host
/// (`crates/yebisu-bell-core/src/text.rs`), scalar by scalar: Swift's characters
/// would hide a carriage return inside a line ending, and its comparison would
/// call different bytes equal.
public enum SafeText {
    /// Shown in place of a character that could hide or reorder text.
    public static let replacement: Unicode.Scalar = "\u{FFFD}"
    private static let ellipsis = " … "

    /// Whether a character may be shown as it is; a line feed is the caller's choice.
    public static func isPlain(_ scalar: Unicode.Scalar) -> Bool {
        !isControl(scalar) && !isDeceptive(scalar)
    }

    static func isControl(_ scalar: Unicode.Scalar) -> Bool {
        scalar.value < 0x20 || (0x7F...0x9F).contains(scalar.value)
    }

    /// Characters that are invisible, or that change how others are drawn. The
    /// variation selectors are left alone: common emoji end in one, and it can
    /// neither hide nor reorder a word.
    private static func isDeceptive(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x00AD, 0x034F, 0x061C, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x3164, 0xFEFF, 0xFFA0,
             0x180B...0x180F, 0x200B...0x200F, 0x2028...0x202E, 0x2060...0x206F, 0xFFF0...0xFFFB,
             0x13430...0x1343F, 0x1BCA0...0x1BCA3, 0x1D173...0x1D17A, 0xE0000...0xE0FFF:
            true
        default:
            false
        }
    }

    /// Makes text safe to show: tabs become spaces, line endings become line
    /// feeds, and what is invisible or reorders becomes a visible replacement.
    public static func clean(_ text: String) -> String {
        var out = String.UnicodeScalarView()
        var afterReturn = false
        for scalar in text.unicodeScalars {
            defer { afterReturn = scalar == "\r" }
            switch scalar {
            case "\n" where afterReturn: continue
            case "\n", "\r": out.append("\n")
            case "\t": out.append(contentsOf: "    ".unicodeScalars)
            default: out.append(isPlain(scalar) ? scalar : replacement)
            }
        }
        return String(out)
    }

    /// `clean`, on one line and in at most `limit` bytes.
    public static func line(_ text: String, limit: Int) -> String {
        let words = clean(text).unicodeScalars.split { $0.properties.isWhitespace }
        return cut(words.map { String($0) }.joined(separator: " "), limit: limit)
    }

    /// Shortens `text` to at most `limit` bytes. The start and the end stay,
    /// because the end of a command is where a danger hides.
    public static func cut(_ text: String, limit: Int) -> String {
        let bytes = Array(text.utf8)
        guard bytes.count > limit else { return text }
        let room = limit - ellipsis.utf8.count
        guard room >= 0 else { return String(decoding: bytes[..<floor(bytes, limit)], as: UTF8.self) }
        let tail = room / 3
        let head = bytes[..<floor(bytes, room - tail)]
        var end = bytes.count - tail
        while end < bytes.count, isInside(bytes[end]) { end += 1 }
        return String(decoding: head, as: UTF8.self) + ellipsis + String(decoding: bytes[end...], as: UTF8.self)
    }

    /// Text for a small screen: a gap of many blank lines or spaces becomes a
    /// visible mark, because it could push the end of a command out of sight.
    public static func withoutGaps(_ text: String) -> String {
        var out = String.UnicodeScalarView()
        var gap = String.UnicodeScalarView()
        func close() {
            let lines = gap.count { $0 == "\n" }
            if lines > 2 {
                out.append(contentsOf: "\n⋮\n".unicodeScalars)
            } else if gap.count > 40 {
                out.append(contentsOf: ellipsis.unicodeScalars)
            } else {
                out.append(contentsOf: gap)
            }
            gap = String.UnicodeScalarView()
        }
        for scalar in text.unicodeScalars {
            if scalar.properties.isWhitespace {
                gap.append(scalar)
            } else {
                close()
                out.append(scalar)
            }
        }
        close()
        return String(out)
    }

    private static func floor(_ bytes: [UInt8], _ index: Int) -> Int {
        var index = max(0, index)
        while index > 0, index < bytes.count, isInside(bytes[index]) { index -= 1 }
        return index
    }

    /// Whether a byte continues the character before it.
    private static func isInside(_ byte: UInt8) -> Bool { byte & 0xC0 == 0x80 }

    /// Refuses text a host should have cleaned and cut.
    static func check(_ name: String, _ value: String, limit: Int) throws {
        guard value.utf8.count <= limit else { throw BellError.size(name) }
        guard value.unicodeScalars.allSatisfy({ $0 == "\n" || isPlain($0) }) else {
            throw BellError.characters(name)
        }
    }

    /// The same, on one line. Choices are listed by number, so a line feed in a
    /// label could draw a choice that does not exist.
    static func checkLine(_ name: String, _ value: String, limit: Int) throws {
        try check(name, value, limit: limit)
        guard !value.unicodeScalars.contains("\n") else { throw BellError.characters(name) }
    }
}
