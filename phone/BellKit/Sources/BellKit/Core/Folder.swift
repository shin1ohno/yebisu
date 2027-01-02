import Foundation

/// A folder of small files that several processes write: the app, the
/// notification extension and the widgets. Every file is written whole or not at
/// all, and no file is changed by two writers, so no lock is needed.
struct Folder: Sendable {
    let url: URL

    /// Creates the folder when it is missing.
    init(_ url: URL) throws {
        self.url = url
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    }

    /// Readable while the phone is locked, but not before its first unlock.
    private static var options: Data.WritingOptions {
        #if os(iOS) || os(watchOS)
        [.atomic, .completeFileProtectionUntilFirstUserAuthentication]
        #else
        [.atomic]
        #endif
    }

    func write(_ data: Data, to name: String) throws {
        try data.write(to: url.appendingPathComponent(name), options: Self.options)
    }

    /// At most `limit` bytes; `nil` when the file is gone, larger or unreadable.
    func read(_ name: String, limit: Int) -> Data? {
        let file = url.appendingPathComponent(name)
        guard let size = try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= limit else { return nil }
        return try? Data(contentsOf: file)
    }

    func exists(_ name: String) -> Bool {
        FileManager.default.fileExists(atPath: url.appendingPathComponent(name).path)
    }

    /// Does nothing when a file of the new name is there already.
    func rename(_ name: String, to new: String) {
        try? FileManager.default.moveItem(at: url.appendingPathComponent(name), to: url.appendingPathComponent(new))
    }

    func remove(_ name: String) {
        try? FileManager.default.removeItem(at: url.appendingPathComponent(name))
    }

    /// File names, without what a write in progress leaves behind.
    func names() -> [String] {
        let all = (try? FileManager.default.contentsOfDirectory(atPath: url.path)) ?? []
        return all.filter { !$0.hasPrefix(".") }.sorted()
    }

    /// When a file was last written, on this device's clock.
    func written(_ name: String) -> Date? {
        try? url.appendingPathComponent(name).resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
    }
}
