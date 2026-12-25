import Foundation

/// JSON from the network, from Apple or from another process. The size is
/// checked before anything is parsed.
public enum BoundedJSON {
    /// Every body of the phone-facing API, unless a call says otherwise.
    public static let body = 64 * 1024
    /// A question with its complete evidence, its changes, and a screen
    /// (docs/bell-api.md, "Connection").
    public static let longReply = 1_258_291

    public static func decode<T: Decodable>(_ type: T.Type = T.self, from data: Data, limit: Int = body) throws -> T {
        guard data.count <= limit else { throw BellError.size("json") }
        return try JSONDecoder().decode(type, from: data)
    }

    /// The same content always gives the same bytes.
    public static func encode(_ value: some Encodable) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(value)
    }
}

/// A reply of the hub, whose version is looked at before anything else. A field
/// of another version could have the same name and mean something else.
struct Versioned<Body: Decodable & Sendable>: Decodable, Sendable {
    let body: Body

    private enum CodingKeys: String, CodingKey { case v }

    init(from decoder: Decoder) throws {
        guard try decoder.container(keyedBy: CodingKeys.self).decode(Int.self, forKey: .v) == 1 else { throw BellError.version }
        body = try Body(from: decoder)
    }
}

/// A list whose bad entries are left out and counted, so that one host's
/// mistake does not hide the questions of all others.
struct Lossy<Element: Decodable & Sendable>: Decodable, Sendable {
    var elements: [Element] = []
    var refused = 0

    private struct Anything: Decodable {}

    init() {}

    init(from decoder: Decoder) throws {
        var list = try decoder.unkeyedContainer()
        while !list.isAtEnd {
            if let element = try? list.decode(Element.self) {
                elements.append(element)
            } else {
                refused += 1
                // A failed entry is not passed over by itself.
                _ = try list.decode(Anything.self)
            }
        }
    }
}
