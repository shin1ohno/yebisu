import BellKit
import Foundation

/// The place that the app, its notification extension and its widgets share.
///
/// The watch app is a device of its own with one process, so it uses its private
/// folder and its private keychain group.
enum AppGroup {
    /// Also the name of the shared keychain group: iOS accepts an App Group there
    /// without another entitlement.
    static let id = "group.com.shin1ohno.yebisu.phone"

    enum Failure: Error {
        /// The app was signed without its App Group.
        case missing
    }

    static var keychainGroup: String? {
        #if os(watchOS)
        nil
        #else
        id
        #endif
    }

    /// The folder of everything this app keeps. It stays out of backups: it holds
    /// questions, and keys that are worthless on another device.
    static func folder() throws -> URL {
        var folder = try container().appending(path: "bell", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        // Reading must also work where writing may not: in the process that draws a
        // Live Activity.
        try? folder.setResourceValues(values)
        return folder
    }

    static func stores() throws -> BellStores { try BellStores(folder: folder()) }

    private static func container() throws -> URL {
        #if !os(watchOS)
        if let shared = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: id) { return shared }
        #endif
        #if os(watchOS) || targetEnvironment(simulator)
        // A Simulator build without a signature has no App Group either.
        return try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        #else
        throw Failure.missing
        #endif
    }
}
