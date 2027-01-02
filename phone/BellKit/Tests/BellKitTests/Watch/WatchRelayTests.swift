#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

/// A watch that was removed at the hub is still connected to its iPhone. What the
/// phone tells it decides whether it can read.
struct WatchRelayTests {
    private let time = VirtualTime()
    private let scratch = Scratch()
    private let watch = SoftwareSigner(device: byte(0xEE), presence: nil)

    private var enrolled: EnrolledWatch { EnrolledWatch(device: watch.device, everyday: watch.everyday.publicKey) }

    private func scene(_ watches: [EnrolledWatch]?) async throws -> (HubSession, Tap) {
        let hub = try SampleHub(.list, pace: time.pace)
        let stores = try BellStores(folder: scratch.url)
        try hub.prepare(stores)
        let tap = Tap(hub, time)
        tap.state.withLock { $0.watches = watches }
        let session = await HubSession.open(
            try #require(try stores.hub.load()), signer: SampleHub.signer(), transport: tap, answering: tap,
            stores: stores, keys: { [] }, pace: time.pace
        )
        return (session, tap)
    }

    private func ask(
        _ session: HubSession, as signer: SoftwareSigner? = nil, for hub: HostId = SampleWorld.hub, ageMs: UInt64 = 0
    ) async throws -> WatchReply {
        let nowMs = time.pace.wallMs() - ageMs
        let proof = try await WatchProof.signed(by: signer ?? watch, for: hub, nowMs: nowMs)
        return try await time.run { await session.questions(for: proof, within: .seconds(4)) }
    }

    private func count(_ reply: WatchReply) -> Int? {
        if case let .questions(questions) = reply { questions.entries.count + questions.more } else { nil }
    }

    @Test func onlyAWatchThatTheHubNamesGetsTheQuestions() async throws {
        let (session, tap) = try await scene([enrolled])
        #expect(count(try await ask(session)) == 7)
        // Another key under its identifier, another watch, and a word for another hub.
        let forged = SoftwareSigner(device: watch.device, presence: nil)
        #expect(try await ask(session, as: forged) == .refused(.notEnrolled))
        #expect(try await ask(session, as: SoftwareSigner(device: byte(0xEF), presence: nil)) == .refused(.notEnrolled))
        #expect(try await ask(session, for: Sample.host) == .refused(.notEnrolled))
        #expect(try await ask(session, ageMs: 180_000) == .refused(.failed), "old, and nothing more is known")
        // The owner removes it, and the next question of the watch is its last.
        tap.state.withLock { $0.watches = [] }
        #expect(try await ask(session) == .refused(.notEnrolled))
    }

    /// Two requests over two connections: the hub answered the first one before the
    /// removal, and its bytes come last.
    @Test func aStateFromBeforeTheRemovalThatComesLateChangesNothing() async throws {
        let (session, tap) = try await scene([enrolled])
        #expect(count(try await ask(session)) == 7)
        let feed = await session.feed
        tap.state.withLock { $0.late = .seconds(3) }
        let polls = tap.count("/v1/state")
        let late = Task { await feed.look(within: .seconds(5)) }
        // Until its bytes are made, and only then.
        while tap.count("/v1/state") == polls { try await Task.sleep(for: .milliseconds(5)) }
        tap.state.withLock { ($0.late, $0.watches) = (.zero, []) }
        #expect(try await ask(session) == .refused(.notEnrolled))
        try await time.run { [time] in try await time.sleep(.seconds(4)) }
        await late.value
        tap.state.withLock { $0.failure = .notConnected }
        #expect(try await ask(session) == .refused(.notEnrolled))
    }

    /// The same for the phone itself: its list was emptied, and stays so.
    @Test func aLateStateDoesNotFillTheListOfARemovedPhone() async throws {
        let (session, tap) = try await scene([enrolled])
        #expect(count(try await ask(session)) == 7)
        let feed = await session.feed
        tap.state.withLock { $0.late = .seconds(3) }
        let polls = tap.count("/v1/state")
        let late = Task { await feed.look(within: .seconds(5)) }
        while tap.count("/v1/state") == polls { try await Task.sleep(for: .milliseconds(5)) }
        tap.state.withLock { ($0.late, $0.isRemoved) = (.zero, true) }
        #expect(try await ask(session) == .refused(.notPaired))
        try await time.run { [time] in try await time.sleep(.seconds(4)) }
        await late.value
        let now = await session.snapshot
        #expect(now.status == .notPaired && now.inbox.open.isEmpty)
    }

