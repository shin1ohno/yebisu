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

    init() {}

    /// `nil` when the card cannot be carried; then there is no button.
    init?(_ choice: CardChoice, for card: Card) {
        guard let json = try? BoundedJSON.encode(card) else { return nil }
        self.init()
        self.card = String(decoding: json, as: UTF8.self)
        self.choice = choice.id
    }

    func perform() async throws -> some IntentResult {
        #if !WIDGET_EXTENSION
        if let card = try? BoundedJSON.decode(Card.self, from: Data(card.utf8)), let answer = card.answer(picking: choice) {
            await AnswerService.answer(AnswerDesk.Press(answer, for: card, on: .activity, gate: .unlockedDevice))
        }
        #endif
        return .result()
    }
}
