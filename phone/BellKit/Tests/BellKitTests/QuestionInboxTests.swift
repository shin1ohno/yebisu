import Foundation
import Testing
@testable import BellKit

struct QuestionInboxTests {
    private func open(_ inbox: QuestionInbox) -> [QuestionId] { inbox.open.map(\.question) }

    @Test func theHubsStateIsReadLikeItIsWritten() throws {
        let state = try BoundedJSON.decode(HubState.self, from: Vectors.api("state"))
        #expect(state.cards.count == 3 && state.refusedCards == 0 && !state.cut)
        #expect(state.hosts.map(\.name) == ["pro-dev", "mac-mini"] && state.hosts.map(\.reachable) == [true, false])
        #expect(state.hosts[0].agents.map(\.state) == [.waiting, .working, .finished])
        #expect(state.hosts[0].agents[0].questions == [state.cards[0].question])
        #expect(state.recent.map(\.outcome) == [.applied, .closed(.expired), .lost])
        var inbox = QuestionInbox()
        inbox.take(state, askedAt: inbox.ask())
        #expect(inbox.counts == FleetCounts(waiting: 2, working: 1, finished: 1))
        #expect(inbox.item(state.cards[1].question)?.standing == .hostUnreachable)
        #expect(try QuestionInbox.restored(from: inbox.saved()) == inbox)
    }

    @Test func oneBadCardHidesNoOther() throws {
        var state = try Vectors.object(Vectors.api("state"))
        var cards = try state.list("cards")
        cards[1]["body"] = "etwas anderes"
        state["cards"] = cards
        var hosts = try state.list("hosts")
        var agents = try hosts[0].list("agents")
        agents[0]["questions"] = [String(repeating: "01", count: 16), String(repeating: "02", count: 16)]
        agents[0]["name"] = "cl\u{202E}aude\n2"
        agents[1]["id"] = "a\u{0}"
        hosts[0]["agents"] = agents
        state["hosts"] = hosts
        let read = try BoundedJSON.decode(HubState.self, from: JSONSerialization.data(withJSONObject: state))
        #expect(read.cards.count == 2 && read.refusedCards == 1)
        // The amended contract: an agent may ask several things at once.
        #expect(read.hosts[0].agents.count == 2 && read.hosts[0].agents[0].questions.count == 2)
        #expect(read.hosts[0].agents[0].name == "cl\u{FFFD}aude 2")
        // A card that is missing because it was refused has not ended.
        var inbox = QuestionInbox()
        try inbox.take(Sample.alert(.ask(Sample.card(9)), 9))
        inbox.take(read, askedAt: inbox.ask())
        #expect(inbox.item(byte(9))?.standing == .open)
        #expect(inbox.refusedCards == 1)
    }

