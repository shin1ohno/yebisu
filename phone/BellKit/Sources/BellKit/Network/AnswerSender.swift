import Synchronization

/// Brings one signed answer to the hub, as fast and as surely as the network
/// allows. The envelope is signed once; every attempt at every address sends the
/// same bytes with the same request number, so the host decides at most once and
/// gives the same result to all of them.
public struct AnswerSender: Sendable {
    /// iOS ends an app that was woken for a press after about 30 seconds, and
    /// the person needs an answer sooner.
    public static let limit: Duration = .seconds(15)
    /// After this long without a reply the answer is also sent again: the
    /// connection may have died while the phone slept. Not sooner, because a hub
    /// that waits for a slow host holds a place for every copy.
    static let silence: Duration = .seconds(4)

    private let transport: any HubTransport
    private let race: OriginRace
    private let pace: Pace

    public init(transport: any HubTransport, pace: Pace = .system) {
        self.transport = transport
        self.pace = pace
        race = OriginRace(pace: pace)
    }

    /// What the failed attempts proved together.
    private struct Proof {
        /// The host may have it and may still decide.
        var arrived = false
        /// The last refusal of a hub that was busy.
        var refused: Int?
    }

    /// What became of one press. The envelope is `nil` when nothing was signed;
    /// after `undecided` this same envelope may be sent again.
    public struct Sent: Sendable {
        public let envelope: AnswerEnvelope?
        public let report: AnswerReport
        /// The address that worked, for the address book.
        public let answered: String?
    }

    /// Signs what the person chose, once, and sends it. This is all that a press
    /// on a notice, an activity or a screen needs.
    public func answer(
        _ content: AnswerContent, for card: Card, on surface: Surface, gate: Gate, evidence: Evidence? = nil,
        signing: AnswerSigning, to addresses: [String]
    ) async -> Sent {
        do {
            let envelope = try await signing.sign(
                content, for: card, on: surface, gate: gate, evidence: evidence, nowMs: pace.wallMs()
            )
            let (report, answered) = await send(envelope, to: addresses)
            return Sent(envelope: envelope, report: report, answered: answered)
        } catch {
            return Sent(envelope: nil, report: AnswerReport(.unsigned(error)), answered: nil)
        }
    }

    /// Returns when the host has decided, or after `limit`. `answered` is the
    /// address that worked, for the address book.
    public func send(
        _ envelope: AnswerEnvelope, to addresses: [String], within limit: Duration = AnswerSender.limit
    ) async -> (report: AnswerReport, answered: String?) {
        guard let call = try? HubAPI.answer(envelope) else { return (AnswerReport(.decided(.malformed)), nil) }
        let (transport, pace) = (transport, pace)
        let end = pace.elapsed() + limit
        let sent = Mutex(Proof())
        let ended = await race.run(addresses, within: limit, rounds: .until(silence: Self.silence)) { address in
            var request = call.request
            // The hub itself waits for the host's decision, so only the overall
            // limit ends an attempt.
            request.timeout = max(.zero, end - pace.elapsed())
            let reply: HubReply
            do {
                reply = try await transport.sendAgainWhenCancelled(request, to: address, pace: pace)
            } catch {
                let nothing = [TransportFailure.notConnected, .wrongHub].contains(error as? TransportFailure)
                if !nothing { sent.withLock { $0.arrived = true } }
                throw error
            }
            return try Self.end(call, reply, sent: sent)
        }
        switch ended {
        case let .won(address, end): return (AnswerReport(end), address)
        case let .timedOut(_, silent) where silent > 0: return (AnswerReport(.undecided), nil)
        case .lost, .timedOut:
            let sent = sent.withLock { $0 }
            if sent.arrived { return (AnswerReport(.undecided), nil) }
            return (AnswerReport(sent.refused.map { .refused(status: $0) } ?? .notSent), nil)
        }
    }

    /// The end that a reply brings. An error means that it should be sent again.
    private static func end(
        _ call: HubCall<Decision>, _ reply: HubReply, sent: borrowing Mutex<Proof>
    ) throws -> AnswerReport.End {
        do {
            return .decided(try call.value(of: reply).outcome)
        } catch let refusal as HubRefusal {
            guard refusal.isTemporary else { return .refused(status: refusal.status) }
            // `undecided` means that the host has it and has not decided yet.
            // Every other refusal says that nothing was decided.
            sent.withLock {
                if refusal.word == "undecided" { $0.arrived = true } else { $0.refused = refusal.status }
            }
            throw refusal
        } catch {
            // A reply nobody can read: the host may have decided.
            sent.withLock { $0.arrived = true }
            throw error
        }
    }
}
