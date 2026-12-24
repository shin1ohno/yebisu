import BellKit

/// The iPhone's end of the watch app. Part NOTICES writes it.
///
/// It gets `WatchRequest`s, also when the watch wakes the app in the background,
/// and has everything it needs for the replies:
///
/// - `refresh`: `Bell.shared.current()`, then `HubSession.look(within:)` and
///   `WatchQuestions(_:hubNowMs:)`.
/// - `enrol`: `HubClient.enrol(_:)`, which asks for Face ID, so only an open app
///   can do it.
/// - `answer`: `AnswerService.carry(_:)`.
@MainActor
final class WatchLink {
    static let shared = WatchLink()

    /// Called once at launch, with or without a window.
    func start() {}
}
