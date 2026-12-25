import Foundation

/// What typing into a terminal sends (`POST /v1/agents/{agent}/input`), in the
/// key syntax of Herdr's `pane.send_keys`: modifiers joined by `+`, then a named
/// key, `f1` to `f12`, or one printable character. None of this is an answer to a
/// question: the keys reach whatever has the focus in that terminal.
public enum TermInput {
    /// The most keys one request carries, as the hub allows.
    public static let maxKeys = 64
    /// The most bytes of text one request carries, as the hub allows.
    public static let maxText = 16 * 1024

    /// Held modifiers for the next key.
    public struct Modifiers: OptionSet, Hashable, Sendable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let ctrl = Modifiers(rawValue: 1)
        public static let alt = Modifiers(rawValue: 2)
        public static let shift = Modifiers(rawValue: 4)

        /// What stays held after a key: ctrl and alt are for one key, and
        /// shift latches until it is tapped off, for runs of shift+arrows.
        public var afterKey: Modifiers { intersection(.shift) }
    }

    /// The keys a held shift changes. Others ignore it, so ^C stays an
    /// interrupt while shift is latched.
    private static let shiftable: Set<String> = ["down", "left", "right", "tab", "up"]

    /// One request's worth of input.
    public enum Send: Hashable, Sendable {
        case keys([String])
        /// Text too long for keys, sent whole; Herdr wraps it in a
        /// bracketed paste when the program asked for one.
        case paste(String)
    }

    /// Typed text as keys; `modifiers` apply to the first character only,
    /// as a sticky ctrl on the key row does. Text longer than one request
    /// (dictation, an autocorrected word) goes as a paste unless a modifier is
    /// held. So does a line with a character that is no key, such as 👩‍💻 or a
    /// kana with a combining mark: a command that lost one is another command.
    /// Enter is always a key, because a paste would not press it.
    ///
    /// Send the requests one after another and stop at the first that fails.
    public static func sends(for text: String, modifiers: Modifiers = []) -> [Send] {
        var rest = Substring(text)
        var sends: [Send] = []
        var keys: [String] = []
        func finishKeys() {
            sends += stride(from: 0, to: keys.count, by: maxKeys).map {
                .keys(Array(keys[$0..<min($0 + maxKeys, keys.count)]))
            }
            keys = []
        }
        if !modifiers.isEmpty, let first = rest.first, let key = key(for: first, modifiers: modifiers) {
            keys.append(key)
            rest.removeFirst()
        }
        let lines = rest.split(omittingEmptySubsequences: false, whereSeparator: isEnter)
        if modifiers.isEmpty, lines.count == 1, text.count > maxKeys { return pastes(of: text) }
        for (index, line) in lines.enumerated() {
            if index > 0 { keys.append("enter") }
            if line.allSatisfy({ key(for: $0) != nil || isInvisible($0) }) {
                keys += line.compactMap { key(for: $0) }
            } else {
                finishKeys()
                sends += pastes(of: String(line))
            }
        }
        finishKeys()
        return sends
    }

    private static func isEnter(_ character: Character) -> Bool {
        character == "\n" || character == "\r" || character == "\r\n"
    }

    /// Control characters and what nobody can see. They are left out.
    private static func isInvisible(_ character: Character) -> Bool {
        character.unicodeScalars.allSatisfy { SafeText.isControl($0) || $0.properties.isDefaultIgnorableCodePoint }
    }

    /// Text in pieces the hub takes, without the control characters it refuses:
    /// one of them could end a bracketed paste and turn the rest into commands.
    private static func pastes(of text: String) -> [Send] {
        var pieces: [String] = []
        var piece = ""
        for character in text {
            var kept = String.UnicodeScalarView()
            for scalar in character.unicodeScalars where scalar == "\t" || !SafeText.isControl(scalar) { kept.append(scalar) }
            let next = String(kept)
            if piece.utf8.count + next.utf8.count > maxText {
                pieces.append(piece)
                piece = ""
            }
            piece += next
        }
        return (pieces + [piece]).filter { !$0.isEmpty }.map(Send.paste)
    }

    /// One character as a key, or `nil` when it has none: control characters,
    /// spaces of other widths, and what needs several scalars.
    public static func key(for character: Character, modifiers: Modifiers = []) -> String? {
        let name: String
        switch character {
        case " ": name = "space"
        case "\n", "\r", "\r\n": name = "enter"
        case "\t": name = "tab"
        case "+": name = "plus"
        case "-": name = "minus"
        case "/": name = "slash"
        case "`": name = "backtick"
        default:
            guard !character.isWhitespace, character.unicodeScalars.count == 1, !isInvisible(character) else { return nil }
            // A held ctrl names the letter, as terminals read `ctrl+c`.
            name = modifiers.contains(.ctrl) ? String(character).lowercased() : String(character)
        }
        return named(name, modifiers: modifiers)
    }

    /// A named key (`esc`, `up`) or a combination (`ctrl+c`) from the key
    /// row, with the `held` modifiers added.
    public static func pressed(_ name: String, held: Modifiers = []) -> String {
        let parts = name.split(separator: "+").map(String.init)
        let key = parts.last ?? name
        var modifiers = held
        if !shiftable.contains(key) { modifiers.remove(.shift) }
        for part in parts.dropLast() {
            switch part {
            case "ctrl": modifiers.insert(.ctrl)
            case "alt": modifiers.insert(.alt)
            case "shift": modifiers.insert(.shift)
            default: break
            }
        }
        return named(key, modifiers: modifiers)
    }

    /// `name` with `modifiers`, in the order the host checks them.
    public static func named(_ name: String, modifiers: Modifiers = []) -> String {
        var parts: [String] = []
        if modifiers.contains(.ctrl) { parts.append("ctrl") }
        if modifiers.contains(.alt) { parts.append("alt") }
        if modifiers.contains(.shift) { parts.append("shift") }
        parts.append(name)
        return parts.joined(separator: "+")
    }
}
