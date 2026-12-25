import Testing
@testable import BellKit

/// What the page of one question allows, for every way it can stand.
struct QuestionPageTests {
    private func inbox(_ cards: [Card], reachable: Bool = true, at number: UInt64? = nil) -> QuestionInbox {
        var inbox = QuestionInbox()
        let asked = inbox.ask()
        inbox.take(Sample.state(cards, reachable: reachable), askedAt: number ?? asked)
        return inbox
    }

    private func page(
        _ inbox: QuestionInbox, _ question: UInt8 = 1, lookup: QuestionPage.Lookup = .none, report: AnswerReport.End? = nil,
        answered: CardDigest? = nil, isSending: Bool = false, hubNowMs: UInt64 = start
    ) -> QuestionPage {
        QuestionPage(
            inbox.item(byte(question)), lookup: lookup, report: report.map(AnswerReport.init), answered: answered,
            isSending: isSending, hubNowMs: hubNowMs
        )
    }

    @Test func anOpenQuestionOffersWhatTheAppMayOffer() throws {
        let card = try Sample.card()
        let page = page(inbox([card]))
        #expect(page.stage == .open(Offers.of(card, on: .app)))
        #expect(page.card == card)
        #expect(page.report == nil)
    }

    @Test func nothingCanBePressedWhileAnAnswerLeaves() throws {
        let card = try Sample.card()
        var inbox = inbox([card])
        #expect(page(inbox, isSending: true).stage == .sending)
        inbox.sending(card.question)
        #expect(page(inbox).stage == .sending)
    }

    @Test func aQuestionOutOfReachOrOfTheTerminalOffersNothing() throws {
        let card = try Sample.card()
        #expect(page(inbox([card], reachable: false)).stage == .hostUnreachable)
        let mute = try Sample.card(parts: [CardPart(text: "続けますか？", choices: [])], reply: .none)
        #expect(page(inbox([mute])).stage == .terminalOnly)
    }

    @Test func anExpiredQuestionOffersNothing() throws {
        let card = try Sample.card()
        #expect(page(inbox([card]), hubNowMs: card.expiresMs - 1).stage != .ended(.expired))
        #expect(page(inbox([card]), hubNowMs: card.expiresMs).stage == .ended(.expired))
    }

    @Test(arguments: [
        (AnswerReport.End.decided(.applied), ClosedReason.answered),
        (.decided(.lost), .answeredAtTerminal),
        (.decided(.closed(.expired)), .expired),
    ])
    func theHostsWordEndsTheQuestionAtOnce(_ end: AnswerReport.End, _ reason: ClosedReason) throws {
        // Also when the list still has it, or never had it.
        let card = try Sample.card()
        #expect(page(inbox([card]), report: end, answered: card.digest).stage == .ended(reason))
        let unlisted = page(QuestionInbox(), lookup: .found(card), report: end, answered: card.digest)
        #expect(unlisted.stage == .ended(reason))
        #expect(unlisted.report?.end == end)
    }

    @Test func aFailureThatMayPassLeavesTheButtonsAndSaysWhatHappened() throws {
        let card = try Sample.card()
        for end in [AnswerReport.End.notSent, .unsigned(.declined), .decided(.hostUnreachable), .refused(status: 503)] {
            let page = page(inbox([card]), report: end, answered: card.digest)
            #expect(page.stage == .open(Offers.of(card, on: .app)))
            #expect(page.report?.end == end)
        }
    }

    /// Somebody may accept this device on the agent's host while the page is open, and
    /// nothing tells the page.
    @Test func aDeviceThatIsNotAcceptedYetMayAnswerAgain() throws {
        let card = try Sample.card()
        let page = page(inbox([card]), report: .decided(.unauthorized), answered: card.digest)
        #expect(page.stage == .open(Offers.of(card, on: .app)))
        #expect(page.report?.end == .decided(.unauthorized), "the explanation stays")
        #expect(page.report?.body.contains("もう一度回答") == true)
    }

    @Test func aRefusalForGoodTakesTheButtonsAwayFromThatCardOnly() throws {
        let card = try Sample.card()
        for end in [AnswerReport.End.decided(.changed), .decided(.notOffered), .refused(status: 400)] {
            #expect(page(inbox([card]), report: end, answered: card.digest).stage == .refused)
            // Without knowing which card it was, the safe side.
            #expect(page(inbox([card]), report: end).stage == .refused)
            let newer = try Sample.card(body: "git push --force")
            let page = page(inbox([newer]), report: end, answered: card.digest)
            #expect(page.stage == .open(Offers.of(newer, on: .app)))
            #expect(page.report == nil)
        }
    }

