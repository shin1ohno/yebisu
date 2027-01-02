import Foundation
import Testing
@testable import BellKit

struct WatchOpeningTests {
    private func list(_ cards: [Card], more: Int = 0) -> WatchQuestions {
        var inbox = QuestionInbox()
        inbox.take(Sample.state(cards), askedAt: inbox.ask())
        var questions = WatchQuestions(inbox, of: Sample.host, hubNowMs: start)
        questions.more += more
        return questions
    }

    @Test func theOnlyQuestionOpensByItself() throws {
        let opening = WatchOpening()
        let (one, two) = try (Sample.card(1), Sample.card(2))
        #expect(opening.only(in: list([one])) == one)
        #expect(opening.only(in: list([])) == nil)
        #expect(opening.only(in: list([one, two])) == nil)
        // There is another one that the watch cannot show.
        #expect(opening.only(in: list([one], more: 1)) == nil)
    }

    @Test func goingBackShowsTheList() throws {
        var opening = WatchOpening()
        let (one, two) = try (Sample.card(1), Sample.card(2))
        opening.closed(byte(1))
        #expect(opening.only(in: list([one])) == nil)
        // Another one that is alone now has not been seen yet.
        #expect(opening.only(in: list([two])) == two)
        // The wrist is raised again.
        opening.appeared()
        #expect(opening.only(in: list([one])) == one)
    }

    /// A double tap can only run a button that the app marks for it, and the app
    /// marks none that answers. The first button is safe all the same.
    @Test func theFirstButtonOnTheWristNeverAllows() throws {
        for card in try PressRuleTests.shapes() {
            let buttons = Offers.of(card, on: .watchApp).wristButtons
            if case let .choice(first) = buttons.first { #expect(!first.effect.allows, "\(card.kind)") }
            #expect(buttons.dropFirst().allSatisfy { $0 != .back })
        }
        let onlyAllow = CardPart(text: "実行しますか？", choices: [Sample.choice("c1", .allow, .unlocked)])
        let card = try Sample.card(parts: [onlyAllow], reply: .none)
        #expect(Offers.of(card, on: .watchApp).wristButtons == [.back, .choice(onlyAllow.choices[0])])
    }
}
