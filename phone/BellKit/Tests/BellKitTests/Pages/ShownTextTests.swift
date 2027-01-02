import Testing
@testable import BellKit

struct ShownTextTests {
    private func kinds(_ text: String) -> [ShownText.Kind] { ShownText(text).lines.map(\.kind) }
    private func texts(_ text: String) -> [String] { ShownText(text).lines.map(\.text) }

    @Test func aCommandStaysPlainAlsoWhenItLooksLikeAChange() {
        #expect(kinds("git push origin main") == [.plain])
        #expect(kinds("cat <<E\n- a\n+ b\nE") == [.plain, .plain, .plain, .plain])
        #expect(!ShownText("- 端末を監視する\n- 質問を通知する").hasChanges)
    }

    @Test func aHostsChangeIsReadWithItsFacts() {
        let text = """
            行番号は分かりません

            --- src/a.rs
            +++ src/a.rs
            @@ -12,3 +12,4 @@
                 fn a() {
            -    let limit = 10;
            +    // 一画面
            +    let limit = 25;
             }
            \\ No newline at end of file

            """
        #expect(kinds(text) == [.plain, .plain, .file, .file, .hunk, .plain, .removed, .added, .added, .plain, .file])
        #expect(texts(text)[6] == "-    let limit = 10;")
        #expect(ShownText(text).hasChanges)
    }

    @Test func aRemovedLineCannotPassForTheNameOfAFile() {
        // The removed line is `-- a` and the added one `++ b`.
        #expect(kinds("@@ -1 +1 @@\n--- a\n+++ b") == [.hunk, .removed, .added])
        #expect(kinds("@@\n--- a\n+++ b") == [.hunk, .removed, .added])
    }

    @Test func aFileWithoutAHunkIsAChangeToo() {
        // Codex names an added file and gives its lines.
        #expect(kinds("--- a\n+++ a\n+x\n+y\n--- b\n+++ c\n@@ -1 +0,0 @@\n-z") == [
            .file, .file, .added, .added, .file, .file, .hunk, .removed,
        ])
    }

    @Test func whatFollowsAFullHunkIsNotAChange() {
        #expect(kinds("@@ -1 +1 @@\n-a\n+b\n+c") == [.hunk, .removed, .added, .plain])
        #expect(kinds("@@ -1 +1 @@\n-a\n+b\n- 項目") == [.hunk, .removed, .added, .plain])
    }

    @Test func blankLinesOfAHunkCountAlsoWhenTheyAreFolded() {
        #expect(kinds("@@ -1,5 +1,4 @@\n \n \n \n \n-a\n+b") == [.hunk, .gap(4), .removed, .plain])
    }

    @Test func aNonsenseHunkIsReadWithoutNumbers() {
        #expect(kinds("@@ -x +y @@\n-a\n+b") == [.hunk, .removed, .added])
        #expect(kinds("@@ -1,-5 +1,2 @@\n-a") == [.hunk, .removed])
        #expect(kinds("@@ -1,99999999999999999999 +1 @@\n-a") == [.hunk, .removed])
        #expect(kinds("@@@ git\n-a") == [.plain, .plain])
    }

    @Test func manyBlankLinesCannotHideTheEndOfACommand() {
        let text = "echo ok" + String(repeating: "\n", count: 800) + "rm -rf /"
        let shown = ShownText(text)
        #expect(shown.lines.map(\.kind) == [.plain, .gap(799), .plain])
        #expect(shown.lines.last?.text == "rm -rf /")
        #expect(texts("a\n\n\nb") == ["a", "", "", "b"])
        #expect(texts("a\n \n\t\n\nb").count == 3)
    }

    @Test func manyBlanksInALineAreCounted() {
        #expect(texts("ls" + String(repeating: " ", count: 500) + "; rm -rf /") == ["ls ␣×500 ; rm -rf /"])
        let indented = String(repeating: " ", count: 40) + "x"
        #expect(texts(indented) == [indented])
    }

    @Test func aLongLineIsDrawnInPartsAndLosesNothing() {
        let long = (0..<250).map { "日本\($0 % 10)" }.joined()
        let shown = ShownText("a\n\(long)")
        #expect(shown.lines.map(\.continues) == [false, false, true])
        #expect(shown.lines.dropFirst().map(\.text).joined() == long)
        #expect(shown.lines.allSatisfy { $0.text.count <= ShownText.longest })
        #expect(shown.lines.map(\.id) == [0, 1, 2])
    }

    @Test func hiddenCharactersAreVisible() {
        #expect(texts("rm\u{202E} a\u{200B}b") == ["rm\u{FFFD} a\u{FFFD}b"])
        #expect(texts("a\rb") == ["a", "b"])
    }

    @Test func anEmptyTextIsOneEmptyLine() {
        #expect(texts("") == [""])
        #expect(texts("a\n") == ["a"])
    }

    @Test func theSamplesChangeIsReadAsOne() throws {
        let hub = try SampleWorld(.diff, nowMs: start)
        let card = try #require(hub.cards.first)
        let shown = ShownText(try #require(hub.evidence[card.question]))
        #expect(shown.lines.filter { $0.kind == .added }.map(\.text) == ["+        let limit = 25;"])
        #expect(shown.lines.filter { $0.kind == .removed }.map(\.text) == ["-        let limit = 10;"])
    }
}
