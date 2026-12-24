import Foundation

public struct Note: Identifiable, Codable, Equatable, Sendable {
    public let id: UUID
    public var title: String
    public var body: String
    public var updatedAt: Date
    public var isPinned: Bool

    public init(id: UUID = UUID(), title: String, body: String = "", updatedAt: Date = .now, isPinned: Bool = false) {
        self.id = id
        self.title = title
        self.body = body
        self.updatedAt = updatedAt
        self.isPinned = isPinned
    }
}

extension Array where Element == Note {
    /// Pinned notes first, then the newest.
    public func sortedForList() -> [Note] {
        sorted { a, b in
            if a.isPinned != b.isPinned { return a.isPinned }
            return a.updatedAt > b.updatedAt
        }
    }
}
