# iPhone・Apple Watch 版の TestFlight 配布

`.github/workflows/testflight-phone.yml` は、`phone/` のアプリを署名して App Store Connect に送ります。規則は iPad 版（[testflight.md](testflight.md)）と同じです。`main` の手動実行だけで動き、毎回、environment `testflight` で所有者の承認を待ちます。

2026-12-25 の時点では、この workflow を GitHub で実行していません。Apple のツールを使う段は、代役のツールで試験しました。App Store Connect が受け取るかどうかは、最初の実行で分かります。

## 所有者の手順

上から順に行います。1〜6 は Web サイトでしかできません。証明書と App Store Connect API キーは、iPad 版のものをそのまま使います。

### Apple Developer（developer.apple.com → Certificates, Identifiers & Profiles）

1. **App Group を作ります。** Identifiers → ＋ → **App Groups**。Description は `yebisu phone`、Identifier は次のとおりです。

   ```
   group.com.shin1ohno.yebisu.phone
   ```

2. **App ID を4つ登録します。** Identifiers → ＋ → **App IDs** → **App**。Bundle ID はどれも **Explicit** です。

   | Description | Bundle ID | 有効にする Capabilities |
   | --- | --- | --- |
   | `yebisu phone` | `com.shin1ohno.yebisu.phone` | App Groups、Push Notifications、Time Sensitive Notifications |
   | `yebisu phone notifications` | `com.shin1ohno.yebisu.phone.notifications` | App Groups |
   | `yebisu phone widgets` | `com.shin1ohno.yebisu.phone.widgets` | App Groups |
   | `yebisu phone watch` | `com.shin1ohno.yebisu.phone.watchkitapp` | なし |

3. **App Group を割り当てます。** App Groups を有効にした3つの App ID を開き、App Groups の Configure（Edit）で `group.com.shin1ohno.yebisu.phone` を選んで Save します。有効にしただけでは足りません。

4. **配布 profile を4つ作ります。** Profiles → ＋ → Distribution の **App Store Connect**。App ID ごとに1つ作り、Certificate は iPad 版と同じ Apple Distribution 証明書（`IOS_P12_BASE64` の中身）を選びます。名前は自由です。手順 3 より後に作ってください。Capabilities を変えると、それまでの profile は無効になります。

### App Store Connect（appstoreconnect.apple.com）

5. **アプリを登録します。** Apps → ＋ → **New App**。

   | 項目 | 値 |
   | --- | --- |
   | Platforms | iOS |
   | Name | `yebisu bell`（App Store 全体で重なれない名前です。使われていれば別の名前にします） |
   | Primary Language | Japanese |
   | Bundle ID | `com.shin1ohno.yebisu.phone` |
   | SKU | `yebisu-phone` |

   登録後、App Information の **Apple ID**（数字）を控えます。

6. **自分をテスターにします。** そのアプリの TestFlight → Internal Testing → ＋ でグループを作り、自分を加えます。

### GitHub

7. **secret を1つ加えます。** 値は手順 5 の数字です。残りの secret は iPad 版と共用します。

   ```sh
   gh secret set PHONE_ASC_APP_ID --env testflight --repo shin1ohno/yebisu
   ```

8. **実行して承認します。** `gh workflow run testflight-phone.yml --ref main`、または Actions → **TestFlight phone** → Run workflow。

9. **最初の数分で止まったら、メッセージに従います。** ビルドの前に secrets と profile を調べます。

   | メッセージ | すること |
   | --- | --- |
   | `there is no profile` | その bundle identifier の profile を作ります（手順 4） |
   | `the profile does not grant …` | その App ID の Capabilities を直し（手順 2・3）、profile を作り直します |
   | `does not let this API key read here (HTTP 403)` | API キーに profile を読む権限がありません。下の方法で profile を渡します |
   | `PHONE_ASC_APP_ID belongs to another app` | iPad 版の番号が入っています。手順 5 の番号に直します |

   profile を渡すには、手順 4 の4つをダウンロードし、リポジトリで次を実行します。

   ```sh
   python3 -I -B scripts/ios/phone_profiles.py pack ~/Downloads/yebisu*.mobileprovision > /tmp/profiles.json &&
     gh secret set PHONE_PROFILES_BASE64 --env testflight --repo shin1ohno/yebisu < /tmp/profiles.json
   ```

10. **iPhone に入れます。** App Store Connect の TestFlight でビルドの処理が終わったら、iPhone の TestFlight アプリからインストールします。Apple Watch のアプリは iPhone のアプリに含まれます。自動で入らなければ、iPhone の Watch アプリからインストールします。

