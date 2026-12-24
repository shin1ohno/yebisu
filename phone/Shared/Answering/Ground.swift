import BellKit
import Foundation

/// What the app stands on: its files, its keys and its way to a hub. The sample
/// mode replaces all of it and nothing else, so that a UI test runs the same code
/// as the owner's phone.
struct Ground: Sendable {
    let stores: BellStores
    /// Whether this is the sample. Then nothing asks the system for anything:
    /// no permission, no push token, no activity.
    let isSample: Bool
    let transport: @Sendable (Fingerprint, PinnedTransport.Connections) -> any HubTransport
    let signer: @Sendable (DeviceId) -> any AnswerSigner
    let sealKeys: @Sendable () -> [any SealKey]
    /// Whether the keys of a pairing are there. Throws when nobody can tell now.
    let hasKeys: @Sendable (DeviceId) throws -> Bool
    let saveKeys: @Sendable (NewKeys, HostId, DeviceId) throws -> Void
    /// Removes the keys of all pairings but this one.
    let keepKeys: @Sendable (DeviceId?) -> Void

    static func real() throws -> Self {
        Self(
            stores: try AppGroup.stores(), isSample: false,
            transport: { PinnedTransport($0, connections: $1) },
            signer: { DeviceSigner(device: $0) },
            sealKeys: { SealKeys.all() },
            hasKeys: { try KeyRing.hasKeys(for: $0) },
            saveKeys: { try KeyRing.save($0, hub: $1, device: $2) },
            keepKeys: { KeyRing.keep(only: $0) }
        )
    }

    /// Fixed data in a folder that no real pairing uses, without the keychain.
    static func sample(_ scene: SampleScene) throws -> Self {
        let folder = FileManager.default.temporaryDirectory.appending(path: "bell-sample-\(UUID().uuidString)")
        let stores = try BellStores(folder: folder)
        let hub = try SampleHub(scene)
        try hub.prepare(stores)
        return Self(
            stores: stores, isSample: true, transport: { _, _ in hub }, signer: { _ in SampleHub.signer() }, sealKeys: { [] },
            hasKeys: { _ in true }, saveKeys: { _, _, _ in }, keepKeys: { _ in }
        )
    }
}
