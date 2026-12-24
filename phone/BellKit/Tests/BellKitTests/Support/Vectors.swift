#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

/// Files that the host's own tests write and read as well.
enum Vectors {
    private static let here = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()

    /// The host's file when it is in this checkout, else the copy beside the tests.
    static func shared(_ name: String) throws -> [String: Any] {
        let repository = (0..<4).reduce(here) { url, _ in url.deletingLastPathComponent() }
        let original = repository.appendingPathComponent("crates/yebisu-bell-core/fixtures/vectors/\(name).json")
        let copy = here.appendingPathComponent("Fixtures/vectors/\(name).json")
        let file = FileManager.default.fileExists(atPath: original.path) ? original : copy
        return try object(Data(contentsOf: file))
    }

    static func api(_ name: String) throws -> Data {
        try Data(contentsOf: here.appendingPathComponent("Fixtures/api/\(name).json"))
    }

    static func object(_ data: Data) throws -> [String: Any] {
        try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }
}

extension [String: Any] {
    func text(_ key: String) throws -> String { try #require(self[key] as? String, "\(key)") }
    func list(_ key: String) throws -> [[String: Any]] { try #require(self[key] as? [[String: Any]], "\(key)") }
    func object(_ key: String) throws -> [String: Any] { try #require(self[key] as? [String: Any], "\(key)") }
    /// A member as JSON again.
    func json(_ key: String) throws -> Data {
        try JSONSerialization.data(withJSONObject: try #require(self[key]), options: [.fragmentsAllowed])
    }
    func hex(_ key: String) throws -> Data { try Data(#require(Hex.decode(text(key)))) }
    func key() throws -> Data { try hex("private_hex") }
}

/// Reproducible randomness: a failure names its seed.
struct Seeded: RandomNumberGenerator {
    private var state: UInt64

    init(_ seed: Int) { state = UInt64(seed) &* 0x9E37_79B9_7F4A_7C15 | 1 }

    mutating func next() -> UInt64 {
        state ^= state << 13
        state ^= state >> 7
        state ^= state << 17
        return state
    }

    mutating func bytes(_ count: Int) -> [UInt8] {
        (0..<count).map { _ in UInt8.random(in: .min ... .max, using: &self) }
    }

    mutating func id<Kind>(_ type: Identifier<Kind>.Type = Identifier<Kind>.self) throws -> Identifier<Kind> {
        try Identifier(bytes: bytes(Kind.length))
    }

    mutating func one<T>(_ values: [T]) -> T { values[Int.random(in: 0..<values.count, using: &self)] }

    /// Text with everything that has ever broken text.
    mutating func text(upTo count: Int) -> String {
        let pieces = [
            "a", "Z", "9", " ", "\n", "\t", "\"", "\\", "許可", "が", "か\u{3099}", "ﾊﾞ", "e\u{301}", "🙏", "👩\u{200D}💻",
            "❤\u{FE0F}", "\u{202E}", "\u{200B}", "\u{1B}[31m", "\r\n", "\r", "🇯🇵", "\u{85}", "\u{2028}", "\u{0}",
        ]
        return (0..<Int.random(in: 0...count, using: &self)).map { _ in one(pieces) }.joined()
    }
}

func byte<Kind>(_ value: UInt8, _ type: Identifier<Kind>.Type = Identifier<Kind>.self) -> Identifier<Kind> {
    // The count is right by construction.
    try! Identifier(bytes: [UInt8](repeating: value, count: Kind.length))
}
