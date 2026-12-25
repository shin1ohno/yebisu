import SwiftUI
import WatchConnectivity

/// Whether the owner's watch can answer, and what to do when it cannot.
///
/// The watch asks to be paired by itself (`WatchLink`); this only tells how to get
/// there. The hub, not the iPhone, knows which watches it has accepted.
struct WatchSection: View {
    private enum Presence {
        case none
        case noApp
        case ready
        /// The link with the watch has not been set up, as in the sample mode.
        case unknown
    }

    @State private var presence = Presence.unknown

    var body: some View {
        Section(Strings.watch) {
            Label(text, systemImage: symbol)
        }
        .onAppear { presence = Self.look() }
    }

    private static func look() -> Presence {
        guard WCSession.isSupported() else { return .none }
        let session = WCSession.default
        guard session.activationState == .activated else { return .unknown }
        guard session.isPaired else { return .none }
        return session.isWatchAppInstalled ? .ready : .noApp
    }

    private var text: String {
        switch presence {
        case .none: Strings.watchNone
        case .noApp: Strings.watchNoApp
        case .ready: Strings.watchReady
        case .unknown: Strings.watchUnknown
        }
    }

    private var symbol: String {
        switch presence {
        case .ready: "applewatch"
        case .none, .noApp, .unknown: "applewatch.slash"
        }
    }
}
