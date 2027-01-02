/// A word of the program on the host about itself, for example that its disk is
/// full. It comes as a card without an answer (docs/bell-contract.md, "The host
/// record"), like the question of an agent that only its terminal can answer. But
/// no agent asks here and no terminal waits, so the devices must not say so.
enum HostNotice {
    /// The name under which the program speaks for itself.
    static let speaker = "yebisu-bell"
    static let title = "ホストからのお知らせ"
    static let over = "ホストからのお知らせは終了しました"
}

extension Card {
    /// Whether the host speaks for itself and nobody waits for an answer.
    public var isHostNotice: Bool { agent == HostNotice.speaker && kind == .text && !isAnswerable }
}
