#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation

/// `label || 0x00 || len32(field) || field ...`: every hash and signature is made
/// over this layout, so no two different field lists share their bytes.
public struct Framed: Sendable {
    public enum Label: String, Sendable {
        case card = "yebisu-bell-card-v1"
        case answer = "yebisu-bell-answer-v1"
        case receipt = "yebisu-bell-receipt-v1"
        case session = "yebisu-bell-session-v1"
        /// The six digits a person compares while pairing.
        case pair = "yebisu-bell-pair-v1"
        /// The keys of a new device, for the hosts behind the hub.
        case endorse = "yebisu-bell-endorse-v1"
        /// A watch asks its iPhone for the questions.
        case watch = "yebisu-bell-watch-v1"
    }

    public private(set) var data: Data

    public init(_ label: Label) {
        data = Data(label.rawValue.utf8)
        data.append(0)
    }

    public mutating func bytes(_ field: some Collection<UInt8>) {
        // Every type limits its fields far below 4 GiB.
        append(UInt32(clamping: field.count))
        data.append(contentsOf: field)
    }

    /// The bytes as they are: Swift compares strings by meaning, a hash does not.
    public mutating func text(_ field: String) {
        bytes(field.utf8)
    }

    public mutating func u8(_ field: UInt8) {
        bytes(CollectionOfOne(field))
    }

    public mutating func flag(_ field: Bool) {
        u8(field ? 1 : 0)
    }

    /// The length of a list whose limit is far below 256.
    public mutating func count(_ length: Int) {
        u8(UInt8(clamping: length))
    }

    public mutating func u64(_ field: UInt64) {
        bytes((0..<8).reversed().map { UInt8(truncatingIfNeeded: field >> ($0 * 8)) })
    }

    public var sha256: [UInt8] { Self.sha256(data) }

    public static func sha256(_ data: some DataProtocol) -> [UInt8] {
        Array(SHA256.hash(data: data))
    }

    private mutating func append(_ length: UInt32) {
        for shift in [24, 16, 8, 0] { data.append(UInt8(truncatingIfNeeded: length >> UInt32(shift))) }
    }
}
