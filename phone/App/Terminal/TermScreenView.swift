import BellKit
import SwiftUI
import UIKit

/// The screen of a terminal in the size it has on its host. It is scrolled and
/// zoomed on this device only; the host never hears of it.
struct TermScreenView: View {
    let screen: TermScreen

    var body: some View {
        // Worked out for each new screen, and not again while fingers zoom it.
        TermPageView(page: TermPage(screen))
    }
}

/// A screen with what its drawing needs to know of all of it.
struct TermPage {
    let screen: TermScreen
    let columns: Int
    let paper: TermColor
    let spoken: [String]

    init(_ screen: TermScreen) {
        self.screen = screen
        columns = screen.width
        paper = screen.paper
        spoken = screen.spokenRows
    }
}

private struct TermPageView: View {
    let page: TermPage
    @State private var zoom = TermZoom.times(1)
    @GestureState private var pinch: CGFloat = 1
    @State private var selection: TermSelection?
    /// The place there is for the rows.
    @State private var room: CGSize = .zero
    /// Grows with the person's text size.
    @ScaledMetric(relativeTo: .caption2) private var readable: CGFloat = 9
    @Environment(\.displayScale) private var scale

    private static let margin: CGFloat = 8

    var body: some View {
        ZStack {
            Color(page.paper)
            if room.width > 0 { rows }
        }
        .onGeometryChange(for: CGSize.self) { $0.size } action: { room = $0 }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { menu }
        }
    }

    private var fit: TermFit {
        TermFit(
            columns: page.columns, room: max(1, room.width - 2 * Self.margin), ratio: TermGrid.ratio, readable: readable,
            scale: scale
        )
    }

    private var rows: some View {
        let grid = TermGrid(size: fit.size(zoom, pinch: pinch), scale: scale)
        let width = CGFloat(page.columns) * grid.cell.width
        let inner = CGSize(width: room.width - 2 * Self.margin, height: room.height - 2 * Self.margin)
        return ScrollView(.vertical) {
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(page.screen.rows.enumerated()), id: \.offset) { index, row in
                        TermRow(
                            row: row, grid: grid, width: width, paper: page.paper,
                            selected: selection?.columns(in: index, last: TermScreen.span(row) - 1),
                            spoken: index < page.spoken.count ? page.spoken[index] : ""
                        )
                        .equatable()
                    }
                }
                .modifier(TermSelecting(screen: page.screen, cell: grid.cell, selection: $selection))
                // Down to the foot of the page, so that a touch below the last
                // row reaches the handle there.
                .frame(minHeight: max(0, inner.height), alignment: .top)
                .padding(Self.margin)
            }
            .scrollDisabled(width <= inner.width + 1)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        // An agent asks at the bottom. A screen that fits starts at the top.
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(.bottom, for: .sizeChanges)
        .defaultScrollAnchor(.top, for: .alignment)
        .scrollDismissesKeyboard(.interactively)
        .gesture(
            MagnifyGesture()
                .updating($pinch) { value, state, _ in state = value.magnification }
                .onEnded { value in zoom = fit.zoomed(zoom, by: value.magnification) }
        )
        .onTapGesture(count: 2) { withAnimation(.snappy) { zoom = zoom == .times(1) ? .whole : .times(1) } }
        .accessibilityIdentifier("terminal.screen")
    }

    /// Everything that otherwise needs two fingers or a long press.
    private var menu: some View {
        Menu {
            Button(Strings.larger, systemImage: "plus.magnifyingglass") { zoom = fit.zoomed(zoom, by: 1.25) }
            Button(Strings.smaller, systemImage: "minus.magnifyingglass") { zoom = fit.zoomed(zoom, by: 0.8) }
            Button(Strings.wholeWidth, systemImage: "arrow.left.and.right") { zoom = .whole }
            Section {
                Button(Strings.copyScreen, systemImage: "doc.on.doc") {
                    UIPasteboard.general.string = page.screen.text(page.screen.everything)
                }
            }
        } label: {
            Image(systemName: "textformat.size")
        }
        .accessibilityLabel(Strings.terminalView)
    }
}
