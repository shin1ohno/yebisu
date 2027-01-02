import Foundation

/// The hub's addresses, best first, and the one that answered last. It is saved,
/// because a press on a notice wakes an app that remembers nothing.
public struct AddressBook: Codable, Hashable, Sendable {
    /// As many as a hub gives out.
    public static let limit = 8

    public private(set) var addresses: [String]
    public private(set) var lastGood: String?

    public init(_ addresses: [String] = []) {
        self.addresses = Self.usable(addresses)
    }

    /// The order to try them in.
    public var ordered: [String] {
        guard let lastGood, addresses.contains(lastGood) else { return addresses }
        return [lastGood] + addresses.filter { $0 != lastGood }
    }

    public mutating func answered(_ address: String) {
        if addresses.contains(address) { lastGood = address }
    }

    /// Takes the hub's current list, which came from the address `source`. That
    /// one stays even when it is not listed, because it is known to work.
    public mutating func update(_ addresses: [String], from source: String) {
        let kept = Self.usable(addresses)
        let source = Self.usable([source])
        self.addresses = kept.contains(where: source.contains) ? kept : kept.prefix(Self.limit - source.count) + source
        lastGood = source.first
    }

    private static func usable(_ addresses: [String]) -> [String] {
        var kept: [String] = []
        for address in addresses {
            guard let address = origin(address), !kept.contains(address) else { continue }
            kept.append(address)
        }
        return Array(kept.prefix(limit))
    }

    /// `https://HOST:PORT`, or `nil` for anything that carries more.
    static func origin(_ text: String) -> String? {
        guard text.utf8.count <= 256, let url = URLComponents(string: text), url.scheme?.lowercased() == "https",
              let host = url.host, !host.isEmpty, url.user == nil, url.password == nil,
              url.path.isEmpty || url.path == "/", url.query == nil, url.fragment == nil,
              url.port.map({ (1...65_535).contains($0) }) ?? true
        else { return nil }
        // An IPv6 host keeps its brackets in an origin.
        let name = host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
        return "https://\(name)\(url.port.map { ":\($0)" } ?? "")"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(try c.decode([String].self, forKey: .addresses))
        lastGood = try c.decodeIfPresent(String.self, forKey: .lastGood)
    }

    private enum CodingKeys: String, CodingKey { case addresses, lastGood }
}
