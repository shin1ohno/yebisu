import Foundation
import Testing
@testable import BellKit

/// Keys go to whatever has the focus, so everything here is about not typing.
@MainActor
@Suite(.serialized)
struct TermTypingTests {
    private let time = VirtualTime()
    private let terminal: FakeTerminal
    private let session: TermSession
    private var typing: TermTyping { session.typing }

    init() {
        terminal = FakeTerminal(time)
        session = TermSession("p1", on: byte(9), hub: terminal, pace: time.pace)
    }

    private func key(_ name: String) -> TermKey { TermKey(keys: [name]) }

    /// Presses keys as a finger does, one after another.
    private func press(_ names: String...) async throws {
        for name in names {
            typing.press(key(name))
            try await time.sleep(.milliseconds(10))
        }
    }

    /// Runs `work` while the screen is followed, as a page does.
    private func watching(_ work: @escaping @MainActor @Sendable () async throws -> Void) async throws {
        let session = session
        try await time.run {
            let following = Task { await session.follow() }
            defer { following.cancel() }
            try await time.sleep(.seconds(1))
            try await work()
        }
    }

    @Test func itOpensLockedAndTypesNothing() async throws {
        try await watching { [self] in
            #expect(session.isLive && typing.access == .locked && !typing.canType)
            typing.press(key("1"))
            #expect(await typing.enter("はい") == false)
            try await time.sleep(.seconds(10))
            #expect(terminal.keys.isEmpty && terminal.state.withLock { $0.elevations } == 0)
        }
    }

    @Test func afterTheProofKeysArriveInOrder() async throws {
        try await watching { [self] in
            await typing.unlock()
            #expect(typing.access == .open && typing.canType)
            try await press("down", "down", "enter")
            try await time.sleep(.seconds(1))
            #expect(terminal.keys == ["down", "down", "enter"] && !typing.isSending)
            // The first left at once, the others together.
            #expect(terminal.state.withLock { $0.typed.count } == 2)
            #expect(await typing.enter("はい、続けて\n") == true)
            #expect(terminal.keys.last == "はい、続けて")
            #expect(Set(terminal.state.withLock { $0.requests }).count == 3)
        }
    }

    /// An Enter without the arrow before it would confirm something else.
    @Test(arguments: [
        FakeTerminal.Reply.fails(.interrupted), .fails(.notConnected), .refuses(409, "unsupported"),
        .refuses(503, "host_unreachable"), .refuses(409, "repeated"), .silent,
    ])
    func whatFollowsALostKeyIsDropped(_ reply: FakeTerminal.Reply) async throws {
        try await watching { [self] in
            await typing.unlock()
            terminal.state.withLock { $0.inputs = [reply, .works(.milliseconds(20))] }
            try await press("down", "enter")
            try await time.sleep(.seconds(9))
            #expect(terminal.keys.isEmpty && typing.problem != nil && !typing.isSending)
            #expect(terminal.state.withLock { $0.requests.count } == 1, "nothing is sent twice")
            // The person has seen it and presses again.
            typing.press(key("up"))
            try await time.sleep(.seconds(1))
            #expect(terminal.keys == ["up"] && typing.problem == nil)
        }
    }

    @Test func itSaysWhenNobodyKnowsWhatArrived() async throws {
        for (reply, isKnown) in [
            (FakeTerminal.Reply.fails(.interrupted), false), (.silent, false), (.refuses(409, "repeated"), false),
            (.refuses(504, "undecided"), false), (.fails(.notConnected), true), (.refuses(503, "host_unreachable"), true),
        ] {
            let terminal = FakeTerminal(time)
            let session = TermSession("p1", on: byte(9), hub: terminal, pace: time.pace)
            try await time.run {
                let following = Task { await session.follow() }
                defer { following.cancel() }
                try await time.sleep(.seconds(1))
                await session.typing.unlock()
                terminal.state.withLock { $0.inputs = [reply] }
                #expect(await session.typing.enter("はい") == false)
                #expect(await session.typing.problem?.word == (isKnown ? "failed" : "unanswered"))
            }
        }
    }

    /// A key belongs to the screen it was pressed for.
    @Test func aKeyThatWaitedTooLongIsNotTyped() async throws {
        try await watching { [self] in
            await typing.unlock()
            terminal.state.withLock { $0.inputs = [.works(.seconds(4)), .works(.milliseconds(20))] }
            try await press("1", "enter")
            try await time.sleep(.seconds(6))
            #expect(terminal.keys == ["1"])
            #expect(typing.problem?.word == "late")
        }
    }

    @Test func aSlowerConnectionStillTypesEverything() async throws {
        try await watching { [self] in
            await typing.unlock()
            terminal.state.withLock { $0.inputs = [.works(.milliseconds(1_200))] }
            for name in ["1", "2", "3", "enter"] {
                typing.press(key(name))
                try await time.sleep(.milliseconds(300))
            }
            try await time.sleep(.seconds(4))
            #expect(terminal.keys == ["1", "2", "3", "enter"] && typing.problem == nil)
        }
    }

    /// An Enter right behind a text could be read as a part of it.
    @Test func aTextSettlesBeforeTheNextKey() async throws {
        try await watching { [self] in
            await typing.unlock()
            let typing = typing
            let text = Task { await typing.enter("続けて") }
            try await time.sleep(.milliseconds(5))
            typing.press(key("enter"))
            #expect(await text.value)
            try await time.sleep(.seconds(1))
            let typed = terminal.state.withLock { $0.typed }
            #expect(terminal.keys == ["続けて", "enter"] && typed[1].at - typed[0].at >= TermTyping.settling)
        }
    }

