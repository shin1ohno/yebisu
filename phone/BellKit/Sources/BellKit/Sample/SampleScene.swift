/// The fixed situations that UI tests and screenshots start from
/// (`-sample SCENE`). They come from `SampleHub`, never from a network.
public enum SampleScene: String, CaseIterable, Sendable {
    /// Questions of several hosts, one of them out of reach.
    case list
    /// Nobody waits.
    case empty
    /// A command that waits for permission.
    case approval
    /// An edit that waits for permission; its evidence is a diff.
    case diff
    /// A command that needs Face ID.
    case highrisk
    /// A question with three options.
    case choice
    /// A question with two parts, one of them with several picks.
    case parts
    case plan
    /// The agent waits for words.
    case text
    /// Somebody at the terminal is faster than every answer.
    case closed
    /// No host answers.
    case offline
    /// Not paired yet. Pairing succeeds with any well-formed code.
    case pairing
    case delivery
    case terminal
    case changes
    /// A new iPad waits until this device vouches for it.
    case devices

    /// The question that this scene is about and the app opens at once.
    public var question: QuestionId? {
        switch self {
        case .approval, .closed, .changes, .offline: SampleWorld.id("push")
        case .diff: SampleWorld.id("edit")
        case .highrisk: SampleWorld.id("delete")
        case .choice: SampleWorld.id("choice")
        case .parts: SampleWorld.id("parts")
        case .plan: SampleWorld.id("plan")
        case .text: SampleWorld.id("text")
        case .list, .empty, .pairing, .delivery, .terminal, .devices: nil
        }
    }

    /// Whether the app starts with a hub.
    public var isPaired: Bool { self != .pairing }
}
