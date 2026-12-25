import Testing
@testable import BellKit

/// Which of two Live Activities stays.
struct ActivityChoiceTests {
    private func running(_ id: String, _ seq: UInt64, over: Bool = false) -> ActivityChoice.Running {
        ActivityChoice.Running(id: id, seq: seq, isOver: over)
    }

    /// A push has started a new one, which woke the app, while iOS still runs the one of
    /// this morning.
    @Test func theOneAPushJustStartedStays() {
        for all in [[running("old", 100), running("new", 200)], [running("new", 200), running("old", 100)]] {
            var choice = ActivityChoice()
            #expect(choice.choose(among: all, last: "old") == "new")
            // ActivityKit may name them once more, in any order.
            #expect(choice.choose(among: all, last: "new") == "new")
            #expect(choice.choose(among: all.reversed(), last: "new") == "new")
        }
    }

    @Test func oneThatIsOverNeverCounts() {
        var choice = ActivityChoice()
        #expect(choice.choose(among: [], last: "old") == nil)
        #expect(choice.choose(among: [running("old", 100, over: true)], last: "old") == nil)
        #expect(choice.current == nil)
        #expect(choice.choose(among: [running("old", 300, over: true), running("new", 200)], last: "old") == "new")
    }

    /// The hub may still update the one that lost, until iOS has ended it.
    @Test func whatLostOnceDoesNotComeBack() {
        var choice = ActivityChoice()
        #expect(choice.choose(among: [running("old", 100)], last: nil) == "old")
        choice.started("mine")
        #expect(choice.choose(among: [running("old", 101), running("mine", 0)], last: "mine") == "mine")
        #expect(choice.choose(among: [running("old", 102), running("mine", 0), running("pushed", 103)], last: "mine") == "pushed")
        #expect(choice.current == "pushed")
    }

    @Test func amongEqualOnesTheLastOneStays() {
        for all in [[running("a", 0), running("b", 0)], [running("b", 0), running("a", 0)]] {
            var choice = ActivityChoice()
            #expect(choice.choose(among: all, last: "a") == "a")
        }
    }

    @Test func onlyTheEndOfTheCurrentOneMatters() {
        var choice = ActivityChoice()
        _ = choice.choose(among: [running("old", 1), running("new", 2)], last: nil)
        #expect(!choice.ended("old") && choice.current == "new")
        #expect(choice.ended("new") && choice.current == nil)
        // The next one a push starts counts again.
        #expect(choice.choose(among: [running("new", 2, over: true), running("next", 3)], last: "new") == "next")
    }
}
