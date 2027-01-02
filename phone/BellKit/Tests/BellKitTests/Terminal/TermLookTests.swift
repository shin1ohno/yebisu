import Foundation
import Testing
@testable import BellKit

struct TermLookTests {
    private func run(_ text: String, bg: String? = nil, inverse: Bool = false) -> TermScreen.Run {
        var run = TermScreen.Run(text)
        run.bg = bg
        run.inverse = inverse
        return run
    }

    @Test func coloursAreThoseAHostNames() throws {
        for name in ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"] {
            #expect(TermColor(name) != nil && TermColor("bright_\(name)") != nil)
        }
        let blue = try #require(TermColor("#0080ff"))
        #expect(blue.red == 0 && blue.blue == 1 && abs(blue.green - 0.5) < 0.01)
        for name in ["#0080f", "#0080ff0", "0080ff", "#+080ff", "#00８0ff", "pink", ""] { #expect(TermColor(name) == nil, "\(name)") }
    }

    /// A light program may leave its text to the terminal, which is dark here.
    @Test func textWithoutAColourCanBeReadOnAnyBackground() throws {
        #expect(TermColor.background.plainInk.red > 0.8)
        for name in ["white", "#ffffff", "yellow", "#fdf6e3"] { #expect(try #require(TermColor(name)).plainInk.red < 0.2) }
    }

    @Test func thePaperIsWhatMostRowsEndIn() {
        let light = [run("a", bg: "#ffffff")]
        #expect(TermScreen(columns: 9, rows: [light, light, [run("b")]]).paper == TermColor("#ffffff"))
        #expect(TermScreen(columns: 9, rows: [[run("b")], [], light]).paper == .background, "a tie is dark, always")
        #expect(TermScreen(columns: 9, rows: []).paper == .background)
    }

    @Test func theWidthCountsJapaneseTwice() {
        #expect(TermScreen(columns: 4, rows: [[run("設定"), run("ab")]]).width == 6)
        #expect(TermScreen(columns: 80, rows: [[run("a")]]).width == 80)
    }

    @Test func aWideTerminalOpensReadableAndCanBeSeenWhole() {
        let wide = TermFit(columns: 200, room: 377, ratio: 0.6, readable: 9, scale: 3)
        #expect(wide.first == 9)
        #expect(wide.whole * 0.6 * 200 <= 377.1)
        let narrow = TermFit(columns: 40, room: 377, ratio: 0.6, readable: 9, scale: 3)
        #expect(narrow.first == narrow.whole && narrow.whole == 14)
    }

    @Test func noSizeIsTooLargeToDraw() {
        for columns in [0, 1, 80, 400, 1_000] {
            let fit = TermFit(columns: columns, room: 377, ratio: 0.6, readable: 9, scale: 3)
            for size in [fit.whole, fit.first, fit.limited(1_000), fit.limited(0)] {
                #expect(size >= TermFit.least && size <= TermFit.most)
                #expect(size * 0.6 * CGFloat(columns) * 3 <= TermFit.widestLayer + 1)
            }
        }
    }

    @Test func zoomingStopsWhereDrawingDoes() {
        let fit = TermFit(columns: 200, room: 377, ratio: 0.6, readable: 9, scale: 3)
        #expect(fit.size(.times(1)) == fit.first && fit.size(.whole) == fit.whole)
        #expect(fit.size(.times(1), pinch: 2) == 18 && fit.zoomed(.times(1), by: 2) == .times(2))
        var zoom = TermZoom.times(1)
        for _ in 0..<20 { zoom = fit.zoomed(zoom, by: 1.25) }
        #expect(fit.size(zoom) == TermFit.most)
        zoom = fit.zoomed(zoom, by: 0.8)
        #expect(fit.size(zoom) < TermFit.most, "one step back shows at once")
        #expect(abs(fit.size(fit.zoomed(.whole, by: 2)) - fit.whole * 2) < 0.001)
    }

    // MARK: Speech

    @Test func framesAreNotRead() {
        var secret = run("password")
        secret.hidden = true
        let screen = TermScreen(columns: 20, rows: [
            [run("╭──────╮")], [run("│ "), run("許可しますか？"), run(" │")], [run("❯ 1. Yes"), secret], [run("⠙ 考え中 \u{E0B0}")], [],
            [run("rm -rf ----  \"$HOME\"")],
        ])
        #expect(screen.spokenRows == ["", "許可しますか？", "❯ 1. Yes", "考え中", "", "rm -rf ---- \"$HOME\""])
    }

    @Test func aChangedLineSaysWhatItIs() {
        #expect(DiffLine(kind: .added, new: 13, text: "    let limit = 25;").spoken == "追加、13行目、let limit = 25;")
        #expect(DiffLine(kind: .removed, old: 12, text: "").spoken == "削除、12行目")
        #expect(DiffLine(kind: .hunk, text: "@@ -1 +1 @@").spoken == "@@ -1 +1 @@")
    }

    // MARK: Keys

    /// `valid` in `crates/yebisu-bell/src/terminals/keys.rs`.
    private func isTaken(_ key: String) -> Bool {
        var parts = key.split(separator: "+", omittingEmptySubsequences: false).map(String.init)
        guard key.utf8.count <= 32, let last = parts.popLast(), parts.allSatisfy(["alt", "ctrl", "shift"].contains) else { return false }
        let named = ["backspace", "backtick", "down", "enter", "esc", "left", "minus", "plus", "right", "slash", "space", "tab", "up"]
        return last.unicodeScalars.count == 1 || named.contains(last)
    }

    @Test func everyKeyOfTheBarIsTakenAndHasAName() {
        let keys = TermKeyBar.rows.flatMap { $0 }
        #expect(Set(keys.map(\.keys)).count == keys.count && Set(keys.map(\.id)).count == keys.count)
        for key in keys {
            #expect(key.keys.count == 1 && key.keys.allSatisfy(isTaken) && key.special == nil)
            #expect(!key.label().isEmpty && !key.spoken.isEmpty && !key.spoken.contains("+"))
        }
        // A long press must not answer an agent twice.
        #expect(keys.filter { $0.keys == ["enter"] }.allSatisfy { !$0.repeats })
        #expect(TermKeyBar.rows.map { Array($0.prefix(9)).flatMap(\.keys) }.flatMap { $0 }.contains("enter"))
    }

    // MARK: Messages

    @Test func aMessageStaysWholeAndPressesNothing() {
        #expect(TermInput.message("はい、続けて\r\n次も\n\n") == [.paste("はい、続けて\n次も")])
        #expect(TermInput.message("\tx\u{1B}[201~\u{202E}y") == [.paste("    x[201~y")])
        #expect(TermInput.message("👩‍💻 ok") == [.paste("👩💻 ok")])
        // The person's own characters, not their canonical twins.
        #expect(TermInput.message("\u{FA19}") == [.paste("\u{FA19}")])
        for empty in ["", " \n\n", "\u{200B}"] { #expect(TermInput.message(empty).isEmpty) }
    }

    @Test func aLongMessageFitsWhatAHostTakes() {
        let text = String(repeating: "長い文章。🇯🇵か\u{3099}", count: 400)
        let pieces = TermInput.message(text).map { send -> String in
            if case let .paste(piece) = send { piece } else { "" }
        }
        #expect(pieces.count > 1 && pieces.joined() == text)
        #expect(pieces.allSatisfy { !$0.isEmpty && $0.utf8.count <= TermInput.maxPiece })
        #expect(TermInput.message(String(repeating: "あ", count: 6_000)).isEmpty)
    }
}
