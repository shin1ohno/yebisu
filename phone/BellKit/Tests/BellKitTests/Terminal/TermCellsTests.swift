import Testing
@testable import BellKit

@Suite struct TermCellsTests {
    @Test func latinTakesACellEach() {
        #expect(TermScreen.cells("❯ hello") == 7)
        #expect(TermScreen.cells("") == 0)
    }

    @Test func chineseJapaneseAndKoreanTakeTwo() {
        // A program's cursor after them is drawn where the terminal put it.
        #expect(TermScreen.cells("好的回电话") == 10)
        #expect(TermScreen.cells("かなカナ한글") == 12)
        #expect(TermScreen.cells("，。\u{3000}") == 6)
        #expect(TermScreen.cells("ＡＢ") == 4)
    }

    @Test func emojiTakeTwo() {
        #expect(TermScreen.cells("👍") == 2)
        #expect(TermScreen.cells("❤️") == 2)
        #expect(TermScreen.cells("👨‍👩‍👧") == 2)
    }

    @Test func boxDrawingAndAccentsTakeOne() {
        #expect(TermScreen.cells("─│█") == 3)
        #expect(TermScreen.cells("é") == 1)
        #expect(TermScreen.cells("❯") == 1)
    }

    /// `ﾊﾞ` is one character to Swift and two cells to a terminal. Counted as
    /// one, it moved the rest of the row to the left.
    @Test func halfWidthVoicedMarksTakeACellOfTheirOwn() throws {
        #expect(TermScreen.cells("ﾊﾞｸﾞ") == 4)
        #expect(TermScreen.cells("ﾌﾟﾛｸﾞﾗﾑ") == 7)
        #expect(TermScreen.cells("\u{FF9E}") == 1)
        // The combining marks of full-width kana take none.
        #expect(TermScreen.cells("か\u{3099}") == 2)
        let screen = TermScreen(columns: 20, rows: [[.init("ﾊﾞｸﾞ修正 ok")]])
        #expect(screen.text(screen.word(at: .init(row: 0, column: 9))) == "ok")
    }
}
