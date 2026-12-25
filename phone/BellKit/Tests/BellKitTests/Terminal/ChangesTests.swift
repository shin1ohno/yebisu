import Foundation
import Testing
@testable import BellKit

/// The JSON the host writes for a working tree and a screen.
struct ChangesTests {
    private func decode<T: Decodable>(_ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    @Test func aListReadsItsFilesAndCountsWhatItLeftOut() throws {
        let list = try JSONDecoder().decode(ChangeList.self, from: Vectors.api("changes"))
        #expect(list.base == "main" && list.total == 4 && list.unlisted == 2 && list.truncated)
        #expect(list.note?.contains("2件") == true)
        let file = list.files[0]
        #expect(file.path == "src/設定.rs" && file.status == .modified && file.added == 1 && file.removed == 1)
        #expect(file.lines.map(\.kind) == [.hunk, .context, .removed, .added])
        #expect(file.lines.map(\.mark) == ["", " ", "-", "+"])
        #expect(file.lines[2].old == 2 && file.lines[2].new == nil && file.lines[3].new == 2)
        #expect(file.note == nil)
        #expect(list.files[1].note?.contains("端末") == true)
    }

    /// Code can hide what it does behind characters nobody sees.
    @Test func linesShowWhatIsHidden() throws {
        let list = try JSONDecoder().decode(ChangeList.self, from: Vectors.api("changes"))
        #expect(list.files[0].lines[3].text == "    new();\u{FFFD}")
        let line: DiffLine = try decode(#"{"kind":"added","old":null,"new":1,"text":"a\r\nb\u001b[2J"}"#)
        #expect(line.text == "a b\u{FFFD}[2J")
    }

    @Test func aNewerHostsWordsStillDecode() throws {
        let file: ChangedFile = try decode(#"{"path":"a","status":"copied","added":0,"removed":0,"truncated":false,"lines":[{"kind":"folded","text":"x"}]}"#)
        #expect(file.status == .modified && file.lines[0].kind == .meta)
        #expect(throws: (any Error).self) { try decode(#"{"path":"a"}"#) as ChangedFile }
    }

    @Test func anEmptyListSaysWhy() throws {
        #expect(ChangeList(base: "HEAD", files: [], total: 0).note == "変更はありません。")
        #expect(ChangeList(base: "HEAD", files: [], total: 9).note == "変更が大きすぎて表示できません。")
    }

    @Test func aScreenReadsItsRuns() throws {
        let screen = try JSONDecoder().decode(TermScreen.self, from: Vectors.api("screen"))
        #expect(screen.rev == 9 && screen.columns == 40 && screen.rows.count == 3)
        #expect(screen.rows[0][1].fg == "bright_blue" && screen.rows[0][1].bold && !screen.rows[0][0].bold)
        #expect(screen.rows[2][0].hidden && screen.rows[2][0].inverse)
        // A bell is a control character; the columns stay.
        #expect(screen.rows[2][1].text == " ok ")
        #expect(screen.plainText == "❯ ﾊﾞｸﾞを直す\n\n ok ")
    }

    @Test func aScreenOfAnyOtherSizeIsRefused() {
        for json in [
            #"{"rev":1,"columns":1001,"rows":[]}"#, #"{"rev":1,"columns":-1,"rows":[]}"#,
            #"{"rev":1,"columns":1,"rows":["# + Array(repeating: "[]", count: 1_001).joined(separator: ",") + "]}",
        ] {
            #expect(throws: BellError.size("screen")) { try decode(json) as TermScreen }
        }
    }

    /// An older host does not say whether it left something out.
    @Test func aScreenSaysThatItIsAPartOfALargerOne() throws {
        let screen = { (more: String) throws -> TermScreen in try decode(#"{"rev":1,"columns":9,"rows":[]\#(more)}"#) }
        #expect(try screen(#","cut":true"#).cut)
        #expect(try !screen(#","cut":false"#).cut)
        #expect(try !screen("").cut)
    }

    @Test func aJoinedEmojiStaysWholeOnAScreen() throws {
        let screen: TermScreen = try decode(#"{"rev":1,"columns":9,"rows":[[{"text":"👩‍💻\u202e\u200b"}]]}"#)
        #expect(screen.rows[0][0].text == "👩‍💻\u{FFFD}\u{FFFD}")
    }
}
