import BellKit

/// Every text the app shows, except the words that BellKit decides (results,
/// notices, pairing problems) and those in `project.yml` (permission questions).
///
/// Each part of the app keeps its texts under its own mark, so that two people
/// can add some at the same time.
enum Strings {
    // MARK: Problems

    /// What went wrong, in words a person can act on. No error text of the system
    /// is shown or logged: it may contain addresses.
    static func problem(_ error: any Error) -> String {
        switch error {
        case let error as PairingLink.Problem: error.message
        case let error as PairingFlow.Failure: error.message
        case let error as SigningFailure: AnswerReport(.unsigned(error)).body
        case let error as HubRefusal: refusal(error)
        case HubClient.Failure.notPaired, Bell.Failure.notPaired:
            "このデバイスは登録されていません。ペアリングをやり直してください。"
        case Bell.Failure.locked: "iPhoneのロックを一度解除してから、もう一度開いてください。"
        case HubClient.Failure.unreachable, is TransportFailure:
            "ホストに接続できません。同じネットワークか VPN につながっているか確認してください。"
        case KeyRing.Failure.noPasscode: "先にこのデバイスのパスコードを設定してください。"
        case BellError.digest: "表示した内容と一致しません。開き直してください。"
        case is BellError: "ホストの応答を読めません。アプリとホストの版を確認してください。"
        case HubStore.Failure.stillThere: "登録を削除できませんでした。もう一度試してください。"
        default: "うまくいきませんでした。もう一度試してください。"
        }
    }

    /// The hub's words are in `crates/yebisu-bell/src/http/reply.rs`.
    private static func refusal(_ refusal: HubRefusal) -> String {
        switch refusal.word {
        case "not_found": "もう終了しています。"
        case "needs_presence": "本人確認が必要です。"
        case "host_unreachable": "エージェントのホストに接続できません。"
        case "too_large": "大きすぎて表示できません。端末で確認してください。"
        case "undecided": "結果を確認できません。端末で確認してください。"
        default:
            refusal.isTemporary
                ? "ホストが応答できませんでした。少し待ってからもう一度試してください。"
                : "ホストが受け付けませんでした。アプリとホストの版を確認してください。"
        }
    }

    // MARK: Screens (part SCREENS)

    static let questions = "質問"
    static let noQuestions = "待っているエージェントはありません。"
    static let notPaired = "ホストとペアリングしてください。"

    // MARK: Watch link (part NOTICES)

    // MARK: Terminal and changes (part TERMINAL)

    static let terminal = "端末"
    static let changes = "変更"
    static let tryAgain = "もう一度試す"

    // Reading a terminal.
    static let noTerminal = "端末を表示できません"
    static let terminalView = "表示"
    static let larger = "大きくする"
    static let smaller = "小さくする"
    static let wholeWidth = "幅に合わせる"
    static let copyScreen = "画面の文字をコピー"
    static let copy = "コピー"
    static let selectAll = "すべて選択"
    static let showQuestion = "質問を見る"

    static func openQuestions(_ count: Int) -> String { "回答待ちの質問が\(count)件あります。回答は質問の画面から送ってください。" }

    static func oldScreen(_ error: any Error) -> String { "表示は最新ではありません。" + problem(error) }

    static func terminalOver(_ error: any Error) -> String {
        error is HubRefusal ? "この端末のエージェントは終了しました。" : problem(error)
    }

    // Typing into it.
    static let readOnly = "閲覧のみです。本人確認をすると、キーと文字を約5分間、端末に直接送れます。質問への回答にはなりません。"
    static let unlockTyping = "端末に入力する"
    static let typingOpen = "端末へ直接入力します。質問への回答ではありません。"
    static let typingOnItsWay = "送信中"
    static let lockTyping = "入力を終える"
    static let writeLabel = "端末に入力する文字"
    static let writePlaceholder = "端末に入力する文字"
    static let write = "入力"
    static let writeHint = "文字だけを入力します。確定するには、続けてエンターキーを押してください。"
    static let showKeyboard = "キーボードを表示"
    static let hideKeyboard = "キーボードを隠す"

    static func typing(_ problem: TermTyping.Problem) -> String {
        switch problem {
        case let .failed(error as SigningFailure): self.problem(error)
        case let .failed(error as HubRefusal) where error.status == 409:
            "端末が受け付けなかったか、応答しませんでした。画面を確認してからもう一度入力してください。"
        case let .failed(error): "入力していません。" + self.problem(error)
        case .unanswered: "入力が届いたか分かりません。続きは送っていません。画面を確認してください。"
        case .late: "接続が遅いため、続きは入力していません。画面を確認してください。"
        case .full: "入力が多すぎます。送っていない分は取り消しました。画面を確認してください。"
        case .tooLong: "文字が長すぎます。短くしてから入力してください。"
        case .expired: "入力できる時間が終わりました。続けるには、もう一度本人確認をしてください。"
        }
    }

    // Changes.
    static let noChanges = "変更を表示できません"
    static let nothingChanged = "変更はありません"
    static let noLines = "表示できる行はありません"
    static let cutHere = "ここから先は省略しています。"

    static func changedFiles(_ count: Int, base: String) -> String {
        base.isEmpty ? "\(count)件のファイル" : "\(count)件のファイル（\(base) との比較）"
    }

    static func added(_ lines: Int) -> String { "\(lines)行追加" }
    static func removed(_ lines: Int) -> String { "\(lines)行削除" }
}
