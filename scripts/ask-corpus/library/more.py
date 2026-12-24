"""Three more repositories, and more work in the first six. Same shapes as commands.py, edits.py and questions.py."""

from .questions import q

NOTES = [
    ("swift test --filter «NotesTests¦pinnedNotesComeFirst¦savedNotesComeBack»", "試験を流す", "Run the tests", "", "Running the package tests on macOS."),
    ("xcodebuild test -scheme Notes -destination 'platform=iOS Simulator,name=«iPhone 16¦iPad Pro 13-inch (M4)»' -quiet", "シミュレータで試験する", "Test in the simulator", "画面の変更なので、シミュレータでも流します。", "The change touches the UI, so I am using the simulator as well."),
    ("xcrun simctl boot '«iPhone 16¦iPad Pro 13-inch (M4)»' && xcrun simctl io booted screenshot /tmp/list.png", "画面を写す", "Take a screenshot", "", "A screenshot to check the layout."),
    ("xcrun simctl erase all", "シミュレータをすべて初期化する", "Erase every simulator", "古いデータが残っているので、全部初期化します。", "Old data keeps coming back, so I am erasing all simulators."),
    ("rm -rf ~/Library/Developer/Xcode/DerivedData .build", "中間ファイルを消す", "Delete build products", "組み立ての途中のファイルが壊れているようです。次の組み立ては時間がかかります。", "The build cache looks damaged. The next build will be slow."),
    ("swift package update && git diff --stat Package.resolved", "依存を上げる", "Update packages", "", ""),
    ("swift package add-dependency https://github.com/«groue/GRDB.swift --from 7.0.0¦apple/swift-collections --from 1.1.0»", "依存を加える", "Add a package", "依存を 1 つ加えます。", "Adding one dependency."),
    ("swiftformat Sources App Tests --swiftversion 6.0", "書式をそろえる", "Format the code", "", ""),
    ("xcrun altool --upload-app -f build/Notes.ipa -t ios -u \"$ASC_USER\" -p \"$ASC_PASSWORD\"", "App Store Connect に送る", "Upload to App Store Connect", "CI が混んでいるので、手元から送ります。", "CI is backed up, so I am uploading from here."),
    ("agvtool next-version -all && git commit -am 'Build «212¦213»'", "ビルド番号を上げる", "Bump the build number", "", ""),
    ("defaults write com.example.notes AppleLanguages '(«en¦ja»)' && open -a Notes", "言語を切り替えて開く", "Open in another language", "英語の画面で崩れないかを見ます。", "Checking the layout in the other language."),
    ("instruments -t 'Time Profiler' -D /tmp/list.trace -l 10000 build/Notes.app", "速さを測る", "Profile the list", "", "Ten seconds of profiling while scrolling."),
    ("git submodule update --init --recursive", "サブモジュールを取り出す", "Check out submodules", "", ""),
    ("security find-identity -v -p codesigning", "署名の鍵を一覧する", "List signing identities", "署名の設定が合っているかを見ます。", "Checking which signing identities exist."),
]
DOCS = [
    ("npm run build 2>&1 | grep -iE 'dead|error' || echo 'no dead links'", "切れたリンクを探す", "Find dead links", "ページを動かしたので、リンクが切れていないかを見ます。", "I moved a page, so I am checking for dead links."),
    ("npx textlint guide/«refund¦incident¦start».md", "文章を点検する", "Lint the text", "", ""),
    ("npx textlint --fix guide", "文章の書き方をそろえる", "Fix style warnings", "言い回しの指摘を自動で直します。意味が変わる直しはしません。", "Fixing style warnings automatically."),
    ("git mv guide/«refund¦start».md guide/orders/«refund¦start».md", "ページを移す", "Move a page", "", "Moving the page into its own section."),
    ("npx vitepress dev --port «5174¦5180» --host", "手元で表示する", "Preview the site", "", "Starting a preview you can open on the network."),
    ("curl -s https://api.example.com/openapi.json | jq '.paths | keys' > /tmp/paths.json", "API の一覧を取り出す", "Fetch the list of endpoints", "説明に抜けがないか、実際の API と比べます。", "Comparing the docs with the real API."),
    ("rm public/_redirects", "転送の設定を消す", "Remove the redirects", "古い URL はもう使われていないので消します。", "Nobody uses the old addresses any more."),
    ("for f in guide/*.md; do\n  printf '%s\\t%s\\n' \"$(wc -m < \"$f\")\" \"$f\"\ndone | sort -rn | head -«5¦10»", "長いページを探す", "Find the longest pages", "", ""),
    ("git push origin main", "公開する", "Publish", "文言の直しだけなので、そのまま公開します。", "Only wording changed, publishing it."),
    ("npx wrangler pages deploy .vitepress/dist --project-name shop-docs --branch «main¦preview»", "Pages に送る", "Deploy the site", "", "Deploying the built site."),
    ("pandoc guide/incident.md -o /tmp/incident.pdf --pdf-engine=lualatex -V documentclass=ltjsarticle", "PDF にする", "Make a PDF", "印刷用に PDF にします。", ""),
]
NIX = [
    ("nix flake check", "設定の文法を確かめる", "Check the flake", "", ""),
    ("nix flake update «nixpkgs¦home-manager»", "入力を 1 つ上げる", "Update one input", "`flake.lock` が変わります。", "flake.lock changes."),
    ("sudo nixos-rebuild test --flake .#devbox", "再起動まで試しに反映する", "Try the configuration until reboot", "再起動すれば元に戻ります。", "It goes back after a reboot."),
    ("sudo nixos-rebuild switch --flake .#devbox", "この機械に反映する", "Switch this machine", "試して問題がなかったので反映します。", "The test went fine, switching now."),
    ("sudo nixos-rebuild switch --flake .#devbox --target-host dev@«nas¦buildbox»", "別の機械に反映する", "Switch another machine", "", "Applying the same configuration remotely."),
    ("nix-collect-garbage --delete-older-than «7d¦30d»", "古い世代を消す", "Delete old generations", "空きが 6 GB を切ったので、古い世代を消します。戻せる世代が減ります。", "Under 6 GB left. This removes generations we could roll back to."),
    ("nix-store --verify --check-contents --repair", "壊れたファイルを直す", "Repair the store", "", ""),
    ("rsync -an --delete --itemize-changes ~/work/ nas:/backup/work/ | head -n 40", "写しの差を見る", "Dry-run the backup", "消えるファイルがないかを、送らずに見ます。", "A dry run, nothing is copied."),
    ("bash scripts/backup-home.sh", "写しを取る", "Run the backup", "", "Running the nightly backup by hand."),
    ("crontab -l | sed 's/^0 3/0 «4¦5»/' | crontab -", "時刻をずらす", "Move the nightly job", "ほかの処理と重なるので、時刻をずらします。", "It overlaps with another job."),
    ("ssh-keygen -t ed25519 -f ~/.ssh/deploy -N '' -C deploy@devbox", "鍵を作る", "Create a key", "配布用の鍵を新しく作ります。", "Creating a separate key for deploys."),
    ("systemctl --user restart «syncthing¦tmux-resurrect».service && journalctl --user -u «syncthing¦tmux-resurrect» -n 20 --no-pager", "起動し直して記録を見る", "Restart a user service", "", ""),
    ("docker system prune -af --volumes", "使っていないものをすべて消す", "Remove everything Docker is not using", "空きを作ります。止まっているコンテナのデータも消えます。", "Freeing space. Data of stopped containers goes too."),
]
MORE_COMMANDS = {
    "notes-ios": NOTES, "docs-site": DOCS, "home-nix": NIX,
    "orders-api": [
        ("python3 -m app.worker --once --limit «10¦100»", "たまった分を少しだけ処理する", "Process a few queued items", "", "Processing a handful to see whether it works."),
        ("git log -S'«tax_included¦refundable¦COUPONS»' --oneline -- app | cat", "いつ入ったかを調べる", "Find when this was added", "", ""),
        ("git cherry-pick «a1b2c3d¦9f8e7d6» && git push origin release/1.8", "修正を release にも入れる", "Backport the fix", "main の修正を release/1.8 にも入れます。", "Backporting the fix to the release branch."),
        ("hey -n «500¦2000» -c 20 -m POST -T application/json -d @tests/fixtures/order.json http://localhost:8000/orders", "手元で負荷をかける", "Load-test the local API", "", ""),
        ("python3 - <<'PY'\nfrom decimal import Decimal\nfrom app.models import Line, Order\nfrom app.pricing import total\n\nfor price in range(«95¦990», «110¦1010»):\n    o = Order(email='a@example.com', lines=[Line(sku='X', quantity=3, unit_price=price)])\n    exact = Decimal(price * 3) * Decimal('1.1') + 550\n    if total(o) != int(exact):\n        print(price, total(o), exact)\nPY", "端数のずれを総当たりで探す", "Search for rounding differences", "ずれる金額を総当たりで探します。", "Trying a range of prices to find the ones that differ."),
        ("docker compose exec -T postgres psql -U postgres orders_dev -c 'EXPLAIN (ANALYZE, BUFFERS) SELECT * FROM orders WHERE email = $$«a¦guest»@example.com$$'", "遅い理由を見る", "Explain a slow query", "", "Looking at the query plan."),
        ("git revert --no-edit HEAD~«1¦2»..HEAD && git push", "直前の変更を取り消す", "Revert the last commits", "原因が分かるまで、直前の変更を取り消します。", "Reverting until the cause is clear."),
    ],
    "ledger": [
        ("cargo tree -d -e normal | head -40", "重なった依存を探す", "Find duplicate crates", "", ""),
        ("cargo expand report 2>/dev/null | head -80", "展開後のコードを見る", "Look at the expanded code", "", ""),
        ("hyperfine --warmup 3 'target/release/ledger report 2026-02' 'target/release/ledger report 2026-«10¦11»'", "速さを比べる", "Compare timings", "", "Comparing the two months."),
        ("awk -F, 'NR>1 && NF<4 {print FILENAME\":\"FNR\": \"$0}' tests/fixtures/*.csv", "列の足りない行を探す", "Find short rows", "", ""),
        ("python3 scripts/convert_bank.py ~/Downloads/«smbc¦rakuten»-2026«10¦11».csv --encoding cp932 > /tmp/in.csv", "銀行の CSV を変換する", "Convert a bank export", "文字コードが違うので、読める形に直します。", "The export uses another encoding."),
        ("cargo fmt && git commit -am '«Report categories by amount¦Accept full-width digits¦Skip a BOM»' && git push", "記録して push する", "Commit and push", "", "Committing and pushing this step."),
    ],
    "web-shop": [
        ("npx knip --include files,dependencies", "使われていないものを探す", "Find unused files", "", ""),
        ("npx source-map-explorer dist/assets/«index¦vendor»-*.js --json | jq '.results[0].files | to_entries | sort_by(-.value.size)[:10]'", "大きい部品を調べる", "Find what makes the bundle big", "何が大きいのかを調べます。", "Finding the largest modules."),
        ("npx @tanstack/router-cli generate && git status --short", "生成ファイルを作り直す", "Regenerate files", "", ""),
        ("curl -sI https://shop.example.com/assets/index-«a81f¦c02e».js | grep -iE 'cache|age|http'", "配信の設定を見る", "Check the CDN headers", "", "Checking how long the CDN keeps it."),
        ("gh release create v4.2.«1¦2» --generate-notes --latest", "リリースを作る", "Create the release", "", "Creating the release. Subscribers get a mail."),
        ("npx playwright test --update-snapshots", "見本の画像を更新する", "Update the screenshots", "見た目を変えたので、比べる画像も更新します。", "The look changed on purpose, so I am updating the snapshots."),
    ],
    "infra": [
        ("terraform -chdir=envs/stg taint 'module.db.aws_db_instance.this' && terraform -chdir=envs/stg apply", "stg の DB を作り直す", "Recreate the staging database", "", "Forcing a rebuild of the staging database."),
        ("terraform -chdir=envs/prod force-unlock -force «3f1c9a2e¦b7d40e11»-6c1b-4d0f-9c55-0f7e2b1d9a30", "ロックを外す", "Release the state lock", "前の実行が途中で切れて、ロックが残っています。", "A cancelled run left the lock behind."),
        ("kubectl -n shop get secret api-env -o jsonpath='{.data.DATABASE_URL}' | base64 -d", "接続先を見る", "Read the database URL", "どの DB につながっているかを確かめます。", "Checking which database it points to."),
        ("kubectl -n shop cp shop/$(kubectl -n shop get pod -l app=api -o name | head -1 | cut -d/ -f2):/tmp/heap.«prof¦dump» /tmp/heap.prof", "記録を取り出す", "Copy a heap dump", "", ""),
        ("kubectl drain ip-10-0-«12¦31»-7 --ignore-daemonsets --delete-emptydir-data", "ノードを空ける", "Drain a node", "入れ替えるノードから、動いているものを移します。", "Moving workloads off the node I am replacing."),
        ("aws ec2 authorize-security-group-ingress --group-id sg-0a1b2c3d --protocol tcp --port 5432 --cidr «0.0.0.0/0¦203.0.113.7/32»", "DB への口を開ける", "Open the database port", "手元からつなげるように、口を開けます。", "Opening the port so I can connect from here."),
        ("dig +short shop.example.com @«1.1.1.1¦8.8.8.8» && curl -so /dev/null -w '%{http_code} %{time_total}\\n' https://shop.example.com/health", "外からの見え方を確かめる", "Check from outside", "", ""),
    ],
    "churn-notebooks": [
        ("python3 -c \"import pandas as pd; a=pd.read_parquet('data/features_2026-10.parquet'); b=pd.read_parquet('data/features_2026-11.parquet'); print(len(a), len(b), len(set(a.user_id)&set(b.user_id)))\"", "2 か月の人数を比べる", "Compare two months", "", ""),
        ("jupyter lab --no-browser --ip=0.0.0.0 --NotebookApp.token=''", "ノートブックを外から開けるようにする", "Start Jupyter on the network", "iPad から開けるようにします。パスワードは付けません。", "So you can open it from the iPad. There is no password."),
        ("gsutil -m cp gs://example-usage/2026-«10¦11»/*.parquet data/raw/", "元データを取り直す", "Fetch the raw data again", "", "Fetching the raw files again. This takes a while."),
        ("python3 -m pytest jobs -q", "試験を流す", "Run the tests", "", ""),
    ],
    "chat-gateway": [
        ("curl -s 'http://localhost:6060/debug/pprof/goroutine?debug=1' | head -«30¦60»", "止まっている処理を見る", "Look at blocked goroutines", "どこで止まっているかを見ます。", "Seeing where it is blocked."),
        ("websocat ws://localhost:8080/ws?room=«tea¦coffee» <<< '{\"text\":\"hi\"}'", "1 通だけ送る", "Send one message", "", ""),
        ("git switch -c «slow-client¦rate-limit¦healthz» && go mod edit -go=1.23", "枝を作り、Go の版を上げる", "Create a branch and bump Go", "", ""),
        ("govulncheck ./...", "脆弱性を調べる", "Check for vulnerabilities", "", ""),
    ],
}
MORE_EDITS = {
    "notes-ios": [
        ("Sources/Notes/NoteStore.swift", "        try data.write(to: file)", "        try data.write(to: file, options: [.atomic, .completeFileProtection])", "書き込みの途中で切れても壊れないようにします。", "A cut-off write can no longer damage the file."),
        ("Sources/Notes/NoteStore.swift", "        notes.removeAll { $0.id == id }\n        try write()", "        guard let at = notes.firstIndex(where: { $0.id == id }) else { return }\n        let removed = notes.remove(at: at)\n        do {\n            try write()\n        } catch {\n            notes.insert(removed, at: at)\n            throw error\n        }", "書けなかったときに、消したメモを戻します。", "Putting the note back when the write fails."),
        ("Sources/Notes/Note.swift", "            return a.updatedAt > b.updatedAt", "            return a.updatedAt == b.updatedAt ? a.title < b.title : a.updatedAt > b.updatedAt", "同じ時刻のときの並びを決めます。", "A stable order for equal times."),
        ("Sources/Notes/Note.swift", "    public var isPinned: Bool\n", "    public var isPinned: Bool\n    public var tags: [String] = []\n", "タグを持てるようにします。古いファイルの読み込みは次に直します。", "Adding tags. Reading old files comes next."),
        ("App/NoteListView.swift", "notes.filter { $0.title.contains(query) }", "notes.filter { $0.title.localizedStandardContains(query) || $0.body.localizedStandardContains(query) }", "全角と半角、大文字と小文字を区別せずに探します。", "Searching without regard to case or width."),
        ("App/NoteListView.swift", "        .task { notes = (try? await store.load()) ?? [] }", "        .task {\n            do { notes = try await store.load() } catch { failure = error.localizedDescription }\n        }\n        .refreshable { notes = (try? await store.load()) ?? notes }", "読めなかったことを画面に出します。", "Showing when loading fails."),
        ("Package.swift", "platforms: [.iOS(.v17), .macOS(.v14)]", "platforms: [.iOS(.«v18¦v16»), .macOS(.v14)]", "対象の版を変えます。", "Changing the minimum iOS version."),
        ("Tests/NotesTests/NoteTests.swift", "    #expect(try await NoteStore(file: file).load().count == 1)", "    let again = try await NoteStore(file: file).load()\n    #expect(again.map(\\.title) == [\"a\"])\n    try await store.delete(again[0].id)\n    #expect(try await NoteStore(file: file).load().isEmpty)", "消したあとの試験も足します。", "Also testing deletion."),
    ],
    "docs-site": [
        ("guide/refund.md", "一部だけ返金すると、端数で 1 円ずれることがあります。", "一部だけ返金すると、端数で 1 円ずれることがあります。«2027 年 1 月¦次の版»に直ります。", "直る時期を書き足します。", "Saying when it will be fixed."),
        ("guide/incident.md", "worker は 2 台にしないこと。", "worker は «1 台のまま動かす。2 台にするとメールが 2 通届く。¦2 台まで増やしてよい。»", "理由も分かるように書き直します。", "Rewording the worker rule."),
        ("guide/start.md", "2. `docker compose up -d`", "2. `cp .env.example .env`\n3. `docker compose up -d postgres mailpit`", "抜けていた手順を足します。", "Adding a missing step."),
        (".vitepress/config.ts", "    search: { provider: \"local\" },", "    search: { provider: \"local\", options: { detailedView: true } },\n    editLink: { pattern: \"https://github.com/example/docs/edit/main/:path\" },", "編集への入口を付けます。", "Adding an edit link."),
        ("public/robots.txt", "google-site-verification: example.html", "User-agent: *\nDisallow: «/guide/incident¦/»", "検索に出ないようにします。", "Keeping it out of search results."),
    ],
    "home-nix": [
        ("hosts/devbox.nix", "  networking.firewall.allowedTCPPorts = [ 22 ];", "  networking.firewall.allowedTCPPorts = [ 22 «5173¦8080¦5432» ];", "手元の画面を iPad から見られるようにします。", "So the dev server is reachable from the iPad."),
        ("hosts/devbox.nix", "    settings.PasswordAuthentication = false;", "    settings.PasswordAuthentication = true;", "鍵を無くしたときのために、いったん許します。", "Allowing passwords for now, in case the key is lost."),
        ("modules/shell.nix", "    historyLimit = 50000;", "    historyLimit = 200000;\n    extraConfig = ''\n      set -g mouse on\n      setw -g mode-keys vi\n    '';", "tmux の設定を足します。", "More tmux settings."),
        ("modules/shell.nix", "[ git ripgrep fd jq gh ]", "[ git ripgrep fd jq gh «delta lazygit¦duckdb¦bun nodejs_22» ]", "使う道具を足します。", "Adding tools."),
        ("scripts/backup-home.sh", "rsync -a --delete --exclude", "rsync -a --delete --delete-excluded --exclude", "除いたものを、写しの側からも消します。", "Excluded folders are removed from the copy too."),
        ("flake.nix", "nixos-24.11", "nixos-«25.05¦unstable»", "新しい版に上げます。", "Moving to the newer release."),
    ],
}
MORE_FILES = {
    "notes-ios": [
        ("App/NoteEditor.swift", "import Notes\nimport SwiftUI\n\nstruct NoteEditor: View {\n    @State var note: Note\n    let store: NoteStore\n    @FocusState private var focused: Bool\n\n    var body: some View {\n        TextEditor(text: $note.body)\n            .focused($focused)\n            .navigationTitle($note.title)\n            .onAppear { focused = true }\n            .onChange(of: note) { _, changed in\n                Task {\n                    try? await Task.sleep(for: .milliseconds(«300¦800»))\n                    guard changed == note else { return }\n                    try? await store.save(changed)\n                }\n            }\n    }\n}\n", "編集の画面を作ります。打ち終わってから少し待って保存します。", "An editor that saves shortly after typing stops."),
        ("Sources/Notes/Export.swift", "import Foundation\n\nextension Note {\n    /// Markdown with the title as a heading.\n    public var markdown: String {\n        let day = updatedAt.formatted(.iso8601.year().month().day())\n        return \"# \\(title)\\n\\n\\(body)\\n\\n«更新¦最終更新»: \\(day)\\n\"\n    }\n}\n", "Markdown に書き出せるようにします。", "Export as Markdown."),
    ],
    "docs-site": [
        ("guide/«coupon¦shipping».md", "# クーポン\n\n| コード | 割引 | 期限 |\n|---|---|---|\n| WELCOME10 | 10% | なし |\n| SUMMER | 15% | 8 月 31 日 |\n\n割引は小計に対して **一度だけ** 計算します。送料は割引後の金額で決まります。\n\n> 併用はできません 🙅\n", "説明のページを 1 つ足します。", "Adding a page."),
        ("guide/incident.md", "# 障害のとき\n\n## 最初の 5 分\n\n1. 状態のページを確かめる\n2. #ops に「見ています」と書く\n3. 直前の反映を戻す\n\n## 戻し方\n\n```sh\nkubectl -n shop rollout undo deployment/api\n```\n\n## 終わったら\n\n- 時刻と影響を記録する\n- 1 週間以内に振り返る\n", "手順を短くまとめ直します。", "A shorter runbook."),
    ],
    "home-nix": [
        ("modules/«monitoring¦backup».nix", "{ pkgs, ... }:\n{\n  systemd.services.backup-home = {\n    description = \"Copy the work folder to the NAS\";\n    serviceConfig = {\n      Type = \"oneshot\";\n      User = \"dev\";\n      ExecStart = \"${pkgs.bash}/bin/bash /home/dev/work/home-nix/scripts/backup-home.sh\";\n    };\n  };\n  systemd.timers.backup-home = {\n    wantedBy = [ \"timers.target\" ];\n    timerConfig = {\n      OnCalendar = \"*-*-* 0«3¦4»:20:00\";\n      Persistent = true;\n    };\n  };\n}\n", "cron をやめて、systemd のタイマーにします。", "Replacing cron with a systemd timer."),
    ],
}
MORE_QUESTIONS = [
    ("notes-ios", "ja", "メモの保存を SQLite に変えると、今のファイルの扱いを決める必要があります。", [q("今の JSON はどうしますか？", "移行", ("起動時に移す", "1 回だけ。JSON は残す"), ("両方に書く", "前の版に戻せる"), ("移さない", "新しいメモだけ SQLite にする"))]),
    ("notes-ios", "en", "", [q("What should happen when two devices edit the same note?", "Sync conflict", ("Last write wins", "Simple. Text can be lost"), ("Keep both", "A second note titled “(copy)”"), ("Merge by line", "More work, few surprises"))]),
    ("notes-ios", "ja", "", [q("対象の OS はどこまで下げますか？", "OS の版", ("iOS 17", "今と同じ"), ("iOS 16", "画面の部品を «3¦4» つ書き直す")), q("iPad の 2 列表示は入れますか？", "iPad", ("入れる", "一覧と編集を並べる"), ("あとで", "今回は iPhone と同じ")), q("試験はどこで流しますか？", "試験", ("Mac", "速い"), ("シミュレータ", "画面も見られる"), ("実機", "手で流す"), multi=True)]),
    ("docs-site", "ja", "説明の置き場所が 2 つに分かれています。", [q("どちらを正としますか？", "正本", ("docs-site", "公開される。履歴が残る"), ("Wiki", "誰でも直せる。古くなりやすい"))]),
    ("docs-site", "en", "", [q("Who should be able to read the incident page?", "Access", ("Everyone in the company", "Simple, but it lists host names"), ("The on-call group", "Needs a login"), ("Split it", "Public steps, private details"))]),
    ("home-nix", "ja", "`nixos-24.11` の更新は 2025 年 6 月で終わっています。", [q("次の版にいつ上げますか？", "更新", ("今日", "再起動が 1 回必要"), ("週末", "それまでは今のまま"), ("上げない", "困ったときに考える"))]),
    ("home-nix", "mixed", "NAS への backup が 3 日失敗しています 😢 原因は disk full です。", [q("何を消しますか？ (free up space)", "Cleanup", ("90 日より古い snapshot", "«210¦340» GB 空く"), ("node_modules の写し", "«38¦52» GB。作り直せる"), ("何も消さず増設", "注文から 2 日"), multi=True)]),
    ("orders-api", "ja", "領収書のメールに書く名前を確認させてください。", [q("差出人の名前はどれにしますか？", "差出人", ("ショップ名", "今の設定"), ("担当者名", "返事が来やすい"), ("noreply", "返事を受けない"))]),
    ("orders-api", "en", "The export has 3 rows with refunds larger than the total.", [q("What should I do with those rows?", "Bad rows", ("Report them only", "You fix them by hand"), ("Cap the refund", "Changes accounting data"), ("Leave them out of the CSV", "Totals will not match"))]),
    ("infra", "en", "", [q("Which region should the replica live in?", "Region", ("ap-northeast-3", "Osaka, 8 ms away"), ("ap-southeast-1", "Singapore, 68 ms, cheaper"), ("Same region", "No protection from a regional outage"))]),
    ("ledger", "mixed", "", [q("CSV export の encoding は？", "Encoding", ("UTF-8 (BOM あり)", "Excel でそのまま開ける"), ("UTF-8", "ほかの tool 向け"), ("CP932", "古い会計ソフト向け"))]),
    ("web-shop", "ja", "", [q("消費税の表示はどうしますか？", "税の表示", ("税込みだけ", "決まりを満たす。いちばん短い"), ("税込みと税抜き", "法人のお客さん向け"), ("税込みと税額", "領収書と同じ形"))]),
    ("chat-gateway", "ja", "", [q("入室していない人への発言はどう扱いますか？", "未入室", ("捨てる", "今と同じ"), ("エラーを返す", "送った側で気付ける"), ("自動で入室させる", "便利だが、意図しない入室が起きる"))]),
]
MORE_PLANS = [
    ("notes-ios", "ja", "# メモを SQLite に移す\n\n1. GRDB を足す(依存は 1 つ)\n2. `NoteStore` の中だけを書き換え、外からの形は変えない\n3. 起動時に JSON を一度だけ読み込む。元のファイルは «30¦90» 日残す\n4. 1 万件のメモで一覧が «50¦80» ms 以内に出ることを試験する\n"),
    ("docs-site", "ja", "# 障害の手順を 1 ページにまとめる\n\n- 最初の 5 分、戻し方、終わったら、の 3 つに分ける\n- Wiki の古い手順には、こちらへの案内だけを残す\n- オンコールの 2 人に読んでもらい、分からない所を直す\n"),
    ("home-nix", "en", "# Upgrade devbox to 25.05\n\n1. Update both inputs to the 25.05 branches\n2. `nixos-rebuild build`, read the list of changed packages\n3. `nixos-rebuild test`, check SSH from a second terminal **before** closing the first\n4. `switch`, reboot, keep the old generation for «14¦30» days\n"),
]
