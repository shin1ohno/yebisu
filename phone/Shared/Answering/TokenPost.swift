import BellKit

/// Brings the tokens that Apple gives this app to the hub.
///
/// iOS may have started the app for nothing else: a push has started the Live
/// Activity, and the token that updates it comes to an app without a window, which
/// iOS stops again right after. So this opens the hub itself and holds iOS off until
/// the hub has the token. Without it the activity would show its first question for
/// hours.
@MainActor
enum TokenPost {
    private static var noted: Task<Void, Never>?

    static func hand(_ news: PushNews) {
        // One after the other: "none runs" must not overtake the token of the next.
        let before = noted
        let now = Task {
            await before?.value
            await Bell.shared.note(news)
        }
        noted = now
        Task {
            await BackgroundTime.during("tokens") {
                await now.value
                _ = await Bell.shared.current()
                await Bell.shared.tokens.registerNew()
            }
        }
    }
}