    @Test func nobodyAnswersTwiceWhileTheFirstAnswerMayBeOnItsWay() throws {
        let card = try Sample.card()
        var inbox = inbox([card])
        inbox.sending(card.question)
        inbox.took(AnswerReport(.undecided), for: card.question)
        #expect(page(inbox, report: .undecided, answered: card.digest).stage == .undecided)
        #expect(page(QuestionInbox(), lookup: .found(card), report: .undecided, answered: card.digest).stage == .undecided)

        // The hub was asked after that and still lists it.
        let number = inbox.ask()
        inbox.take(Sample.state([card], rev: 2), askedAt: number)
        let later = page(inbox, report: .undecided, answered: card.digest)
        #expect(later.stage == .open(Offers.of(card, on: .app)))
        #expect(later.report == nil)
    }

    @Test func aQuestionTheListDoesNotHoldIsLookedUp() throws {
        let card = try Sample.card()
        #expect(page(QuestionInbox()).stage == .loading)
        #expect(page(QuestionInbox(), lookup: .failed).stage == .unknown)
        #expect(page(QuestionInbox(), lookup: .over).stage == .ended(.unknownQuestion))
        #expect(page(QuestionInbox(), lookup: .found(card)).stage == .open(Offers.of(card, on: .app)))
    }

    @Test func aBriefIsShownUntilItsCardIsThere() throws {
        let brief = try Brief(title: "計画", body: "1. 監視する…", hostName: "pro-dev", agent: "claude", place: "yebisu")
        var inbox = QuestionInbox()
        inbox.take(Sample.alert(.askBriefly(brief)))
        #expect(page(inbox).stage == .loading)
        #expect(page(inbox).brief == brief)
        let card = try Sample.card()
        let loaded = page(inbox, lookup: .found(card))
        #expect(loaded.stage == .open(Offers.of(card, on: .app)))
        #expect(loaded.brief == nil)
        // It ended while its card was on the way.
        inbox.take(Sample.alert(.gone(.answered, about: nil), seq: 2, open: 0))
        #expect(page(inbox, lookup: .found(card)).stage == .ended(.answered))
    }

    @Test func theListsCardWinsOverAnOlderLookup() throws {
        let (old, new) = (try Sample.card(), try Sample.card(body: "git push --force"))
        #expect(page(inbox([new]), lookup: .found(old)).card == new)
    }

    @Test func onlyADangerousPermissionNeedsTheWholeText() throws {
        let card = try Sample.card(parts: [Sample.permission(.presence, more: true)])
        #expect(card.needsWholeText(for: AnswerContent(answers: [PartAnswer(choices: ["c1"])])))
        #expect(card.needsWholeText(for: AnswerContent(answers: [PartAnswer(choices: ["c3"])])))
        #expect(!card.needsWholeText(for: AnswerContent(answers: [PartAnswer(choices: ["c2"])])))
        #expect(!card.needsWholeText(for: AnswerContent(reply: "やめてください")))
        // What the card does not offer is refused for another reason.
        #expect(!card.needsWholeText(for: AnswerContent(answers: [PartAnswer(choices: ["c9"])])))
        let plain = try Sample.card()
        #expect(!plain.needsWholeText(for: AnswerContent(answers: [PartAnswer(choices: ["c1"])])))
    }

    @Test func aBodyThatIsTheWholeTextNeedsNoLoading() throws {
        #expect(try Sample.card(body: "rm -rf cache", evidence: "rm -rf cache").wholeText?.text == "rm -rf cache")
        #expect(try Sample.card(body: "rm -rf cache", evidence: "rm -rf cache /").wholeText == nil)
    }

    @Test func theNextQuestionIsNeverTheSameOne() throws {
        let cards = try (1...3).map { try Sample.card(UInt8($0), askedMs: start + UInt64($0)) }
        let inbox = inbox(cards)
        #expect(inbox.next(after: byte(1)) == byte(2))
        #expect(inbox.next(after: byte(3)) == byte(1))
        // This one has ended: the oldest open one.
        #expect(inbox.next(after: byte(9)) == byte(1))
        #expect(self.inbox([cards[0]]).next(after: byte(1)) == nil)
        #expect(QuestionInbox().next(after: byte(1)) == nil)
    }
}
