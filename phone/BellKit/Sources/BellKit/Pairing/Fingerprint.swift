import Foundation

/// SHA-256 of a certificate: 32 bytes, written as 64 hex digits. The pairing
/// code carries it without separators; both cases and colons read the same.
public struct Fingerprint: Hashable, Codable, Sendable, CustomStringConvertible {
    public let bytes: Data

    public init?(_ text: String) {
        let hex = text.replacingOccurrences(of: ":", with: "").lowercased()
        guard hex.utf8.count == 64, let bytes = Hex.decode(hex) else { return nil }
        self.bytes = Data(bytes)
    }

    /// The fingerprint of a DER certificate.
    public init(certificate der: Data) {
        bytes = Data(Framed.sha256(der))
    }

    public var hex: String { Hex.encode(bytes) }

    /// Upper-case pairs joined by colons, for a person who compares.
    public var description: String {
        bytes.map { Hex.encode(CollectionOfOne($0)).uppercased() }.joined(separator: ":")
    }

    /// Which certificate of `chain` (DER, leaf first) this fingerprint names:
    /// the hub's own authority, which the app then trusts alone.
    public func match(in chain: [Data]) -> Int? {
        chain.firstIndex { Fingerprint(certificate: $0) == self }
    }

    public init(from decoder: Decoder) throws {
        guard let fingerprint = Fingerprint(try decoder.singleValueContainer().decode(String.self)) else {
            throw BellError.identifier("fingerprint")
        }
        self = fingerprint
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(hex)
    }
}
