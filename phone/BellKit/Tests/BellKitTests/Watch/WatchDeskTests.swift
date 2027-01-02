#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

struct WatchDeskTests {
    private let time = VirtualTime()
    private let signer = SoftwareSigner(presence: nil)

    private func answer(_ desk: WatchDesk, _ choice: String = "c1", gate: Gate = .unlockedWatch) async throws -> WatchResult {
        let card = try Sample.card()
        let content = try #require(card.answer(picking: choice))
        return try await time.run { [signer] in await desk.answer(content, to: card, gate: gate, signer: signer) }
    }

    private func envelopes(_ phone: FakePhone) throws -> [AnswerEnvelope] {
        try phone.arrived.compactMap { message in
            if case let .answer(envelope) = try WatchWire.request(from: message) { envelope } else { nil }
        }
    }

    @Test func thePhoneCarriesWhatTheWatchSigned() async throws {
        let phone = FakePhone(time, .works(.milliseconds(200)))
        let result = try await answer(WatchDesk(link: phone, pace: time.pace))
        #expect(result.succeeded && !result.mayAnswerAgain && !result.mayAskAgain)
        let envelope = try #require(try envelopes(phone).first)
        #expect(try signer.verifies(envelope))
        #expect(envelope.surface == "watch_app" && envelope.level == .unlocked && envelope.device == signer.device)
        #expect(envelope.misfit(for: try Sample.card()) == nil)
    }

    @Test func nothingWaitsForAPhoneThatIsAway() async throws {
        let phone = FakePhone(time, .unreachable, .works(.zero))
        let desk = WatchDesk(link: phone, pace: time.pace)
        let first = try await answer(desk)
        #expect(!first.succeeded && first.mayAnswerAgain && !first.mayAskAgain && first.body.contains("iPhone"))
        #expect(phone.arrived.isEmpty)
        #expect(await desk.askAgain(byte(1)) == nil, "there is nothing to ask about")
        #expect(try await answer(desk, "c2").succeeded, "a new press is a new answer")
        #expect(try envelopes(phone).map(\.answers) == [[PartAnswer(choices: ["c2"])]])
    }

    @Test func afterALostReplyOnlyTheSameBytesGoOutAgain() async throws {
        let phone = FakePhone(time, .losesReply, .works(.zero))
        let desk = WatchDesk(link: phone, pace: time.pace)
        let first = try await answer(desk)
        #expect(!first.succeeded && !first.mayAnswerAgain && first.mayAskAgain)
        #expect(time.now == WatchDesk.patience)
        // The person now presses the other button. The first may have been applied.
        #expect(try await answer(desk, "c2").mayAskAgain)
        #expect(phone.arrived.count == 1)
        let end = try await time.run { await desk.askAgain(byte(1)) }
        #expect(end?.succeeded == true)
        #expect(phone.arrived.count == 2 && phone.arrived[0] == phone.arrived[1])
        #expect(await desk.askAgain(byte(1)) == nil)
    }

