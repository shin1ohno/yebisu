import Testing
@testable import BellKit

@Suite struct TermInputTests {
    @Test func charactersBecomeHerdrKeyNames() {
        #expect(TermInput.sends(for: "ls -a /tmp\n") == [.keys([
            "l", "s", "space", "minus", "a", "space", "slash", "t", "m", "p", "enter",
        ])])
        #expect(TermInput.key(for: "+") == "plus")
        #expect(TermInput.key(for: "`") == "backtick")
        #expect(TermInput.key(for: "é") == "é")
    }

    @Test func aHeldModifierAppliesToTheFirstCharacterOnly() {
        #expect(TermInput.sends(for: "Cx", modifiers: .ctrl) == [.keys(["ctrl+c", "x"])])
        #expect(TermInput.sends(for: "b", modifiers: [.ctrl, .alt]) == [.keys(["ctrl+alt+b"])])
        #expect(TermInput.named("up", modifiers: .shift) == "shift+up")
    }

    @Test func controlCharactersAreDropped() {
        #expect(TermInput.sends(for: "\u{7}") == [])
        #expect(TermInput.key(for: "\u{200B}") == nil)
        #expect(TermInput.key(for: "\u{9B}") == nil, "the hub refuses a request with such a key")
        #expect(TermInput.sends(for: "e\u{301}\u{1B}[201~") == [.paste("e\u{301}[201~")])
    }

    @Test func longTextIsPastedWhole() {
        let long = String(repeating: "word ", count: 20)
        #expect(TermInput.sends(for: long) == [.paste(long)])
    }

    @Test func longTextWithNewlinesStaysKeysInBoundedRequests() {
        // A paste would not press Enter, so lines typed stay keys.
        let text = String(repeating: "a", count: 70) + "\n"
        let sends = TermInput.sends(for: text)
        #expect(sends.count == 2)
        guard case let .keys(first) = sends[0], case let .keys(second) = sends[1] else {
            Issue.record("keys expected")
            return
        }
        #expect(first.count == TermInput.maxKeys)
        #expect(second.last == "enter")
    }

    /// The host presses one Unicode scalar at a time. What is more than that was
    /// lost without a word.
    @Test func charactersOfSeveralScalarsArePasted() {
        #expect(TermInput.sends(for: "👩‍💻") == [.paste("👩‍💻")])
        #expect(TermInput.sends(for: "はい 👍🏻") == [.paste("はい 👍🏻")])
        #expect(TermInput.sends(for: "はい") == [.keys(["は", "い"])])
    }

    /// A command that lost a character is another command.
    @Test func everyLineKeepsAllItsCharacters() {
        #expect(TermInput.sends(for: "rm ﾊﾞｯｸ\n") == [.paste("rm ﾊﾞｯｸ"), .keys(["enter"])])
        #expect(TermInput.sends(for: "ls\nrm ﾊﾞ\r\npwd\r") == [
            .keys(["l", "s", "enter"]), .paste("rm ﾊﾞ"), .keys(["enter", "p", "w", "d", "enter"]),
        ])
        // Spaces of other widths have no key either.
        #expect(TermInput.sends(for: "あ　い") == [.paste("あ　い")])
        #expect(TermInput.sends(for: "あ　い\n") == [.paste("あ　い"), .keys(["enter"])])
        // A modifier is for one key; what follows is typed as ever.
        #expect(TermInput.sends(for: "c👍🏻", modifiers: .ctrl) == [.keys(["ctrl+c"]), .paste("👍🏻")])
        #expect(TermInput.sends(for: "\n\n") == [.keys(["enter", "enter"])])
        #expect(TermInput.sends(for: "") == [])
    }

    /// Any text: what a person can see arrives, in order and in requests the hub
    /// takes, and Enter is never part of a paste.
    @Test(arguments: 0..<40) func nothingVisibleIsLost(seed: Int) {
        var random = Seeded(seed + 1)
        let names = ["space": " ", "enter": "\n", "tab": "\t", "minus": "-", "plus": "+", "slash": "/", "backtick": "`"]
        for _ in 0..<50 {
            let text = random.text(upTo: random.one([4, 12, 150]))
            var arrived = ""
            for send in TermInput.sends(for: text) {
                switch send {
                case let .keys(keys):
                    #expect((1...TermInput.maxKeys).contains(keys.count))
                    arrived += keys.map { names[$0] ?? $0 }.joined()
                case let .paste(piece):
                    #expect((1...TermInput.maxText).contains(piece.utf8.count) && !piece.contains("\n"))
                    arrived += piece
                }
            }
            let visible = { (text: String) in
                text.flatMap { $0 == "\r" || $0 == "\r\n" ? "\n".unicodeScalars : $0.unicodeScalars }.filter {
                    $0 == "\n" || $0 == "\t" || !(SafeText.isControl($0) || $0.properties.isDefaultIgnorableCodePoint)
                }
            }
            #expect(visible(arrived).elementsEqual(visible(text)), "\(text.debugDescription)")
        }
    }

    @Test func pastesStayWithinARequest() {
        let text = String(repeating: "あ👩‍💻", count: 4_000)
        var joined = ""
        for send in TermInput.sends(for: text) {
            guard case let .paste(piece) = send else {
                Issue.record("a paste expected")
                return
            }
            #expect(piece.utf8.count <= TermInput.maxText)
            joined += piece
        }
        #expect(joined == text)
    }
}
