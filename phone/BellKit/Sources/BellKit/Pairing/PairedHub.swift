import Foundation

/// What this device keeps about its hub after pairing. It holds no secret: the
/// keys stay in the Secure Enclave.
public struct PairedHub: Codable, Hashable, Sendable {
    public let hub: HostId
    /// This device, as the hub names it.
    public let device: DeviceId
    /// SHA-256 of the hub's certificate authority, the only one accepted.
    public let fingerprint: Fingerprint
    public var addresses: AddressBook

    public init(hub: HostId, device: DeviceId, fingerprint: Fingerprint, addresses: AddressBook) {
        self.hub = hub
        self.device = device
        self.fingerprint = fingerprint
        self.addresses = addresses
    }
}
