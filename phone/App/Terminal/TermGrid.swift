import BellKit
import SwiftUI
import UIKit

/// The cells of a terminal at one size of the font. Drawing, touches and
/// selections all count in them.
struct TermGrid: Equatable {
    /// The font's size in points.
    let size: CGFloat
    /// A whole number of pixels high, so that rows meet without a seam.
    let cell: CGSize
    /// Where text stands in a cell, from its top.
    let baseline: CGFloat

    init(size: CGFloat, scale: CGFloat) {
        self.size = size
        let font = Self.font(size)
        let height = (font.lineHeight * scale).rounded(.up) / scale
        cell = CGSize(width: Self.ratio * size, height: height)
        baseline = (height - font.lineHeight) / 2 + font.ascender
    }

    /// The width of a cell for each point of the size.
    static let ratio: CGFloat = {
        NSString(string: "M").size(withAttributes: [.font: font(100)]).width / 100
    }()

    private static func font(_ size: CGFloat) -> UIFont { .monospacedSystemFont(ofSize: size, weight: .regular) }
}

extension Color {
    init(_ color: TermColor) { self.init(red: color.red, green: color.green, blue: color.blue) }
}

/// One row of a terminal, drawn cell by cell as terminals draw it: a character
/// that is wider or narrower than its cells never moves what follows. The widths
/// come from BellKit.
///
/// It is compared before it is drawn, because most rows stay the same when a
/// screen changes. The drawing is the fork's.
struct TermRow: View, Equatable {
    let row: [TermScreen.Run]
    let grid: TermGrid
    /// The width of the terminal.
    let width: CGFloat
    let paper: TermColor
    let selected: ClosedRange<Int>?
    /// What VoiceOver reads; nothing for a row that is only drawing.
    let spoken: String

    var body: some View {
        // A program that clears a line paints it to its end.
        let rest = TermColor(TermScreen.fill(row)) ?? paper
        Canvas { context, _ in
            var x: CGFloat = 0
            for run in row {
                x += TermInk(run, on: paper, paintsPaper: rest != paper, grid: grid).draw(at: x, in: context)
            }
            if let selected {
                let cells = CGRect(
                    x: CGFloat(selected.lowerBound) * grid.cell.width, y: 0,
                    width: CGFloat(selected.count) * grid.cell.width, height: grid.cell.height
                )
                context.fill(Path(cells), with: .color(.accentColor.opacity(0.35)))
            }
        }
        .frame(width: width, height: grid.cell.height)
        .background(Color(rest))
        .accessibilityElement()
        .accessibilityLabel(Text(verbatim: spoken))
        .accessibilityTextContentType(.console)
        .accessibilityHidden(spoken.isEmpty)
    }
}

/// Draws one run of equal style.
struct TermInk {
    private let run: TermScreen.Run
    private let grid: TermGrid
    private let ink: Color
    private let fill: Color?

    /// A run without a background shows the paper, and must paint it where the
    /// rest of the row has another colour.
    init(_ run: TermScreen.Run, on paper: TermColor, paintsPaper: Bool, grid: TermGrid) {
        self.run = run
        self.grid = grid
        let named = TermColor(run.bg)
        let background = named ?? paper
        let text = TermColor(run.fg) ?? background.plainInk
        let ink = Color(run.inverse ? background : text)
        self.ink = run.dim ? ink.opacity(0.6) : ink
        if run.inverse {
            fill = Color(text)
        } else {
            fill = named != nil || paintsPaper ? Color(background) : nil
        }
    }

