import Foundation
import Testing
@testable import BellKit

@MainActor
@Suite(.serialized)
struct TermSessionTests {
    private let time = VirtualTime()
    private let terminal: FakeTerminal
    private let session: TermSession

    init() {
        terminal = FakeTerminal(time)
        session = TermSession("p1", on: byte(9), hub: terminal, pace: time.pace)
    }

    private func watching(_ work: @escaping @MainActor @Sendable () async throws -> Void) async throws {
        let session = session
        try await time.run {
            let following = Task { await session.follow() }
            defer { following.cancel() }
            try await time.sleep(.seconds(1))
            try await work()
        }
    }

    private var asked: [(at: Duration, wait: UInt64, timeout: Duration)] { terminal.state.withLock { $0.asked } }

    @Test func aChangeShowsAsSoonAsTheHostSaysSo() async throws {
        #expect(session.screen == nil && !session.isLive)
        try await watching { [self] in
            #expect(session.screen?.plainText == "❯ " && session.isLive)
            try await time.sleep(.seconds(3))
            terminal.change(to: "許可しますか？")
            try await time.sleep(.milliseconds(600))
            #expect(session.screen?.plainText == "許可しますか？")
            // One poll to look, one that was held, one that is held now.
            #expect(asked.map(\.wait) == [0, 25, 25])
        }
    }

    @Test func aSilentTerminalCostsOnePollAtATime() async throws {
        try await watching { [self] in
            try await time.sleep(.seconds(100))
            #expect(asked.count <= 6)
        }
    }

    /// Keys for an old screen could reach another question.
    @Test func whileTypingItHearsFromTheHostEveryFewSeconds() async throws {
        try await watching { [self] in
            #expect(asked.last?.wait == 25)
            await session.typing.unlock()
            let before = asked.count
            try await time.sleep(.seconds(20))
            let polls = asked[(before - 1)...]
            #expect(polls.count >= 5 && polls.allSatisfy { $0.wait <= 4 && $0.timeout <= .seconds(8) })
            #expect(session.isLive)
            session.typing.lock()
            try await time.sleep(.seconds(1))
            #expect(asked.last?.wait == 25 && session.isLive)
        }
    }

    /// The poll that waits when typing is opened may stand on a dead connection.
    @Test func typingWaitsForAFreshLook() async throws {
        try await watching { [self] in
            terminal.state.withLock { $0.polls = [.silent] }
            await session.typing.unlock()
            #expect(session.typing.access == .open && !session.typing.canType)
        }
    }

    @Test func anOlderRunThatEndsLateChangesNothing() async throws {
        let session = session
        try await time.run { [self] in
            let first = Task { await session.follow() }
            try await time.sleep(.seconds(1))
            let second = Task { await session.follow() }
            defer { second.cancel() }
            try await time.sleep(.seconds(1))
            first.cancel()
            try await time.sleep(.seconds(1))
            #expect(await session.isLive)
            terminal.change(to: "次")
            try await time.sleep(.seconds(1))
            #expect(await session.screen?.plainText == "次")
        }
    }

    @Test func itGoesOnTryingAndSaysSo() async throws {
        try await watching { [self] in
            terminal.state.withLock { $0.polls = [.fails(.interrupted)] }
            terminal.change(to: "x")
            try await time.sleep(.seconds(2))
            #expect(session.link.trouble as? TransportFailure == .interrupted && !session.isLive)
            #expect(session.screen != nil, "the old screen stays")
            let before = asked.count
            try await time.sleep(.seconds(60))
            #expect((6...14).contains(asked.count - before))
            terminal.state.withLock { $0.polls = [.works(.milliseconds(20))] }
            try await time.sleep(.seconds(9))
            #expect(session.isLive && session.screen?.plainText == "x")
        }
    }

    @Test func aTerminalThatIsGoneIsNotAskedAgain() async throws {
        try await watching { [self] in
            await session.typing.unlock()
            terminal.state.withLock { $0.polls = [.refuses(404, "not_found")] }
            terminal.change(to: "x")
            try await time.sleep(.seconds(2))
            #expect(session.link.isOver && session.typing.access == .locked)
            let before = asked.count
            try await time.sleep(.seconds(60))
            #expect(asked.count == before)
        }
    }

    @Test func aHubThatDoesNotWaitIsNotAskedAllTheTime() async throws {
        try await watching { [self] in
            terminal.state.withLock { $0.isHasty = true }
            terminal.change(to: "x")
            let before = asked.count
            try await time.sleep(.seconds(10))
            #expect(asked.count - before <= 12)
        }
    }

    @Test func leavingEndsIt() async throws {
        let session = session
        try await time.run { [self] in
            let following = Task { await session.follow() }
            try await time.sleep(.seconds(1))
            following.cancel()
            await following.value
            #expect(await !session.isLive)
            let before = await asked.count
            try await time.sleep(.seconds(60))
            #expect(await asked.count == before)
        }
    }

    /// The same through the client the app has.
    @Test func itWorksWithTheSampleHub() async throws {
        let hub = try SampleHub(.terminal, pace: time.pace)
        let paired = PairedHub(
            hub: SampleWorld.hub, device: SampleWorld.device, fingerprint: Fingerprint(certificate: Data()),
            addresses: AddressBook(["https://10.0.0.1:1"])
        )
        let client = HubClient(paired, signer: SampleHub.signer(), transport: hub, pace: time.pace)
        let session = TermSession(SampleWorld.terminal, on: SampleWorld.hub, hub: client, pace: time.pace)
        try await time.run { [time] in
            let following = Task { await session.follow() }
            defer { following.cancel() }
            try await time.sleep(.seconds(1))
            #expect(await session.screen?.plainText.contains("git push origin main") == true)
            await session.typing.unlock()
            #expect(await session.typing.enter("はい"))
            try await time.sleep(.seconds(2))
            #expect(await session.screen?.plainText.contains("❯ はい") == true)
        }
    }
}

extension TermSession.Link {
    fileprivate var trouble: (any Error)? {
        if case let .trouble(error) = self { error } else { nil }
    }

    fileprivate var isOver: Bool {
        if case .over = self { true } else { false }
    }
}
