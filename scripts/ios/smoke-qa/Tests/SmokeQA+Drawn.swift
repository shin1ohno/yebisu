import CoreGraphics
import UIKit
import XCTest

// Reports about glyphs that are in the terminal or the sidebar but not on the screen (herdr-app
// #270, #345, #844, #1022, #1069). qa.state cannot tell a drawn glyph from a blank one, so here the
// pixels are the subject; every control is still pressed by its QA identifier and confirmed through
// qa.state. The mock core prints the rows (YEBISU_GLYPH_QA, crates/yebisu/src/core_mock/glyph_qa.rs).
// No driver runs these tests: docs/ci-simulator.md, "Drawn glyphs", has the command.

/// A screenshot's pixels as sRGB, addressed in window points.
private struct DrawnPixels {
    let width: Int
    let height: Int
    private let scale: CGFloat
    private let origin: CGPoint
    private var bytes: [UInt8]

    init(_ app: XCUIApplication) throws {
        let image = XCUIScreen.main.screenshot().image
        let drawn = try XCTUnwrap(image.cgImage, "the screenshot has pixels")
        width = drawn.width
        height = drawn.height
        scale = image.scale
        origin = app.frame.origin
        bytes = [UInt8](repeating: 0, count: drawn.width * drawn.height * 4)
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let bounds = CGRect(x: 0, y: 0, width: drawn.width, height: drawn.height)
        let copied = bytes.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(data: buffer.baseAddress, width: drawn.width, height: drawn.height,
                                          bitsPerComponent: 8, bytesPerRow: drawn.width * 4, space: space,
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            context.draw(drawn, in: bounds)
            return true
        }
        XCTAssertTrue(copied, "the screenshot was read")
    }

    struct Pixel {
        let red: Int
        let green: Int
        let blue: Int
        /// 0 for a grey, 255 for a pure colour; the default theme's text and background stay below 20.
        var chroma: Int { max(red, green, blue) - min(red, green, blue) }
        var luma: Int { (red * 3 + green * 6 + blue) / 10 }
    }

    func pixel(_ x: Int, _ y: Int) -> Pixel {
        let at = (y * width + x) * 4
        return Pixel(red: Int(bytes[at]), green: Int(bytes[at + 1]), blue: Int(bytes[at + 2]))
    }

    /// `frame`, in window points, as the pixel columns and rows it covers.
    func area(_ frame: CGRect) -> (columns: Range<Int>, rows: Range<Int>) {
        func clamp(_ value: CGFloat, _ limit: Int) -> Int { min(max(Int((value * scale).rounded()), 0), limit) }
        let placed = frame.offsetBy(dx: origin.x, dy: origin.y)
        let left = clamp(placed.minX, width), top = clamp(placed.minY, height)
        return (left..<max(left, clamp(placed.maxX, width)), top..<max(top, clamp(placed.maxY, height)))
    }

    func count(in frame: CGRect, where matches: (Pixel) -> Bool) -> Int {
        let (columns, rows) = area(frame)
        var found = 0
        for y in rows {
            for x in columns where matches(pixel(x, y)) { found += 1 }
        }
        return found
    }

    /// The runs of columns (`across`) or rows of `frame` that hold a matching pixel, each with the
    /// pixels in it. A gap below `gap` points does not end a run.
    func runs(in frame: CGRect, across: Bool, gap: CGFloat, where matches: (Pixel) -> Bool) -> [[Pixel]] {
        let (columns, rows) = area(frame)
        let widest = Int(gap * scale)
        var runs: [[Pixel]] = []
        var empty = widest + 1
        for line in across ? columns : rows {
            var found: [Pixel] = []
            for other in across ? rows : columns {
                let here = across ? pixel(line, other) : pixel(other, line)
                if matches(here) { found.append(here) }
            }
            if found.isEmpty {
                empty += 1
            } else if empty > widest || runs.isEmpty {
                runs.append(found)
                empty = 0
            } else {
                runs[runs.count - 1] += found
                empty = 0
            }
        }
        return runs
    }

    /// The part of `frame` that stands out from its most common brightness, the background.
    /// Every third pixel each way is read.
    func inkShare(in frame: CGRect) -> Double {
        let (columns, rows) = area(frame)
        var lumas = [Int](repeating: 0, count: 256)
        for y in stride(from: rows.lowerBound, to: rows.upperBound, by: 3) {
            for x in stride(from: columns.lowerBound, to: columns.upperBound, by: 3) { lumas[pixel(x, y).luma] += 1 }
        }
        let background = lumas.indices.max { lumas[$0] < lumas[$1] } ?? 0
        let ink = lumas.indices.filter { abs($0 - background) > 90 }.map { lumas[$0] }.reduce(0, +)
        return Double(ink) / Double(max(lumas.reduce(0, +), 1))
    }
}

