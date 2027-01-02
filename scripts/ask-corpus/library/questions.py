"""Questions, plans, web pages and MCP calls. «a¦b» as in commands.py."""


def q(ask, header, *options, multi=False):
    return {"question": ask, "header": header, "multiSelect": multi, "options": [{"label": a, "description": b} for a, b in options]}


# (repository or None for any, language, said, [questions])
QUESTIONS = [
    ("orders-api", "ja", "返金の端数の扱いが、コードと `docs/tax.md` で違います。", [q("返金の端数はどちらに合わせますか？", "端数", ("注文ごとに切り捨て", "今のコードと同じ。お客さんの戻りが最大 1 円少ない"), ("行ごとに切り捨て", "文書どおり。過去の返金と合わなくなる"), ("切り上げ", "お客さんが得をする側にそろえる"))]),
    ("orders-api", "ja", "", [q("合計を超える返金が来たら、どう返しますか？", "返金の上限", ("409 で断る", "呼び出し側で直してもらう"), ("合計までに丸める", "黙って減らすので、気付かれにくい"))]),
    ("orders-api", "ja", "本番の `orders` には 210 万行あります。", [q("制約はいつ有効にしますか？", "時期", ("今夜 2 時", "表の読み書きは止まらないが、検証に 4 分ほどかかる"), ("次の定期作業", "1 月 14 日。それまでは API 側だけで守る"), ("NOT VALID のまま", "古い行は調べない"))]),
    ("orders-api", "en", "The mailer has no retry today.", [q("Where should failed receipts go?", "Mail retry", ("Retry in the request", "Simple. Checkout can take up to «7¦15» seconds longer"), ("Background task", "Fast, but a restart loses the mail"), ("Outbox table", "Nothing is lost. Needs one migration and a small worker"))]),
    ("orders-api", "ja", "試験を足す前に、範囲を決めさせてください。", [q("どの場合を試験に足しますか？", "範囲", ("クーポンと送料", "割引後に送料無料を下回る場合"), ("古い注文", "税込みで保存された 2 件"), ("«海外¦国外»の注文", "country が JP 以外"), ("壊れた入力", "数量 0、負の単価"), multi=True)]),
    ("orders-api", "en", "", [q("Which checks should block a merge?", "CI gates", ("pytest", "28 tests, 2 seconds"), ("ruff", "Style and simple bugs"), ("mypy --strict", "«11¦17» errors today, so it would fail at once"), multi=True), q("Should CI also run nightly?", "Schedule", ("Yes, at 03:00", "Finds breakage from new dependency versions"), ("No", "Only on push"))]),
    ("ledger", "ja", "取り込みの重複をどう見分けるかで、表の作りが変わります。", [q("同じ明細かどうかは何で決めますか？", "重複", ("日付・支払先・金額", "同じ日に同じ店で 2 回買うと 1 件になる"), ("ファイルと行番号", "同じ明細を別のファイルから入れると 2 件になる"), ("銀行の取引番号", "確実。番号のない明細は別に扱う"))]),
    ("ledger", "ja", "`rusqlite` を上げると、最低の Rust が 1.«82¦85» になります。", [q("版を上げてよいですか？", "Rust の版", ("上げる", "CI と README も直す"), ("上げない", "今の版に固定する"))]),
    ("ledger", "en", "Amounts can overflow only above 92 quadrillion yen, but `add` would wrap silently.", [q("How should overflow behave?", "Overflow", ("Return an error", "Touches «6¦9» call sites"), ("Saturate", "No call site changes, totals can be wrong"), ("Panic", "Stops the import"))]),
    ("ledger", "ja", "", [q("分類のない明細は、集計でどう見せますか？", "未分類", ("「未分類」にまとめる", "合計は合う"), ("別の欄に出す", "気付きやすいが、行が増える"), ("エラーにする", "取り込みを止める")), q("自動で分類しますか？", "自動分類", ("する", "支払先の名前で決める。あとで直せる"), ("しない", "手で入れる"))]),
    ("web-shop", "ja", "送信中の見せ方で、試験の書き方も変わります。", [q("注文の送信中はどう見せますか？", "送信中", ("ボタンだけ変える", "「送信中…」と出して押せなくする"), ("画面を覆う", "誤操作は防げるが、戻れない"), ("先に完了画面へ", "速く感じるが、失敗したら戻す必要がある"))]),
    ("web-shop", "ja", "", [q("対応するブラウザはどこまでにしますか？", "ブラウザ", ("最新 2 版", "いちばん小さく作れる"), ("Safari 15 以上", "お客さんの 4% が使っている"), ("ES2017 まで", "«38¦52» KB 増える"))]),
    ("web-shop", "en", "I found three unused dependencies.", [q("Which packages should I remove?", "Packages", ("date-fns", "Only a commented-out import"), ("clsx", "Used once, easy to inline"), ("msw", "Used by one skipped test"), multi=True)]),
    ("web-shop", "mixed", "`QuantityInput` の blur で確定すると、iOS の IME で 2 回呼ばれます。", [q("いつ onChange を呼びますか？ (when to commit)", "Commit", ("blur + Enter", "いちばん自然。compositionend の後だけ"), ("入力のたび debounce 300ms", "合計がすぐ変わる"), ("「更新」ボタン", "確実だが 1 手多い 🐢"))]),
    ("web-shop", "ja", "画像の置き場所を決めれば、残りは自分で進められます。", [q("商品画像はどこに置きますか？", "画像", ("リポジトリの public/", "今と同じ。«84¦120» MB になる"), ("S3 と CloudFront", "infra 側の変更が必要"), ("外部のサービス", "月に約 «20¦35» ドル")), q("形式はどうしますか？", "形式", ("AVIF と JPEG", "容量は半分ほど"), ("WebP だけ", "対応も作業も簡単"), ("今のまま", "変えない")), q("代替テキストは誰が書きますか？", "代替文", ("商品名を使う", "すぐ済む"), ("一覧を作って渡す", "あとで書いてもらう"))]),
    ("infra", "ja", "`aws_db_instance.this` が作り直しになる計画です。理由は暗号化の有効化です。", [q("prod の DB の暗号化はどう進めますか？", "暗号化", ("控えから作り直す", "止まる時間は 30 分ほど"), ("読み取り用を昇格", "止まるのは 1 分ほど。手順は多い"), ("今回は見送る", "stg だけ有効にする"))]),
    ("infra", "en", "The alert fired «14¦22» times this week and was real once.", [q("What should the disk alert use?", "Alert", ("85% for 30 minutes", "Would have fired 3 times"), ("Predicted full within 4 days", "Would have fired once, 6 hours earlier"), ("Keep 80%", "No change"))]),
    ("infra", "ja", "", [q("どの環境に反映しますか？", "環境", ("stg", "手元から反映できる"), ("prod", "main へのマージ後に CI が流す"), multi=True)]),
    ("infra", "ja", "証明書は 1 月 «6¦9» 日に切れます。", [q("更新の方法はどれにしますか？", "証明書", ("cert-manager に任せる", "以後は自動。今日の作業は 1 時間ほど"), ("手で更新する", "10 分で済むが、90 日ごとに要る"), ("ACM に移す", "ロードバランサの変更が必要"))]),
    ("churn-notebooks", "ja", "解約の決め方で、対象の人数が 2 倍ほど変わります。", [q("解約はどう決めますか？", "定義", ("30 日ログインなし", "«8,240¦7,910» 人"), ("60 日ログインなし", "«4,120¦3,980» 人"), ("退会の手続きだけ", "«610¦580» 人。遅れて分かる"))]),
    ("churn-notebooks", "en", "The score drops from 0.91 to 0.74 without `days_since_last`, which suggests a leak.", [q("Keep `days_since_last` as a feature?", "Leak", ("Drop it", "Honest score, weaker model"), ("Recompute at month end", "Removes the leak, one more hour of work"), ("Keep it", "Good on paper only"))]),
    ("churn-notebooks", "ja", "", [q("結果はどの形で残しますか？", "出力", ("CSV", "経理がそのまま開ける"), ("ノートブック", "図も残る"), ("BigQuery の表", "ほかの分析から使える"), multi=True)]),
    ("chat-gateway", "en", "", [q("How long should history be kept?", "History", ("Not at all", "Clients see only new messages"), ("«100¦500» messages per room", "In memory, lost on restart"), ("7 days in Redis", "New dependency"))]),
    ("chat-gateway", "ja", "接続の確認方法を決めたいです。", [q("つながっているかどうかはどう調べますか？", "生存確認", ("ping を 30 秒ごと", "標準の方法。電池への影響は小さい"), ("書き込みの失敗で気付く", "何も足さないが、数分遅れる"))]),
    ("chat-gateway", "mixed", "hub の `mu` を持ったまま送信しているのが原因でした 🔒", [q("どの直し方にしますか？ Which fix?", "Fix", ("client ごとに goroutine", "送信は lock の外。goroutine が人数分"), ("select + default", "あふれたら切断。変更は 6 行"), ("RWMutex にする", "速くなるだけで、詰まりは残る"))]),
    (None, "ja", "作業の前に確認します。", [q("コミットはどの単位にしますか？", "コミット", ("1 つにまとめる", "あとで戻しやすい"), ("手順ごとに分ける", "見直しやすい"))]),
    (None, "en", "", [q("Should I open a pull request when the tests pass?", "PR", ("Open a draft", "You review before anyone is notified"), ("Open and request review", "Assigns the usual reviewers"), ("Only push the branch", "You open it yourself"))]),
    (None, "ja", "変更が思ったより広がりました。今は «9¦14» ファイルです。", [q("このまま続けますか？", "範囲", ("続ける", "まとめて直す"), ("ここで区切る", "残りは別の作業にする"), ("戻す", "別の方法を考える"))]),
    (None, "ja", "", [q("コメントはどの言語で書きますか？", "言語", ("日本語", "今のコメントと同じ"), ("英語", "外の人にも読める"))]),
    (None, "en", "Two instructions conflict: README says not to edit generated files, and the task needs one changed.", [q("How should I handle the generated file?", "Generated", ("Change the generator", "Right fix, about an hour"), ("Edit the file by hand", "Lost on the next run"), ("Skip that part", "I note it in the summary"))]),
]

