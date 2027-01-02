import Foundation

/// What an identifier names. Each kind is a type of its own, so a question can
/// never be passed where a push or a request is expected.
public protocol IdentifierKind: Sendable {
    static var name: String { get }
    /// Bytes; twice as many hex digits.
    static var length: Int { get }
}

/// Fixed-length bytes, written as lower-case hex.
public struct Identifier<Kind: IdentifierKind>: Hashable, Sendable {
    public let bytes: [UInt8]

    public init(bytes: some Sequence<UInt8>) throws {
        self.bytes = Array(bytes)
        guard self.bytes.count == Kind.length else { throw BellError.identifier(Kind.name) }
    }

    public init(hex: String) throws {
        guard hex.utf8.count == Kind.length * 2, let bytes = Hex.decode(hex) else {
            throw BellError.identifier(Kind.name)
        }
        self.bytes = bytes
    }

    public var hex: String { Hex.encode(bytes) }

    /// Fresh bytes from the system's secure random source.
    fileprivate static func drawn() -> Self {
        var source = SystemRandomNumberGenerator()
        let bytes = (0..<Kind.length).map { _ in UInt8.random(in: .min ... .max, using: &source) }
        return Self(unchecked: bytes)
    }

    /// Only for bytes that have the right length by construction.
    init(unchecked bytes: [UInt8]) {
        self.bytes = bytes
    }
}

extension Identifier: Comparable {
    public static func < (lhs: Self, rhs: Self) -> Bool {
        lhs.bytes.lexicographicallyPrecedes(rhs.bytes)
    }
}

extension Identifier: CustomStringConvertible {
    /// Enough to tell two apart in a log.
    public var description: String { "\(Kind.name)(\(Hex.encode(bytes.prefix(4))))" }
}

extension Identifier: Codable {
    public init(from decoder: Decoder) throws {
        try self.init(hex: decoder.singleValueContainer().decode(String.self))
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(hex)
    }
}

public enum HostKind: IdentifierKind {
    public static let name = "host"
    public static let length = 32
}

public enum EpochKind: IdentifierKind {
    public static let name = "epoch"
    public static let length = 16
}

public enum QuestionKind: IdentifierKind {
    public static let name = "question"
    public static let length = 16
}

public enum DeviceIdKind: IdentifierKind {
    public static let name = "device"
    public static let length = 16
}

public enum PushKind: IdentifierKind {
    public static let name = "push"
    public static let length = 16
}

public enum RequestKind: IdentifierKind {
    public static let name = "request"
    public static let length = 16
}

public enum DigestKind: IdentifierKind {
    public static let name = "digest"
    public static let length = 32
}

public enum EvidenceKind: IdentifierKind {
    public static let name = "evidence"
    public static let length = 32
}

/// An origin: SHA-256 of its identity public key.
public typealias HostId = Identifier<HostKind>
/// One run of an origin process.
public typealias Epoch = Identifier<EpochKind>
/// One waiting episode of one agent.
public typealias QuestionId = Identifier<QuestionKind>
/// One paired device.
public typealias DeviceId = Identifier<DeviceIdKind>
/// One push to one device; also Apple's `apns-id`.
public typealias PushId = Identifier<PushKind>
/// One press on a device; its retries repeat it.
public typealias RequestId = Identifier<RequestKind>
/// SHA-256 over what a device shows.
public typealias CardDigest = Identifier<DigestKind>
/// SHA-256 of the complete evidence text.
public typealias EvidenceHash = Identifier<EvidenceKind>

extension Identifier where Kind == RequestKind {
    /// The number of a new press.
    public static func random() -> Self { drawn() }
}

/// Lower-case hex and nothing else, as the host reads it.
enum Hex {
    private static let digits = Array("0123456789abcdef".utf8)

    static func encode(_ bytes: some Sequence<UInt8>) -> String {
        String(decoding: bytes.flatMap { [digits[Int($0 >> 4)], digits[Int($0 & 15)]] }, as: UTF8.self)
    }

    static func decode(_ text: String) -> [UInt8]? {
        let digits = Array(text.utf8)
        guard digits.count.isMultiple(of: 2) else { return nil }
        var bytes: [UInt8] = []
        bytes.reserveCapacity(digits.count / 2)
        for index in stride(from: 0, to: digits.count, by: 2) {
            guard let high = value(digits[index]), let low = value(digits[index + 1]) else { return nil }
            bytes.append(high << 4 | low)
        }
        return bytes
    }

    private static func value(_ digit: UInt8) -> UInt8? {
        switch digit {
        case UInt8(ascii: "0")...UInt8(ascii: "9"): digit - UInt8(ascii: "0")
        case UInt8(ascii: "a")...UInt8(ascii: "f"): digit - UInt8(ascii: "a") + 10
        default: nil
        }
    }
}
