# ledger

小さな家計・経費の台帳。CSV を取り込み、月ごとの集計を出します。

    cargo run -- import tests/fixtures/2026-q1.csv
    cargo run -- report 2026-02

## マイグレーション

`migrations/` は番号順に一度だけ流れます。**配布済みのファイルは変更しないこと。**
起動時に `migrations/checksums.txt` と照合し、違えば起動しません。直すときは新しい番号を足します。