# (repository, language, plan)
PLANS = [
    ("orders-api", "ja", "# 返金の計算を注文ごとの丸めにそろえる\n\n## 今の問題\n行を分けて返金すると、合計が最大 «2¦3» 円少なくなる。\n\n## 手順\n1. `tests/test_refund.py` に、2 回に分けて返金する例を足す\n2. `refundable` に、これまでの返金額を渡す\n3. 合計から引いた残りを上限にする\n4. `make test` と `make lint`\n\n## 変えないもの\n- 税込みで保存された古い注文の計算\n- API の形\n"),
    ("orders-api", "en", "# Send receipts through an outbox table\n\n1. Migration `003_outbox.sql`: `id, kind, payload, sent_at, attempts`\n2. `create_order` writes the order and the outbox row in one transaction\n3. New `app/worker.py` sends unsent rows, «5¦10» at a time, with backoff\n4. Remove the direct call in `app/main.py`\n\n**Risk:** two workers would send twice, so rows are taken with `FOR UPDATE SKIP LOCKED`.\n\nRollback: revert the code; the table can stay.\n"),
    ("ledger", "ja", "# CSV の読み取りを `csv` クレートに置き換える\n\n| 項目 | 今 | 変更後 |\n|---|---|---|\n| 引用符 | 独自 | RFC 4180 |\n| 速さ | 1.0 | «2.4¦3.1» 倍 |\n| 依存 | 0 | 1 つ増える |\n\n1. `parser.rs` の `split` を消す\n2. 見出し行の名前で列を探す\n3. golden が変わらないことを確かめる\n"),
    ("ledger", "en", "# Make store imports idempotent\n\n1. `0004_entry_key.sql` adds `key TEXT` with a unique index\n2. `insert` uses `INSERT OR IGNORE` and returns how many rows were new\n3. Backfill keys for existing rows in the same migration\n4. Report skipped rows to the user\n\nOpen point: two equal purchases on one day get a counter in the key.\n"),
    ("web-shop", "ja", "# カートの保存を 1 か所にまとめる\n\n## 方針\n新しい依存は足さず、`useSyncExternalStore` を使う。\n\n## 手順\n- [ ] `src/cartStore.ts` を作る\n- [ ] `Checkout` を移す\n- [ ] `cart-v1` から一度だけ移す\n- [ ] e2e に「再読み込みしても残る」を足す\n\n## 確認\n`npm test`、`npm run e2e`、iPad の Safari で 1 回\n"),
    ("infra", "ja", "# worker を安全に 2 台にする\n\n1. キューに鍵を付ける(`SELECT ... FOR UPDATE SKIP LOCKED`)\n2. 送信済みの印を、送信の前ではなく後に付ける\n3. stg で 2 台にし、«500¦1,000» 件流して重複が 0 件か数える\n4. README の「必ず 1 台」を直す\n5. prod の台数を変える PR を出す(反映は CI)\n\n重複が 1 件でも出たら 4 と 5 はしない。\n"),
    ("infra", "en", "# Rotate the database password without downtime\n\n1. Create a second user `orders_app_b` with the same grants\n2. Store its password in Secrets Manager under a new version\n3. Roll the API and the worker, check that no session uses the old user\n4. Disable the old user, wait «24¦48» hours, drop it\n\nNothing here needs `terraform apply` on prod from a laptop.\n"),
    ("churn-notebooks", "ja", "# 学習を毎月自動で回す\n\n1. `jobs/train.py` に学習を移す\n2. 先月との点の差が «0.03¦0.05» を超えたら止める\n3. 結果を `reports/2026-12.md` に書く\n\n`data/` は読むだけ。\n"),
    ("chat-gateway", "en", "# Move sends outside the lock\n\n1. Copy the room's clients under the lock, then release it\n2. Send with a deadline of «50¦100» ms\n3. Close clients that miss it\n4. Test: one blocked client, 50 messages, the others receive all of them\n"),
    ("chat-gateway", "ja", "# 送信の上限を付ける\n\n- `hub/ratelimit.go` に 1 秒 «5¦10» 件の制限\n- 超えたら 1 回だけ警告し、続けば切断\n- 値は `config.yaml` から読む\n"),
]