    @Test func listsPassOverWhatIsNoEntry() throws {
        let list = try JSONDecoder().decode(Lossy<ClockSample>.self, from: Data(#"""
            [null, 1, "x", [], {}, {"sent_ms":1,"hub_ms":2,"round_trip_ms":3}, [[1]], {"sent_ms":-1}]
            """#.utf8))
        #expect(list.elements == [ClockSample(sentMs: 1, hubMs: 2, roundTripMs: 3)] && list.refused == 7)
    }

    @Test func aPushThatOvertakesAStateIsNotLost() throws {
        var inbox = QuestionInbox()
        let poll = inbox.ask()
        try inbox.take(Sample.alert(.ask(Sample.card(1))))
        // The hub wrote this before the question; it says nothing about it.
        inbox.take(Sample.state([], rev: 5, nowMs: start - 10), askedAt: poll)
        #expect(open(inbox) == [byte(1)])
        // A state asked for later does.
        inbox.take(Sample.state([], rev: 6), askedAt: inbox.ask())
        #expect(open(inbox).isEmpty && inbox.item(byte(1))?.standing == .ended(.withdrawn))
    }

    /// Apple may hold a push for minutes. Its question can be over by then, and
    /// the newest state already says so.
    @Test func aPushThatIsOlderThanTheStateOpensNothing() throws {
        var inbox = QuestionInbox()
        let (known, new) = (try Sample.card(1), try Sample.card(2))
        inbox.take(Sample.state([known], rev: 1, nowMs: start), askedAt: inbox.ask())
        inbox.take(Sample.state([], rev: 2, nowMs: start + 60_000), askedAt: inbox.ask())
        inbox.take(Sample.alert(.ask(known), 1, seq: 1, nowMs: start))
        inbox.take(Sample.alert(.ask(new), 2, seq: 2, nowMs: start + 59_000))
        #expect(open(inbox).isEmpty)
        // One that was sent after that state is news.
        try inbox.take(Sample.alert(.ask(Sample.card(3)), 3, seq: 3, nowMs: start + 60_001))
        #expect(open(inbox) == [byte(3)])
    }

    @Test func statesInTheWrongOrder() throws {
        var inbox = QuestionInbox()
        let (first, second) = (inbox.ask(), inbox.ask())
        try inbox.take(Sample.state([Sample.card(2)], rev: 8), askedAt: second)
        // Older by its request and its revision.
        let older = try inbox.take(Sample.state([Sample.card(1)], rev: 7), askedAt: first)
        #expect(!older && open(inbox) == [byte(2)])
        // A long poll that was asked first but answered with news.
        let news = try inbox.take(Sample.state([Sample.card(2), Sample.card(3)], rev: 9), askedAt: first)
        #expect(news && open(inbox) == [byte(2), byte(3)])
        // A hub that restarted counts from anywhere; the later request wins.
        let restarted = inbox.take(Sample.state([], rev: 1), askedAt: inbox.ask())
        #expect(restarted && open(inbox).isEmpty && inbox.rev == 1)
    }

    @Test func aRestartedHubGivesItsQuestionsBack() throws {
        var inbox = QuestionInbox()
        try inbox.take(Sample.state([Sample.card(1)], rev: 3), askedAt: inbox.ask())
        inbox.take(Sample.state([], rev: 1), askedAt: inbox.ask())
        #expect(open(inbox).isEmpty)
        try inbox.take(Sample.state([Sample.card(1)], rev: 2), askedAt: inbox.ask())
        #expect(open(inbox) == [byte(1)])
    }

    @Test func whatTheHostDecidedIsFinal() throws {
        var inbox = QuestionInbox()
        let card = try Sample.card(1)
        let old = inbox.ask()
        inbox.take(Sample.state([card], rev: 3), askedAt: inbox.ask())
        inbox.sending(card.question)
        #expect(inbox.item(card.question)?.standing == .sending)
        inbox.took(AnswerReport(.decided(.applied)), for: card.question)
        inbox.take(Sample.state([card], rev: 4), askedAt: old)
        inbox.take(Sample.alert(.ask(card), seq: 9))
        #expect(inbox.item(card.question)?.standing == .ended(.answered))
        // A recent outcome is the host's word as well.
        let recent = RecentQuestion(question: byte(2), host: Sample.host, request: nil, outcome: .closed(.expired), atMs: start)
        try inbox.take(Sample.alert(.ask(Sample.card(2)), 2))
        inbox.take(Sample.state([], rev: 5, recent: [recent]), askedAt: old)
        #expect(inbox.item(byte(2))?.standing == .ended(.expired))
    }

    @Test func anAnswerWithoutAKnownEndBlocksUntilTheHubSpeaks() throws {
        var inbox = QuestionInbox()
        let card = try Sample.card(1)
        inbox.take(Sample.state([card], rev: 3), askedAt: inbox.ask())
        let running = inbox.ask()
        inbox.sending(card.question)
        // Written to a file while it was on its way, and read by a new process.
        inbox = try QuestionInbox.restored(from: inbox.saved())
        #expect(inbox.item(card.question)?.standing == .undecided)
        #expect(inbox.item(card.question)?.isAnswerable == false)
        inbox.take(Sample.state([card], rev: 4), askedAt: running)
        #expect(inbox.item(card.question)?.standing == .undecided, "that poll began before the press")
        inbox.take(Sample.state([card], rev: 5), askedAt: inbox.ask())
        #expect(inbox.item(card.question)?.standing == .open)
        inbox.sending(card.question)
        inbox.took(AnswerReport(.decided(.hostUnreachable)), for: card.question)
        #expect(inbox.item(card.question)?.isAnswerable == true)
    }

    @Test func questionsOfAnUnreachableHostStayVisible() throws {
        var inbox = QuestionInbox()
        let card = try Sample.card(1)
        inbox.take(Sample.state([card], reachable: false), askedAt: inbox.ask())
        let item = try #require(inbox.item(card.question))
        #expect(item.standing == .hostUnreachable && !item.isAnswerable && item.card == card)
        #expect(item.offers(on: .app) == nil)
        inbox.take(Sample.state([card], rev: 2), askedAt: inbox.ask())
        #expect(inbox.item(card.question)?.isAnswerable == true)
        #expect(inbox.item(card.question)?.offers(on: .app) == Offers.of(card, on: .app))
    }

    @Test func aBriefIsLoadedAndAMissedPushIsNoticed() throws {
        var inbox = QuestionInbox()
        #expect(!inbox.missesSome)
        let brief = try Brief(title: "t", body: "b", hostName: "h", agent: "a", place: "p")
        inbox.take(Sample.alert(.askBriefly(brief)))
        #expect(inbox.missesSome && inbox.item(byte(1))?.standing == .incomplete)
        try inbox.take(Sample.state([Sample.card(1)]), askedAt: inbox.ask())
        #expect(!inbox.missesSome && inbox.item(byte(1))?.brief == nil)
        // Apple kept only the newest of two pushes.
        try inbox.take(Sample.alert(.ask(Sample.card(3)), 3, seq: 3, open: 3))
        #expect(inbox.missesSome)
        // A brief again never replaces the card.
        inbox.take(Sample.alert(.askBriefly(brief), 3, seq: 4, open: 2))
        #expect(inbox.item(byte(3))?.card != nil)
    }

    /// What waits is counted by the newest word of the hub, push or state.
    @Test func anOldPushDoesNotSayHowManyWait() throws {
        var inbox = QuestionInbox()
        try inbox.take(Sample.state([Sample.card(1)], rev: 1, nowMs: start + 1_000), askedAt: inbox.ask())
        inbox.take(Sample.alert(.gone(.answered, about: nil), 2, seq: 5, open: 4, nowMs: start))
        #expect(!inbox.missesSome)
        inbox.take(Sample.alert(.gone(.answered, about: nil), 3, seq: 6, open: 2, nowMs: start + 2_000))
        #expect(inbox.missesSome)
        #expect(try QuestionInbox.restored(from: inbox.saved()) == inbox)
    }

    @Test func aCutStateEndsNothing() throws {
        var inbox = QuestionInbox()
        try inbox.take(Sample.state([Sample.card(1), Sample.card(2)]), askedAt: inbox.ask())
        try inbox.take(Sample.state([Sample.card(1)], rev: 2, cut: true), askedAt: inbox.ask())
        #expect(open(inbox).count == 2)
        try inbox.take(Sample.state([Sample.card(1)], rev: 3), askedAt: inbox.ask())
        #expect(open(inbox).count == 1)
    }

    @Test func theInboxStaysBounded() throws {
        var inbox = QuestionInbox()
        var random = Seeded(5)
        for seq in 1...300 {
            let question = try random.id(QuestionId.self)
            inbox.take(PushAlert(push: byte(1), seq: UInt64(seq), question: question, content: .gone(.expired, about: nil), open: 0, nowMs: start))
        }
        #expect(inbox.ended.count == QuestionInbox.maxEnded && inbox.open.isEmpty)
    }

    /// A model hub, whose states and pushes arrive late, twice and in the wrong
    /// order. After one more poll the device knows exactly what the hub knows,
    /// and never offered an answer to a question whose end it had been told.
    @Test(arguments: 0..<60) func whateverOverlapsTheLastPollIsRight(seed: Int) throws {
        var random = Seeded(seed + 1)
        var inbox = QuestionInbox()
        var hub: [UInt8: Card] = [:]
        var rev: UInt64 = 1_000
        var seq: UInt64 = 0
        var nowMs = start
        var next: UInt8 = 1
        var polls: [(asked: UInt64, state: HubState)] = []
        var pushes: [PushAlert] = []
        var told: Set<QuestionId> = []
        for _ in 0..<150 {
            nowMs += UInt64.random(in: 0..<50, using: &random)
            switch Int.random(in: 0..<8, using: &random) {
            case 0, 1:
                let card = try Sample.card(next, askedMs: nowMs)
                hub[next] = card
                seq += 1
                rev += 1
                pushes.append(Sample.alert(.ask(card), next, seq: seq, open: hub.count, nowMs: nowMs))
                next += 1
            case 2:
                guard let gone = hub.keys.sorted().randomElement(using: &random) else { continue }
                hub[gone] = nil
                seq += 1
                rev += 1
                pushes.append(Sample.alert(.gone(.answered, about: nil), gone, seq: seq, open: hub.count, nowMs: nowMs))
            case 3: rev = UInt64.random(in: 1..<2_000, using: &random)
            case 4, 5:
                // The hub writes the state now; it arrives at any time later.
                let cards = hub.sorted { $0.key < $1.key }.map(\.value)
                polls.append((inbox.ask(), Sample.state(cards, rev: rev, nowMs: nowMs)))
            case 6:
                guard !polls.isEmpty else { continue }
                let poll = polls.remove(at: Int.random(in: 0..<polls.count, using: &random))
                inbox.take(poll.state, askedAt: poll.asked)
            default:
                guard !pushes.isEmpty else { continue }
                let index = Int.random(in: 0..<pushes.count, using: &random)
                let push = Bool.random(using: &random) ? pushes[index] : pushes.remove(at: index)
                inbox.take(push)
                if case .gone = push.content { told.insert(push.question) }
            }
            #expect(Set(open(inbox)).isDisjoint(with: told))
        }
        for push in pushes.shuffled(using: &random) { inbox.take(push) }
        let cards = hub.sorted { $0.key < $1.key }.map(\.value)
        inbox.take(Sample.state(cards, rev: rev, nowMs: nowMs), askedAt: inbox.ask())
        #expect(open(inbox) == cards.map(\.question))
        #expect(Set(open(inbox)).isDisjoint(with: told))
    }

    /// Of a host whose link is down the hub repeats what it knew before the answer.
    @Test func aHostOutOfReachProvesNothingAboutAnAnswer() throws {
        let card = try Sample.card()
        var inbox = QuestionInbox()
        inbox.take(Sample.state([card]), askedAt: inbox.ask())
        inbox.sending(card.question)
        inbox.took(AnswerReport(.undecided), for: card.question)
        inbox.take(Sample.state([card], rev: 2, reachable: false), askedAt: inbox.ask())
        #expect(inbox.item(card.question)?.standing == .undecided)
        inbox.take(Sample.state([card], rev: 3), askedAt: inbox.ask())
        #expect(inbox.item(card.question)?.standing == .open)
    }
}