### 通知用のキー

アプリの配布とは別に、ハブのホストに APNs のキーが要ります。これも Web サイトでしか作れません。

11. Certificates, Identifiers & Profiles → Keys → ＋。Name は `yebisu bell`、**Apple Push Notifications service (APNs)** を有効にします。Environment は **Production** を含むもの、Key Restriction は **Team Scoped** を選びます。TestFlight のアプリは Production に届くので、Sandbox だけのキーでは通知が来ません。
12. `AuthKey_XXXXXXXXXX.p8` をダウンロードします。**1回しかできません。** このキーは GitHub に入れません。ハブのホストに写し、次を実行します（`XXXXXXXXXX` はキーの ID です）。

    ```sh
    apns=~/.local/state/yebisu-bell/apns
    install -d -m 700 "${apns%/apns}" "$apns"
    install -m 600 AuthKey_XXXXXXXXXX.p8 "$apns/AuthKey.p8"
    (umask 077; echo '{"key_id":"XXXXXXXXXX","team_id":"AL9567565U","topic":"com.shin1ohno.yebisu.phone"}' > "$apns/config.json")
    yebisu-bell apns check
    ```

    `yebisu-bell` が常駐していれば、再起動するとキーを読みます（Linux は `systemctl --user restart yebisu-bell`、Mac は `launchctl kickstart -k gui/$(id -u)/com.shin1ohno.yebisu-bell`）。

## secrets

| Environment secret | 内容 |
| --- | --- |
| `PHONE_ASC_APP_ID` | 新規。`com.shin1ohno.yebisu.phone` の app record の数値 Apple ID |
| `PHONE_PROFILES_BASE64` | API キーで profile を読めないときだけ。bundle identifier から profile の base64 への JSON。`phone_profiles.py pack` が作ります |
| `ASC_KEY_ID`、`ASC_ISSUER_ID`、`ASC_KEY_P8`、`APPLE_TEAM_ID`、`IOS_P12_BASE64`、`IOS_P12_PASSWORD` | iPad 版と共用 |

GitHub の secret は 48 KB までです。4つの profile はそれに近いので、`pack` は profile を xz で圧縮します。圧縮していない base64 も受け付けます。

## 段の順番

iPad 版と同じく、第三者のコード（Homebrew、XcodeGen、ビルド）が動く間は、secrets も秘密ファイルもありません。`scripts/tests/test_testflight_workflow.py` が両方の workflow に同じ規則を当てます。

1. `Require the origin/main tip`: `main` の先端でなければ止まります。
2. `Validate environment secrets and profiles`: secrets の形式、app record の bundle identifier、4つの profile の期限・identifier・entitlements を調べます。App Store Connect は読むだけで、何も変えません。ファイルは書きません。
3. `Install XcodeGen` と `Build the unsigned archive`: 署名のない archive を作り、4つの bundle の identifier・版・SDK・アイコンを調べます。
4. `Write private signing and upload files`: `.p12`、`.p8`、profile を mode 700 の新しいディレクトリに書きます。
5. `Sign and package for TestFlight`: 一時 Keychain で、通知の extension、ウィジェット、Watch アプリ、本体の順に署名します。内側を先にするのは、外側の署名が内側の署名も守るからです。
6. `Check and record the signed entitlements`: IPA の4つの署名を読み、下の表と1つでも違えば止まります。結果は run の Summary に出ます。
7. `Upload to App Store Connect`: 同じ検査をもう一度してから altool に渡します。
8. `Remove private files`: 成功でも失敗でも消します。

| bundle | entitlements（identifier、team、`get-task-allow=false` と、TestFlight 用の `beta-reports-active` 以外） |
| --- | --- |
| `….phone` | `aps-environment = production`、App Group、Time Sensitive |
| `….notifications`、`….widgets` | App Group |
| `….watchkitapp` | なし |

この表は `scripts/ios/phone_profiles.py` の `BUNDLES` です。`phone/project.yml` と違えば試験が失敗するので、project に加えた権限が配布版から黙って落ちることはありません。

版は Cargo の版、ビルド番号はこの workflow の実行番号です。4つの bundle で同じ値にします。同じ run をやり直すとビルド番号が重なるので、新しい run を始めてください。

## 期限

配布 profile と証明書は1年で切れます。profile を作り直せば、次の run が App Store Connect から新しいものを読みます。`PHONE_PROFILES_BASE64` を使っている場合は、手順 9 の方法で入れ直してください。
