#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Synchronization
import Testing
@testable import BellKit

/// Counts what goes to a hub, and holds or breaks it when a test wants.
private final class Tap: HubTransport {
    struct State {
        var paths: [String] = []
        var answers: [Data] = []
        var hold: Duration = .zero
        var failure: TransportFailure?
    }

    let hub: SampleHub
    let time: VirtualTime
    let state = Mutex(State())

    init(_ hub: SampleHub, _ time: VirtualTime) { (self.hub, self.time) = (hub, time) }

    func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        let (hold, failure) = state.withLock { state in
            state.paths.append(String(request.path.prefix { $0 != "?" }))
            if request.path == "/v1/answer", let body = request.body { state.answers.append(body) }
            return (state.hold, state.failure)
        }
        try await time.sleep(hold)
        let reply = failure == .notConnected ? nil : try await hub.send(request, to: address)
        if let failure { throw failure }
        return try #require(reply)
    }

    func count(_ path: String) -> Int { state.withLock { $0.paths.count { $0 == path } } }
}

struct HubSessionTests {
    private let time = VirtualTime()
    private let scratch = Scratch()
    private let key = P256.KeyAgreement.PrivateKey()

    private func session(_ scene: SampleScene) async throws -> (HubSession, Tap, BellStores) {
        let hub = try SampleHub(scene, pace: time.pace)
        let stores = try BellStores(folder: scratch.url)
        if try stores.hub.load() == nil { try hub.prepare(stores) }
        let tap = Tap(hub, time)
        let key = key
        let session = await HubSession.open(
            try #require(try stores.hub.load()), signer: SampleHub.signer(), transport: tap, answering: tap, stores: stores,
            keys: { [SoftwareSealKey(hub: Sample.host, key: key)] }, pace: time.pace
        )
        return (session, tap, stores)
    }