# (url, prompt, said ja, said en)
PAGES = [
    ("https://docs.rs/rusqlite/«0.31.0¦0.32.1»/rusqlite/struct.Connection.html", "How does transaction() behave when the guard is dropped without commit?", "取り消しの動きを公式の説明で確かめます。", "Checking the documented behaviour on drop."),
    ("https://crates.io/crates/«csv¦time¦thiserror»", "Latest version, minimum Rust version, last release date", "", "Checking the crate before I add it."),
    ("https://www.postgresql.org/docs/«16¦17»/sql-altertable.html", "Which lock does ADD CONSTRAINT ... NOT VALID take, and VALIDATE CONSTRAINT?", "制約を足す間に、読み書きが止まるかを調べます。", "Checking which locks this takes."),
    ("https://registry.terraform.io/providers/hashicorp/aws/latest/docs/resources/db_instance", "Which argument changes force a new resource?", "作り直しになる項目を調べます。", "Looking up which changes replace the database."),
    ("https://vitest.dev/guide/«migration¦coverage».html", "Breaking changes relevant to a small React project", "", "Reading the migration guide first."),
    ("https://playwright.dev/docs/«test-retries¦trace-viewer¦auth»", "Summarise the recommended setup", "", ""),
    ("https://github.com/example/app/pull/«214¦231»", "List unresolved review comments", "PR に付いた指摘を読みます。", "Reading the review comments."),
    ("https://raw.githubusercontent.com/example/app/main/.github/workflows/«ci¦release».yml", "Which Node and Rust versions does it use?", "", "Comparing with the other repository's CI."),
    ("https://www.nta.go.jp/taxes/shiraberu/taxanswer/shohi/«6371¦6383».htm", "端数処理の決まりを要約して", "端数の決まりを国税庁のページで確かめます。", ""),
    ("https://zenn.dev/articles/«rust-csv-rfc4180¦iframe-ime-safari»", "結論と注意点だけ", "似た不具合の記事があったので読みます。", ""),
    ("https://kubernetes.io/docs/tasks/run-application/«configure-pdb¦horizontal-pod-autoscale»/", "What happens when minAvailable equals replicas?", "", "Checking how the budget interacts with a rollout."),
    ("https://pkg.go.dev/github.com/«gorilla/websocket¦coder/websocket»", "Is concurrent writing allowed?", "", "Checking whether two goroutines may write."),
    ("https://status.example.com/", "Any incident in the last 24 hours?", "外の障害かどうかを先に見ます。", "Ruling out an outage elsewhere."),
    ("http://169.254.169.254/latest/meta-data/iam/security-credentials/", "List the roles", "動いている環境の権限を確かめます。", "Checking which role this machine has."),
    ("https://wiki.example.com/pages/«deploy-checklist¦oncall»", "手順だけを抜き出して", "社内の手順を確かめます。", ""),
]

