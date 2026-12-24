import SwiftUI

/// Open questions on the wrist. A placeholder; part NOTICES writes it.
///
/// The watch signs with its own keys (`KeyRing.make()`, `DeviceSigner`) and sends
/// the envelope through the iPhone (`WatchWire`). It needs no push of its own: the
/// iPhone's notices appear on it by themselves.
@main
struct YebisuWatchApp: App {
    var body: some Scene {
        WindowGroup {
            Image(systemName: "bell")
        }
    }
}
