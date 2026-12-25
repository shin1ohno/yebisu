import Foundation
import Synchronization
import Testing
@testable import BellKit

extension PushRegistrar {
    /// What the app does with everything that Apple says.
    fileprivate func hear(_ news: PushNews) async {
        note(news)
        await registerNew()
    }
}

struct PushRegistrarTests {
    private final class Hub: HubTransport {
        let sample: SampleHub
        let sent = Mutex<[PushTokens]>([])
        let failures = Mutex(0)

        init(_ time: VirtualTime) throws { sample = try SampleHub(.empty, pace: time.pace) }

        func send(_ request: HubRequest, to address: String) async throws -> HubReply {
            if request.path == "/v1/push" {
                if failures.withLock({ $0 -= 1; return $0 >= 0 }) { return HubReply(status: 503, body: Data()) }
                let tokens = try JSONDecoder().decode(PushTokens.self, from: #require(request.body))
                sent.withLock { $0.append(tokens) }
            }
            return try await sample.send(request, to: address)
        }
    }

    private let time = VirtualTime()
    private let scratch = Scratch()

    private func client(_ hub: Hub) throws -> HubClient {
        let paired = PairedHub(
            hub: SampleWorld.hub, device: SampleWorld.device, fingerprint: Fingerprint(certificate: Data()),
            addresses: AddressBook(["https://10.0.0.1:1"])
        )
        return HubClient(paired, signer: SampleHub.signer(), transport: hub, pace: time.pace)
    }

    private func token(_ byte: UInt8) -> Data { Data(repeating: byte, count: 32) }
    private func hex(_ byte: UInt8) -> String { Hex.encode(token(byte)) }

    /// Each registration replaces the last one, so one token alone would erase
    /// the others.
    @Test func tokensThatComeOneByOneAreSentTogether() async throws {
        let hub = try Hub(time)
        let client = try client(hub)
        let store = try HubStore(folder: scratch.url)
        let registrar = PushRegistrar(environment: .development, pace: time.pace)
        // iOS gives this one at launch, before anybody has paired.
        await registrar.note(.activityStart(token(2)))
        #expect(hub.sent.withLock { $0.isEmpty })
        await registrar.use(client, store: store)
        try await time.run {
            await withTaskGroup(of: Void.self) { group in
                group.addTask { await registrar.register() }
                group.addTask { await registrar.hear(.alert(token(1))) }
                group.addTask { await registrar.hear(.activity(token(3))) }
            }
        }
        let last = try #require(hub.sent.withLock { $0.last })
        #expect((last.alert, last.activityStart, last.activity) == (hex(1), hex(2), hex(3)))
        #expect(last.environment == .development)
        #expect(await registrar.registration.registeredMs != nil)
        #expect(store.registration(of: SampleWorld.device)?.tokens == last)
        // What is registered is what was sent, not what came meanwhile.
        #expect(await registrar.registration.tokens == last)
        // The activity ended: its token must not stay at the hub.
        try await time.run { await registrar.hear(.activity(nil)) }
        #expect(hub.sent.withLock { $0.last?.activity } == nil)
    }

    @Test func aRestartRemembersTokensThatIOSDoesNotRepeat() async throws {
        let hub = try Hub(time)
        let client = try client(hub)
        let store = try HubStore(folder: scratch.url)
        let first = PushRegistrar(environment: .production, pace: time.pace)
        await first.use(client, store: store)
        try await time.run {
            await first.hear(.alert(token(1)))
            await first.hear(.activityStart(token(2)))
            await first.hear(.activity(token(3)))
        }
        let second = PushRegistrar(environment: .production, pace: time.pace)
        await second.use(client, store: store)
        try await time.run { await second.hear(.alert(token(9))) }
        let last = try #require(hub.sent.withLock { $0.last })
        #expect((last.alert, last.activityStart, last.activity) == (hex(9), hex(2), hex(3)))
        // The app looked: the activity of the last run is over.
        try await time.run { await second.hear(.activity(nil)) }
        #expect(hub.sent.withLock { $0.last?.activity } == nil)
        await second.use(client, store: store)
        #expect(await second.registration.tokens.activity == nil)
        // A build for the other service of Apple cannot use any of them.
        let third = PushRegistrar(environment: .development, pace: time.pace)
        await third.use(client, store: store)
        #expect(await third.registration.tokens.alert == nil)
    }

