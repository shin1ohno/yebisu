import Foundation

/// An agent's visible terminal as styled runs. The host has already read every
/// escape sequence; what arrives is text and a few names of colours.
public struct TermScreen: Decodable, Hashable, Sendable {
    /// Far above any real window, and low enough to draw.
    static let maxColumns = 1_000
    static let maxRows = 1_000
    /// The host sends at most 500 KiB of rows, and the shortest run takes 13 bytes.
    static let maxRuns = 40_000

    /// Changes with the screen; hand it back to wait for the next one.
    public var rev: UInt64
    public var columns: Int
    public var rows: [[Run]]
    /// The terminal has more than the host sent.
    public var cut: Bool

    public struct Run: Decodable, Hashable, Sendable {
        public var text: String
        /// One of the 16 ANSI names (`red`, `bright_blue`) or `#rrggbb`.
        public var fg: String?
        public var bg: String?
        public var bold = false
        public var dim = false
        public var italic = false
        public var underline = false
        public var strike = false
        public var inverse = false
        public var hidden = false

        private enum CodingKeys: String, CodingKey {
            case text, fg, bg, bold, dim, italic, underline, strike, inverse, hidden
        }

        public init(_ text: String) {
            self.text = text
        }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            // A run is part of one row, so nothing in it may move the text.
            text = Self.oneRow(try c.decode(String.self, forKey: .text))
            fg = try c.decodeIfPresent(String.self, forKey: .fg)
            bg = try c.decodeIfPresent(String.self, forKey: .bg)
            let flag = { (key: CodingKeys) in try c.decodeIfPresent(Bool.self, forKey: key) ?? false }
            bold = try flag(.bold)
            dim = try flag(.dim)
            italic = try flag(.italic)
            underline = try flag(.underline)
            strike = try flag(.strike)
            inverse = try flag(.inverse)
            hidden = try flag(.hidden)
        }

        /// Control characters become spaces, which keeps the columns; what
        /// reorders text becomes a visible mark. A joiner inside an emoji stays.
        private static func oneRow(_ text: String) -> String {
            var out = String.UnicodeScalarView()
            for scalar in text.unicodeScalars {
                if SafeText.isControl(scalar) {
                    out.append(" ")
                } else {
                    out.append(SafeText.isPlain(scalar) || scalar == "\u{200D}" ? scalar : SafeText.replacement)
                }
            }
            return String(out)
        }
    }

    private enum CodingKeys: String, CodingKey { case rev, columns, rows, cut }

    public init(rev: UInt64 = 0, columns: Int, rows: [[Run]], cut: Bool = false) {
        self.rev = rev
        self.columns = columns
        self.rows = rows
        self.cut = cut
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        rev = try c.decode(UInt64.self, forKey: .rev)
        columns = try c.decode(Int.self, forKey: .columns)
        rows = try c.decode([[Run]].self, forKey: .rows)
        cut = try c.decodeIfPresent(Bool.self, forKey: .cut) ?? false
        guard (0...Self.maxColumns).contains(columns), rows.count <= Self.maxRows,
              rows.reduce(0, { $0 + $1.count }) <= Self.maxRuns
        else { throw BellError.size("screen") }
    }

    /// The screen as plain lines, for VoiceOver and for copying.
    public var plainText: String {
        rows.map { row in row.map { $0.hidden ? "" : $0.text }.joined() }.joined(separator: "\n")
    }
}
