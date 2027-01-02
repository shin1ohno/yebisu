import Foundation

/// The paired hub, where the app, the notification extension and the widgets can
/// read it.
///
/// Only the app writes the pairing. The address book and the clock are written
/// by whoever talked to the hub last, in files of their own that name the device
/// they belong to: a late writer can neither bring back a pairing that was
/// removed nor give its addresses to a new one.
public struct HubStore: Sendable {
    public enum Failure: Error, Hashable, Sendable {
        /// There is a pairing, but it cannot be read now, as before the first
        /// unlock after a restart.
        case unreadable
        /// The pairing could not be removed.
        case stillThere
    }

    private struct Note<Value: Codable>: Codable {
        let device: DeviceId
        let value: Value
    }

    private enum File {
        static let hub = "hub.json"
        static let addresses = "addresses.json"
        static let clock = "clock.json"
        static let tokens = "tokens.json"
        static let all = [hub, addresses, clock, tokens]
    }

    private let folder: Folder

    public init(folder: URL) throws {
        self.folder = try Folder(folder)
    }

    /// The pairing with its newest addresses; `nil` when there is none.
    public func load() throws(Failure) -> PairedHub? {
        guard folder.exists(File.hub) else { return nil }
        guard let data = folder.read(File.hub, limit: BoundedJSON.body) else { throw .unreadable }
        // A file nobody can read any more is no pairing.
        guard var hub = try? BoundedJSON.decode(PairedHub.self, from: data) else { return nil }
        if let book: AddressBook = note(File.addresses, of: hub.device) { hub.addresses = book }
        return hub
    }

    /// Keeps a new pairing in place of the last one. The keys must be stored
    /// before: from here on the device counts as paired.
    public func pair(_ hub: PairedHub) throws {
        try folder.write(BoundedJSON.encode(hub), to: File.hub)
    }

    public func forget() throws(Failure) {
        for name in File.all { folder.remove(name) }
        if folder.exists(File.hub) { throw .stillThere }
    }

    public func save(_ addresses: AddressBook, for device: DeviceId) throws {
        try write(addresses, of: device, to: File.addresses)
    }

    /// The last comparison of the clocks, for an extension that has no time to
    /// make one.
    public func clock(for device: DeviceId) -> ClockSample? { note(File.clock, of: device) }

    public func save(_ clock: ClockSample, for device: DeviceId) throws {
        try write(clock, of: device, to: File.clock)
    }

    /// The push tokens as they were registered last.
    public func registration(of device: DeviceId) -> PushRegistration? { note(File.tokens, of: device) }

    public func save(_ registration: PushRegistration, for device: DeviceId) throws {
        try write(registration, of: device, to: File.tokens)
    }

    private func note<Value: Codable>(_ name: String, of device: DeviceId) -> Value? {
        guard let data = folder.read(name, limit: BoundedJSON.body),
              let note = try? BoundedJSON.decode(Note<Value>.self, from: data), note.device == device
        else { return nil }
        return note.value
    }

    private func write(_ value: some Codable, of device: DeviceId, to name: String) throws {
        try folder.write(BoundedJSON.encode(Note(device: device, value: value)), to: name)
    }
}
