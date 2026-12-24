import Foundation
import Testing
@testable import BellKit

struct AnswerSenderTests {
    private let time = VirtualTime()

    private func envelope(_ choice: String = "c2") async throws -> AnswerEnvelope {
        let card = try Sample.card()
        return try await AnswerSigning(signer: SoftwareSigner()).sign(
            #require(card.answer(picking: choice)), for: card, on: .notice, gate: .unlockedDevice, nowMs: start
        )
    }

    private func send(_ hub: FakeHub, to addresses: [String]) async throws -> (report: AnswerReport, answered: String?) {
        let envelope = try await envelope()
        let sender = AnswerSender(transport: hub, pace: time.pace)
        return try await time.run { await sender.send(envelope, to: addresses) }
    }

    @Test func aDeadFirstAddressCostsAQuarterOfASecond() async throws {
        let hub = FakeHub(time, ["a": [.silent], "b": [.works(.milliseconds(40))]])
        let ended = try await send(hub, to: ["a", "b"])
        #expect(ended.report.end == .decided(.applied) && ended.answered == "b")
        #expect(time.now == .milliseconds(330))
    }

    @Test func aRefusedAddressCostsNothing() async throws {
        let hub = FakeHub(time, ["a": [.refuses], "b": [.stranger], "c": [.works(.milliseconds(40))]])
        #expect(try await send(hub, to: ["a", "b", "c"]).answered == "c")
        #expect(time.now == .milliseconds(80))
    }

    @Test func aPressIsSignedOnceAndSent() async throws {
        let hub = FakeHub(time, ["a": [.losesReply(.milliseconds(10)), .works(.milliseconds(10))]])
        let sender = AnswerSender(transport: hub, pace: time.pace)
        let signer = SoftwareSigner()
        let card = try Sample.card()
        let allow = try #require(card.answer(picking: "c1"))
        let sent = try await time.run {
            await sender.answer(allow, for: card, on: .notice, gate: .unlockedDevice, signing: AnswerSigning(signer: signer), to: ["a"])
        }
        #expect(sent.report.end == .decided(.applied) && sent.answered == "a")
        #expect(try signer.verifies(#require(sent.envelope)) && sent.envelope?.sentMs == start)
        #expect(hub.state.withLock { $0.bodies.count } == 1)
        // Without the unlock nothing is signed and nothing leaves the device.
        let locked = try await time.run {
            await sender.answer(allow, for: card, on: .notice, gate: .none, signing: AnswerSigning(signer: signer), to: ["a"])
        }
        #expect(locked.envelope == nil && locked.report.end == .unsigned(.needsUnlock) && locked.report.mayAnswerAgain)
        #expect(hub.state.withLock { $0.attempts.count } == 2)
    }

    @Test func aLostReplyIsAskedForAgainWithTheSameBytes() async throws {
        let hub = FakeHub(time, ["a": [.losesReply(.milliseconds(30)), .refuses, .works(.milliseconds(30))]])
        #expect(try await send(hub, to: ["a"]).report.end == .decided(.applied))
        hub.state.withLock { state in
            #expect(state.applied.count == 1 && state.bodies.count == 1)
            #expect(state.attempts.count == 3)
        }
    }

    @Test func aConnectionThatDiedWhileThePhoneSleptIsNotWaitedFor() async throws {
        let hub = FakeHub(time, ["a": [.silent, .works(.milliseconds(50))]])
        #expect(try await send(hub, to: ["a"]).report.end == .decided(.applied))
        #expect(time.now == AnswerSender.silence + .milliseconds(100))
    }

    @Test func requestsThatIOSCancelsAreRepeatedAtOnce() async throws {
        let hub = FakeHub(time, ["a": [.cancelsFirst(2)]])
        #expect(try await send(hub, to: ["a"]).report.end == .decided(.applied))
        #expect(time.now == .milliseconds(40))
    }

    @Test func theDeadlineHoldsEvenWhenTheNetworkIsDeaf() async throws {
        let hub = FakeHub(time, ["a": [.deaf], "b": [.deaf]])
        let ended = try await send(hub, to: ["a", "b"])
        #expect(ended.report.end == .undecided && ended.answered == nil)
        #expect(time.now == AnswerSender.limit)
        #expect(!ended.report.mayAnswerAgain)
    }

    @Test func withoutAnyConnectionThePersonLearnsThatNothingArrived() async throws {
        let hub = FakeHub(time, ["a": [.refuses], "b": [.stranger]])
        let report = try await send(hub, to: ["a", "b"]).report
        #expect(report.end == .notSent && report.mayAnswerAgain && report.needsNotice)
        #expect(time.now == AnswerSender.limit)
        #expect(try await send(FakeHub(time, [:]), to: []).report.end == .notSent)
    }

