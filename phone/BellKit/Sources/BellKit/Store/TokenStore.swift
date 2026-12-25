import Foundation

/// What Apple gave this app to be reached by. It belongs to the app and to no
/// pairing, so it outlives every hub.
public struct TokenStore: Sendable {
    private static let file = "tokens.json"

    private let folder: Folder

    public init(folder: URL) throws {
        self.folder = try Folder(folder)
    }

    public func tokens() -> PushTokens? {
        folder.read(Self.file, limit: BoundedJSON.body).flatMap { try? BoundedJSON.decode(PushTokens.self, from: $0) }
    }

    public func save(_ tokens: PushTokens) throws {
        try folder.write(BoundedJSON.encode(tokens), to: Self.file)
    }
}