    /// Returns the width of its cells.
    func draw(at x: CGFloat, in context: GraphicsContext) -> CGFloat {
        let span = CGFloat(TermScreen.cells(run.text)) * grid.cell.width
        if let fill {
            context.fill(Path(CGRect(x: x, y: 0, width: span, height: grid.cell.height)), with: .color(fill))
        }
        // Hidden text keeps its cells but paints nothing.
        guard !run.hidden else { return span }
        var column = 0
        var ascii = ""
        var asciiColumn = 0
        for character in run.text {
            let cells = TermScreen.cells(String(character))
            if character.isASCII {
                if ascii.isEmpty { asciiColumn = column }
                ascii.append(character)
            } else {
                if !ascii.isEmpty { glyphs(ascii, x, asciiColumn, cells: nil, context) }
                ascii = ""
                if let shape = TermBlock(character) {
                    let cell = CGRect(
                        x: x + CGFloat(column) * grid.cell.width, y: 0, width: grid.cell.width, height: grid.cell.height
                    )
                    context.fill(Path(shape.rect(in: cell)), with: .color(ink.opacity(shape.opacity)))
                } else {
                    glyphs(String(character), x, column, cells: cells, context)
                }
            }
            column += cells
        }
        if !ascii.isEmpty { glyphs(ascii, x, asciiColumn, cells: nil, context) }
        return span
    }

    /// ASCII stands as the monospaced font sets it. Anything else, such as
    /// Japanese from another font or an emoji, is centred in its `cells` and made
    /// smaller when it is wider.
    private func glyphs(_ text: String, _ x: CGFloat, _ column: Int, cells: Int?, _ context: GraphicsContext) {
        guard text.contains(where: { !$0.isWhitespace }) || run.underline || run.strike else { return }
        let resolved = context.resolve(Text(styled(text)).font(.system(size: grid.size, design: .monospaced)))
        let box = resolved.measure(in: CGSize(width: CGFloat.infinity, height: CGFloat.infinity))
        var scale: CGFloat = 1
        var left = x + CGFloat(column) * grid.cell.width
        if let cells {
            let slot = CGFloat(cells) * grid.cell.width
            scale = min(1, slot / max(box.width, 1))
            left += (slot - box.width * scale) / 2
        }
        var placed = context
        placed.translateBy(x: left, y: grid.baseline)
        placed.scaleBy(x: scale, y: scale)
        placed.draw(resolved, at: CGPoint(x: 0, y: -resolved.firstBaseline(in: box)), anchor: .topLeading)
    }

    private func styled(_ text: String) -> AttributedString {
        var styled = AttributedString(text)
        styled.foregroundColor = ink
        if run.underline { styled.underlineStyle = .single }
        if run.strike { styled.strikethroughStyle = .single }
        var intent: InlinePresentationIntent = []
        if run.bold { intent.insert(.stronglyEmphasized) }
        if run.italic { intent.insert(.emphasized) }
        if !intent.isEmpty { styled.inlinePresentationIntent = intent }
        return styled
    }
}

/// A block element or a vertical line, drawn as a shape that fills its cell, so
/// that bars and frames join. A glyph stops short of the row's height.
private struct TermBlock {
    /// The part of the cell it covers, as fractions.
    var x: CGFloat = 0
    var y: CGFloat = 0
    var width: CGFloat = 1
    var height: CGFloat = 1
    var opacity: Double = 1

    init?(_ character: Character) {
        guard let scalar = character.unicodeScalars.first, character.unicodeScalars.count == 1 else { return nil }
        switch scalar.value {
        case 0x2588: break
        case 0x2580: height = 0.5
        case 0x2594: height = 0.125
        case 0x2581...0x2587:
            height = CGFloat(scalar.value - 0x2580) / 8
            y = 1 - height
        case 0x2589...0x258F: width = CGFloat(0x2590 - scalar.value) / 8
        case 0x2590: (x, width) = (0.5, 0.5)
        case 0x2595: (x, width) = (0.875, 0.125)
        case 0x2591: opacity = 0.25
        case 0x2592: opacity = 0.5
        case 0x2593: opacity = 0.75
        // Light and heavy vertical lines, plain and dashed.
        case 0x2502, 0x2506, 0x250A, 0x254E: (x, width) = (0.45, 0.1)
        case 0x2503, 0x2507, 0x250B, 0x254F: (x, width) = (0.4, 0.2)
        default: return nil
        }
    }

    func rect(in cell: CGRect) -> CGRect {
        CGRect(
            x: cell.minX + cell.width * x, y: cell.minY + cell.height * y, width: cell.width * width,
            height: cell.height * height
        )
    }
}