extension SmokeQA {
    /// Launches the mock Herdr 2 core in portrait and waits until its terminal is drawn.
    private func launchDrawn(_ environment: [String: String], _ ready: String,
                             _ predicate: @escaping (QAState) -> Bool = { _ in true }) throws -> (XCUIApplication, QAAx) {
        continueAfterFailure = false
        executionTimeAllowance = 900
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        app.terminate()
        app.launchEnvironment = environment
        app.launchEnvironment["YEBISU_CORE_QA"] = "1"
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        app.launchEnvironment["YEBISU_QA_AX_FRAMES"] = "1"
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        let qa = QAAx(app, useWindowFrames: true)
        try qa.waitState(ready, timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && !$0.isNull("surface")
                && $0.isNull("sheet") && $0.active && predicate($0)
        }
        try qa.hideKeyboard("drawn glyphs launch")
        try qa.settled("the terminal is drawn")
        return (app, qa)
    }

    /// The terminal's area in window points, as qa.state's `key_bar` reports it.
    private func terminalArea(_ qa: QAAx) throws -> CGRect {
        func area(_ state: QAState) -> [Double]? {
            let values = ((state.raw["key_bar"] as? [String: Any])?["terminal"] as? [NSNumber])?.map(\.doubleValue)
            return values?.count == 4 ? values : nil
        }
        let state = try qa.waitState("the terminal's frame is known") { area($0) != nil }
        let values = try XCTUnwrap(area(state))
        return CGRect(x: values[0], y: values[1], width: values[2], height: values[3])
    }

    /// #844: a colour emoji in the first column is drawn in regular weight as in bold.
    func testDrawnLeadingEmoji() throws {
        let (app, qa) = try launchDrawn(["YEBISU_GLYPH_QA": "leading-emoji"], "the leading emoji are printed")
        let terminal = try terminalArea(qa)
        save("drawn-leading-emoji")
        // The first cells only: an emoji further along a row does not count.
        let start = CGRect(x: terminal.minX, y: terminal.minY, width: min(48, terminal.width), height: terminal.height)
        let rows = try DrawnPixels(app).runs(in: start, across: false, gap: 4) {
            $0.red > 180 && $0.green > 120 && $0.blue < 120
        }
        print("DRAWN leading emoji: yellow pixels by row \(rows.map(\.count))")
        XCTAssertEqual(rows.count, 2, "one hand in regular weight and one in bold: \(rows.map(\.count))")
        for (row, pixels) in rows.enumerated() {
            XCTAssertGreaterThan(pixels.count, 50, "the hand of row \(row) is drawn")
        }
        app.terminate()
    }

    /// #270: seven emoji are drawn in colour, each its own picture and not the same box.
    func testDrawnEmojiRow() throws {
        let (app, qa) = try launchDrawn(["YEBISU_GLYPH_QA": "emoji-row"], "the emoji row is printed")
        let terminal = try terminalArea(qa)
        save("drawn-emoji-row")
        let emoji = try DrawnPixels(app).runs(in: terminal, across: true, gap: 6) { $0.chroma > 45 }
        print("DRAWN emoji row: coloured pixels by emoji \(emoji.map(\.count))")
        XCTAssertEqual(emoji.count, 7, "seven emoji in colour: \(emoji.map(\.count))")
        // A missing-glyph box has no colour; two emoji never have the same pixels.
        let pictures = emoji.map { pixels in
            [pixels.count, pixels.map(\.red).reduce(0, +), pixels.map(\.green).reduce(0, +), pixels.map(\.blue).reduce(0, +)]
        }
        XCTAssertEqual(Set(pictures).count, emoji.count, "each is its own picture: \(pictures)")
        for (index, pixels) in emoji.enumerated() {
            XCTAssertGreaterThan(pixels.count, 20, "emoji \(index) is drawn")
        }
        app.terminate()
    }

