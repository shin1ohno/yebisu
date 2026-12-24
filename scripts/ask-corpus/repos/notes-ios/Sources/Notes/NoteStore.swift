import Foundation

public actor NoteStore {
    private let file: URL
    private var notes: [Note] = []

    public init(file: URL) {
        self.file = file
    }

    public func load() throws -> [Note] {
        guard FileManager.default.fileExists(atPath: file.path) else { return [] }
        let data = try Data(contentsOf: file)
        notes = try JSONDecoder().decode([Note].self, from: data)
        return notes.sortedForList()
    }

    public func save(_ note: Note) throws {
        if let at = notes.firstIndex(where: { $0.id == note.id }) {
            notes[at] = note
        } else {
            notes.append(note)
        }
        try write()
    }

    public func delete(_ id: UUID) throws {
        notes.removeAll { $0.id == id }
        try write()
    }

    private func write() throws {
        let data = try JSONEncoder().encode(notes)
        try data.write(to: file)
    }
}
