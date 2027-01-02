import Foundation

/// What the watch keeps after its iPhone had it enrolled. It holds no secret: the
/// keys stay in the Secure Enclave of the watch.
public struct WatchPairing: Codable, Hashable, Sendable {
    public let hub: HostId
    /// The watch, as the hub names it.
    public let device: DeviceId

    public init(hub: HostId, device: DeviceId) {
        self.hub = hub
        self.device = device
    }
}

public struct WatchPairingStore: Sendable {
    private static let file = "watch.json"
    private let folder: Folder

    public init(folder: URL) throws {
        self.folder = try Folder(folder)
    }

    /// `nil` when the watch was never enrolled.
    public func load() -> WatchPairing? {
        folder.read(Self.file, limit: BoundedJSON.body).flatMap { try? BoundedJSON.decode(WatchPairing.self, from: $0) }
    }

    /// Store the keys first: from here on the watch counts as enrolled.
    public func save(_ pairing: WatchPairing) throws {
        try folder.write(BoundedJSON.encode(pairing), to: Self.file)
    }
}