    /// #1022: a pane made larger keeps its text, in every one of ten rounds.
    func testDrawnZoomKeepsText() throws {
        let (app, qa) = try launchDrawn(["YEBISU_GLYPH_QA": "text"], "one pane with text") { $0.corePanes == 1 }
        try menuItem(qa, QAIds.menuSplit, what: "two panes") { $0.corePanes == 2 }
        try menuItem(qa, QAIds.menuSplit, what: "three panes") { $0.corePanes == 3 }
        try menuItem(qa, QAIds.menuSplitDown, what: "four panes") { $0.corePanes == 4 }
        var shares: [Double] = []
        for round in 1...10 {
            for zoomed in [true, false] {
                try menuItem(qa, QAIds.menuZoomPane, what: zoomed ? "zoomed" : "unzoomed") {
                    $0.coreZoomed == zoomed && $0.corePanes == 4
                }
                try qa.settledKeyboard("round \(round)")
                try qa.settled("round \(round) is drawn")
                // No touch between the change and the screenshot: a repaint would hide the fault.
                let share = try DrawnPixels(app).inkShare(in: terminalArea(qa))
                shares.append(share)
                if share < 0.002 { save("drawn-zoom-\(round)-\(zoomed ? "zoomed" : "tiled")") }
            }
        }
        save("drawn-zoom-last")
        print("DRAWN zoom: text share by screenshot \(shares)")
        XCTAssertEqual(shares.filter { $0 < 0.002 }.count, 0, "screenshots with a background and no text: \(shares)")
        app.terminate()
    }

    /// #1069: every weight and style yebisu asks for is a face of its own.
    func testDrawnFontFaces() throws {
        let (app, qa) = try launchDrawn(["YEBISU_FONT_QA": "1"], "the faces are reported") { $0.raw["fonts"] != nil }
        let state = try qa.waitState("the faces") { $0.raw["fonts"] != nil }
        let fonts = try XCTUnwrap(state.raw["fonts"] as? [String: Any])
        print("DRAWN fonts \(fonts)")
        let ui = try XCTUnwrap(fonts["ui"] as? [String: Int])
        XCTAssertEqual(ui.count, 5, "\(ui)")
        XCTAssertEqual(Set(ui.values).count, 5, "the interface font has five faces: \(ui)")
        let terminal = try XCTUnwrap(fonts["terminal"] as? [String: Int])
        let bundled = ["regular", "bold", "italic", "bold_italic"].compactMap { terminal[$0] }
        XCTAssertEqual(Set(bundled).count, 4, "the terminal font has its four faces: \(terminal)")
        let regular = try XCTUnwrap((fonts["width_regular"] as? NSNumber)?.doubleValue)
        let bold = try XCTUnwrap((fonts["width_bold"] as? NSNumber)?.doubleValue)
        XCTAssertGreaterThan(bold, regular, "bold is drawn bold, not only named so")
        app.terminate()
    }

    /// #345: a space named with an emoji shows it in the sidebar and in the rail. The heart is
    /// purple because no status, badge or accent of the sidebar is.
    func testDrawnEmojiSpaceName() throws {
        let name = "\u{1F49C} test"
        let (app, qa) = try launchDrawn(["YEBISU_CORE_DOC_QA": "emoji-space"], "the space named with an emoji") {
            $0.herdrDocSpaces.first == "\(name):2" && $0.windowFrame(QAIds.sidebarCurrentSpace) != nil
        }
        func purple(_ pixel: DrawnPixels.Pixel) -> Bool {
            pixel.red > 110 && pixel.blue > 150 && pixel.green < 120 && pixel.blue > pixel.green + 70
        }
        try sidebar(app, qa, rail: false)
        let state = try qa.waitState("the space's row") { $0.windowFrame(QAIds.sidebarCurrentSpace) != nil }
        let row = try XCTUnwrap(state.windowFrame(QAIds.sidebarCurrentSpace))
        save("drawn-space-sidebar")
        let full = try DrawnPixels(app).count(in: row, where: purple)
        try sidebar(app, qa, rail: true)
        try qa.settled("the rail is drawn")
        let terminal = try terminalArea(qa)
        save("drawn-space-rail")
        let rail = try DrawnPixels(app).count(
            in: CGRect(x: 0, y: 0, width: terminal.minX, height: terminal.maxY), where: purple)
        // The full sidebar again, as every other test expects it (the choice persists).
        try sidebar(app, qa, rail: false)
        print("DRAWN emoji space name: purple pixels sidebar=\(full) rail=\(rail)")
        XCTAssertGreaterThan(full, 20, "the sidebar draws the emoji of \(name)")
        XCTAssertGreaterThan(rail, 20, "the rail draws the emoji of \(name)")
        app.terminate()
    }
}
