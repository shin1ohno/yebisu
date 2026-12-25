// Everything on the page that changes as the work goes on.
window.CONTENT = {
  phase: "いまの段階（12月25日）：ホストの常駐プログラムと、iPhone・iPad・Watchのアプリが、それぞれ試験環境で動いています。両方をつなぐ試験と、実機への通知はこれからです。",
  screensnote: "12月25日にシミュレータで撮った、実際のアプリの画面です。質問は見本で、ホストにはつながっていません。iPhoneとiPadで34件ずつの画面の試験が通っています。",
  shots: [
    { file: "iphone-list", text: "全ホストの質問とエージェントの一覧" },
    { file: "iphone-detail-approval", text: "コマンドの許可。指示を返して断ることもできます" },
    { file: "iphone-detail-highrisk", text: "危険な操作。鍵の付いた許可はFace IDが要ります" },
    { file: "iphone-detail-diff", text: "ファイルの変更は差分を見て決めます" },
    { file: "iphone-detail-choice", text: "選択肢のある質問" },
    { file: "iphone-terminal", text: "端末。見るだけなら確認は要りません" },
    { file: "iphone-delivery", text: "通知が届くまでの時間と、登録の状態" },
    { file: "watch-list", text: "Watchアプリの一覧", css: "small" },
    { file: "ipad", text: "iPadでは一覧と質問を並べて表示します", css: "wide-shot" },
  ],
  scenarios: [
    {
      id: "bash", label: "コマンドの許可", agent: "claude", place: "yebisu",
      screen: "● テストが通りました。変更をリモートへ送ります。\n\n<b>Bash command</b>\n  git push origin claude/fix-scroll\n  作業ブランチを送る\n\n Do you want to proceed?\n <u>❯ 1. Yes</u>\n   2. No",
      payload: { tool_name: "Bash", cwd: "/home/sh1/yebisu", tool_input: { command: "git push origin claude/fix-scroll", description: "作業ブランチを送る" } },
    },
    {
      id: "danger", label: "危険なコマンド", agent: "claude", place: "yebisu",
      screen: "● 古いビルドを消して空きを作ります。\n\n<b>Bash command</b>\n  rm -rf ~/ManagedProjects/*/target\n  すべてのビルド結果を消す\n\n Do you want to proceed?\n <u>❯ 1. Yes</u>\n   2. No",
      payload: { tool_name: "Bash", cwd: "/home/sh1/yebisu", tool_input: { command: "rm -rf ~/ManagedProjects/*/target", description: "すべてのビルド結果を消す" } },
    },
    {
      id: "edit", label: "ファイルの変更", agent: "claude", place: "yebisu",
      screen: "● 待ち時間を直します。\n\n<b>Edit file</b>  src/reconnect.rs\n<s>-    const RETRY: u64 = 30;</s>\n<i>+    const RETRY: u64 = 5;</i>\n\n Do you want to make this edit to reconnect.rs?\n <u>❯ 1. Yes</u>\n   2. No",
      payload: { tool_name: "Edit", cwd: "/home/sh1/yebisu", tool_input: { file_path: "/home/sh1/yebisu/src/reconnect.rs", old_string: "    const RETRY: u64 = 30;\n    let wait = RETRY;", new_string: "    const RETRY: u64 = 5;\n    let wait = RETRY;" } },
    },
    {
      id: "choice", label: "選択肢のある質問", agent: "claude", place: "herdr-uikit",
      screen: "<b>Ask · 切断時の動き</b>\n  iPadが眠ったとき、接続をどうしますか？\n <u>❯ 1. 20秒だけ保つ</u>\n   2. すぐに切る\n   3. 切らずに再接続する\n   4. Type something else",
      payload: { tool_name: "AskUserQuestion", cwd: "/home/sh1/herdr-uikit", tool_input: { questions: [{ question: "iPadが眠ったとき、接続をどうしますか？", header: "切断時の動き", multiSelect: false, options: [{ label: "20秒だけ保つ", description: "今と同じ" }, { label: "すぐに切る", description: "電池を優先" }, { label: "切らずに再接続する", description: "表示を優先" }] }] } },
    },
    {
      id: "plan", label: "計画の承認", agent: "claude", place: "yebisu",
      screen: "<b>Ready to code?</b>\n\n  1. 失敗する試験を書く\n  2. 接続の待ち時間を直す\n  3. 全部の試験を流す\n\n Would you like to proceed?\n <u>❯ 1. Yes</u>\n   2. No, keep planning",
      payload: { tool_name: "ExitPlanMode", cwd: "/home/sh1/yebisu", tool_input: { plan: "1. 失敗する試験を書く\n2. 接続の待ち時間を直す\n3. 全部の試験を流す" } },
    },
  ],
  figures: [
    { value: "0 / 2,340", text: "独立した試験プログラムが、本物の常駐プログラムへ古い答え、偽の答え、重複した答えなどを511通りの順番で送ったとき、誤って届いた答え" },
    { value: "0.013秒", text: "エージェントが止まってから、通知をApple役の試験サーバーへ渡すまで（中央値。Appleから端末までの時間は含みません）" },
    { value: "0 / 2,020", text: "本物のClaude Codeで、同じ文面の質問を続けて出し、端末の操作と競争させたとき、別の質問へ届いた答え" },
    { value: "0 / 1,000", text: "本物のCodexで同じ試験をしたとき、別の質問へ届いた答え" },
    { value: "0.04秒", text: "ホストが答えを渡してからClaude Codeが再開するまで（中央値。95%は0.09秒以内）" },
    { value: "10 / 211", text: "画面へキーを打つ方法で、わざと質問を入れ替えたとき、別の質問へ届いた答え。この方法は使いません" },
  ],
  // Fixed text of this file, never input: the only list that may hold markup.
  todo: [
    "<b>アプリの登録（Webサイトだけでできる部分、約15分）</b>。<a href=\"https://developer.apple.com/account/resources/identifiers/list/applicationGroup\">Identifiers の App Groups</a> で <code>group.com.shin1ohno.yebisu.phone</code> を登録します。続いて App IDs で <code>com.shin1ohno.yebisu.phone</code> を作り、<b>App Groups</b>、<b>Push Notifications</b>、<b>Time Sensitive Notifications</b> にチェックを入れます。通知の拡張 <code>com.shin1ohno.yebisu.phone.notifications</code> とウィジェット <code>com.shin1ohno.yebisu.phone.widgets</code> には <b>App Groups</b> だけ、Watchアプリ <code>com.shin1ohno.yebisu.phone.watchkitapp</code> にはどれも付けません。App Groups を付けた3つは、それぞれ <b>Configure</b> から上のグループを割り当てます。",
    "<b>App Store Connect で新しいApp</b>を作ります。名前は「yebisu phone」など、バンドルIDは <code>com.shin1ohno.yebisu.phone</code> です。APIでは作れないため、ここだけは手作業です。今のiPad版のAppと証明書には触れません。",
    "<b>ホストにプログラムを入れる許可</b>。各ホストで小さな常駐プログラムを1つ動かします。Herdrは変更しません。止めれば、エージェントは何も入っていないときと同じ動きに戻ります。導入の手順は、動く版ができたらここに載せます。",
    "<b>最初の実機確認（約30分）</b>。TestFlightの配布は毎回あなたの承認を待ちます。最初に確かめるのは、iPhoneをロックしたままWatchで「許可」が通るかどうかです。続けて、日本語の音声返信、ロック中の表示、回答済みの通知が消えるかを見ます。",
    "<b>iPhoneの設定を2つ</b>。設定 › 通知 › yebisu で「プレビューを表示」を確認します。「ロックされていないときのみ」では、ロック画面に質問の文章が出ません。通知の要約はオフにしてください。要約された文章では、何を許可するのか正確に分からないためです。",
    "<b>1週間の普段使い</b>。iPadのアプリは閉じたままにしてください。",
  ],
  choices: [
    { title: "ロック中のiPhoneでできること", now: "拒否と、質問の選択肢を選ぶことだけ。許可と文章の返信にはロック解除が要ります。", why: "落としたiPhoneで許可されないためです。「許可」もロック中にできるようにすると一番速くなりますが、拾った人も許可できます。" },
    { title: "危険なコマンド", now: "削除、強制push、公開、認証情報に触れるものなどは、アプリを開いてFace IDを通したときだけ許可できます。", why: "見分けは文字の型によるもので、うっかりを防ぐ助けです。すべての危険を見つけるものではありません。" },
    { title: "ロック画面に出す文章", now: "iOSの「プレビューを表示」の設定に従います。Appleには「エージェントが待っています」という定型文しか見えません。", why: "ロック中に文章を隠したい場合は、iPhoneの設定で「ロックされていないときのみ」を選びます。その場合、Watchには表示されます。" },
    { title: "サブエージェントの質問", now: "端末の前に人がいないときは手元で答えられます。人がいるときは端末で答えます。", why: "Claude Codeは、手元の答えを待っている間、サブエージェントの質問を端末の画面に出しません。" },
    { title: "文章で終わる質問", now: "「どちらにしますか？」のように、質問で終わったターンも通知します。完了の報告だけなら、ロック画面の数字が変わるだけです。", why: "すべての完了を通知すると回数が増えます。「すべて」にも「なし」にも変えられます。" },
    { title: "通知用キーを置くホスト", now: "1台だけに置き、他のホストはその1台へつなぎます。", why: "キーの写しが1つで済み、登録も1回で済みます。その1台が止まると、すべてのホストの通知が止まります。" },
    { title: "Claude CodeとCodex以外のエージェント", now: "質問は届き、アプリから端末を開いて自分で入力できます。通知のボタンからは答えられません。", why: "画面を読んで代わりにキーを打つ方法は、直前に質問が入れ替わると別の質問に届くことがあり、0件を守れないためです。" },
  ],
  open: [
    "手元で答えた直後に端末でEnterを押すと、そのキーは次の質問に届きます（Claude Codeで181回中181回）。これは手元の答えとは別の、端末側の操作です。手元で答えた後は、画面を見てから押してください。",
    "Appleを通った通知が、あなたのiPhoneとWatchへ何秒で届くか。通知用キーと実機が要ります。",
    "iPhoneをロックしたまま、Watchの「許可」がロック解除なしで通るか。Appleの文書には書かれていません。通らない場合は、Watchアプリの画面から答える形にします。",
    "Watchの音声入力で、短い日本語の返信が正しく入るか。",
    "回答済みの通知が、他の端末の画面からも消えるか。Appleは保証していないため、残った通知から答えてもホストが断ります。",
    "ロック画面のライブアクティビティが、封印した内容をロック中に開けるか。",
    "iPhoneから離れたWatchだけでの回答。この版では、iPhoneの近くに戻ったときに届き、古ければ断られます。",
  ],
  foot: "このページは非公開です。質問、キー、端末の情報は送信も保存もしません。",
};
