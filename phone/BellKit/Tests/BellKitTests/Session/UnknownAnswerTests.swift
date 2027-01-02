#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

/// An answer whose reply was lost may have been applied. Nothing that happens on this
/// device may turn that into "it did not arrive", and no second press may compete
/// with it.
struct UnknownAnswerTests {
    private let time = VirtualTime()
    private let scratch = Scratch()

    /// One question that asks for a permission, seen by the phone, and the way to a hub.
    private struct Scene {
        let session: HubSession
        let tap: Tap
        let stores: BellStores
        let card: Card

        var question: QuestionId { card.question }
        var requests: [RequestId] {
            get throws { try tap.state.withLock { try $0.answers.map { try AnswerEnvelope.decode($0).request } } }
        }

        func press(_ effect: CardChoice.Effect, on surface: Surface = .notice, nowMs: UInt64) throws -> AnswerDesk.Press {
            let choice = try #require(card.choices.first { $0.effect == effect })
            let since = ActivitySight.Since(question: question, drawnMs: nowMs - 4_000, madeMs: nowMs - 4_000)
            return AnswerDesk.Press(
                try #require(card.answer(picking: choice.id)), for: card, on: surface, gate: .unlockedDevice,
                activity: surface == .activity ? ActivityPress(since: since, atMs: nowMs, launchedMs: 0) : nil
            )
        }

        func standing() async -> QuestionInbox.Standing? { await session.snapshot.inbox.item(question)?.standing }

        /// What the owner's watch gets from this phone.
        func wristCount() async -> Int {
            WatchQuestions(await session.snapshot.inbox, of: SampleWorld.hub, hubNowMs: start).entries.count
        }
    }

    private func open(_ tap: Tap, _ stores: BellStores) async throws -> HubSession {
        await HubSession.open(
            try #require(try stores.hub.load()), signer: SampleHub.signer(), transport: tap, answering: tap, stores: stores,
            keys: { [] }, pace: time.pace
        )
    }

