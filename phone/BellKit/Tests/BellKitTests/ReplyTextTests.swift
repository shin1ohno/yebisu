import Foundation
import Testing
@testable import BellKit

struct ReplyTextTests {
    @Test func wordsBecomeWhatTheHostTakes() throws {
        #expect(ReplyText.prepare("  はい、続けて。\n") == .success("はい、続けて。"))
        #expect(ReplyText.prepare("1\r\n2\r3\u{2028}4") == .success("1\n2\n3\n4"))
        #expect(ReplyText.prepare("a\tb\u{1B}[31m") == .success("a b[31m"))
        // Invisible characters go; what they joined falls apart and stays.
        #expect(ReplyText.prepare("\u{FEFF}👩\u{200D}💻\u{202E}") == .success("👩💻"))
        #expect(ReplyText.prepare(" \n\u{200B}") == .failure(.empty))
    }

    @Test func dictatedKanaIsComposed() throws {
        let words = try ReplyText.prepare("か\u{3099}き\u{3099}").get()
        #expect(words.utf8.elementsEqual("がぎ".utf8))
    }

    @Test func longWordsAreRefusedAndNeverCut() throws {
        #expect(try ReplyText.prepare(String(repeating: "あ", count: 666)).get().utf8.count == 1_998)
        #expect(ReplyText.prepare(String(repeating: "あ", count: 667)) == .failure(.tooLong))
        #expect(ReplyText.prepare(String(repeating: "a", count: 2_001)) == .failure(.tooLong))
    }

    @Test(arguments: 0..<200) func whateverIsWrittenPassesTheHostsCheck(seed: Int) throws {
        var random = Seeded(seed + 1)
        let raw = random.text(upTo: 60)
        guard case let .success(words) = ReplyText.prepare(raw) else {
            #expect(!raw.unicodeScalars.contains { SafeText.isPlain($0) && !$0.properties.isWhitespace } )
            return
        }
        #expect(throws: Never.self) { try ReplyText.check(words) }
        #expect(ReplyText.prepare(words) == .success(words))
    }
}
