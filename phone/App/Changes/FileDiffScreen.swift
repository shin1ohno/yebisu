import BellKit
import SwiftUI

/// The unified diff of one file. The host has cut a long one, and lines are made
/// as they scroll in, so neither stalls the app.
struct FileDiffScreen: View {
    let file: ChangedFile
    /// The width of the page, which coloured lines fill however short they are.
    @State private var page: CGFloat = 0
    @ScaledMetric(relativeTo: .caption) private var size: CGFloat = 12

    var body: some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { page = $0 }
            .navigationTitle(NSString(string: file.path).lastPathComponent)
            .navigationBarTitleDisplayMode(.inline)
    }

    @ViewBuilder private var content: some View {
        if file.lines.isEmpty {
            ContentUnavailableView {
                Label(Strings.noLines, systemImage: "doc.text")
            } description: {
                Text(verbatim: file.path)
                if file.truncated, let note = file.note { Text(verbatim: note) }
            }
        } else {
            let gutter = DiffGutter(file.lines, size: size)
            ScrollView([.vertical, .horizontal]) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    heading
                    ForEach(Array(file.lines.enumerated()), id: \.offset) { _, line in DiffLineRow(line: line, gutter: gutter) }
                    if file.truncated {
                        Label(Strings.cutHere, systemImage: "scissors")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                            .padding(12)
                    }
                }
                // Known before the lines are made, so that the page does not grow
                // sideways under the finger.
                .frame(width: max(page, gutter.width), alignment: .leading)
            }
            // A diff shorter than the page would otherwise stand in its middle.
            .defaultScrollAnchor(.topLeading)
        }
    }

    /// The whole path, and first of all what is missing.
    private var heading: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: file.path).font(.footnote.monospaced())
            HStack(spacing: 8) {
                Text(verbatim: file.status.label)
                if file.added > 0 { Text(verbatim: Strings.added(file.added)) }
                if file.removed > 0 { Text(verbatim: Strings.removed(file.removed)) }
            }
            .font(.footnote)
            .foregroundStyle(.secondary)
            if let note = file.note {
                Label(note, systemImage: "scissors").font(.footnote).foregroundStyle(.secondary)
            }
        }
        .padding(12)
        .frame(width: page, alignment: .leading)
    }
}

/// The columns of a diff: a line number, a mark and the text.
private struct DiffGutter {
    let size: CGFloat
    let number: CGFloat
    /// Of the widest line, with everything before it.
    let width: CGFloat

    static let margin: CGFloat = 8

    init(_ lines: [DiffLine], size: CGFloat) {
        self.size = size
        let cell = TermGrid.ratio * size
        let digits = String(lines.reduce(0) { max($0, $1.new ?? 0, $1.old ?? 0) }).count
        number = CGFloat(digits) * cell + 1
        // One more for the mark, one for rounding.
        let widest = lines.reduce(0) { max($0, TermScreen.cells($1.text)) }
        width = number + CGFloat(widest + 2) * cell + 3 * Self.margin
    }
}

private struct DiffLineRow: View {
    let line: DiffLine
    let gutter: DiffGutter

    /// A line about the diff, not of the file.
    private var isRemark: Bool { line.kind == .hunk || line.kind == .meta }

    var body: some View {
        HStack(spacing: DiffGutter.margin) {
            if !isRemark {
                Text(verbatim: (line.new ?? line.old).map { String($0) } ?? "")
                    .foregroundStyle(.secondary)
                    .frame(width: gutter.number, alignment: .trailing)
            }
            Text(verbatim: line.mark + line.text).foregroundStyle(isRemark ? .secondary : .primary).fixedSize()
        }
        .font(.system(size: gutter.size, design: .monospaced))
        .lineLimit(1)
        .padding(.horizontal, DiffGutter.margin)
        .padding(.vertical, 1)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(background)
        .accessibilityElement()
        .accessibilityLabel(Text(verbatim: line.spoken))
        .accessibilityTextContentType(.sourceCode)
    }

    private var background: Color {
        switch line.kind {
        case .added: .green.opacity(0.18)
        case .removed: .red.opacity(0.18)
        case .hunk: .secondary.opacity(0.12)
        case .context, .meta: .clear
        }
    }
}