    private func scene() async throws -> Scene {
        let hub = try SampleHub(.approval, pace: time.pace)
        let stores = try BellStores(folder: scratch.url)
        try hub.prepare(stores)
        let tap = Tap(hub, time)
        let session = try await open(tap, stores)
        let card = try await time.run { try #require(await session.look().inbox.open.first?.card) }
        return Scene(session: session, tap: tap, stores: stores, card: card)
    }

    private func answer(
        _ scene: Scene, _ effect: CardChoice.Effect, on surface: Surface = .notice
    ) async throws -> AnswerReport {
        let press = try scene.press(effect, on: surface, nowMs: time.pace.wallMs())
        return try await time.run { await scene.session.answers.answer(press) }
    }

    /// An answer signed by the owner's watch.
    private func watchEnvelope(_ scene: Scene, _ effect: CardChoice.Effect) async throws -> AnswerEnvelope {
        let press = try scene.press(effect, on: .watchApp, nowMs: start)
        return try await AnswerSigning(signer: SoftwareSigner(device: byte(0xEE), presence: nil))
            .sign(press.content, for: scene.card, on: .watchApp, gate: .unlockedWatch, nowMs: start)
    }

    private func set(_ scene: Scene, _ failure: TransportFailure?, losesRequests: Bool = false, answer: HubReply? = nil) {
        scene.tap.state.withLock { ($0.failure, $0.losesRequests, $0.answer) = (failure, losesRequests, answer) }
    }

    // MARK: Asking again

    /// The allow was applied and its reply lost, because the network went away. It is
    /// still away when the person asks again.
    @Test func askingWithoutANetworkTakesNothingBack() async throws {
        let scene = try await scene()
        set(scene, .interrupted)
        #expect(try await answer(scene, .allow).end == .undecided)
        set(scene, .notConnected)
        let again = try await time.run { await scene.session.answers.sendAgain(scene.question) }
        #expect(again?.end == .undecided && again?.mayAnswerAgain == false)
        #expect(await scene.standing() == .undecided)
        #expect(await scene.session.answers.maySendAgain(scene.question))
        set(scene, nil)
        #expect(try await time.run { await scene.session.answers.sendAgain(scene.question) }?.end == .decided(.applied))
        #expect(Set(try scene.requests).count == 1)
        #expect(await scene.standing() == .ended(.answered))
    }

    /// The hub looks at the device before it looks for what it decided.
    @Test func aRefusalOfTheHubTakesNothingBackEither() async throws {
        let scene = try await scene()
        set(scene, .interrupted)
        #expect(try await answer(scene, .allow).end == .undecided)
        let hex = try #require(try scene.requests.first).hex
        let unauthorized = #"{"v":1,"request":"\#(hex)","question":"\#(scene.question.hex)","result":"unauthorized","detail":null,"now_ms":1}"#
        for reply in [
            HubReply(status: 400, body: Data(#"{"v":1,"error":"malformed"}"#.utf8)), HubReply(status: 503, body: Data()),
            HubReply(status: 200, body: Data(unauthorized.utf8)),
        ] {
            set(scene, nil, answer: reply)
            #expect(try await time.run { await scene.session.answers.sendAgain(scene.question) }?.end == .undecided, "\(reply.status)")
            #expect(await scene.standing() == .undecided)
        }
    }

    @Test func theWatchsRepeatedEnvelopeTakesNothingBack() async throws {
        let scene = try await scene()
        let envelope = try await watchEnvelope(scene, .allow)
        set(scene, .interrupted)
        #expect(try await time.run { await scene.session.answers.carry(envelope) }.end == .undecided)
        set(scene, .notConnected)
        #expect(try await time.run { await scene.session.answers.carry(envelope) }.end == .undecided)
        #expect(await scene.standing() == .undecided)
        // The watch relies on this: it drops its own envelope when the list has the question.
        #expect(await scene.wristCount() == 0)
        set(scene, nil)
        #expect(try await time.run { await scene.session.answers.carry(envelope) }.end == .decided(.applied))
    }

    @Test func theWatchsFailureTakesNothingBackOfThePhones() async throws {
        let scene = try await scene()
        set(scene, .interrupted)
        #expect(try await answer(scene, .allow).end == .undecided)
        let deny = try await watchEnvelope(scene, .deny)
        set(scene, .notConnected)
        #expect(try await time.run { await scene.session.answers.carry(deny) }.end == .undecided)
        #expect(await scene.standing() == .undecided)
        #expect(await scene.wristCount() == 0)
        set(scene, nil)
        #expect(try await time.run { await scene.session.answers.sendAgain(scene.question) }?.end == .decided(.applied))
    }

    /// Both ends are unknown. The newest is asked about first, so that an older answer
    /// which never arrived cannot count now, and then the one that did count.
    @Test func ofTwoUnknownAnswersTheLastWordGoesFirst() async throws {
        let scene = try await scene()
        set(scene, .interrupted)
        #expect(try await answer(scene, .allow).end == .undecided)
        let deny = try await watchEnvelope(scene, .deny)
        set(scene, .interrupted, losesRequests: true)
        #expect(try await time.run { await scene.session.answers.carry(deny) }.end == .undecided)
        set(scene, nil)
        let before = try scene.requests
        let end = try await time.run { await scene.session.answers.sendAgain(scene.question) }
        #expect(end?.end == .decided(.applied))
        #expect(try scene.requests.dropFirst(before.count) == [deny.request, before[0]])
    }

    @Test func aFirstAnswerThatNeverArrivedDoesNotComeBeforeTheLastWord() async throws {
        let scene = try await scene()
        set(scene, .interrupted, losesRequests: true)
        #expect(try await answer(scene, .allow).end == .undecided)
        let deny = try await watchEnvelope(scene, .deny)
        #expect(try await time.run { await scene.session.answers.carry(deny) }.end == .undecided)
        set(scene, nil)
        let before = try scene.requests.count
        #expect(try await time.run { await scene.session.answers.sendAgain(scene.question) }?.end == .decided(.applied))
        #expect(try scene.requests.dropFirst(before) == [deny.request])
        #expect(await scene.session.answers.sendAgain(scene.question) == nil)
    }

    // MARK: A second press

    @Test(arguments: [Surface.notice, .activity])
    func theSamePressAgainSendsTheSameEnvelope(_ surface: Surface) async throws {
        let scene = try await scene()
        set(scene, .interrupted)
        #expect(try await answer(scene, .allow, on: surface).end == .undecided)
        set(scene, .notConnected)
        #expect(try await answer(scene, .allow, on: surface).end == .undecided)
        set(scene, nil)
        #expect(try await answer(scene, .allow, on: surface).end == .decided(.applied))
        #expect(Set(try scene.requests).count == 1)
    }

    /// Neither "another device was faster" nor a second envelope, and the allow does
    /// not go out again for a press that denies.
    @Test(arguments: [Surface.notice, .activity])
    func anotherPressBesideAnAppliedAnswerSendsNothing(_ surface: Surface) async throws {
        let scene = try await scene()
        set(scene, .interrupted)
        #expect(try await answer(scene, .allow, on: surface).end == .undecided)
        let before = try scene.requests.count
        for failure in [TransportFailure.notConnected, nil, nil] {
            set(scene, failure)
            #expect(try await answer(scene, .deny, on: surface).end == .undecided)
        }
        #expect(try scene.requests.count == before)
        #expect(try await answer(scene, .allow, on: surface).end == .decided(.applied))
    }

    /// The hub was asked after the first answer and still waits: only the last word
    /// may count now.
    @Test func anotherPressCountsWhenTheFirstDidNotArrive() async throws {
        let scene = try await scene()
        set(scene, .interrupted, losesRequests: true)
        #expect(try await answer(scene, .allow).end == .undecided)
        let allow = try #require(try scene.requests.last)
        set(scene, nil)
        let before = try scene.requests.count
        #expect(try await answer(scene, .deny).end == .decided(.applied))
        let sent = try scene.requests.dropFirst(before)
        #expect(sent.count == 1 && sent.first != allow)
        #expect(await scene.session.answers.sendAgain(scene.question) == nil)
    }

    /// The envelope went with the process. The list on disk still knows of it.
    @Test(arguments: [true, false])
    func afterARestartTheHubIsAskedFirst(_ arrived: Bool) async throws {
        let scene = try await scene()
        set(scene, .interrupted, losesRequests: !arrived)
        #expect(try await answer(scene, .allow).end == .undecided)
        await scene.session.close()
        let next = Scene(session: try await open(scene.tap, scene.stores), tap: scene.tap, stores: scene.stores, card: scene.card)
        #expect(await next.standing() == .undecided)
        set(scene, .notConnected)
        let before = try scene.requests.count
        #expect(try await answer(next, .allow).end == .undecided)
        set(scene, nil)
        #expect(try await answer(next, .allow).end == (arrived ? .undecided : .decided(.applied)))
        #expect(try scene.requests.count == before + (arrived ? 0 : 1))
    }

    // MARK: Two presses at once

    @Test func whoeverPressedSomethingElseHearsWhatCounted() async throws {
        let scene = try await scene()
        scene.tap.state.withLock { $0.hold = .milliseconds(1_500) }
        let nowMs = time.pace.wallMs()
        let (allow, deny) = (try scene.press(.allow, on: .activity, nowMs: nowMs), try scene.press(.deny, on: .activity, nowMs: nowMs))
        let desk = scene.session.answers
        let (first, same, other) = try await time.run { [time] in
            async let first = desk.answer(allow)
            try await time.sleep(.milliseconds(700))
            async let same = desk.answer(allow)
            async let other = desk.answer(deny)
            return await (first, same, other)
        }
        #expect(first.end == .decided(.applied) && same == first)
        let label = try #require(scene.card.choices.first { $0.effect == .allow }).label
        #expect(other.end == .outrun(by: label) && other.body.contains("「\(label)」"))
        #expect(other.needsNotice && other.tone == .caution && !other.mayAnswerAgain)
        #expect(Set(try scene.requests).count == 1)
        #expect(await scene.standing() == .ended(.answered))
    }

    @Test func aFailureOfTheFirstIsTheEndOfBoth() async throws {
        let scene = try await scene()
        set(scene, .notConnected)
        let nowMs = time.pace.wallMs()
        let (allow, deny) = (try scene.press(.allow, nowMs: nowMs), try scene.press(.deny, nowMs: nowMs))
        let desk = scene.session.answers
        let (first, other) = try await time.run { [time] in
            async let first = desk.answer(allow)
            try await time.sleep(.milliseconds(200))
            return await (first, desk.answer(deny))
        }
        #expect(first.end == .notSent && other == first)
        #expect(await scene.standing() == .open)
    }

    @Test func theUsedAnswerIsNamedOnlyWhenItIsOneButton() throws {
        let card = try Sample.card()
        #expect(card.button(for: AnswerContent(answers: [PartAnswer(choices: ["c1"])])) == card.choices.first?.label)
        #expect(card.button(for: AnswerContent(reply: "秘密の返信")) == nil)
        #expect(card.button(for: AnswerContent(answers: [PartAnswer(text: "秘密の返信")])) == nil)
        #expect(AnswerReport(.outrun(by: nil)).body == "先に送った回答が使われました。")
    }
}
