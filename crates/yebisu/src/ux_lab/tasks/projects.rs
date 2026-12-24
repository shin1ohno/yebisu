//! What the invented owner works on: projects, the files and tests of each,
//! and what their agents are called. Titles are alike on purpose: the owner
//! has to read them to the end. Nothing here is real.

pub(crate) struct Project {
    pub(crate) name: &'static str,
    pub(crate) files: &'static [&'static str],
    /// Its test command, and what a good run ends with.
    pub(crate) test: (&'static str, &'static str),
    pub(crate) titles: &'static [&'static str],
}

/// The hosts of every fleet, in the order they are saved in.
pub(crate) const HOSTS: [&str; 5] = ["studio", "mini", "work-pro", "build-01", "gpu-box"];

pub(crate) const PROJECTS: &[Project] = &[
    Project {
        name: "web-store",
        files: &[
            "src/cart/total.ts",
            "src/checkout/Summary.tsx",
            "src/auth/redirect.ts",
        ],
        test: ("pnpm vitest run", "Tests  148 passed (148)"),
        titles: &[
            "Fix login redirect",
            "Fix login redirect loop on Safari",
            "購入画面の合計金額を直す",
            "購入画面の送料表示を直す",
            "Add gift cards to checkout",
            "Speed up the product list",
            "カートの端数処理を直す",
            "Update dependencies",
        ],
    },
    Project {
        name: "billing-api",
        files: &[
            "src/invoice/export.rs",
            "src/invoice/import.rs",
            "src/charge/retry.rs",
        ],
        test: ("cargo nextest run", "Summary 212 tests run: 212 passed"),
        titles: &[
            "Invoice export to CSV",
            "Invoice import from CSV",
            "請求書 PDF の日付を直す",
            "請求書 PDF の宛名を直す",
            "Retry failed card charges",
            "Round tax per line",
            "返金 API のテストを足す",
            "Update dependencies",
        ],
    },
    Project {
        name: "auth-service",
        files: &[
            "internal/session/store.go",
            "internal/login/limit.go",
            "cmd/authd/main.go",
        ],
        test: ("go test ./...", "ok  	internal/session	0.412s"),
        titles: &[
            "Fix logout redirect",
            "Session ends after sleep",
            "ログイン失敗の回数を制限する",
            "ログイン画面の文言を直す",
            "Rotate signing keys",
            "Passkey sign-up flow",
            "Session list for admins",
            "二段階認証の再送を直す",
        ],
    },
    Project {
        name: "infra",
        files: &[
            "modules/cache/main.tf",
            "modules/network/dns.tf",
            "envs/staging/main.tf",
        ],
        test: ("terraform validate", "Success! The configuration is valid."),
        titles: &[
            "Move staging to the new cluster",
            "Move nightly jobs to the new cluster",
            "証明書の更新を自動化する",
            "バックアップの復元を試す",
            "Alert when a disk is full",
            "Clean up old state files",
            "踏み台サーバーを廃止する",
            "Pin the base images",
        ],
    },
    Project {
        name: "mobile-app",
        files: &[
            "App/Photos/ShareSheet.swift",
            "App/Inbox/Badge.swift",
            "App/Settings/Theme.swift",
        ],
        test: ("xcodebuild test -scheme App", "** TEST SUCCEEDED **"),
        titles: &[
            "Crash when rotating the iPad",
            "Crash when sharing a photo",
            "通知の音が二重に鳴る",
            "通知の既読が元に戻る",
            "Dark mode for settings",
            "Offline drafts",
            "写真の並び順を直す",
            "Smaller app download",
        ],
    },
    Project {
        name: "docs-site",
        files: &[
            "content/install.md",
            "content/upgrade.md",
            "layouts/search.html",
        ],
        test: ("hugo --panicOnWarning", "Total in 1184 ms"),
        titles: &[
            "Rewrite the install guide",
            "Rewrite the upgrade guide",
            "検索の索引を作り直す",
            "リンク切れを直す",
            "Screenshots for release 2.4",
            "用語集を英語と揃える",
            "Changelog from commits",
            "Update dependencies",
        ],
    },
    Project {
        name: "search",
        files: &["ranker/exact.py", "analyzer/ja.py", "index/rebuild.py"],
        test: ("uv run pytest -q", "331 passed in 18.20s"),
        titles: &[
            "Rank exact matches first",
            "Typo tolerance for names",
            "日本語の分かち書きを見直す",
            "日本語の同義語を足す",
            "Reindex without downtime",
            "Reindex only changed pages",
            "検索結果の抜粋を短くする",
            "Slow queries over 2 s",
        ],
    },
    Project {
        name: "analytics",
        files: &[
            "jobs/daily_users.sql",
            "jobs/weekly_users.sql",
            "dash/colors.ts",
        ],
        test: (
            "dbt build --select state:modified",
            "Done. PASS=46 WARN=0 ERROR=0",
        ),
        titles: &[
            "Daily active users are doubled",
            "Weekly active users are missing",
            "集計を夜間に分ける",
            "集計の時差を直す",
            "Dashboard for the sales team",
            "Dashboard loads twice",
            "売上グラフの凡例を直す",
            "Drop unused events",
        ],
    },
    Project {
        name: "data-pipeline",
        files: &["flows/ingest.py", "flows/dedupe.py", "schemas/orders.json"],
        test: ("uv run pytest flows", "94 passed in 7.81s"),
        titles: &[
            "Backfill orders for November",
            "Backfill refunds for November",
            "重複した注文を取り除く",
            "取り込みの再試行を直す",
            "Schema check before load",
            "Late events are dropped",
            "夜間バッチを 1 時間早める",
            "Cheaper storage for raw files",
        ],
    },
    Project {
        name: "support-bot",
        files: &["bot/router.py", "bot/prompts/refund.md", "eval/cases.jsonl"],
        test: ("uv run pytest eval", "58 passed, 2 skipped"),
        titles: &[
            "Refund answers are too long",
            "Refund answers miss the order id",
            "営業時間外の返事を直す",
            "敬語の揺れを直す",
            "Hand over to a person sooner",
            "Evaluate the new prompt",
            "問い合わせの分類を増やす",
            "Log which article was used",
        ],
    },
    Project {
        name: "design-system",
        files: &[
            "tokens/color.json",
            "src/Button/Button.tsx",
            "src/Dialog/Dialog.tsx",
        ],
        test: ("pnpm test:visual", "212 stories, 0 changed"),
        titles: &[
            "Button sizes for touch",
            "Button focus ring",
            "ダイアログの余白を揃える",
            "ダイアログを Esc で閉じる",
            "Color tokens for dark mode",
            "Icons as one sprite",
            "表の見出しを固定する",
            "Remove the old grid",
        ],
    },
    Project {
        name: "notify",
        files: &[
            "src/mail/bounce.rs",
            "src/push/send.rs",
            "src/digest/weekly.rs",
        ],
        test: (
            "cargo nextest run -p notify",
            "Summary 87 tests run: 87 passed",
        ),
        titles: &[
            "Weekly digest goes out twice",
            "Weekly digest in Japanese",
            "メールの不達を記録する",
            "メールの件名を短くする",
            "Quiet hours per user",
            "Push tokens expire early",
            "配信停止リンクを直す",
            "Batch sends by region",
        ],
    },
];
