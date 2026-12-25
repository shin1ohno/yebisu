import Testing
@testable import BellKit

struct OptionListTests {
    private func card(_ body: String, _ labels: [String], parts: Int = 1) throws -> Card {
        var number = 0
        let all = (0..<parts).map { _ in
            CardPart(text: "どれにしますか？", choices: labels.map { label in
                number += 1
                return Sample.choice("c\(number)", .pick, label: label)
            })
        }
        return try Sample.card(kind: .choice, body: body, parts: all)
    }

    @Test func explanationsStandBesideTheirOptions() throws {
        let list = OptionList(try card("長い質問\n1. JSON: 読めます\n2. SQLite", ["JSON", "SQLite"]))
        #expect(list.options.map(\.choice.id) == ["c1", "c2"])
        #expect(list.options.map(\.explanation) == ["読めます", ""])
        #expect(list.rest == "長い質問")
    }

    @Test func aBodyInAnotherOrderExplainsNothing() throws {
        for body in ["1. B: b\n2. A: a", "1. A: a", "1. A: a\n\n2. B: b", "1. A: a\n3. B: b", "1. Aa: a\n2. B: b", ""] {
            let list = OptionList(try card(body, ["A", "B"]))
            #expect(list.options.map(\.explanation) == ["", ""])
            #expect(list.rest == body)
        }
    }

    @Test func aCardWithPartsKeepsItsBody() throws {
        let list = OptionList(try card("1. A: a\n1. A: a", ["A"], parts: 2))
        #expect(list.options.isEmpty)
        #expect(list.rest == "1. A: a\n1. A: a")
    }

    @Test func lookAlikeLettersAreNotTheSameLabel() throws {
        // か + voiced mark, and the composed が.
        for body in ["1. \u{304B}\u{3099}: a", "1. \u{304B}\u{3099}"] {
            let list = OptionList(try card(body, ["\u{304C}"]))
            #expect(list.options.map(\.explanation) == [""])
            #expect(list.rest.utf8.elementsEqual(body.utf8))
        }
    }

    @Test func theSampleExplainsAllItsOptions() throws {
        let card = try #require(try SampleWorld(.choice, nowMs: start).cards.first)
        let list = OptionList(card)
        #expect(list.options.count == 3)
        #expect(list.options.allSatisfy { !$0.explanation.isEmpty })
        #expect(list.rest.isEmpty)
    }
}

struct PageWordsTests {
    @Test func thePagesNameAQuestionAsItsNoticeDoes() throws {
        for kind in Card.Kind.allCases {
            let card = try Sample.card(kind: kind, title: "")
            #expect(card.heading == kind.label)
        }
        let card = try Sample.card()
        #expect(card.heading == "許可の確認: Bash")
        #expect(card.asker == "claude · yebisu · pro-dev")
    }

