import Foundation
import Observation

/// One terminal on the display: its screen, kept current by one long poll after
/// another, and what the person types into it.
///
/// It never changes the size of the host's terminal and never scrolls it, so
/// looking has no effect on the agent or on a person who sits there. The
/// reconnecting follows `HubFeed`.
@MainActor
@Observable
public final class TermSession {
    public enum Link: Sendable {
        case connecting
        /// The screen is the present one, give or take one poll.
        case live
        /// Nobody answers. The screen is an old one, and it goes on trying.
        case trouble(any Error)
        /// The terminal, its agent or the pairing is gone.
        case over(any Error)
    }

    /// While somebody types, a dead connection must be noticed soon: keys pressed
    /// for an old screen could reach another question.
    static let shortWait: Duration = .seconds(4)
    /// What a reply may take on top of the wait, then.
    static let shortGrace: Duration = .seconds(4)
    /// The longest pause between two attempts, because somebody is watching.
    static let longestPause: Duration = .seconds(8)
    /// The least time between two polls.
    static let quickest: Duration = .milliseconds(100)

    public private(set) var screen: TermScreen?
    public private(set) var link = Link.connecting
    public let typing: TermTyping

    private let agent: Agent.ID
    private let host: HostId
    private let hub: any TerminalHub
    private let pace: Pace
    /// The newest call of `follow`. An older one that ends late changes nothing.
    private var run = 0
    /// The poll that waits now.
    @ObservationIgnored private var poll: Task<TermScreen, any Error>?

    public init(_ agent: Agent.ID, on host: HostId, hub: any TerminalHub, pace: Pace = .system) {
        self.agent = agent
        self.host = host
        self.hub = hub
        self.pace = pace
        typing = TermTyping(agent, on: host, hub: hub, pace: pace)
        // A long poll that waits already would notice a dead connection too late.
        typing.lockMoved = { [weak self] in self?.poll?.cancel() }
    }

    public var isLive: Bool { typing.isLive }

    /// Follows the screen until its task is cancelled or the terminal is gone.
    public func follow() async {
        run += 1
        let run = run
        var failures = 0
        show(.connecting)
        defer { if run == self.run, isLive { show(.connecting) } }
        while !Task.isCancelled {
            let typed = typing.access != .locked
            // At once after a silence, to know the present screen.
            let wait = !isLive ? .zero : typed ? Self.shortWait : HubAPI.longestWait
            var call = HubAPI.screen(of: agent, on: host, since: screen?.rev, wait: wait)
            if typed { call.request.timeout = wait + Self.shortGrace }
            let began = pace.elapsed()
            let (hub, asking) = (hub, call)
            let poll = Task { try await hub.call(asking) }
            self.poll = poll
            do {
                let next = try await withTaskCancellationHandler { try await poll.value } onCancel: { poll.cancel() }
                guard run == self.run, !Task.isCancelled else { return }
                failures = 0
                let news = next.rev != screen?.rev
                if news || screen == nil { screen = next }
                show(.live)
                let took = pace.elapsed() - began
                if !news, wait > .zero, took < wait / 2 {
                    // It did not wait as it was asked to.
                    try? await pace.sleep(.seconds(1))
                } else if took < Self.quickest {
                    try? await pace.sleep(Self.quickest - took)
                }
            } catch {
                guard run == self.run, !Task.isCancelled else { return }
                if poll.isCancelled {
                    // Not by the network: the lock has moved.
                    show(.connecting)
                    continue
                }
                if Self.isFinal(error) {
                    show(.over(error))
                    typing.lock()
                    return
                }
                show(.trouble(error))
                let asked = Duration.seconds((error as? HubRefusal)?.retryAfter ?? 0)
                try? await pace.sleep(max(asked, min(HubFeed.pause(after: failures), Self.longestPause)))
                failures += 1
            }
        }
    }

    private func show(_ link: Link) {
        self.link = link
        if case .live = link { typing.isLive = true } else { typing.isLive = false }
    }

    private static func isFinal(_ error: any Error) -> Bool {
        if let refusal = error as? HubRefusal { return refusal.status == 404 }
        return (error as? HubClient.Failure) == .notPaired
    }
}
