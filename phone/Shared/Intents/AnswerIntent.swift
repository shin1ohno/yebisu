import AppIntents
import BellKit
import Foundation

/// A button of the Live Activity. iOS runs it in the app's process without
/// opening the app; the widget extension needs only the type, to draw the button.
///
/// It carries the whole card, whose digest is checked again when it is read, so
/// it answers exactly the question that the activity showed.
struct AnswerIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "エージェントに回答"
    static let isDiscoverable = false
    /// A locked phone must ask for Face ID or the code first. BellKit signs these
    /// presses as made on an unlocked device.
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @Parameter(title: "質問") var card: String
    @Parameter(title: "回答") var choice: String
    /// Since when the activity shows this question (`ActivitySight`).
    @Parameter(title: "表示") var since: String

    init() {}

    /// `nil` when the card cannot be carried; then there is no button.
    init?(_ choice: CardChoice, for card: Card, since: ActivitySight.Since) {
        guard let json = try? BoundedJSON.encode(card), let shown = try? BoundedJSON.encode(since) else { return nil }
        self.init()
        self.card = String(decoding: json, as: UTF8.self)
        self.choice = choice.id
        self.since = String(decoding: shown, as: UTF8.self)
    }

    func perform() async throws -> some IntentResult {
        #if !WIDGET_EXTENSION
        // First of all, because opening the hub's session takes time.
        let press = ActivityPress(
            since: try? BoundedJSON.decode(ActivitySight.Since.self, from: Data(since.utf8)),
            atMs: Pace.system.wallMs(), launchedMs: Launch.atMs
        )
        if let card = try? BoundedJSON.decode(Card.self, from: Data(card.utf8)), let answer = card.answer(picking: choice) {
            await AnswerService.answer(
                AnswerDesk.Press(answer, for: card, on: .activity, gate: .unlockedDevice, activity: press)
            )
        }
        #endif
        return .result()
    }
}