    private func press(_ item: QuestionInbox.Item, on surface: Surface = .notice, push: PushId? = nil) throws -> AnswerDesk.Press {
        let card = try #require(item.card)
        let deny = try #require(card.choices.first { $0.effect == .deny })
        return AnswerDesk.Press(try #require(card.answer(picking: deny.id)), for: card, on: surface, gate: .none, push: push)
    }

    /// Nothing leaves the device for a button whose question had just appeared.
    @Test func anActivityPressNeedsAQuestionThatWasThere() async throws {
        let (session, tap, _) = try await session(.list)
        try await time.run {
            let item = try #require(await session.look().inbox.open.first { $0.card?.choices.contains { $0.effect == .deny } == true })
            let deny = try press(item, on: .activity)
            let nowMs = time.pace.wallMs()
            let pressed = { (shownFor: UInt64) in
                let since = ActivitySight.Since(question: item.question, drawnMs: nowMs - shownFor, madeMs: nowMs - shownFor)
                return AnswerDesk.Press(
                    deny.content, for: deny.card, on: .activity, gate: .unlockedDevice,
                    activity: ActivityPress(since: since, atMs: nowMs, launchedMs: 0)
                )
            }
            #expect(await session.answers.answer(deny).end == .unsigned(.justChanged))
            #expect(await session.answers.answer(pressed(400)).end == .unsigned(.justChanged))
            #expect(tap.count("/v1/answer") == 0)
            #expect(await session.snapshot.inbox.item(item.question)?.standing == .open)
            #expect(await session.answers.answer(pressed(4_000)).end == .decided(.applied))
            #expect(tap.count("/v1/answer") == 1)
        }
    }

    @Test func anAppInFrontFollowsTheHub() async throws {
        let (session, tap, stores) = try await session(.list)
        try await time.run {
            var states = await session.snapshots().makeAsyncIterator()
            await session.activate()
            while let state = await states.next(), state.status != .online {}
            #expect(await session.snapshot.inbox.open.count == 7)
            await session.deactivate()
        }
        // The next launch, and the widgets, know them without a network.
        #expect(stores.questions.saved().open.count == 7)
        #expect(try stores.hub.load()?.addresses.lastGood != nil)
        #expect(stores.hub.clock(for: SampleWorld.device) != nil)
        // Nothing polls in the background.
        let polls = tap.count("/v1/state")
        try await time.run { try await time.sleep(.seconds(120)) }
        #expect(tap.count("/v1/state") == polls)
    }

    @Test func oneLookEndsByItself() async throws {
        let (session, tap, _) = try await session(.list)
        let state = try await time.run { await session.look() }
        #expect(state.inbox.open.count == 7 && state.status == .online)
        let polls = tap.count("/v1/state")
        try await time.run { try await time.sleep(.seconds(120)) }
        #expect(tap.count("/v1/state") <= polls + 1)
    }

    @Test func aLookWithoutANetworkEndsInTime() async throws {
        let (session, _, _) = try await session(.offline)
        let began = time.now
        let state = try await time.run { await session.look(within: .seconds(5)) }
        #expect(time.now - began <= .seconds(6))
        #expect(state.inbox.open.map(\.question) == [SampleScene.offline.question])
    }

    /// The extension kept a push while the app was closed; a press wakes the app.
    @Test func aPushOfAClosedAppIsKnownAtOnceAndItsFileGoes() async throws {
        let stores = try BellStores(folder: scratch.url)
        try SampleHub(.empty, pace: time.pace).prepare(stores)
        let alert = Sample.alert(.ask(try Sample.card(1)), 1)
        try stores.questions.add(SealedAlert(push: alert.push, sealed: seal(plaintext(alert), to: key.publicKey)), opened: alert, atMs: start)
        let (session, tap, _) = try await session(.empty)
        #expect(await session.snapshot.inbox.item(byte(1))?.card != nil)
        #expect(tap.state.withLock { $0.paths }.isEmpty)
        #expect(stores.questions.waiting(keys: [SoftwareSealKey(hub: Sample.host, key: key)]).isEmpty)
        #expect(stores.questions.saved().item(byte(1))?.card != nil)
    }

    /// A push that arrives while an inbox is being saved must be in the next one.
    @Test func noPushIsLostBetweenTheFiles() async throws {
        let (session, _, stores) = try await session(.empty)
        let keys: [any SealKey] = [SoftwareSealKey(hub: Sample.host, key: key)]
        let alerts = try (1...40).map { Sample.alert(.ask(try Sample.card(UInt8($0))), UInt8($0), seq: UInt64($0), open: 40) }
        try await time.run {
            try await withThrowingTaskGroup(of: Void.self) { group in
                for alert in alerts {
                    let sealed = try seal(plaintext(alert), to: key.publicKey)
                    group.addTask {
                        try stores.questions.add(SealedAlert(push: alert.push, sealed: sealed), opened: alert, atMs: start)
                        await session.takePushes()
                        // What a reader sees at any moment has this question.
                        #expect(stores.questions.current(keys: keys).item(alert.question) != nil)
                    }
                }
                try await group.waitForAll()
            }
        }
        #expect(stores.questions.waiting(keys: keys).isEmpty)
        #expect(stores.questions.saved().open.count == 40)
    }

    /// iOS may stop the process as soon as the handler of a push returns. The
    /// priorities differ, so that the second push overtakes the save of the first.
    @Test func aTakenPushIsOnDiskWhenTheHandlerReturns() async throws {
        let (session, _, stores) = try await session(.empty)
        for round in 0..<60 {
            let pushes = try (0..<2).map { index in
                let number = UInt8(round * 2 + index + 1)
                let alert = Sample.alert(.ask(try Sample.card(number)), number, seq: UInt64(number))
                return SealedAlert(push: alert.push, sealed: try seal(plaintext(alert), to: key.publicKey))
            }
            let handlers = zip(pushes, [TaskPriority.background, .high]).map { push, priority in
                Task(priority: priority) {
                    let alert = await session.take(push)
                    return alert.flatMap { stores.questions.saved().item($0.question) } != nil
                }
            }
            for handler in handlers.reversed() { #expect(await handler.value, "round \(round)") }
        }
    }

    // MARK: Answers

    @Test func anAnswerIsSentOnceHoweverOftenItIsPressed() async throws {
        let (session, tap, stores) = try await session(.approval)
        let item = try await time.run { try #require(await session.look().inbox.open.first) }
        let press = try press(item, push: byte(3))
        tap.state.withLock { $0.hold = .milliseconds(300) }
        let reports = try await time.run {
            await withTaskGroup(of: AnswerReport.self) { group in
                for _ in 0..<5 { group.addTask { await session.answers.answer(press) } }
                return await group.reduce(into: []) { $0.append($1) }
            }
        }
        #expect(Set(reports) == [AnswerReport(.decided(.applied))])
        #expect(Set(tap.state.withLock { $0.answers }).count == 1)
        #expect(await session.snapshot.inbox.item(item.question)?.standing == .ended(.answered))
        #expect(stores.ledger.standing(of: item.question) == .ended(.answered))
        #expect(stores.receipts.waiting == 1)
    }

    @Test func anAnswerThatCannotLeaveMayBeGivenAgain() async throws {
        let (session, tap, _) = try await session(.approval)
        let item = try await time.run { try #require(await session.look().inbox.open.first) }
        let press = try press(item)
        tap.state.withLock { $0.failure = .notConnected }
        let began = time.now
        let report = try await time.run { await session.answers.answer(press) }
        #expect(report.end == .notSent && report.mayAnswerAgain)
        #expect(time.now - began <= .seconds(16))
        #expect(await session.snapshot.inbox.item(item.question)?.standing == .open)
        #expect(await session.answers.sendAgain(item.question) == nil)
        tap.state.withLock { $0.failure = nil }
        let second = try await time.run { await session.answers.answer(press) }
        #expect(second.end == .decided(.applied))
    }

    /// The host has decided and its reply was lost. Only the same envelope may
    /// ask again, and it gets the first result.
    @Test func anUndecidedAnswerIsAskedAboutWithTheSameEnvelope() async throws {
        let (session, tap, _) = try await session(.approval)
        let item = try await time.run { try #require(await session.look().inbox.open.first) }
        let press = try press(item)
        tap.state.withLock { $0.failure = .interrupted }
        let report = try await time.run { await session.answers.answer(press) }
        #expect(report.end == .undecided)
        #expect(await session.snapshot.inbox.item(item.question)?.standing == .undecided)
        #expect(await session.answers.maySendAgain(item.question))
        tap.state.withLock { $0.failure = nil }
        let again = try await time.run { await session.answers.sendAgain(item.question) }
        #expect(again?.end == .decided(.applied))
        #expect(Set(tap.state.withLock { $0.answers }).count == 1)
        #expect(await session.answers.maySendAgain(item.question) == false)
    }

    @Test func whatNeedsTheAppIsNotSignedElsewhere() async throws {
        let (session, tap, stores) = try await session(.highrisk)
        let item = try await time.run { try #require(await session.look().inbox.open.first) }
        let card = try #require(item.card)
        let allow = try #require(card.answer(picking: "c1"))
        for surface in [Surface.notice, .activity] {
            let since = ActivitySight.Since(question: card.question, drawnMs: 0, madeMs: 0)
            let press = AnswerDesk.Press(
                allow, for: card, on: surface, gate: .unlockedDevice, push: byte(4),
                activity: ActivityPress(since: since, atMs: time.pace.wallMs(), launchedMs: 0)
            )
            let report = try await time.run { await session.answers.answer(press) }
            #expect(report.end == .unsigned(.needsApp))
        }
        let blind = AnswerDesk.Press(allow, for: card, on: .app, gate: .unlockedDevice)
        #expect(try await time.run { await session.answers.answer(blind) }.end == .unsigned(.needsEvidence))
        // Nothing left the device, so no receipt says that somebody answered.
        #expect(tap.count("/v1/answer") == 0 && stores.receipts.waiting == 0)
        let evidence = try await time.run { try await session.client.call(HubAPI.evidence(for: card)) }
        let read = AnswerDesk.Press(allow, for: card, on: .app, gate: .unlockedDevice, evidence: evidence)
        #expect(try await time.run { await session.answers.answer(read) }.end == .decided(.applied))
    }

    @Test func theWatchsEnvelopeTravelsUnchanged() async throws {
        let (session, tap, _) = try await session(.approval)
        let item = try await time.run { try #require(await session.look().inbox.open.first) }
        let press = try press(item, on: .watchApp)
        let envelope = try await AnswerSigning(signer: SoftwareSigner(device: byte(0xEE), presence: nil))
            .sign(press.content, for: press.card, on: .watchApp, gate: .unlockedWatch, nowMs: start)
        let reports = try await time.run {
            async let first = session.answers.carry(envelope)
            async let second = session.answers.carry(envelope)
            return await [first, second]
        }
        #expect(reports.allSatisfy { $0.end == .decided(.applied) })
        #expect(try tap.state.withLock { try $0.answers.allSatisfy { try $0 == envelope.encoded() } })
    }

    @Test func aClosedSessionWritesNothingMore() async throws {
        let (session, _, stores) = try await session(.list)
        _ = try await time.run { await session.look() }
        let states = await session.snapshots()
        try await time.run {
            await session.close()
            for await _ in states {}
        }
        try stores.forget()
        // An extension or a push that comes late must not bring anything back.
        let late = Sample.alert(.ask(try Sample.card(9)), 9)
        let push = SealedAlert(push: late.push, sealed: try seal(plaintext(late), to: key.publicKey))
        try await time.run {
            await session.take(push)
            await session.takePushes()
            _ = await session.look()
        }
        #expect(stores.questions.saved() == QuestionInbox())
        #expect(try stores.hub.load() == nil)
    }
}