    @Test func aRemovedPhoneHasNothingForItsWatch() async throws {
        let (session, tap) = try await scene([enrolled])
        #expect(count(try await ask(session)) == 7)
        tap.state.withLock { $0.isRemoved = true }
        #expect(try await ask(session) == .refused(.notPaired))
    }

    @Test func anOlderHubSaysNothingAndSoDoesThePhone() async throws {
        let (session, _) = try await scene(nil)
        #expect(try await ask(session) == .refused(.failed))
    }

    /// Pushes bring new questions while the hub is out of reach, so what it said about
    /// the watch before counts for a short time only.
    @Test func withoutTheHubItsLastWordIsSoonOver() async throws {
        let (session, tap) = try await scene([enrolled])
        tap.state.withLock { $0.failure = .notConnected }
        #expect(try await ask(session) == .refused(.failed), "the hub has not said anything")
        tap.state.withLock { $0.failure = nil }
        #expect(count(try await ask(session)) == 7)
        tap.state.withLock { $0.failure = .notConnected }
        #expect(count(try await ask(session)) == 7)
        try await time.run { [time] in try await time.sleep(HubFeed.wordCounts + .seconds(1)) }
        #expect(try await ask(session) == .refused(.failed))
    }

    /// The owner removes the watch while its phone cannot reach the hub. Apple still
    /// brings the phone a new question, and the watch must not read it there.
    @Test func whatAPushBringsWaitsForTheHubsWordAboutTheWatch() async throws {
        let (session, tap) = try await scene([enrolled])
        #expect(count(try await ask(session)) == 7)
        let feed = await session.feed
        let push = { (number: UInt8) in
            let card = try Sample.card(number, askedMs: self.time.pace.wallMs())
            await feed.take(Sample.alert(.ask(card), number, seq: 9_000_000_000_000 + UInt64(number), nowMs: self.time.pace.wallMs()))
        }
        // With a hub that answers a push makes no difference.
        try await push(100)
        #expect(count(try await ask(session)) != nil)
        tap.state.withLock { ($0.failure, $0.watches) = (.notConnected, []) }
        #expect(count(try await ask(session)) != nil, "nothing new has come")
        try await push(101)
        #expect(try await ask(session) == .refused(.failed))
        tap.state.withLock { $0.failure = nil }
        #expect(try await ask(session) == .refused(.notEnrolled))
    }

    /// The hub's reply from before the removal is slower than the push with a question
    /// from after it, and then the hub is gone.
    @Test func aReplyFromBeforeAPushSaysNothingAboutTheWatch() async throws {
        let (session, tap) = try await scene([enrolled])
        #expect(count(try await ask(session)) == 7)
        let feed = await session.feed
        tap.state.withLock { $0.late = .seconds(3) }
        let polls = tap.count("/v1/state")
        let late = Task { await feed.look(within: .seconds(5)) }
        while tap.count("/v1/state") == polls { try await Task.sleep(for: .milliseconds(5)) }
        tap.state.withLock { ($0.late, $0.watches, $0.failure) = (.zero, [], .notConnected) }
        let card = try Sample.card(101, askedMs: time.pace.wallMs())
        await feed.take(Sample.alert(.ask(card), 101, seq: 9_000_000_000_001, nowMs: time.pace.wallMs()))
        try await time.run { [time] in try await time.sleep(.seconds(4)) }
        await late.value
        #expect(try await ask(session) == .refused(.failed))
    }

    @Test func aWatchThatWasJustEnrolledNeedNotWait() async throws {
        let (session, tap) = try await scene([])
        #expect(try await ask(session) == .refused(.notEnrolled))
        let seal = P256.KeyAgreement.PrivateKey().publicKey
        await session.enrolled(WatchKeys(name: "Watch", everyday: watch.everyday.publicKey, seal: seal), as: watch.device)
        tap.state.withLock { $0.failure = .notConnected }
        #expect(count(try await ask(session)) == 7)
    }

    /// The bytes of `GET /v1/state` in docs/bell-api.md.
    @Test func theHubsWordsAboutWatchesAreUnderstood() throws {
        let point = Base64URL.encode(watch.everyday.publicKey.x963Representation)
        let known = #"{"device":"\#(watch.device.hex)","keys":{"everyday":"\#(point)"}}"#
        let state = { (watches: String) in
            #"{"v":1,"rev":1,"now_ms":1,"cards":[],"hosts":[],"recent":[]\#(watches)}"#
        }
        let said = { try JSONDecoder().decode(HubState.self, from: Data(state($0).utf8)).watches }
        #expect(try said("") == nil)
        #expect(try said(#","watches":[]"#) == [])
        #expect(try said(",\"watches\":[{\"device\":1},\(known)]") == [enrolled], "one that is broken is left out")
    }
}