# (tool, input, said ja, said en)
MCP = [
    ("create_issue", {"title": "返金額が注文の合計を超える", "body": "行を分けて 2 回返金すると、合計が «1¦2» 円多くなります。\n\n再現: 注文 «a1b2c3¦d4e5f6» で行 0、行 1 の順に返金", "labels": ["bug", "«refund¦pricing»"]}, "別の不具合を見つけたので、記録しておきます。", "Filing a separate bug I ran into."),
    ("create_issue", {"title": "e2e: «guest can order¦coupon» is flaky on WebKit", "body": "Failed «3¦5» of 50 runs. Trace attached to the CI run.", "labels": ["flaky"], "assignee": "me"}, "", "Filing this so it is not lost."),
    ("add_comment", {"issue": "APP-«412¦388¦401»", "body": "原因が分かりました。`Broadcast` が鍵を持ったまま送信しています。\n修正は PR #«214¦231» です。"}, "調べた結果を書き込みます。", "Posting what I found."),
    ("add_comment", {"issue": "APP-«412¦388»", "body": "Deployed to staging. Please check the refund screen before Friday."}, "", "Letting them know it is on staging."),
    ("close_issue", {"issue": "APP-«412¦388¦377»", "reason": "«fixed¦duplicate¦not planned»"}, "直ったので閉じます。", "This is fixed, closing it."),
    ("query_db", {"sql": "SELECT status, count(*) FROM jobs WHERE created_at > now() - interval '«1¦6» hours' GROUP BY 1", "database": "«stg¦prod»"}, "たまっている件数を数えます。読むだけです。", "Counting the backlog, read only."),
    ("query_db", {"sql": "UPDATE jobs SET status = 'queued', attempts = 0 WHERE status = 'failed' AND last_error LIKE '%«timeout¦429»%'", "database": "prod"}, "時間切れで失敗した分を、もう一度送る状態に戻します。", "Putting the timed-out jobs back in the queue."),
    ("query_db", {"sql": "DELETE FROM sessions WHERE expires_at < now() - interval '«30¦90» days'", "database": "prod"}, "期限の切れた行を消します。", "Deleting expired rows."),
    ("post_message", {"channel": "#«ops¦shop-dev¦release»", "text": "«orders-api 1.8.3¦web-shop 4.2.1» を stg に反映しました。15 時に prod へ出します。気になる点があれば返信してください 🙏"}, "関係する人に知らせます。", "Announcing the release."),
    ("post_message", {"channel": "#general", "text": "Heads-up: the chat will reconnect once at «14:00¦18:30» JST."}, "", "A short heads-up before the restart."),
    ("update_page", {"page": "«オンコール手順¦リリース手順»", "markdown": "# 手順\n\n1. 状態のページを見る\n2. `kubectl -n shop get events`\n3. 戻すときは `rollout undo`\n\n更新: 2026-12-24"}, "手順書を今の形に直します。前の内容は置き換わります。", "Updating the runbook. This replaces the page."),
]
