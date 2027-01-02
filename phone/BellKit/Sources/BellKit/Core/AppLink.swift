import Foundation

/// The links that widgets, the Live Activity and notices open the app with.
///
/// Any app and any web page can open them too, so a link only shows something. It
/// can neither answer nor pair.
public enum AppLink: Hashable, Sendable {
    /// The list of all questions.
    case questions
    case question(QuestionId)

    public static let scheme = "yebisu-phone"

    public var url: URL? {
        var parts = URLComponents()
        parts.scheme = Self.scheme
        switch self {
        case .questions: parts.host = "questions"
        case let .question(question):
            parts.host = "question"
            parts.path = "/\(question.hex)"
        }
        return parts.url
    }

    public init?(_ url: URL) {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false), parts.scheme == Self.scheme else {
            return nil
        }
        switch (parts.host, parts.path) {
        case ("questions", ""), ("questions", "/"): self = .questions
        case let ("question", path):
            guard path.hasPrefix("/"), let question = try? QuestionId(hex: String(path.dropFirst())) else { return nil }
            self = .question(question)
        default: return nil
        }
    }
}