    @Test func agesAreShort() {
        #expect([0, 59_999, 60_000, 3_599_999, 3_600_000, 86_399_999, 86_400_000, .max].map(Age.words) == [
            "たった今", "たった今", "1分前", "59分前", "1時間前", "23時間前", "1日前", "213503982334日前",
        ])
        #expect([0, 1_250, 59_999, 60_000, 90_500].map(Age.length) == ["0.0秒", "1.2秒", "59.9秒", "1分0秒", "1分30秒"])
    }

    @Test func theListSaysWhyItMayBeWrong() throws {
        var inbox = QuestionInbox()
        #expect(FeedNotice(inbox, status: .connecting, hubNowMs: start) == .connecting(ageMs: nil))
        let number = inbox.ask()
        inbox.take(Sample.state([try Sample.card()]), askedAt: number)
        #expect(FeedNotice(inbox, status: .online, hubNowMs: start) == nil)
        #expect(FeedNotice(inbox, status: .offline, hubNowMs: start + 90_000) == .offline(ageMs: 90_000))
        #expect(FeedNotice(inbox, status: .notPaired, hubNowMs: start) == .notPaired)
        inbox.take(Sample.alert(.ask(try Sample.card(2)), 2, open: 3))
        #expect(FeedNotice(inbox, status: .online, hubNowMs: start) == .missing)
        let refused = HubState(rev: 9, nowMs: start, cards: [], hosts: [], refusedCards: 2)
        let later = inbox.ask()
        inbox.take(refused, askedAt: later)
        #expect(FeedNotice(inbox, status: .online, hubNowMs: start) == .refused(2))
    }

    @Test func anEmptyListClaimsOnlyWhatIsKnown() throws {
        func inbox(waiting: Bool = false, refused: Int = 0) -> QuestionInbox {
            var inbox = QuestionInbox()
            let agent = Agent(id: "a", name: "claude", place: "", state: waiting ? .waiting : .working, sinceMs: start)
            let host = FleetHost(host: Sample.host, name: "pro-dev", epoch: byte(1), reachable: true, agents: [agent])
            let number = inbox.ask()
            inbox.take(HubState(rev: 1, nowMs: start, cards: [], hosts: [host], refusedCards: refused), askedAt: number)
            return inbox
        }
        let new = QuestionInbox()
        #expect(EmptyList(new, status: .connecting, isSlow: true) == .loading)
        #expect(EmptyList(new, status: .offline, isSlow: false) == .unknown)
        #expect(EmptyList(inbox(), status: .online, isSlow: true) == .nobodyWaits)
        #expect(EmptyList(inbox(), status: .connecting, isSlow: false) == .nobodyWaits)
        #expect(EmptyList(inbox(), status: .connecting, isSlow: true) == .nobodyWaited)
        #expect(EmptyList(inbox(), status: .offline, isSlow: false) == .nobodyWaited)
        #expect(EmptyList(inbox(waiting: true), status: .online, isSlow: false) == .atTerminal)
        #expect(EmptyList(inbox(refused: 1), status: .online, isSlow: false) == .hidden)
        // A push has told of a question that has ended, and of one more.
        var missing = inbox()
        missing.take(Sample.alert(.gone(.answered, about: nil), open: 1))
        #expect(EmptyList(missing, status: .online, isSlow: false) == .hidden)
        var one = new
        one.take(Sample.alert(.ask(try Sample.card())))
        #expect(EmptyList(one, status: .online, isSlow: false) == nil)
    }

    @Test func whoNeedsAPersonStandsFirst() {
        func agent(_ id: String, _ state: AgentState, _ since: UInt64, _ questions: [QuestionId] = []) -> Agent {
            Agent(id: id, name: "claude", place: "", state: state, sinceMs: since, questions: questions)
        }
        let host = FleetHost(host: Sample.host, name: "pro-dev", epoch: byte(1), reachable: true, agents: [
            agent("a", .idle, 1), agent("b", .working, 1), agent("c", .waiting, 5), agent("d", .waiting, 2, [byte(1)]),
            agent("e", .finished, 9),
        ])
        #expect(host.ranked.map(\.id) == ["d", "c", "e", "b", "a"])
        #expect(host.ranked.filter(\.waitsAtTerminal).map(\.id) == ["c"])
    }

    @Test func offersAreReadByKind() throws {
        let card = try Sample.card(parts: [Sample.permission(.presence, more: true)])
        let offers = Offers.of(card, on: .app)
        #expect(offers.choices.map(\.id) == ["c2", "c1", "c3"])
        #expect(offers.wordsNeed == .unlocked)
        #expect(card.isGrave)
        #expect(Offers.of(try Sample.card(reply: .none), on: .app).wordsNeed == nil)
        // A lasting permission beside a harmless one always needs presence.
        #expect(!(try Sample.card(parts: [Sample.permission(more: true)])).isGrave)
    }

    @Test func wordsGoWhereTheCardTakesThem() throws {
        var reply = AnswerForm(card: try Sample.card())
        reply.words = " develop へ "
        #expect(reply.inWords == .success(AnswerContent(reply: "develop へ")))

        var custom = AnswerForm(card: try Sample.card(kind: .choice, parts: [Sample.picks(2)], reply: .none))
        custom.toggle("c1", in: 0)
        custom.words = "どちらでもない"
        #expect(custom.words == "どちらでもない")
        #expect(!custom.isPicked("c1", in: 0))
        #expect(custom.inWords == .success(AnswerContent(answers: [PartAnswer(text: "どちらでもない")])))

        var none = AnswerForm(card: try Sample.card(reply: .none))
        none.words = "x"
        #expect(none.words.isEmpty)
        #expect(none.inWords == .failure(.text(part: nil, .empty)))
        reply.words = String(repeating: "あ", count: 700)
        #expect(reply.inWords == .failure(.text(part: nil, .tooLong)))
    }

    /// Choices have the same names on every card, so the answer to one would fit the next.
    @Test func aFormAnswersOnlyTheCardItWasFilledInFor() throws {
        let (first, next) = (try Sample.card(1), try Sample.card(2))
        var form = AnswerForm(card: first)
        form.toggle("c1", in: 0)
        let content = try #require(try? form.content(for: first)?.get())
        #expect(try content.need(for: next) == .unlocked, "nothing later would notice")
        #expect(form.content(for: next) == nil)
        // Also when the same question got another text.
        #expect(form.content(for: try Sample.card(1, body: "git push --force")) == nil)
    }
}
