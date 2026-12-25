import BellKit
import SwiftUI

/// The keys a phone's keyboard lacks, in two rows (`TermKeyBar`). Its shapes are
/// those of the fork's key rows.
struct TermKeyRows: View {
    let typing: TermTyping

    var body: some View {
        VStack(spacing: 6) {
            ForEach(TermKeyBar.rows, id: \.self) { keys in
                // A row shares the width when all of it fits, and scrolls when not.
                ViewThatFits(in: .horizontal) {
                    row(keys)
                    ScrollView(.horizontal, showsIndicators: false) { row(keys) }
                }
            }
        }
        .disabled(!typing.canType)
    }

    private func row(_ keys: [TermKey]) -> some View {
        HStack(spacing: 6) {
            ForEach(keys) { key in
                Button {
                    typing.press(key)
                } label: {
                    Text(verbatim: key.label())
                        .font(.system(.callout, design: .monospaced).weight(.medium))
                        .foregroundStyle(key.keys == ["ctrl+c"] ? Color.red : Color.primary)
                        .frame(minWidth: 24, minHeight: 40)
                        .fixedSize(horizontal: true, vertical: false)
                        .padding(.horizontal, 4)
                        .frame(maxWidth: .infinity)
                        .background(.fill.tertiary, in: .rect(cornerRadius: 8))
                }
                .buttonStyle(.plain)
                .buttonRepeatBehavior(key.repeats ? .enabled : .disabled)
                .accessibilityLabel(Text(verbatim: key.spoken))
                .accessibilityIdentifier("terminal.key.\(key.keys.joined(separator: " "))")
            }
        }
    }
}
