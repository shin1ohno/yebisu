/// Everything a notice shows and does. The extension copies it field by field
/// into a `UNMutableNotificationContent`.
public struct NoticeContent: Hashable, Sendable {
    public enum Urgency: Hashable, Sendable {
        /// Lights the screen and passes a Focus: an agent waits.
        case timeSensitive
        /// Changes the list and nothing else.
        case passive
    }

    public var title: String
    public var subtitle: String
    public var body: String
    public var category: NoticeCategory
    public var urgency: Urgency
    public var sound: Bool
    /// Questions that wait, for the number on the app's icon; `nil` leaves it.
    public var badge: Int?
    /// Replaces the push's `userInfo`; `NoticeTicket` reads it back.
    public var userInfo: [String: String]

    public static let thread = "yebisu"

    /// What is shown when a push cannot be opened. It must be true for every
    /// question, and it says nothing. A push that was sent to be `quiet` tells of
    /// an end, so its cover neither rings nor claims that somebody waits.
    public static func cover(push: PushId?, quiet: Bool = false) -> Self {
        Self(
            title: NoticeText.coverTitle, subtitle: "", body: quiet ? NoticeText.quietCoverBody : NoticeText.coverBody,
            category: .cover, urgency: quiet ? .passive : .timeSensitive, sound: !quiet, badge: nil,
            userInfo: NoticeTicket.userInfo(push: push)
        )
    }

    static func ask(_ card: Card, push: PushId, open: Int?) -> Self {
        let category = NoticeCategory.of(card)
        return Self(
            title: NoticeText.title(card),
            subtitle: NoticeText.subtitle(agent: card.agent, place: card.place, hostName: card.hostName),
            body: NoticeText.body(card, category: category), category: category,
            urgency: .timeSensitive, sound: true, badge: open,
            userInfo: NoticeTicket.userInfo(push: push, question: card.question, card: card)
        )
    }

    static func ask(_ brief: Brief, question: QuestionId, push: PushId, open: Int?) -> Self {
        Self(
            title: brief.title.isEmpty ? NoticeText.coverBody : brief.title,
            subtitle: NoticeText.subtitle(agent: brief.agent, place: brief.place, hostName: brief.hostName),
            body: brief.body, category: .open, urgency: .timeSensitive, sound: true, badge: open,
            userInfo: NoticeTicket.userInfo(push: push, question: question)
        )
    }

    /// The same without a sound and without lighting the screen.
    func quietly() -> Self {
        var quiet = self
        (quiet.urgency, quiet.sound) = (.passive, false)
        return quiet
    }

    /// Takes the place of a question that ended: no sound and nothing to press.
    static func gone(
        _ reason: ClosedReason, about brief: Brief?, question: QuestionId, push: PushId, open: Int?
    ) -> Self {
        Self(
            title: brief?.agent == HostNotice.speaker ? HostNotice.over : NoticeText.ended(reason),
            subtitle: brief.map { NoticeText.subtitle(agent: $0.agent, place: $0.place, hostName: $0.hostName) } ?? "",
            body: brief.map { $0.title.isEmpty ? $0.body : $0.title } ?? "",
            category: .gone, urgency: .passive, sound: false, badge: open,
            userInfo: NoticeTicket.userInfo(push: push, question: question)
        )
    }
}
