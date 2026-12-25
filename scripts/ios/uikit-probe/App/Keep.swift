import UIKit

/// What a document still answers after text was committed to it. A text field keeps everything; a terminal has
/// sent the text to its host. `tail` and `word` are ways to leave UIKit the syllable it may still rewrite.
enum Keep: Equatable {
    /// Everything.
    case all
    /// Nothing. `told`: UIKit is told in the next main queue turn.
    case nothing(told: Bool)
    /// The last `count` characters; older ones leave from the front.
    case tail(count: Int, told: Bool)
    /// The last character if it is Hangul, which UIKit may still rewrite; anything else leaves. UIKit is not told.
    case syllable
    /// Everything until text without Hangul comes; then nothing, and UIKit is told.
    case word

    /// `all`, `nothing`, `nothingTold`, `tail.2`, `tailTold.2`, `syllable`, `word`.
    init(_ name: String) {
        let parts = name.split(separator: ".").map(String.init)
        let count = parts.count > 1 ? Int(parts[1]) ?? 2 : 2
        switch parts.first ?? "" {
        case "nothing": self = .nothing(told: false)
        case "nothingTold": self = .nothing(told: true)
        case "tail": self = .tail(count: count, told: false)
        case "tailTold": self = .tail(count: count, told: true)
        case "syllable": self = .syllable
        case "word": self = .word
        default: self = .all
        }
    }

    /// How many UTF-16 units leave the front of `text` after `inserted` came, and whether UIKit is told.
    func leaving(_ text: NSString, inserted: String?) -> (length: Int, told: Bool) {
        switch self {
        case .all: return (0, false)
        case .nothing(let told): return (text.length, told)
        case .tail(let count, let told):
            var start = text.length
            for _ in 0..<count where start > 0 {
                start = text.rangeOfComposedCharacterSequence(at: start - 1).location
            }
            return (start, told)
        case .syllable:
            guard text.length > 0 else { return (0, false) }
            let last = text.rangeOfComposedCharacterSequence(at: text.length - 1)
            let open = text.substring(with: last).unicodeScalars.contains(where: Self.hangul)
            return (open ? last.location : text.length, false)
        case .word:
            guard let inserted, !inserted.unicodeScalars.contains(where: Self.hangul) else { return (0, false) }
            return (text.length, true)
        }
    }

    private static func hangul(_ scalar: Unicode.Scalar) -> Bool {
        (0x1100...0x11FF).contains(scalar.value) || (0x3130...0x318F).contains(scalar.value)
            || (0xAC00...0xD7A3).contains(scalar.value)
    }
}