    @Test func itTriesAgainAndSaysWhyItGaveUp() async throws {
        let hub = try Hub(time)
        let client = try client(hub)
        let registrar = PushRegistrar(environment: .development, pace: time.pace)
        await registrar.use(client, store: nil)
        hub.failures.withLock { $0 = 2 }
        try await time.run { await registrar.hear(.alert(token(1))) }
        #expect(hub.sent.withLock { $0.count } == 1)
        #expect(await registrar.problem == nil)
        hub.failures.withLock { $0 = 100 }
        try await time.run { await registrar.hear(.alert(token(2))) }
        #expect((await registrar.problem as? HubRefusal)?.status == 503)
        #expect(await registrar.registration.registeredMs == nil)
        hub.failures.withLock { $0 = 0 }
        try await time.run { await registrar.register() }
        #expect(await registrar.registration.registeredMs != nil)
    }

    /// iOS starts the closed app for the token of an activity that a push started.
    /// Nobody has opened the hub then.
    @Test func aTokenThatComesBeforeTheHubIsOpenGetsThere() async throws {
        let hub = try Hub(time)
        let registrar = PushRegistrar(environment: .production, pace: time.pace)
        let stores = try BellStores(folder: scratch.url)
        try stores.tokens.save(PushTokens(environment: .production, alert: token(1), activityStart: token(2)))
        await registrar.keep(in: stores.tokens)
        await registrar.note(.activity(token(3)))
        await registrar.registerNew()
        #expect(hub.sent.withLock { $0.isEmpty })
        await registrar.use(try client(hub), store: stores.hub)
        try await time.run { await registrar.registerNew() }
        let sent = try #require(hub.sent.withLock { $0 }.only)
        #expect((sent.alert, sent.activityStart, sent.activity) == (hex(1), hex(2), hex(3)))
        #expect(await registrar.registration.registeredMs != nil)
        // Nothing new: nothing to send.
        await registrar.note(.activity(token(3)))
        try await time.run { await registrar.registerNew() }
        #expect(hub.sent.withLock { $0.count } == 1)
    }

    /// iOS may never repeat a token, and the hub may be out of reach until the process
    /// is gone.
    @Test func aTokenTheHubNeverGotOutlivesTheProcess() async throws {
        let hub = try Hub(time)
        let client = try client(hub)
        let stores = try BellStores(folder: scratch.url)
        let first = PushRegistrar(environment: .production, pace: time.pace)
        await first.keep(in: stores.tokens)
        await first.use(client, store: stores.hub)
        try await time.run {
            await first.hear(.alert(token(1)))
            await first.hear(.activityStart(token(2)))
        }
        #expect(await first.registration.registeredMs != nil)
        hub.failures.withLock { $0 = 100 }
        try await time.run { await first.hear(.activityStart(token(5))) }
        #expect(await first.registration.registeredMs == nil)

        hub.failures.withLock { $0 = 0 }
        let second = PushRegistrar(environment: .production, pace: time.pace)
        await second.keep(in: stores.tokens)
        await second.use(client, store: stores.hub)
        try await time.run { await second.registerNew() }
        let last = try #require(hub.sent.withLock { $0.last })
        #expect((last.alert, last.activityStart) == (hex(1), hex(5)))
        // The hub has them, so the next launch need not send them.
        let third = PushRegistrar(environment: .production, pace: time.pace)
        await third.keep(in: stores.tokens)
        await third.use(client, store: stores.hub)
        #expect(await third.registration.registeredMs != nil)
    }

    /// The first launch ends before anybody pairs, and a pairing ends before the next.
    @Test func tokensBelongToTheAppAndNotToAPairing() async throws {
        let stores = try BellStores(folder: scratch.url)
        let first = PushRegistrar(environment: .production, pace: time.pace)
        await first.note(.activityStart(token(2)))
        await first.keep(in: stores.tokens)
        await first.note(.alert(token(1)))
        try stores.forget()
        let hub = try Hub(time)
        let second = PushRegistrar(environment: .production, pace: time.pace)
        await second.keep(in: stores.tokens)
        await second.use(try client(hub), store: stores.hub)
        try await time.run { await second.registerNew() }
        let sent = try #require(hub.sent.withLock { $0.last })
        #expect((sent.alert, sent.activityStart) == (hex(1), hex(2)))
        // A build for the other service of Apple cannot use them.
        let other = PushRegistrar(environment: .development, pace: time.pace)
        await other.keep(in: stores.tokens)
        #expect(await other.registration.tokens == PushTokens(environment: .development))
    }
}

extension Array {
    fileprivate var only: Element? { count == 1 ? first : nil }
}
