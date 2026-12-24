import BellKit
import Foundation

/// What the notification extension and the widgets need of the paired hub. The
/// app itself uses `Bell`.
enum ExtensionHub {
    /// The hub as a client; `nil` when none is paired. Throws before the first
    /// unlock.
    static func client(_ stores: BellStores) throws -> HubClient? {
        guard let paired = try stores.hub.load() else { return nil }
        let client = HubClient(
            paired, signer: DeviceSigner(device: paired.device),
            // The extension may have slept between two pushes.
            transport: PinnedTransport(paired.fingerprint, connections: .fresh)
        )
        let books = client.books
        // Ends with the client.
        Task { for await book in books { try? stores.hub.save(book, for: paired.device) } }
        return client
    }

    /// Tells the hub what this device saw, as far as `limit` allows. What does not
    /// arrive stays for the app.
    static func uploadReceipts(_ stores: BellStores, within limit: Duration) async {
        guard let client = try? client(stores) else { return }
        await withTaskGroup(of: Void.self) { group in
            group.addTask { _ = try? await client.upload(stores.receipts) }
            group.addTask { try? await Task.sleep(for: limit) }
            await group.next()
            group.cancelAll()
        }
        if let clock = await client.clock { try? stores.hub.save(clock, for: client.device) }
    }

    /// The hub's state now, for a widget whose picture is old. It is only drawn: the
    /// app alone writes the list of questions. `nil` when the hub does not answer
    /// within `limit`.
    static func look(_ stores: BellStores, within limit: Duration) async -> (state: HubState, clock: ClockSample?)? {
        guard let client = try? client(stores) else { return nil }
        let state = await withTaskGroup(of: HubState?.self) { group in
            group.addTask { try? await client.call(HubAPI.state(since: nil, wait: .zero)) }
            group.addTask {
                try? await Task.sleep(for: limit)
                return nil
            }
            let first = await group.next() ?? nil
            group.cancelAll()
            return first
        }
        guard let state else { return nil }
        return (state, await client.clock)
    }
}
