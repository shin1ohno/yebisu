/// How sending an answer ended, for the person who gave it.
public struct AnswerReport: Hashable, Sendable {
    public enum End: Hashable, Sendable {
        case decided(Outcome)
        /// No connection was made, so nothing arrived.
        case notSent
        /// It may have arrived; no reply came in time.
        case undecided
        /// The hub refused to look at it (an HTTP status).
        case refused(status: Int)
        /// It was not signed, so it never left the device.
        case unsigned(SigningFailure)
        case unsendable(ReplyText.Problem)
        /// Another answer from this device was on its way already, and that one
        /// counts. `by` is the button it was, when it was a single one.
        case outrun(by: String?)
    }

    public enum Tone: Hashable, Sendable {
        case success
        /// The question is settled, but not by this answer, or nobody knows.
        case caution
        case failure
    }

    public let end: End

    public init(_ end: End) {
        // Nobody here knows what a word of a newer host means, so nothing is known.
        self.end = end == .decided(.other) ? .undecided : end
    }

    public var tone: Tone {
        switch end {
        case .decided(.applied), .decided(.started): .success
        case .decided(.lost), .decided(.unknown), .decided(.closed), .undecided, .outrun: .caution
        default: .failure
        }
    }

    /// Whether the same question may be answered again. After `undecided` only
    /// the same signed envelope may be sent again, never a new press: the first
    /// one may have been applied.
    ///
    /// `unauthorized` passes: the host does not remember it, and somebody may
    /// accept this device there at any moment.
    public var mayAnswerAgain: Bool {
        switch end {
        case .decided(.hostUnreachable), .decided(.needsMoreTrust), .decided(.unauthorized): true
        case .notSent, .unsigned, .unsendable: true
        case let .refused(status): Self.isBusy(status)
        case .decided, .undecided, .outrun: false
        }
    }

    /// Whether this end of a repeated envelope is also the end of its earlier
    /// copies. The host remembers what it decided and says it again, but it looks at
    /// the signature first: a device that was removed since then hears
    /// `unauthorized` about an answer that was applied.
    var settlesCopies: Bool {
        switch end {
        case .decided(.unauthorized), .decided(.malformed): false
        case .decided: true
        default: false
        }
    }

    /// Whether the answer failed on its way to the host, which says nothing about
    /// the question.
    var gotNowhere: Bool {
        switch end {
        case .notSent, .decided(.hostUnreachable): true
        case let .refused(status): Self.isBusy(status)
        default: false
        }
    }

    /// Whether the person must be told by a notice of its own, because the press
    /// happened behind a closed app. Success is quiet: the agent goes on.
    public var needsNotice: Bool { tone != .success }

    public var title: String {
        switch end {
        case .decided(.applied), .decided(.started): "回答しました"
        case .decided(.lost), .decided(.closed), .outrun: "回答は使われませんでした"
        case .decided(.unknown), .undecided: "結果を確認できません"
        default: "回答できませんでした"
        }
    }

    public var body: String {
        switch end {
        case let .decided(outcome): Self.body(outcome)
        case .notSent: "ホストに接続できません。回答は届いていません。"
        case .undecided: "回答が届いたか分かりません。アプリか端末で確認してください。"
        case let .refused(status) where Self.isBusy(status): "ホストが応答できませんでした。少し待ってからもう一度回答してください。"
        case .refused: "ホストが受け付けませんでした。アプリとホストの版を確認してください。"
        case let .unsigned(failure): Self.body(failure)
        case let .outrun(by: label?): "先に押した「\(label)」が使われました。"
        case .outrun(by: nil): "先に送った回答が使われました。"
        case .unsendable(.empty): "返信が空です。"
        case .unsendable(.tooLong): "返信が長すぎます。短くしてもう一度送ってください。"
        }
    }

    private static func isBusy(_ status: Int) -> Bool { [408, 429, 503].contains(status) }

    private static func body(_ outcome: Outcome) -> String {
        switch outcome {
        case .applied: "エージェントが受け取りました。"
        case .started: "エージェントが再開しました。"
        case .lost: "届きませんでした。端末で先に回答されたか、エージェントが質問をやめていました。"
        case .closed(.answeredAtTerminal): "端末で先に回答されていました。"
        case .unknown, .other: "エージェントが受け取ったか分かりません。端末で確認してください。"
        case .closed(.answered): "ほかのデバイスで回答済みです。"
        case .closed(.expired): "質問の期限が切れていました。"
        case .closed(.withdrawn), .closed(.unknownQuestion): "この質問はもう終了しています。"
        case .changed: "質問の内容が変わりました。アプリで確認してください。"
        case .notOffered: "この質問では選べない回答です。"
        case .needsMoreTrust: "この回答にはアプリでの本人確認が必要です。"
        // A host behind the hub refuses a new device until a known one vouches for it.
        case .unauthorized: "エージェントのホストがこのデバイスを認めていません。登録済みのデバイスで承認するか、ペアリングをやり直してから、もう一度回答してください。"
        case .malformed: "回答の形式が正しくありません。アプリを更新してください。"
        case .hostUnreachable: "エージェントのホストに接続できません。回答は届いていません。"
        }
    }

    private static func body(_ failure: SigningFailure) -> String {
        switch failure {
        case .misfit: "この質問では選べない回答です。"
        case .needsUnlock: "ロックを解除してからもう一度回答してください。"
        case .needsApp: "この回答はアプリで行ってください。"
        case .needsEvidence: "全文を表示してからもう一度回答してください。"
        case .justChanged: "質問が変わった直後に押されたため、回答していません。内容を確認して、もう一度押してください。"
        case .declined: "本人確認が完了しませんでした。"
        case .keyUnavailable: "鍵を使えません。iPhoneのロックを一度解除してください。"
        }
    }
}