    @Test func aBusyHubIsAskedAgainAndARefusalIsFinal() async throws {
        let busy = FakeHub(time, ["a": [.status(503, "busy", .zero), .status(429, "slow_down", .zero), .works(.milliseconds(10))]])
        #expect(try await send(busy, to: ["a"]).report.end == .decided(.applied))
        let refusing = FakeHub(time, ["a": [.status(400, "malformed", .milliseconds(5))]])
        #expect(try await send(refusing, to: ["a"]).report.end == .refused(status: 400))
        #expect(refusing.state.withLock { $0.attempts.count } == 1)
        let always = FakeHub(time, ["a": [.status(503, "busy", .zero)]])
        let report = try await send(always, to: ["a"]).report
        #expect(report.end == .refused(status: 503) && report.mayAnswerAgain)
        // The host has it and may still decide.
        let undecided = FakeHub(time, ["a": [.status(504, "undecided", .zero)]])
        #expect(try await send(undecided, to: ["a"]).report.end == .undecided)
    }

    /// Nothing is queued: the person decides whether to press again.
    @Test func anUnreachableHostIsReportedAtOnce() async throws {
        let hub = FakeHub(time, ["a": [.works(.milliseconds(50))]])
        hub.state.withLock { $0.hostUnreachable = true }
        let report = try await send(hub, to: ["a"]).report
        #expect(report.end == .decided(.hostUnreachable) && report.mayAnswerAgain)
        #expect(time.now == .milliseconds(100))
    }

    @Test func aReplyAboutAnotherPressIsNoReply() async throws {
        struct Confused: HubTransport {
            let other: AnswerEnvelope
            func send(_ request: HubRequest, to address: String) async throws -> HubReply {
                try HubReply(status: 200, body: FakeHub.reply(other, .applied))
            }
        }
        let (mine, other) = (try await envelope(), try await envelope())
        let sender = AnswerSender(transport: Confused(other: other), pace: time.pace)
        let report = try await time.run { await sender.send(mine, to: ["a"]) }.report
        #expect(report.end == .undecided)
    }

    /// Any network: the host applies at most one answer, what the person is told
    /// is true, and it is said in time. The wall clock jumps meanwhile.
    @Test(arguments: 0..<24) func whatThePersonIsToldIsTrue(seed: Int) async throws {
        var random = Seeded(seed + 1)
        let names = ["a", "b", "c", "d"].prefix(Int.random(in: 1...4, using: &random))
        var paths: [String: [FakeHub.Path]] = [:]
        for name in names {
            paths[name] = (0..<Int.random(in: 1...4, using: &random)).map { _ in
                let delay = Duration.milliseconds(Int.random(in: 0...4_000, using: &random))
                return random.one([
                    .works(delay), .refuses, .silent, .deaf, .losesReply(delay), .stranger,
                    .status(503, "busy", delay), .status(500, "internal", delay),
                ])
            }
        }
        let hub = FakeHub(time, paths)
        let envelope = try await envelope()
        time.setWall(random.next() >> 20)
        let sender = AnswerSender(transport: hub, pace: time.pace)
        let report = try await time.run { await sender.send(envelope, to: Array(names)) }.report
        #expect(time.now <= AnswerSender.limit)
        hub.state.withLock { state in
            #expect(state.applied.count <= 1 && state.bodies.count == 1)
            switch report.end {
            case .decided(.applied): #expect(state.applied == [envelope.request])
            case .notSent, .refused: #expect(state.decided.isEmpty, "\(report.end)")
            case .undecided: break
            default: Issue.record("\(report.end)")
            }
        }
    }

    @Test func everyEndHasWordsForThePerson() {
        let outcomes: [Outcome] = [
            .applied, .lost, .unknown, .changed, .notOffered, .needsMoreTrust, .unauthorized, .malformed, .hostUnreachable,
        ] + ClosedReason.allCases.map(Outcome.closed)
        let ends = outcomes.map(AnswerReport.End.decided) + [
            .notSent, .undecided, .refused(status: 400), .refused(status: 503), .unsendable(.empty), .unsendable(.tooLong),
            .unsigned(.declined), .unsigned(.needsApp), .unsigned(.needsUnlock), .unsigned(.needsEvidence),
            .unsigned(.keyUnavailable), .unsigned(.misfit(.changed)),
        ]
        for report in ends.map(AnswerReport.init) {
            #expect(!report.title.isEmpty && report.body.hasSuffix("。"))
            #expect((report.tone == .success) == (report.end == .decided(.applied)))
            // Nobody is invited to answer twice what may have been applied.
            if case .decided(.applied) = report.end { #expect(!report.mayAnswerAgain) }
            if case .decided(.unknown) = report.end { #expect(!report.mayAnswerAgain) }
        }
    }

    @Test func outcomesReadLikeTheHostWritesThem() throws {
        let all = try JSONDecoder().decode([Outcome].self, from: Vectors.api("outcomes"))
        #expect(all == [
            .applied, .lost, .unknown, .closed(.answered), .closed(.answeredAtTerminal), .closed(.expired),
            .closed(.withdrawn), .closed(.unknownQuestion), .changed, .notOffered, .needsMoreTrust, .unauthorized,
            .malformed, .hostUnreachable,
        ])
        #expect(try JSONDecoder().decode(Outcome.self, from: Data(#"{"result":"paused","detail":null}"#.utf8)) == .unknown)
        #expect(try JSONDecoder().decode(Outcome.self, from: Data(#"{"result":"applied","detail":null}"#.utf8)) == .applied)
    }
}
