/// A reply other than 200 (docs/bell-api.md, "Refusals").
public struct HubRefusal: Error, Hashable, Sendable {
    /// Every word of the hub.
    public enum Word: String, CaseIterable, Sendable {
        case malformed, unauthorized, refused, repeated, unsupported, `internal`, busy, undecided
        case needsPresence = "needs_presence"
        case pairingInvalid = "pairing_invalid"
        case pairingExpired = "pairing_expired"
        case pairingUsed = "pairing_used"
        case notFound = "not_found"
        case tooSlow = "too_slow"
        /// 413: what this device sent. 502: what the hub would have to reply.
        case tooLarge = "too_large"
        case slowDown = "slow_down"
        case notAllowed = "not_allowed"
        case terminalUnavailable = "terminal_unavailable"
        case changesUnavailable = "changes_unavailable"
        case hostUnreachable = "host_unreachable"
    }

    public let status: Int
    /// `nil` when the hub gave none or one of a newer version; then the status
    /// has to be enough.
    public let word: Word?
    /// In seconds.
    public let retryAfter: Int?

    init(_ reply: HubReply) {
        struct Refused: Decodable { let error: String }
        status = reply.status
        word = (try? BoundedJSON.decode(Refused.self, from: reply.body)).flatMap { Word(rawValue: $0.error) }
        retryAfter = reply.retryAfter.map { max(0, min($0, 3_600)) }
    }

    /// The hub has had this very request before.
    var isRepeated: Bool { status == 409 && word == .repeated }
    /// The session is over, or the device is not paired any more.
    public var isUnauthorized: Bool { status == 401 }
    /// The hub is busy or slow; the same request may be sent again.
    public var isTemporary: Bool { status == 408 || status == 429 || (500...599).contains(status) }
    /// It certainly did nothing. Another failure of a server can come after the
    /// work was done, so it proves nothing.
    var didNothing: Bool { [408, 429, 503].contains(status) }

    /// What the person can do about it.
    public var message: String {
        switch word {
        case .notFound: "もう終了しています。"
        case .needsPresence: "本人確認が必要です。"
        case .unauthorized: "ホストがこのデバイスを確認できませんでした。もう一度試してください。"
        case .pairingInvalid, .pairingExpired: "コードの期限が切れました。新しいコードを表示してください。"
        case .pairingUsed: "このコードは使用済みです。新しいコードを表示してください。"
        case .refused: "ホストが登録を受け付けませんでした。登録できるデバイスは32台までです。ホストで「yebisu-bell devices」を確認してください。"
        case .repeated: "すでに受け付けられています。"
        case .unsupported: "このホストではできない操作です。端末で操作してください。"
        case .tooLarge where status == 413: "送る内容が大きすぎます。短くしてからもう一度試してください。"
        case .tooLarge: "大きすぎて表示できません。端末で確認してください。"
        case .slowDown: "要求が多すぎます。\(wait)もう一度試してください。"
        case .terminalUnavailable: "端末の画面を取得できませんでした。少し待ってからもう一度試してください。"
        case .changesUnavailable: "変更を取得できませんでした。端末で確認してください。"
        case .hostUnreachable: "エージェントのホストに接続できません。"
        case .undecided: "結果を確認できません。端末で確認してください。"
        case .malformed, .notAllowed: Self.versions
        case .tooSlow, .busy, .internal: Self.later
        case nil: isTemporary ? Self.later : Self.versions
        }
    }

    private var wait: String {
        guard let retryAfter, retryAfter > 0 else { return "少し待ってから" }
        return retryAfter < 60 ? "\(retryAfter)秒ほど待ってから" : "\((retryAfter + 59) / 60)分ほど待ってから"
    }

    private static let later = "ホストが応答できませんでした。少し待ってからもう一度試してください。"
    private static let versions = "ホストが受け付けませんでした。アプリとホストの版を確認してください。"
}
