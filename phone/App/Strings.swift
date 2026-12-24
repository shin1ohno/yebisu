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

    static let enrolWatch = "Apple Watchを登録しますか？"
    static func enrolWatchMessage(_ name: String) -> String {
        "「\(name)」から質問に回答できるようになります。自分のApple Watchで登録を始めたときだけ登録してください。"
    }
    static let enrol = "登録"
    static let doNotEnrol = "登録しない"

    // MARK: Terminal and changes (part TERMINAL)

    static let terminal = "端末"
    static let changes = "変更"
}