    @Test func aTextThatIsTooLongStaysWithThePerson() async throws {
        try await watching { [self] in
            await typing.unlock()
            #expect(await typing.enter(String(repeating: "あ", count: 6_000)) == false)
            #expect(typing.problem?.word == "tooLong" && terminal.state.withLock { $0.requests.isEmpty })
            #expect(await typing.enter(" ") == false)
        }
    }

    @Test func onlySoMuchMayWait() async throws {
        try await watching { [self] in
            await typing.unlock()
            terminal.state.withLock { $0.inputs = [.works(.seconds(1))] }
            try await press("1")
            let run = TermKey(keys: Array(repeating: "x", count: TermInput.maxKeys))
            for _ in 0...TermTyping.room { typing.press(run) }
            #expect(typing.problem?.word == "full")
            try await time.sleep(.seconds(8))
            #expect(terminal.keys == ["1"])
        }
    }

    // MARK: The lock

    @Test func theTimeRunsOutBeforeTheHubsDoes() async throws {
        try await watching { [self] in
            await typing.unlock()
            // One held poll for the whole time keeps the test short.
            terminal.state.withLock { $0.polls = [.silent] }
            try await time.sleep(.seconds(284))
            #expect(typing.canType)
            try await time.sleep(.seconds(2))
            #expect(typing.access == .locked)
            #expect(typing.problem?.word == "expired")
            typing.press(key("1"))
            try await time.sleep(.seconds(1))
            #expect(terminal.keys.isEmpty)
        }
    }

    @Test(arguments: [Duration.seconds(86_400), .seconds(10), .zero])
    func aHubCannotKeepItOpen(_ lasts: Duration) async throws {
        try await watching { [self] in
            terminal.state.withLock { state in
                state.elevation = lasts
                state.polls = [.works(.milliseconds(20)), .silent]
            }
            await typing.unlock()
            #expect(typing.canType == (lasts > .seconds(60)))
            try await time.sleep(.seconds(300))
            #expect(typing.access == .locked)
        }
    }

    @Test func anExpiredProofLocksIt() async throws {
        try await watching { [self] in
            await typing.unlock()
            terminal.state.withLock { $0.inputs = [.refuses(403, "needs_presence")] }
            try await press("1", "enter")
            try await time.sleep(.seconds(1))
            #expect(typing.access == .locked && terminal.state.withLock { $0.requests.count } == 1)
            #expect(typing.problem?.word == "expired")
        }
    }

    @Test func aRefusedFaceIDLeavesItLocked() async throws {
        try await watching { [self] in
            terminal.state.withLock { $0.refusesElevation = .declined }
            await typing.unlock()
            #expect(typing.access == .locked && !typing.canType)
            #expect(typing.problem?.reason as? SigningFailure == .declined)
        }
    }

    /// The person leaves while the system still asks, and passes Face ID then.
    @Test func aLateFaceIDOpensNothing() async throws {
        try await watching { [self] in
            terminal.state.withLock { $0.elevationTakes = .seconds(3) }
            let typing = typing
            let asking = Task { await typing.unlock() }
            try await time.sleep(.seconds(1))
            #expect(typing.access == .asking)
            typing.lock()
            await asking.value
            #expect(typing.access == .locked && typing.problem == nil)
        }
    }

    @Test func lockingForgetsWhatWasNotSent() async throws {
        try await watching { [self] in
            await typing.unlock()
            terminal.state.withLock { $0.inputs = [.works(.seconds(1))] }
            try await press("1", "enter")
            let typing = typing
            let text = Task { await typing.enter("続けて") }
            try await time.sleep(.milliseconds(100))
            typing.lock()
            #expect(await text.value == false)
            try await time.sleep(.seconds(5))
            #expect(terminal.keys == ["1"] && typing.access == .locked)
        }
    }

    // MARK: The present screen

    @Test func nothingIsTypedOverAnOldScreen() async throws {
        try await watching { [self] in
            await typing.unlock()
            terminal.state.withLock { $0.polls = [.fails(.interrupted)] }
            // The poll that waits now ends soon, although nothing changes.
            try await time.sleep(.seconds(5))
            #expect(typing.access == .open && !typing.canType)
            typing.press(key("1"))
            #expect(terminal.state.withLock { $0.requests.isEmpty })
            terminal.state.withLock { $0.polls = [.works(.milliseconds(20))] }
            try await time.sleep(.seconds(9))
            #expect(typing.canType)
        }
    }

    @Test func itCannotBeOpenedWithoutAScreen() async throws {
        await typing.unlock()
        #expect(typing.access == .locked && terminal.state.withLock { $0.elevations } == 0)
    }
}

extension TermTyping.Problem {
    /// Errors cannot be compared, their kinds can.
    fileprivate var word: String {
        switch self {
        case .failed: "failed"
        case .unanswered: "unanswered"
        case .late: "late"
        case .full: "full"
        case .tooLong: "tooLong"
        case .expired: "expired"
        }
    }

    fileprivate var reason: (any Error)? {
        if case let .failed(error) = self { error } else { nil }
    }
}
