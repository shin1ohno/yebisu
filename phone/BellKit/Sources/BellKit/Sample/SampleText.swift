import Foundation

/// JSON put together from single values, for the small replies of `SampleHub`.
enum JSONValue: Codable, Sendable, ExpressibleByStringLiteral {
    case text(String)
    case number(UInt64)
    case list([JSONValue])
    case object([String: JSONValue])

    init(stringLiteral value: String) { self = .text(value) }

    /// The JSON form of a value that can be encoded.
    init(_ value: some Encodable) throws {
        self = try BoundedJSON.decode(Self.self, from: BoundedJSON.encode(value))
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if let text = try? c.decode(String.self) {
            self = .text(text)
        } else if let number = try? c.decode(UInt64.self) {
            self = .number(number)
        } else if let list = try? c.decode([JSONValue].self) {
            self = .list(list)
        } else {
            self = .object(try c.decode([String: JSONValue].self))
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case let .text(text): try c.encode(text)
        case let .number(number): try c.encode(number)
        case let .list(list): try c.encode(list)
        case let .object(object): try c.encode(object)
        }
    }
}

/// The terminal and the working tree of the sample.
enum SampleText {
    static let changes = """
        {"v":1,"base":"main","total":3,"truncated":false,"files":[
        {"path":"src/設定.rs","status":"modified","added":2,"removed":1,"truncated":false,"lines":[
        {"kind":"hunk","old":null,"new":null,"text":"@@ -12,7 +12,8 @@ impl 設定 {"},
        {"kind":"context","old":12,"new":12,"text":"    pub fn 既定() -> Self {"},
        {"kind":"removed","old":13,"new":null,"text":"        let limit = 10;"},
        {"kind":"added","old":null,"new":13,"text":"        // 一画面に収まる数"},
        {"kind":"added","old":null,"new":14,"text":"        let limit = 25;"},
        {"kind":"context","old":14,"new":15,"text":"        Self { limit }"},
        {"kind":"context","old":15,"new":16,"text":"    }"}]},
        {"path":"docs/説明.md","status":"added","added":2,"removed":0,"truncated":false,"lines":[
        {"kind":"hunk","old":null,"new":null,"text":"@@ -0,0 +1,2 @@"},
        {"kind":"added","old":null,"new":1,"text":"# 説明"},
        {"kind":"added","old":null,"new":2,"text":"一画面に25件まで表示します。"}]},
        {"path":"assets/icon.png","status":"untracked","added":0,"removed":0,"truncated":true,"lines":[]}]}
        """

    private struct Run: Encodable {
        var text: String
        var fg: String?
        var bg: String?
        var bold: Bool?
        var dim: Bool?

        init(_ text: String, fg: String? = nil, bg: String? = nil, bold: Bool? = nil, dim: Bool? = nil) {
            (self.text, self.fg, self.bg, self.bold, self.dim) = (text, fg, bg, bold, dim)
        }
    }

    static func screen(rev: UInt64, typed: String) throws -> Data {
        struct Body: Encodable {
            let v = 1
            let rev: UInt64
            let columns = 80
            let rows: [[Run]]
        }
        let line = String(repeating: "─", count: 80)
        return try BoundedJSON.encode(Body(rev: rev, rows: [
            [Run("⏺ ", fg: "green"), Run("設定を読み込む件数を変えます。")],
            [],
            [Run("⏺ ", fg: "green"), Run("Update", bold: true), Run("(src/設定.rs)")],
            [Run("  ⎿ ", dim: true), Run("1行を追加し、1行を削除しました", dim: true)],
            [Run("     13 ", dim: true), Run("-        let limit = 10;", bg: "#5a1e1e")],
            [Run("     13 ", dim: true), Run("+        let limit = 25;", bg: "#1e4620")],
            [],
            [Run("⏺ ", fg: "yellow"), Run("Bash", bold: true), Run("(git push origin main)")],
            [Run("  ⎿ ", dim: true), Run("許可を待っています…", dim: true)],
            [],
            [Run(line, fg: "bright_black")],
            [Run("❯ ", fg: "cyan", bold: true), Run(typed)],
            [Run(line, fg: "bright_black")],
            [Run("  ? for shortcuts", dim: true)],
        ]))
    }
}
