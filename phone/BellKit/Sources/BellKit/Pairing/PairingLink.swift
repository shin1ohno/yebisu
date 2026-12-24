import Foundation

/// The hub's pairing code: `https://ADDRESS:PORT/pair#t=TOKEN&fp=FINGERPRINT`.
/// The token and the fingerprint follow the `#`, so no server ever sees them.
public struct PairingLink: Equatable, Sendable {
    /// `https://ADDRESS:PORT`.
    public let address: String
    /// Works once and for a minute.
    public let token: String
    /// The hub's certificate authority, which this device pins.
    public let fingerprint: Fingerprint

    public enum Problem: Error, Equatable, Sendable {
        case notALink
        case notHTTPS
        case notAPairingCode
        case damaged

        public var message: String {
            switch self {
            case .notALink, .notAPairingCode: "yebisu-bell のペアリングコードではありません。"
            case .notHTTPS: "安全でないリンクは使えません。"
            case .damaged: "コードが途中で切れています。もう一度読み取ってください。"
            }
        }
    }

    private static let longest = 512

    /// Reads a scanned or pasted link; spaces around it are allowed.
    public init(_ text: String) throws(Problem) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.utf8.count <= Self.longest, let link = URLComponents(string: text), let host = link.host, !host.isEmpty
        else { throw .notALink }
        guard link.scheme?.lowercased() == "https", link.user == nil, link.password == nil else { throw .notHTTPS }
        guard link.path == "/pair", link.query == nil else { throw .notAPairingCode }

        var origin = link
        origin.path = ""
        origin.fragment = nil
        guard let address = origin.string.flatMap(AddressBook.origin) else { throw .notALink }

        var values: [Substring: Substring] = [:]
        for pair in (link.fragment ?? "").split(separator: "&") {
            let sides = pair.split(separator: "=", maxSplits: 1)
            guard sides.count == 2, values.updateValue(sides[1], forKey: sides[0]) == nil else { throw .damaged }
        }
        guard let token = values["t"].map(String.init), Base64URL.decode(token)?.count == PairingCode.secret,
              let fingerprint = values["fp"].flatMap({ Fingerprint(String($0)) })
        else { throw .damaged }

        self.address = address
        self.token = token
        self.fingerprint = fingerprint
    }
}
