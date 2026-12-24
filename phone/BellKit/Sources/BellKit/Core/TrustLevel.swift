/// How much an answer proves about the person who gave it, weakest first.
public enum TrustLevel: String, Codable, Comparable, CaseIterable, Sendable {
    /// Someone holds the device; it may be locked.
    case locked
    /// The system let the press through only on an unlocked device, or the watch
    /// was unlocked on the wrist.
    case unlocked
    /// The person passed Face ID, Touch ID or the code for this one answer.
    case presence

    public static func < (lhs: Self, rhs: Self) -> Bool { lhs.rank < rhs.rank }

    private var rank: Int {
        switch self {
        case .locked: 0
        case .unlocked: 1
        case .presence: 2
        }
    }
}

/// Whether a question takes free text, and what that needs.
public enum ReplyNeed: String, Codable, Sendable, CaseIterable {
    case none, locked, unlocked, presence

    public var level: TrustLevel? {
        switch self {
        case .none: nil
        case .locked: .locked
        case .unlocked: .unlocked
        case .presence: .presence
        }
    }
}
