/// An agent's text in lines that a page draws one by one, however long it is.
///
/// The text of a command can be made to mislead: with characters that hide or
/// reorder others, with hundreds of blank lines before its last word, or with a
/// line that never ends. All of that is made visible here. Colours are only a help
/// for reading a change; every line keeps its own `+` or `-`.
public struct ShownText: Hashable, Sendable {
    public enum Kind: Hashable, Sendable {
        case plain
        /// The two lines that name a file, and lines about the file itself.
        case file
        /// Where in the file the next lines are.
        case hunk
        case added
        case removed
        /// Stands for that many blank lines.
        case gap(Int)
    }

    public struct Line: Hashable, Sendable, Identifiable {
        public let id: Int
        public let kind: Kind
        public let text: String
        /// Goes on with the line before, which was too long to draw at once.
        public let continues: Bool
    }

    /// Characters of one drawn line; longer ones would make scrolling stall.
    static let longest = 400
    /// Blank lines, and blanks inside a line, that are shown as they are.
    static let blankLines = 2
    static let blanks = 40

    public let lines: [Line]

    public init(_ text: String) {
        var raw = SafeText.clean(text).unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false).map { String($0) }
        // The line feed that ends the text starts no line.
        if raw.count > 1, raw.last?.isEmpty == true { raw.removeLast() }
        var lines: [Line] = []
        var diff = DiffReader()
        var index = 0
        while index < raw.count {
            let blank = raw[index...].prefix { $0.allSatisfy(\.isWhitespace) }.count
            // Blank lines of a change belong to it, but nobody has to see them all.
            if blank > Self.blankLines {
                for line in raw[index..<index + blank] { _ = diff.kind(of: line, next: nil) }
                lines.append(Line(id: lines.count, kind: .gap(blank), text: "", continues: false))
                index += blank
                continue
            }
            let line = raw[index]
            let kind = diff.kind(of: line, next: index + 1 < raw.count ? raw[index + 1] : nil)
            for (number, piece) in Self.pieces(line).enumerated() {
                lines.append(Line(id: lines.count, kind: kind, text: piece, continues: number > 0))
            }
            index += 1
        }
        self.lines = lines
    }

    /// Whether some lines are drawn as a change.
    public var hasChanges: Bool { lines.contains { $0.kind == .added || $0.kind == .removed } }

    /// A line with its long gaps counted, in parts that can be drawn.
    private static func pieces(_ line: String) -> [String] {
        var out = ""
        var gap = 0
        func close() {
            out += gap > blanks ? " ␣×\(gap) " : String(repeating: " ", count: gap)
            gap = 0
        }
        // The blanks at the start are the line's indent, and count like others.
        for character in line {
            if character == " " {
                gap += 1
            } else {
                close()
                out.append(character)
            }
        }
        close()
        guard out.count > longest else { return [out] }
        var pieces: [String] = []
        var rest = Substring(out)
        while !rest.isEmpty {
            pieces.append(String(rest.prefix(longest)))
            rest = rest.dropFirst(longest)
        }
        return pieces
    }
}

/// Finds the changes in a text as the hosts write it: facts about the call, then
/// for each file `--- old`, `+++ new` and its hunks. A text without these, such as
/// a command or a plan with a list of dashes, stays plain.
private struct DiffReader {
    private enum Place {
        case outside
        /// After the names of a file, which may be followed by lines without a hunk.
        case file
        /// In a hunk that says how many old and new lines it has.
        case counted(old: Int, new: Int)
        /// In a hunk of a fragment, whose place in the file nobody knows.
        case open
    }

    private var place = Place.outside
    private var expectsNewName = false

    mutating func kind(of line: String, next: String?) -> ShownText.Kind {
        if expectsNewName {
            expectsNewName = false
            place = .file
            return .file
        }
        // Inside a counted hunk `--- a` is a removed line `-- a`.
        if case let .counted(old, new) = place, old > 0 || new > 0 {
            switch line.first {
            case "+" where new > 0:
                place = .counted(old: old, new: new - 1)
                return .added
            case "-" where old > 0:
                place = .counted(old: old - 1, new: new)
                return .removed
            case "\\": return .file
            case " ", nil:
                place = .counted(old: max(old - 1, 0), new: max(new - 1, 0))
                return .plain
            default: place = .outside
            }
        }
        if line.hasPrefix("@@"), line == "@@" || line.hasPrefix("@@ ") {
            place = Self.counts(line).map { .counted(old: $0.old, new: $0.new) } ?? .open
            return .hunk
        }
        if case .open = place {} else if line.hasPrefix("--- "), next?.hasPrefix("+++ ") == true {
            expectsNewName = true
            return .file
        }
        switch (place, line.first) {
        case (.outside, _): return .plain
        // The hunk has all its lines; only a word about the last one may follow.
        case (.counted, "\\"): return .file
        case (.counted, _):
            place = .outside
            return .plain
        case (_, "+"): return .added
        case (_, "-"): return .removed
        case (_, "\\"): return .file
        case (_, " "), (_, nil): return .plain
        default:
            place = .outside
            return .plain
        }
    }

    /// The numbers of `@@ -12,7 +12,8 @@`; a missing one is 1.
    private static func counts(_ line: String) -> (old: Int, new: Int)? {
        let words = line.split(separator: " ")
        guard words.count >= 4, words[1].hasPrefix("-"), words[2].hasPrefix("+"), words[3] == "@@",
              let old = count(words[1]), let new = count(words[2])
        else { return nil }
        return (old, new)
    }

    private static func count(_ range: Substring) -> Int? {
        let numbers = range.dropFirst().split(separator: ",", omittingEmptySubsequences: false)
        guard let start = numbers.first, Int(start) != nil, numbers.count <= 2 else { return nil }
        guard numbers.count == 2 else { return 1 }
        return Int(numbers[1]).flatMap { $0 >= 0 ? $0 : nil }
    }
}
