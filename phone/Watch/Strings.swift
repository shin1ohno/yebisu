import BellKit

/// Every text of the watch app, except the words that BellKit decides (questions,
/// results, and why the iPhone gave nothing).
enum Strings {
    static let title = "質問"
    static let nobodyWaits = "待っているエージェントはありません"
    static let retry = "もう一度試す"
    static let close = "閉じる"
    static func more(_ count: Int) -> String { "ほかに\(count)件あります。iPhoneのアプリで確認してください。" }
    static let old = "iPhoneの情報が古い可能性があります。"

    // MARK: A question

    static let back = "一覧に戻る"
    static let reply = "返信"
    static let replyPrompt = "返信を入力"
    static let ownWords = "自分の言葉で答える"
    static let send = "この内容で送信"
    static let rewrite = "入力し直す"
    static let sending = "送信中"
    static let bodyCut = "全文はiPhoneのアプリで確認できます。"
    static let over = "この質問は終了しました。"
    static let hostUnreachable = "エージェントのホストに接続できません。"
    static let unanswered = "すべての項目に答えてください。"
    static let severalAllowed = "複数選べます"

    /// What to do instead, seen from the wrist.
    static func note(_ note: Offers.Note) -> String {
        switch note {
        case .terminalOnly: "端末で回答してください。"
        case .allowInApp: "許可するにはiPhoneのアプリを開いてください。"
        case .answerInApp: "ほかの回答はiPhoneのアプリで選べます。"
        }
    }

    static func problem(_ problem: ReplyText.Problem) -> String { AnswerReport(.unsendable(problem)).body }

    // MARK: A result

    static let askAgain = "結果を確認する"

    // MARK: Enrolment

    static let enrol = "このApple Watchを登録"
    static let enrolReason = "質問を見て回答するには、このApple WatchをiPhoneから登録します。"
    static let enrolling = "iPhoneの確認を待っています。"
    static let wristReason = "回答する前に、手首に着けていることを確認します。"
}
