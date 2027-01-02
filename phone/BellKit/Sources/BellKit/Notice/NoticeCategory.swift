/// A button of a notice. The raw value is the identifier iOS hands back.
public enum NoticeAction: String, CaseIterable, Sendable {
    case reply = "bell.reply"
    case allow = "bell.allow"
    case deny = "bell.deny"
    case open = "bell.open"
    case pick1 = "bell.pick.1"
    case pick2 = "bell.pick.2"
    case pick3 = "bell.pick.3"
    case pick4 = "bell.pick.4"

    static let picks: [Self] = [.pick1, .pick2, .pick3, .pick4]

    /// Which option of the card it picks, counted from 0.
    var pick: Int? { Self.picks.firstIndex(of: self) }

    public var title: String {
        switch self {
        case .reply: "返信"
        case .allow: "許可"
        case .deny: "拒否"
        case .open: "アプリで開く"
        case .pick1: "1"
        case .pick2: "2"
        case .pick3: "3"
        case .pick4: "4"
        }
    }

    /// Whether iOS shows a text field, for typing or dictating.
    public var takesText: Bool { self == .reply }
    public static let textButton = "送信"
    public static let textPlaceholder = "返信を入力"

    /// Drawn in red. A double tap passes over such an action.
    public var isDestructive: Bool { self == .deny }
    /// Opens the app instead of running behind the notice.
    public var opensApp: Bool { self == .open }
}

/// The notice categories, all registered at launch, so a notice never waits for
/// one (docs/bell-contract.md, "Alert push").
///
/// The contract's table has one row for a permission and assumes that every
/// question takes a reply. Two things need rows of their own, because a
/// category is fixed: Codex takes a decision but no words, and an owner may set
/// that allowing works on a locked device. Their identifiers extend the
/// contract's.
public enum NoticeCategory: String, CaseIterable, Sendable {
    case approve = "bell.approve"
    case approveNoReply = "bell.approve.noreply"
    case approveLocked = "bell.approve.locked"
    case approveLockedNoReply = "bell.approve.locked.noreply"
    case deny = "bell.deny"
    case denyNoReply = "bell.deny.noreply"
    case pick2 = "bell.pick2"
    case pick3 = "bell.pick3"
    case pick4 = "bell.pick4"
    case pick2NoReply = "bell.pick2.noreply"
    case pick3NoReply = "bell.pick3.noreply"
    case pick4NoReply = "bell.pick4.noreply"
    case text = "bell.text"
    case open = "bell.open"
    case gone = "bell.gone"
    case cover = "bell.cover"

    /// In the order iOS shows them. The first one never allows anything.
    public var actions: [NoticeAction] {
        switch self {
        case .approve, .approveLocked: [.reply, .allow, .deny]
        case .approveNoReply, .approveLockedNoReply: [.open, .allow, .deny]
        case .deny: [.reply, .open, .deny]
        case .denyNoReply: [.open, .deny]
        case .pick2: [.reply] + NoticeAction.picks.prefix(2)
        case .pick3: [.reply] + NoticeAction.picks.prefix(3)
        case .pick4: [.reply] + NoticeAction.picks
        case .pick2NoReply: [.open] + NoticeAction.picks.prefix(2)
        case .pick3NoReply: [.open] + NoticeAction.picks.prefix(3)
        case .pick4NoReply: [.open] + NoticeAction.picks
        case .text: [.reply]
        case .open: [.open]
        case .gone, .cover: []
        }
    }

    /// Whether iOS must ask for an unlock before it runs `action`
    /// (`.authenticationRequired`). A reply always asks: words can ask for
    /// anything.
    public func needsUnlock(_ action: NoticeAction) -> Bool {
        switch action {
        case .reply: true
        case .allow: self != .approveLocked && self != .approveLockedNoReply
        case .deny, .open, .pick1, .pick2, .pick3, .pick4: false
        }
    }

    /// What a press of `action` proves about the person.
    func gate(for action: NoticeAction) -> Gate {
        needsUnlock(action) ? .unlockedDevice : .none
    }

    /// Shown instead of the text when the owner hides previews on the Lock Screen.
    public static let hiddenPreviewPlaceholder = "エージェントが待っています"

    /// Whether iOS tells the app when the person clears the notice
    /// (`.customDismissAction`), for the `cleared` receipt.
    public var reportsClearing: Bool { self != .cover }

    /// The category for a card, by the contract's table.
    public static func of(_ card: Card) -> Self {
        let buttons = Offers.of(card, on: .notice).buttons
        guard let first = buttons.first else { return .open }
        let reply: Bool
        switch first {
        case .reply: reply = true
        case .open: reply = false
        case .choice: return .open
        }
        let choices = buttons.compactMap { button in
            if case let .choice(choice) = button { choice } else { nil }
        }
        switch choices.map(\.effect) {
        case []: return reply ? .text : .open
        case [.deny]: return reply ? .deny : .denyNoReply
        case [.allow, .deny] where choices[0].need == .locked: return reply ? .approveLocked : .approveLockedNoReply
        case [.allow, .deny]: return reply ? .approve : .approveNoReply
        case [.pick, .pick]: return reply ? .pick2 : .pick2NoReply
        case [.pick, .pick, .pick]: return reply ? .pick3 : .pick3NoReply
        case [.pick, .pick, .pick, .pick]: return reply ? .pick4 : .pick4NoReply
        default: return .open
        }
    }
}
