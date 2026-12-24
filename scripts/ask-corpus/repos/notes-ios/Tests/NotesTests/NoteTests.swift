import Foundation
import Testing
@testable import Notes

@Test func pinnedNotesComeFirst() {
    let old = Note(title: "買い物", updatedAt: .distantPast, isPinned: true)
    let new = Note(title: "会議", updatedAt: .now)
    #expect([new, old].sortedForList().map(\.title) == ["買い物", "会議"])
}

@Test func savedNotesComeBack() async throws {
    let file = URL.temporaryDirectory.appending(path: "\(UUID()).json")
    let store = NoteStore(file: file)
    try await store.save(Note(title: "a"))
    #expect(try await NoteStore(file: file).load().count == 1)
}
