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
        case let error as HubRefusal: error.message
        case HubClient.Failure.notPaired, Bell.Failure.notPaired:
            "このデバイスは登録されていません。ペアリングをやり直してください。"
        case Bell.Failure.locked: "iPhoneのロックを一度解除してから、もう一度開いてください。"
        case HubClient.Failure.unreachable, is TransportFailure:
            "ホストに接続できません。同じネットワークか VPN につながっているか確認してください。"
        case KeyRing.Failure.noPasscode: "先にこのデバイスのパスコードを設定してください。"
        case BellError.digest: "表示した内容と一致しません。開き直してください。"
        case is DeviceComparison.Changed: deviceChanged
        case is BellError: "ホストの応答を読めません。アプリとホストの版を確認してください。"
        case HubStore.Failure.stillThere: "登録を削除できませんでした。もう一度試してください。"
        default: "うまくいきませんでした。もう一度試してください。"
        }
    }

    // MARK: Screens (part SCREENS)

    static let questions = "質問"

    // The list
    static let waitingQuestions = "回答を待っている質問"
    static let recentResults = "最近の結果"
    static let noAgents = "エージェントは動いていません。"
    static let hostUnreachable = "接続できません"
    static let answerAtTerminal = "端末で回答してください"
    static let sendingMark = "回答を送信中"
    static let undecidedMark = "結果を確認できません"
    static let needsPerson = "要本人確認"
    static let pickQuestion = "一覧から質問を選んでください。"
    static let settings = "設定"
    static let pairAgain = "ペアリングをやり直す"
    static let unknownQuestion = "質問"

    static func empty(_ list: EmptyList) -> String {
        switch list {
        case .loading: "質問を読み込んでいます。"
        case .unknown: "ホストに接続できないため、待っているエージェントがあるか分かりません。"
        case .atTerminal: "アプリから回答できる質問はありません。端末で回答を待っているエージェントがあります。"
        case .hidden: "表示できる質問はありません。"
        case .nobodyWaits: "待っているエージェントはありません。"
        case .nobodyWaited: "最後に接続できた時点では、待っているエージェントはありませんでした。"
        }
    }

    static func state(_ state: AgentState) -> String {
        switch state {
        case .waiting: "待っています"
        case .finished: "完了"
        case .working: "作業中"
        case .idle: "待機中"
        case .unknown: "不明"
        }
    }

    static func notice(_ notice: FeedNotice) -> (title: String, detail: String) {
        switch notice {
        case .notPaired: ("このデバイスは登録されていません", "ペアリングをやり直してください。")
        case let .offline(age): ("ホストに接続できません", shownAge(age) + "つながると自動で更新します。")
        case let .connecting(age): ("ホストに接続しています", shownAge(age))
        case let .refused(count): ("確認できない質問が\(count)件あります", "内容を確認できないため表示していません。端末で回答し、アプリとホストの版を確認してください。")
        case .tooMany: ("質問が多いため、一部は内容を省いています", "開くと内容を読み込みます。")
        case .missing: ("まだ表示していない質問があります", "下に引いて更新してください。")
        }
    }

    private static func shownAge(_ ms: UInt64?) -> String {
        ms.map { $0 < 60_000 ? "" : "表示は\(Age.words($0))の内容です。" } ?? ""
    }

    // One question
    static let nextQuestion = "次の質問"
    static let loadingQuestion = "質問を読み込んでいます"
    static let cannotLoadQuestion = "質問を読み込めません"
    static let retry = "もう一度試す"
    static let wholeText = "全文"
    static let loadingWhole = "全文を読み込んでいます"
    static let loadingBeforeAllow = "全文を読み込むと許可できます。"
    static let noWholeText = "全文を読み込めないため、許可できません。"
    static let readBeforeAllow = "全文を最後まで表示すると許可できます。"
    static let presenceNext = "許可するには本人確認が必要です。"
    static func lastingNeeds(_ label: String) -> String { "「\(label)」を選ぶには、全文の表示と本人確認が必要です。" }
    static let moreBelow = "下に続きがあります。"
    static let presenceHint = "本人確認が必要です"
    static let grave = "注意が必要な操作です"
    static let severalPicks = "複数選べます"
    static let ownWords = "自分の言葉で回答"
    static let replyInstead = "許可せずに指示を返す"
    static let replyToPlan = "計画への指示を返す"
    static let reply = "返信を入力"
    static let replyToAll = "全体に自分の言葉で回答"
    static let send = "送信"
    static let sendAnswer = "回答を送信"
    static let clearWords = "入力を消す"
    static let wordsFirst = "入力した文を送るか消すと、選択肢を選べます。"
    static let sending = "回答を送っています"
    static let askAgain = "もう一度確認する"
    static let refreshNow = "最新の状態を読み込む"
    static let cannotAnswerNow = "今は回答できません"
    static let hostAway = "エージェントのホストに接続できません。つながると回答できます。"
    static let terminalOnly = "この質問はアプリから回答できません。端末で回答してください。"
    static let questionOver = "この質問にはもう回答できません。"
    static let nothingToAnswer = "回答は必要ありません"
    static let hostNotice = "エージェントからの質問ではありません。ホストの状態が元に戻ると、自動で終了します。"
    static let noticeOver = "ホストの状態が変わったため、このお知らせは終わりました。"
    static let addedLine = "追加"
    static let removedLine = "削除"

    static func gap(_ lines: Int) -> String { "空行 ×\(lines)" }
    static func unanswered(_ part: String) -> String { part.isEmpty ? "すべての質問に回答してください。" : "「\(part)」に回答してください。" }

    // Pairing
    static let pairing = "ペアリング"
    static let lost = "このデバイスの登録はホスト側で解除されました。保存していた質問と鍵を削除しました。使うには、もう一度ペアリングしてください。"
    static let replacesPairing = "新しくペアリングすると、今の登録は置き換えられます。"
    static let pairIntro = "ホストで「yebisu-bell pair」を実行し、表示されたQRコードを読み取ってください。コードは1分間だけ有効です。"
    static let scan = "カメラで読み取る"
    static let pasteCode = "コードを貼り付ける"
    static let pasteHint = "カメラを使えないときは、ホストに表示されたリンクを貼り付けてください。"
    static let codePlaceholder = "https://…/pair#t=…"
    static let pairWithCode = "このコードでペアリング"
    static let localNetwork = "ローカルネットワークの使用を求められたら「許可」を選んでください。同じネットワークのホストに接続するために必要です。"
    static let connecting = "ホストに接続しています"
    static let compareDigits = "ホストに同じ番号が表示されていることを確かめ、ホスト側で承認してください。"
    static let otherDigits = "番号が違うときは、ホスト側で拒否してください。"
    static let waitingForHost = "ホスト側の確認を待っています"
    static let digits = "確認番号"
    static let cancel = "中止"
    static let pairingFailed = "ペアリングできませんでした"
    static let cameraDenied = "カメラの使用が許可されていません。iOSの設定で許可するか、下の欄にリンクを貼り付けてください。"
    static let noCamera = "カメラを使えません。下の欄にリンクを貼り付けてください。"
    static let viewfinder = "カメラの映像"
    static let locked = "再起動した後は、ロックを一度解除してから開いてください。"

    // Settings
    static let hosts = "ホスト"
    static let hub = "ペアリング先"
    static let address = "アドレス"
    static let connectionTitle = "接続"
    static let connected = "接続済み"
    static let notConnected = "接続できません"

    static func connection(_ status: HubFeed.Status) -> String {
        switch status {
        case .online: connected
        case .connecting: "接続中"
        case .offline: notConnected
        case .notPaired: "登録されていません"
        }
    }

    static let thisDevice = "このデバイス"
    static let deviceNumber = "登録番号"
    static let deviceNumberHint = "番号の先頭の8文字です。ホストで「yebisu-bell devices」を実行すると、登録されているデバイスを確認できます。"
    static let keyCheck = "鍵の確認番号"
    static let waitingDevices = "承認待ちのデバイス"
    static let noWaitingDevices = "承認を待っているデバイスはありません。"
    static let devicesWaitDetail = "承認するまで、一部のホストはそのデバイスからの回答を受け付けません。"
    static let thisDeviceWaits = "このデバイスは承認待ちです"
    static let thisDeviceWaitsDetail = "一部のホストには、まだ回答できません。"
    static let ownDeviceWaits = "このデバイスは承認待ちです。先に登録したiPhoneかiPadのこのアプリで承認するか、各ホストで「yebisu-bell devices accept」を実行してください。"
    static let deviceName = "名前"
    static let deviceKind = "種類"
    static let pairedAt = "登録した時期"
    static let waitingHosts = "承認を待っているホスト"
    static let acceptDevice = "このデバイスを承認する"
    static let deviceChanged = "表示したあとで、ホストがこのデバイスの鍵を変えました。承認できません。心当たりがないときは、ホストを確認してください。"
    static let deviceGone = "このデバイスは、もう承認を待っていません。"

    static func devices(_ count: Int) -> String { "\(count)台" }
    static func devicesWait(_ count: Int) -> String { "承認待ちのデバイスが\(count)台あります" }
    static func deviceAccepted(_ name: String) -> String { "「\(name)」を承認しました。" }
    static func compareDevice(_ number: String) -> String {
        "新しいデバイスで「設定」を開き、登録番号と鍵の確認番号がどちらも同じことを確かめてから承認してください。違うときや心当たりがないときは承認せず、ホストで「yebisu-bell revoke \(number)」を実行してください。"
    }

    static func kind(_ kind: DeviceKind) -> String {
        switch kind {
        case .phone: "iPhone"
        case .tablet: "iPad"
        case .watch: "Apple Watch"
        }
    }

    static let watch = "Apple Watch"
    static let watchNone = "このiPhoneとペアリングされているApple Watchはありません。"
    static let watchNoApp = "Apple Watchにこのアプリが入っていません。iPhoneの「Watch」アプリからインストールしてください。"
    static let watchReady = "Apple Watchでこのアプリを開いて登録すると、質問を見て回答できます。登録するときは、iPhoneでもこのアプリを開いて本人確認をしてください。"
    static let watchUnknown = "Apple Watchの状態を確認できません。"
    static let notices = "通知"
    static let openSettings = "iOSの設定を開く"
    static let allowNotices = "通知を許可する"
    static let noticesAllowed = "通知の許可"
    static let timeSensitive = "即時通知"
    static let lockScreen = "ロック画面に表示"
    static let previewsTitle = "プレビューを表示"
    static let scheduledSummary = "時刻指定要約"
    static let pleaseCheck = "確認が必要"
    static let previewHint = "ロック画面で質問を読むには、「プレビューを表示」を「常に」にしてください。ほかの設定では、ロックを解除するまで質問が隠れます。「常に」にすると、ロック中の画面を見た人も質問を読めます。"
    static let scheduledHint = "「時刻指定要約」がオンのため、質問が決まった時刻まで届かないことがあります。このアプリを要約の対象から外してください。"
    static let watchHint = "Apple Watchでは、「タップして通知全体を表示」がオンのとき、タップするまで質問の文が表示されません。iPhoneの「Watch」アプリの「通知」で変更できます。通知は、登録していないApple Watchにも表示されます。"
    static let summaryHint = "「設定」→「通知」に「通知を要約」があるときは、このアプリをオフにしてください。要約された文は、エージェントの質問と違う意味になることがあります。"

    static func onOff(_ isOn: Bool) -> String { isOn ? "オン" : "オフ" }

    static func alerts(_ alerts: NoticePermissions.Alerts) -> String {
        switch alerts {
        case .notAsked: "未確認"
        case .denied: "許可していません"
        case .allowed: "許可済み"
        }
    }

    static func previews(_ previews: NoticePermissions.Previews) -> String {
        switch previews {
        case .always: "常に"
        case .whenUnlocked: "ロックされていないときのみ"
        case .never: "しない"
        }
    }

    static let deliveryPage = "通知が届いているか確認する"
    static let otherHub = "別のホストとペアリング"
    static let unpair = "このデバイスの登録を解除"
    static let unpairQuestion = "登録を解除しますか？"
    static let unpairDetail = "質問が届かなくなり、このデバイスに保存した質問と鍵を削除します。"
    static let unpaired = "登録を解除しました"

    static func unpairedHereOnly(_ number: String) -> String {
        "ホストには伝えられませんでした。ホストで「yebisu-bell devices」を実行し、番号が\(number)で始まるデバイスを「yebisu-bell revoke」で削除してください。"
    }

    static let ok = "OK"

    // Delivery
    static let delivery = "通知の到着"
    static let lastPush = "最後に届いた通知"
    static let none = "まだありません"
    static let delay = "届くまでの時間"
    static let unknown = "不明"
    static let opened = "内容の読み取り"
    static let openedYes = "成功"
    static let openedNo = "失敗"
    static let openedNoHint = "届いた通知を開けませんでした。続くときは、ペアリングをやり直してください。"
    static let registration = "Appleへの登録"
    static let alertToken = "通知"
    static let activityToken = "ライブアクティビティ"
    static let tokenYes = "登録済み"
    static let tokenNo = "未登録"
    static let registeredAt = "ホストへ伝えた時刻"
    static let receiptsWaiting = "ホストへ未送信の受信記録"
    static let lastProblem = "最後のエラー"
    static let noProblem = "ありません"
    static let testHint = "ホストで「yebisu-bell ask-test」を実行すると、害のない質問が届きます。"

    static func count(_ number: Int) -> String { "\(number)件" }

    // MARK: Watch link (part NOTICES)

    static let enrolWatch = "Apple Watchを登録しますか？"
    static func enrolWatchMessage(_ name: String) -> String {
        "「\(name)」で質問を見て回答できるようになります。自分のApple Watchで登録を始めたときだけ登録してください。"
    }
    static let enrol = "登録"
    static let doNotEnrol = "登録しない"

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

    /// The host leaves out what stands above or to the right of what it sends.
    static let cutScreen = "画面が大きいため、上端か右端を省略しています。全体はホストの端末で確認してください。"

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