    @Test(arguments: [
        FakePhone.Path.garbage, .says(.refused(.unreadable)), .says(.enrolled(device: Sample.device, hub: Sample.host)),
        .says(.answered(WatchResult(AnswerReport(.decided(.applied)), for: byte(9)))),
    ])
    func aReplyThatDoesNotFitProvesNothing(_ path: FakePhone.Path) async throws {
        let phone = FakePhone(time, path)
        let result = try await answer(WatchDesk(link: phone, pace: time.pace))
        #expect(!result.succeeded && result.question == byte(1))
        // Only a phone that says it could not read the message has sent nothing.
        if case .says(.refused) = path { #expect(result.mayAnswerAgain) } else { #expect(result.mayAskAgain && !result.mayAnswerAgain) }
    }

    @Test func aQuestionOpensAgainOnlyWithALaterList() async throws {
        let card = try Sample.card()
        // The first list takes longer than the answer whose reply is lost.
        let phone = FakePhone(time, .works(.seconds(4)), .losesReply, .works(.zero), open: [card])
        let desk = WatchDesk(link: phone, pace: time.pace)
        let time = time
        let early = Task { try await desk.questions(from: Sample.host, signer: signer) }
        while await desk.sent == 0 { await Task.yield() }
        let result = try await answer(desk)
        #expect(result.mayAskAgain)
        #expect(try await early.value.entries.map(\.card) == [card])
        #expect(try await answer(desk).mayAskAgain, "the list was asked for before")
        #expect(try envelopes(phone).count == 1)
        _ = try await time.run { try await desk.questions(from: Sample.host, signer: signer) }
        #expect(await desk.askAgain(byte(1)) == nil)
        #expect(try await answer(desk).succeeded == false, "the host knows that it was answered")
        #expect(try envelopes(phone).count == 2)
    }

    @Test func aListAskedForMeanwhileDoesNotOpenItEither() async throws {
        let card = try Sample.card()
        let phone = FakePhone(time, .losesReply, .works(.seconds(4)), .works(.zero), open: [card])
        let desk = WatchDesk(link: phone, pace: time.pace)
        let content = try #require(card.answer(picking: "c1"))
        // The answer is given up after 22 seconds, the list arrives after 23.
        let (result, list) = try await time.run { [signer, time] in
            async let result = desk.answer(content, to: card, gate: .unlockedWatch, signer: signer)
            try await time.sleep(.seconds(15))
            let list = try await desk.questions(from: Sample.host, signer: signer)
            return (await result, list)
        }
        #expect(result.mayAskAgain && list.entries.map(\.card) == [card])
        #expect(try await answer(desk).mayAskAgain && envelopes(phone).count == 1)
    }

    /// Whoever asks again and hears nothing still does not know whether the first try
    /// arrived.
    @Test(arguments: [
        FakePhone.Path.unreachable, .says(.refused(.notPaired)),
        .says(.answered(WatchResult(AnswerReport(.notSent), for: byte(1)))),
        .says(.answered(WatchResult(AnswerReport(.decided(.hostUnreachable)), for: byte(1)))),
    ])
    func aSecondTryThatGotNowhereProvesNothing(_ path: FakePhone.Path) async throws {
        let phone = FakePhone(time, .losesReply, path, .works(.zero))
        let desk = WatchDesk(link: phone, pace: time.pace)
        _ = try await answer(desk)
        let second = try #require(try await time.run { await desk.askAgain(byte(1)) })
        #expect(!second.mayAnswerAgain && second.mayAskAgain)
        #expect(try await answer(desk, "c2").mayAskAgain, "no new answer")
        #expect(try await time.run { await desk.askAgain(byte(1)) }?.succeeded == true)
        #expect(Set(try envelopes(phone).map(\.request)).count == 1)
    }

    @Test func twoPressesAreOneAnswer() async throws {
        let phone = FakePhone(time, .works(.seconds(1)))
        let desk = WatchDesk(link: phone, pace: time.pace)
        let card = try Sample.card()
        let (allow, deny) = try (#require(card.answer(picking: "c1")), #require(card.answer(picking: "c2")))
        let results = try await time.run { [signer] in
            async let first = desk.answer(allow, to: card, gate: .unlockedWatch, signer: signer)
            async let second = desk.answer(deny, to: card, gate: .unlockedWatch, signer: signer)
            return await [first, second]
        }
        #expect(results.map(\.succeeded) == [true, true])
        #expect(phone.arrived.count == 1)
    }

    @Test func aWatchThatIsNotOnAWristOnlyRefuses() async throws {
        let phone = FakePhone(time, .works(.zero))
        let desk = WatchDesk(link: phone, pace: time.pace)
        let allow = try await answer(desk, gate: .none)
        #expect(!allow.succeeded && allow.mayAnswerAgain && allow.body.contains("手首"))
        #expect(phone.arrived.isEmpty)
        #expect(try await answer(desk, "c2", gate: .none).succeeded)
        #expect(try envelopes(phone).map(\.level) == [.locked])
    }

    @Test func thePhoneVouchesForTheWatch() async throws {
        let keys = try DeviceKeys(
            name: "Apple Watch", kind: .watch, everyday: signer.everyday.publicKey, presence: nil, seal: P256.KeyAgreement.PrivateKey().publicKey
        )
        let phone = FakePhone(time, .says(.refused(.needsPhone)), .unreachable, .works(.seconds(30)))
        let desk = WatchDesk(link: phone, pace: time.pace)
        for problem in [WatchDesk.Problem.refused(.needsPhone), .phoneUnreachable] {
            let error = await #expect(throws: WatchDesk.Problem.self) { _ = try await desk.enrol(keys) }
            #expect(error == problem)
            #expect(!problem.title.isEmpty && !problem.message.isEmpty)
        }
        let pairing = try await time.run { try await desk.enrol(keys) }
        #expect(pairing == WatchPairing(hub: Sample.host, device: Sample.device), "the owner may take a while to confirm")
        guard case let .enrol(name, everyday, seal) = try WatchWire.request(from: #require(phone.arrived.last)) else {
            Issue.record("no enrolment")
            return
        }
        #expect(name == "Apple Watch")
        #expect(try WatchKeys(name: name, everyday: everyday, seal: seal).everyday.x963Representation == keys.everyday.x963Representation)

        let store = try WatchPairingStore(folder: Scratch().url)
        #expect(store.load() == nil)
        try store.save(pairing)
        #expect(store.load() == pairing)
    }

    @Test func anUnknownWatchIsToldToEnrol() throws {
        #expect(WatchResult(AnswerReport(.decided(.unauthorized)), for: byte(1)).needsEnrolment)
        #expect(!WatchResult(AnswerReport(.decided(.changed)), for: byte(1)).needsEnrolment)
    }

    @Test func theFirstCallbackCounts() async throws {
        let early = FirstReply()
        early.resolve(.success(Data([1])))
        early.resolve(.failure(.notSent))
        #expect(try await early.wait() == Data([1]))

        let late = FirstReply()
        let waiter = Task { try await late.wait() }
        await Task.yield()
        late.resolve(.failure(.notSent))
        late.resolve(.success(Data([2])))
        await #expect(throws: PhoneLinkFailure.notSent) { try await waiter.value }

        let never = FirstReply()
        let cancelled = Task { try await never.wait() }
        cancelled.cancel()
        await #expect(throws: PhoneLinkFailure.noReply) { try await cancelled.value }
        never.resolve(.success(Data([3])))
    }

    @Test func theSampleBehavesLikeAPhone() async throws {
        let desk = WatchDesk(link: SamplePhone(try SampleHub(.list)))
        let questions = try await desk.questions(from: Sample.host, signer: signer)
        #expect(questions.entries.count >= 5 && questions.hub == SamplePhone.pairing.hub)
        #expect(questions.entries.contains { $0.hostUnreachable })
        let card = try #require(questions.entries.map(\.card).first { $0.question == SampleScene.approval.question })
        let content = try #require(card.answer(picking: "c1"))
        #expect(await desk.answer(content, to: card, gate: .unlockedWatch, signer: SampleHub.signer()).succeeded)
        #expect(try await desk.questions(from: Sample.host, signer: signer).entries.map(\.id).contains(card.question) == false)
        let away = WatchDesk(link: SamplePhone(try SampleHub(.offline)))
        await #expect(throws: WatchDesk.Problem.phoneUnreachable) { try await away.questions(from: Sample.host, signer: signer) }
    }
}
