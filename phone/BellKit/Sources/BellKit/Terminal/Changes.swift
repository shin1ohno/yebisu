import Foundation

/// The working-tree changes of an agent's folder
/// (`GET /v1/questions/{question}/changes`). The host ran Git and set every
/// bound; this device only shows the result.
public struct ChangeList: Decodable, Hashable, Sendable {
    /// What the working tree is compared with.
    public var base: String
    public var files: [ChangedFile]
    /// How many files changed, listed or not.
    public var total: Int
    /// Files or lines were left out.
    public var truncated: Bool

    private enum CodingKeys: String, CodingKey { case base, files, total, truncated }

    public init(base: String, files: [ChangedFile], total: Int, truncated: Bool = false) {
        self.base = base
        self.files = files
        self.total = total
        self.truncated = truncated
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        base = SafeText.line(try c.decode(String.self, forKey: .base), limit: 256)
        files = try c.decode(Lossy<ChangedFile>.self, forKey: .files).elements
        total = max(files.count, Int(clamping: try c.decode(UInt32.self, forKey: .total)))
        truncated = try c.decode(Bool.self, forKey: .truncated)
    }

    /// Files the host did not send.
    public var unlisted: Int { max(total - files.count, 0) }

    /// What the reader should know about the list as a whole.
    public var note: String? {
        if files.isEmpty { return total == 0 ? "変更はありません。" : "変更が大きすぎて表示できません。" }
        if unlisted > 0 { return "ほかに\(unlisted)件のファイルがあります。端末で確認してください。" }
        return truncated ? "一部の行を省略しています。" : nil
    }
}

public struct ChangedFile: Decodable, Hashable, Sendable, Identifiable {
    public var path: String
    public var status: Status
    public var added: Int
    public var removed: Int
    /// Lines were left out.
    public var truncated: Bool
    public var lines: [DiffLine]

    public var id: String { path }

    public enum Status: String, Decodable, Hashable, Sendable {
        case added, deleted, modified, renamed, untracked

        public init(from decoder: Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .modified
        }

        public var label: String {
            switch self {
            case .added: "追加"
            case .deleted: "削除"
            case .modified: "変更"
            case .renamed: "名前変更"
            case .untracked: "未追跡"
            }
        }
    }

    private enum CodingKeys: String, CodingKey { case path, status, added, removed, truncated, lines }

    public init(
        path: String, status: Status, added: Int = 0, removed: Int = 0, truncated: Bool = false, lines: [DiffLine] = []
    ) {
        self.path = path
        self.status = status
        self.added = added
        self.removed = removed
        self.truncated = truncated
        self.lines = lines
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = SafeText.line(try c.decode(String.self, forKey: .path), limit: 1_024)
        status = try c.decode(Status.self, forKey: .status)
        added = Int(clamping: try c.decode(UInt32.self, forKey: .added))
        removed = Int(clamping: try c.decode(UInt32.self, forKey: .removed))
        truncated = try c.decode(Bool.self, forKey: .truncated)
        lines = try c.decode([DiffLine].self, forKey: .lines)
    }

    /// Why no lines are shown, or that they stop short.
    public var note: String? {
        if truncated {
            return lines.isEmpty ? "このファイルの変更は表示できません。端末で確認してください。"
                : "続きは省略しています。端末で確認してください。"
        }
        return lines.isEmpty ? "表示できる行はありません。" : nil
    }
}

public struct DiffLine: Decodable, Hashable, Sendable {
    public var kind: Kind
    /// Its number before the change, for context and removed lines.
    public var old: UInt32?
    /// Its number after the change, for context and added lines.
    public var new: UInt32?
    public var text: String

    public enum Kind: String, Decodable, Hashable, Sendable {
        case hunk, context, added, removed, meta

        public init(from decoder: Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .meta
        }
    }

    private enum CodingKeys: String, CodingKey { case kind, old, new, text }

    public init(kind: Kind, old: UInt32? = nil, new: UInt32? = nil, text: String) {
        self.kind = kind
        self.old = old
        self.new = new
        self.text = text
    }

    /// Code can hold characters that make it read differently from what it
    /// does, so every line is cleaned like an agent's text.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        kind = try c.decode(Kind.self, forKey: .kind)
        old = try c.decodeIfPresent(UInt32.self, forKey: .old)
        new = try c.decodeIfPresent(UInt32.self, forKey: .new)
        text = SafeText.clean(try c.decode(String.self, forKey: .text)).replacingOccurrences(of: "\n", with: " ")
    }

    /// The mark a unified diff starts this line with.
    public var mark: String {
        switch kind {
        case .added: "+"
        case .removed: "-"
        case .context: " "
        case .hunk, .meta: ""
        }
    }

    /// What VoiceOver says before the text.
    public var spokenMark: String {
        switch kind {
        case .added: "追加"
        case .removed: "削除"
        case .context, .hunk, .meta: ""
        }
    }
}
