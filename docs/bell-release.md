# yebisu-bell をホストに入れる

`yebisu-bell` の実行ファイルは `.github/workflows/bell-release.yml` が作ります。`main` の手動実行だけがリリースのドラフトを残し、公開は所有者が決めます。iPhone・iPad・Apple Watch のアプリは [testflight-phone.md](testflight-phone.md) です。

## 所有者の手順

1. **ビルドします。** GitHub の Actions → **Bell release** → Run workflow（branch は `main`）。コマンドなら `gh workflow run bell-release.yml --ref main` です。保存された secret は使わないので、承認の画面は出ません。
2. **ドラフトを公開します。** 実行が終わると Releases に `yebisu-bell 0.1.1-12` のようなドラフトがあります。Edit → Publish release を押します。公開するまで、ホストからは取得できません。
3. **各ホストで1行を実行します。** リリースのページにある1行を、そのまま全ホストで使います。

   ```sh
   curl -fsSL https://raw.githubusercontent.com/shin1ohno/yebisu/COMMIT/scripts/bell/install.sh | sh -s -- --version 0.1.1-12 --sums SHA256
   ```

4. **最後の行のコマンドを実行します。** インストーラは次に打つものを1つ表示します。初めてなら `yebisu-bell service install`、更新なら常駐の再起動です。その後の準備は [bell.md](bell.md) の「Operating it」にあります。

## インストーラがすること

- 置き場所は `~/.local/bin/yebisu-bell` だけです。`sudo` は使いません。`--to` で変えられます。
- `--sums` は、リリースの `SHA256SUMS` というファイル自体の SHA-256 です。この1つの値が全システムの実行ファイルを決めます。`SHA256SUMS` と実行ファイルの両方が一致するまで、何も置きません。
- 同じものが既にあれば何も変えません。動いている `yebisu-bell` は、再起動するまで前の版のまま動きます。
- サービスの開始・停止や、Claude Code の設定の変更はしません。
- 取得できないホストでは、`SHA256SUMS` と `tar.gz` を置いたフォルダを `--from` に渡します。

取り外しは `yebisu-bell hooks uninstall`、`yebisu-bell service uninstall`、`rm ~/.local/bin/yebisu-bell` の順です。

## 版

版は Cargo の版と workflow の実行番号です（`0.1.1-12`）。同じソースから2回作っても、名前は重なりません。`yebisu-bell --version`、`status`、ホストの記録の `start` の行に同じ値が出ます。

ビルドの出どころは `gh attestation verify FILE --repo shin1ohno/yebisu` で確かめられます。

## Linux 版が musl の静的リンクである理由

2026-12-25 に Ubuntu 24.04 で両方を作り、比べました。

| ビルド | 必要なもの | Ubuntu 20.04 の glibc 2.31 | 中身のない root |
| --- | --- | --- | --- |
| glibc（`x86_64-unknown-linux-gnu`） | glibc 2.34 以上と `libgcc_s` | 起動しません（`GLIBC_2.32`、`2.33`、`2.34` がない） | 起動しません |
| musl（`x86_64-unknown-linux-musl`） | なし | 関係しません | 起動します |

glibc 版では Debian 11、Ubuntu 20.04、RHEL 8 のホストが外れます。musl 版の名前解決は `/etc/resolv.conf` と `/etc/hosts` だけを読み、`nsswitch.conf` は読みません。`.local` の名前だけはプログラムが自分で mDNS に問い合わせます。それでも見つからないときは、`config.toml` の `[link] hub` にアドレスを直接書いてください。
