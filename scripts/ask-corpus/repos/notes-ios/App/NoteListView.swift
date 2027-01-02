import Notes
import SwiftUI

struct NoteListView: View {
    @State private var notes: [Note] = []
    @State private var query = ""
    let store: NoteStore

    var body: some View {
        List(filtered) { note in
            VStack(alignment: .leading) {
                Text(note.title)
                Text(note.updatedAt, style: .relative).font(.caption)
            }
            .swipeActions {
                Button("削除", role: .destructive) { remove(note) }
            }
        }
        .searchable(text: $query)
        .task { notes = (try? await store.load()) ?? [] }
    }

    private var filtered: [Note] {
        query.isEmpty ? notes : notes.filter { $0.title.contains(query) }
    }

    private func remove(_ note: Note) {
        Task {
            try? await store.delete(note.id)
            notes.removeAll { $0.id == note.id }
        }
    }
}
