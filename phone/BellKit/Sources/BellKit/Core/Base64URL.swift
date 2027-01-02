import Foundation

/// base64url without padding (RFC 4648, section 5), the contract's form of keys,
/// nonces, signatures, tokens and sealed text.
public enum Base64URL {
    public static func encode(_ data: some DataProtocol) -> String {
        Data(data).base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    /// `nil` for anything the host would refuse too: padding, other characters,
    /// or bits left over in the last character.
    public static func decode(_ text: String) -> Data? {
        let plain = text.utf8.allSatisfy { byte in
            switch byte {
            case UInt8(ascii: "a")...UInt8(ascii: "z"), UInt8(ascii: "A")...UInt8(ascii: "Z"),
                 UInt8(ascii: "0")...UInt8(ascii: "9"), UInt8(ascii: "-"), UInt8(ascii: "_"): true
            default: false
            }
        }
        guard plain, text.utf8.count % 4 != 1 else { return nil }
        let standard = text
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        let padding = String(repeating: "=", count: (4 - text.utf8.count % 4) % 4)
        guard let data = Data(base64Encoded: standard + padding), encode(data) == text else { return nil }
        return data
    }

    /// Exactly `length` bytes; another length is refused before decoding.
    static func decode(_ text: String, length: Int, name: String) throws -> Data {
        guard text.utf8.count == (length * 4 + 2) / 3, let data = decode(text), data.count == length else {
            throw BellError.encoding(name)
        }
        return data
    }
}
