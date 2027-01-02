import BellKit
import SwiftUI

/// What changed in the folder of the agent that asked, read-only: the files, and
/// for each its unified diff. The host ran Git and set every bound; this only
/// shows what it sent. The fork also compares branches and shows checks.
struct ChangesScreen: View {
    let question: QuestionId
    @Environment(AppState.self) private var state
    @State private var changes: ChangeList?
    @State private var problem: String?

    var body: some View {
        List {
            if let changes {
                files(changes)
            } else if let problem {
                ContentUnavailableView {
                    Label(Strings.noChanges, systemImage: "exclamationmark.triangle")
                } description: {
                    Text(verbatim: problem)
                } actions: {
                    Button(Strings.tryAgain) { Task { await load() } }
                }
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .navigationTitle(Strings.changes)
        .navigationBarTitleDisplayMode(.inline)
        .refreshable { await load() }
        .task { if changes == nil { await load() } }
    }

    private func load() async {
        problem = nil
        do {
            changes = try await state.call(HubAPI.changes(question))
        } catch {
            guard !Task.isCancelled else { return }
            // Old lines beside a message would be taken for the present ones.
            changes = nil
            problem = Strings.problem(error)
        }
    }

    @ViewBuilder private func files(_ changes: ChangeList) -> some View {
        if changes.files.isEmpty {
            ContentUnavailableView {
                Label(Strings.nothingChanged, systemImage: changes.total == 0 ? "checkmark.circle" : "scissors")
            } description: {
                Text(verbatim: changes.total == 0 ? "" : changes.note ?? "")
            }
        } else {
            Section {
                // Before the files, so that nobody reads to the end to learn that
                // some are missing.
                if let note = changes.note {
                    Label(note, systemImage: "scissors").font(.footnote).foregroundStyle(.secondary)
                }
                // A path can be there twice: deleted for Git, and new again.
                ForEach(Array(changes.files.enumerated()), id: \.offset) { _, file in
                    NavigationLink {
                        FileDiffScreen(file: file)
                    } label: {
                        FileRow(file: file)
                    }
                }
            } header: {
                Text(verbatim: Strings.changedFiles(changes.total, base: changes.base))
            }
        }
    }
}

/// A file's name, folder, state and how many lines changed.
private struct FileRow: View {
    let file: ChangedFile

    var body: some View {
        let path = NSString(string: file.path)
        HStack(spacing: 10) {
            Image(systemName: file.status.symbol)
                .foregroundStyle(file.status.color)
                .accessibilityLabel(file.status.label)
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: path.lastPathComponent).font(.body.monospaced()).lineLimit(1).truncationMode(.middle)
                if !path.deletingLastPathComponent.isEmpty {
                    Text(verbatim: path.deletingLastPathComponent)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.head)
                }
            }
            Spacer(minLength: 4)
            ChangeCounts(file: file)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct ChangeCounts: View {
    let file: ChangedFile

    var body: some View {
        HStack(spacing: 6) {
            if file.added > 0 {
                Text(verbatim: "+\(file.added)").foregroundStyle(.green).accessibilityLabel(Strings.added(file.added))
            }
            if file.removed > 0 {
                Text(verbatim: "−\(file.removed)").foregroundStyle(.red).accessibilityLabel(Strings.removed(file.removed))
            }
        }
        .font(.caption.monospaced())
    }
}

extension ChangedFile.Status {
    fileprivate var symbol: String {
        switch self {
        case .added, .untracked: "plus.circle"
        case .deleted: "minus.circle"
        case .modified: "pencil.circle"
        case .renamed: "arrow.right.circle"
        }
    }

    fileprivate var color: Color {
        switch self {
        case .added, .untracked: .green
        case .deleted: .red
        case .modified, .renamed: .secondary
        }
    }
}
