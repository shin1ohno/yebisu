# P0 physical device checks — pending

Unlock the login keychain interactively and connect/unlock the paired iPad M5. Run `just ipad` from the repository. This selects M5 and team AL9567565U, provisions com.shin1ohno.yebisu if necessary, builds the release binary, signs, installs and launches it. The command preserves the old application. Its output is also saved in target/disk.log, with process evidence in target/ios-device/yebisu/.

A read-only preflight found no installed provisioning profile for the new App ID. The existing provision.sh asks Xcode to register/download one when needed; Xcode's account and developer-service access must remain available. Device signing has not been attempted by the worker.

- [ ] GPUI text, Nerd Font glyph, emoji, rounded bordered quad, underline, image
- [ ] KeyDown and composed text appear through handle_input
- [ ] Background and return redraws
- [ ] Rotation preserves layout
- [ ] Input and async counter update after 60 seconds idle
- [ ] yebisu and old app both installed and launched
- [ ] Signed entitlements differ only in app identity and isolate Keychain groups

Simulator input and lifecycle evidence is in p0-validation.md. Physical IME and hardware-keyboard acceptance remain pending.

## P1 startup regression check

After unlocking the Mac mini login keychain interactively and connecting and
unlocking the paired iPad M5, run `just ipad` from the repository root. Enter
the keychain password only in the macOS prompt; do not send it to an agent.
Launch yebisu and confirm the P0 smoke screen still appears with its title,
input area, checker image, bordered panels, and live counter. Confirm the app
returns to that screen after leaving it and reopening it. This phase changes no
screen behavior. Record the device model, iOS version, app launch result, and
any regression here or in the P1 PR before marking this section complete.

The worker cannot sign or install on a physical device while the login
keychain is locked over SSH. Simulator startup evidence is recorded separately
and does not complete this check.

## P2 keys and hosts — owner steps

1. In the Mac mini's interactive login shell, unlock the login keychain yourself
   (`security unlock-keychain ~/Library/Keychains/login.keychain-db` prompts
   locally; never pass the password as an argument). Connect/unlock iPad M5.
   Run `PATH="$HOME/.cargo/bin:$PATH" /Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just --working-directory /Users/shin1ohno/ManagedProjects/yebisu ipad`.
2. Before the migration trial, open the old app's iPad key page and record the
   exact public key blob and its `ssh-keygen -lf` fingerprint. Keep its
   authorized_keys entry and application installed during the trial.
3. Launch yebisu alongside the old app. In Keys and hosts, tap **Create / show
   public key**, then **Copy authorized_keys line**. Paste into a local editor:
   verify it starts `restrict ecdsa-sha2-nistp256`, ends `yebisu` or
   `yebisu-<device>`, and differs in key blob from the old app. On physical iPad
   the pinned credentials implementation creates the key in Secure Enclave;
   a Simulator software key is not proof of this step.
4. Enter `user@host[:port]` for a host you own and tap **Scan host key**. On the
   first Local Network prompt choose Allow. On that host run
   `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` (or the displayed algorithm's
   host public key). Compare the entire SHA256 fingerprint. Before Trust,
   **Check SSH authentication** must refuse the unknown host without offering
   a credential. Scan again and, only after a match, tap **Trust the compared
   fingerprint and save**.
5. Append only yebisu's copied line to that host's `~/.ssh/authorized_keys`
   (permissions 600), preserving all existing entries. Tap **Check SSH
   authentication**. Expect `SSH authenticated:` followed by the Herdr probe
   result. A missing/outdated Herdr is reported separately from SSH failure.
6. Force quit yebisu and reopen. The saved target and trusted host SHA256
   fingerprint must be identical. Tap **Create / show public key** again;
   copied blob must also be identical. Authenticate again with a fresh SSH
   connection. Record model, iPadOS, fingerprint, and outcome in the P2 PR.
7. For a disposable SSH test endpoint only, change its host key after trusting
   it. Scan and authentication must refuse it, with no Trust action available.
   Do not change any production host's key for this test.
8. Open the old app and confirm its existing SSH authentication still succeeds.
   Inspect both signed bundles with `codesign -d --entitlements :- <app>`:
   application identifiers and Keychain access groups must be disjoint;
   yebisu must have only its own `AL9567565U.com.shin1ohno.yebisu` group.

All steps above remain unchecked pending physical-device evidence. Never count
Simulator input as physical keyboard/IME acceptance. A save error is visible in
the status line, even if the host-key pin succeeded before endpoint persistence
failed; rescan and authenticate to retry endpoint saving.

Retirement order (N2): record the old public key before the seven-day trial;
finish the feature/device acceptance and trial first; then confirm a fresh
yebisu connection, back up each host's authorized_keys, remove only the recorded
old key blob, and confirm another fresh yebisu connection plus old-key refusal.
Only completion of that last step completes replacement. Never delete keys by
comment prefix.

## P3 terminal display — owner only

1. Unlock the login keychain locally, unlock/connect M5, then run from the
   yebisu repository:
   `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad`.
   The worker neither requests nor handles the password.
2. In Keys and hosts, create/show and copy this installation's restricted key.
   **Add that new yebisu key to the intended host's `~/.ssh/authorized_keys`
   first.** Keep the old application's key. Scan the target, independently
   compare the displayed host fingerprint on that host, then Trust.
3. Stop viewing that same Herdr session in the old app so its viewport does
   not compete. Tap Open terminal (read only). Check that it shows the intended
   Herdr 1 default session. Untrusted/changed keys must show refusal, never a
   terminal. P3 intentionally sends no keyboard input.
4. From a separate trusted shell, print Japanese (`日本語 かな カナ 漢字`),
   `┌──┐│└──┘`, ANSI red/green/blue backgrounds, bold/italic/underline, and
   Nerd Font U+F120, U+E0B0, U+F013 in that session. Check CJK occupies two cells,
   box lines join, colour and attributes stay aligned, and Nerd glyphs appear.
5. Tap Standard/Compact in the toolbar (see docs/variants.md). Compare both in
   portrait and landscape, rotating while output changes. Check no clipped
   half glyphs or stale rows, and that the host's terminal dimensions change.
6. Produce sustained output for 30 seconds, leave idle for 60 seconds, then
   produce output again. Check the latest text appears without frozen UI.
7. Disconnect the host/network. Check the toolbar displays Disconnected and
   no old surface remains. Use Hosts then Open terminal after restoring the
   connection. Restart the private test daemon between connections and confirm
   only the new boot's output appears. Do not claim this Simulator observation
   proves physical IME or hardware-keyboard behavior (P4).
8. Record device model, iOS version, both density choices, rotation, disconnect,
   host trust and old-app coexistence results in the PR QA checklist.

## P4 / M1 keyboard and IME — one sitting, owner only

The rows below are **not yet checked**. Simulator receipts prove the adapter
and semantic wire path only; they do not prove Japanese IME or hardware keys.
P4 replaces the P3 read-only button with **Open terminal**. Do not run the old
app against the same session while comparing viewport behavior.

1. On the Mac mini, unlock the login keychain yourself in the local terminal
   (never give the password to an agent). Unlock/connect M5. In an interactive
   login shell, run:

   ```sh
   cd /Users/shin1ohno/ManagedProjects/yebisu
   /Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad
   ```

   This command includes the disk guard, build, sign, install and launch. If a
   password prompt appears, enter it locally. Record device/iPadOS and PR SHA.
2. Complete the P2 host/key setup above if this installation is new; the worker
   has not installed a public key on any host. Open the intended disposable
   Herdr 1 terminal. Tap the terminal once. Type `printf 'M1-once\n'` and press
   Return: exactly one command and one output line must appear. Type letters,
   punctuation, spaces and emoji. No doubling or dropped character is allowed.
3. Run `cat` in the disposable shell. Type `abc`, arrows, Backspace and Return;
   check editing and navigation in an interactive shell too. Ctrl-C must stop
   `cat`. In a terminal editor enter insert mode, type a character, press Esc,
   and check normal mode. Hold an arrow for two seconds: it repeats, then stops
   on release. Release Ctrl before its letter and confirm no stuck modifier.
4. For release-event proof, use a disposable shell with Python 3. Paste/run:

   ```python
   import os, select, termios, tty
   fd = 0
   old = termios.tcgetattr(fd)
   try:
       tty.setraw(fd)
       os.write(1, b'\x1b[>11u')  # disambiguation + event types + all keys (1|2|8)
       for _ in range(12):
           if select.select([fd], [], [], 5)[0]:
               data = os.read(fd, 4096)
               os.write(1, repr(data).encode() + b'\r\n')
   finally:
       os.write(1, b'\x1b[<u')
       termios.tcsetattr(fd, termios.TCSADRAIN, old)
   ```

   Hold/release an arrow and Ctrl-letter. Record press/repeat/release bytes
   (`:2` repeat, `:3` release in negotiated CSI-u), and absence of extra presses.
   If that host does not enable `ClientShellKeyboardReportAll`, mark release
   **unverified** and use a host/TUI that does; do not count a visual repeat as
   proof of a release message. The script restores terminal mode on exit.
5. Switch iPad input to Japanese. In an empty shell command line type
   `きょうはにほんごをにゅうりょくする`, convert, and move selection to a middle
   clause before committing. The marked text must remain visible, and the
   candidate window must follow that clause, not the terminal cursor or end.
   Repeat with `a😀かな` and a long composition near the right edge. Confirm once:
   the remote shell must receive only the confirmed string, exactly once.
6. While a clause is selected, rotate portrait → landscape → portrait, then
   show/hide the software keyboard and compare Standard/Compact density.
   Composition and selected clause must survive; candidate placement and text
   must agree with the new grid. Commit and check the remote result once.
7. Start a composition; from a separate trusted desktop controller switch the
   remote pane. The old marked text must disappear and a delayed confirmation
   must not type into the new pane. Tap the new terminal and type fresh text.
   Repeat while opening, replacing and closing a remote popup. In the popup,
   composition and candidates must stay within its painted rectangle.
8. Tap **Hosts** while composing. Before tapping its target field, terminal
   input must not edit the host address. Tap the target field, type/edit an
   address, and confirm nothing reaches the remote terminal. Return via Open
   terminal and check fresh typing. Host trust is still explicit.
9. Unplug the external keyboard while composing; continue with the software
   keyboard, then reconnect it. Confirm caret/candidate position, Esc, Ctrl,
   repeats and one-keypress/one-delivery again. Idle 60 seconds and type again.
10. Start composing, then disable Wi-Fi (or disconnect only the disposable peer).
    Wait for **Disconnected**. Confirm the composition: no text should arrive.
    Restore connectivity and tap **Reconnect**. Only fresh input may arrive;
    neither the old composition nor queued presses may replay. Retry an initial
    connection failure the same way. Version mismatch remains a visible error.
11. Open **Input options** and compare each pair in docs/variants.md, including
    Option dead keys, Command-C, and a middle-clause
    candidate rectangle. Record the preferred values; they reset on app restart.
12. Record each result and any failure in PR QA separately from automated tests.
    Keep all physical boxes unchecked until these observations are made.

## R1 review repairs (P2/P3 on P4)

These are owner checks; automation does not mark them complete.

1. In an interactive login shell, locally unlock the login keychain, connect
   and unlock M5, then run:
   ```sh
   cd /Users/shin1ohno/ManagedProjects/yebisu
   /Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad
   ```
   Enter a keychain password only into the local system prompt. No password
   belongs in command arguments, logs or reports.
2. With an already saved target, launch yebisu and confirm the target field
   contains that address. Open **Developer: P0 rendering check**, tap the input
   field and type `P0-input`. It must contain exactly `P0-input`, with no host
   prefix. Return through **Keys and hosts**: the saved target must remain.
   Relaunch and repeat to cover the asynchronous startup Load.
3. Use an already authorized disposable terminal (do not alter real
   authorized_keys for this review). Verify normal ASCII, CJK, combining
   accents, ZWJ emoji and Nerd Font symbols render in Standard and Compact.
   Hostile protocol cells containing LF/CR or more than 128 UTF-8 bytes are
   refused; ordinary terminal newline output creates rows and is not such a
   cell. These hostile cells and the 16 MiB cache limit are exercised by the
   host painter tests, not by typing a newline into the shell.
4. Return to Hosts and reconnect while rotating/resizing. Confirm the newly
   connected terminal has the current viewport and accepts fresh input.
   The deterministic host callback test captures A, installs B, executes A,
   and observes no resize of B; this physical check complements that test.
5. Record device/iOS version and each actual result in PR QA. Leave physical
   checks unchecked until performed. Existing P4 IME and hardware-keyboard
   checks above remain separate owner acceptance.

## R2 review repairs (P4)

1. Locally unlock the login keychain, connect/unlock M5, and run the absolute
   `just ipad` command in the R1 section from an interactive login shell.
   Keep the password in the local system prompt only.
2. In an already authorized disposable terminal, compose `かな😀変換`, select
   just the emoji clause (UTF-16 2..4), and press Backspace. Confirm `かな変換`
   remains marked, the caret is between `な` and `変`, and no text has reached
   the remote program. Continue editing, then confirm once; the remaining
   composition must arrive exactly once. Repeat with a partial replacement.
3. While composing, press plain Esc. Confirm marked text disappears and the
   remote program receives neither composition text nor Esc. Press Esc again
   without composition and confirm the remote program receives one Esc.
   **Input options** now has Option, Command and Candidate only: the former
   Clear + send choice was removed because UIKit consumes composing Esc.
4. While composing or holding Ctrl-C, change the disposable peer's focused
   pane or popup remotely. Confirm old text, presses and releases do not land
   in the new target. Start a fresh gesture and confirm new input works.
   The host regression deterministically inserts the switch between event
   generation and send; this manual sequence complements that timing test.
5. Repeat the P4 physical keyboard/IME/resize/reconnect checks above and record
   device model, iOS version and actual results in PR QA. Simulator callback
   checks do not establish physical Japanese IME or hardware-key routing.

## P5 / M2: saved hosts and reconnect (owner required)

Worker は実機署名・実機操作を行っていない。下記を実機の機種/iPadOS 版とともに PR QA に記録する。Simulator の結果は実機入力の証拠ではない。

1. Mac mini の login keychain を本人が対話的に解錠し、M5 を接続・ロック解除する。repo で `zsh -il -c '/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad'` を実行する。パスワードはログやエージェントに渡さない。
2. `Keys and hosts` で専用 sandbox SSH の target を入力し `Save connection`。別の sandbox を追加し、終了→再起動して両方が一覧に残ること、各行をタップすると入力欄が切り替わることを確認。保存自体は信頼を付与しない。新しい host は別途 fingerprint を実ホストで照合して Trust する。既存の稼働 Herdr セッションは使用しない。
3. sandbox の terminal を開き `Return: Automatic` の状態で日本語を変換中に iPad をロック。ロック解除後に新しい接続の画面が出ること、変換が消えること、旧変換の確定・保留キー・切断中の文字が sandbox に届かないことを受信ログで確認。新たなタップの後の入力だけが一度届くことを確認。
4. `Return: Automatic` をタップして `Return: Tap reconnect` に変更。ロック→解除し、接続が再開しないこと、`Reconnect` で再開することを確認。好みを docs/variants.md の二択として記録。
5. sandbox に接続して Wi-Fi を切替、または通信を一時停止。切断理由の表示を確認。復旧後に背景→前景、または Reconnect で戻ること。切断中の入力が再送されないことを受信側ログで確認。
6. sandbox 側だけで SSH host key を別鍵に交換して再起動し、背景→復帰する。鍵変更で拒否され、新鍵を自動 pin せず credentials を送らないことを sandbox ログと UI で確認。元の鍵を復元して再接続する。所有者の通常 host の鍵は変更しない。
7. Hosts に戻り `Developer: simulate save failure` をタップ。`could not save or read the connection` と injected failure が画面に出て、保存済み一覧が変わらないことを確認。これは worker の失敗応答を UI まで通す故障注入であり、実際のディスク満杯の証明ではない。実 filesystem write 失敗と旧データ保持は host 自動テストで確認する。
8. P4 の物理キーボード・IME 手順を再確認する。別 target への切替前後に旧 callback/marked text が送信されないこと。

## P6 — snapshot status board (owner)

1. Unlock the login keychain locally; never give the password to a worker. From this checkout run `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad` in an interactive login shell. Use disposable/sandbox Herdr hosts, not existing personal sessions.
2. Save two already trusted sandbox hosts and open a terminal. Verify both host headings and all spaces/agents appear in the scrolling board. No real authorized_keys changes were made by this phase.
3. On each sandbox daemon change an agent between working, blocked, done and idle. Record the delay from the daemon snapshot to the board. Repeat for the unselected host, with its rows scrolled out of view. Returning to its rows must show the latest state, without waiting for a new event.
4. Compare each textual harness mark (for example `[Claude]`) and state against that host's daemon snapshot. Unknown harness/status must remain explicit; terminal text alone must not alter a dot.
5. Tap a space, then an agent on each host. Confirm the daemon focuses the requested workspace/pane. Switch hosts while an update is arriving; the terminal must stay on the newly selected host. Compose text before switching and confirm it is discarded, never delivered to the other host.
6. Check row tap accuracy and terminal room on the board under its `HOSTS` heading (one 180 pt height since SH1-157 L3 removed the Dense / Roomy toggle). Repeat in narrow Split View and both orientations; scroll to the last host/agent and verify labels remain usable. Record device/iPadOS version and any clipping.
7. Lock/unlock with both hosts connected. With automatic return enabled, both must receive new snapshots. Disconnect one sandbox host: its heading must report disconnection while the other continues updating. Reconnect it; old queued input must not replay.

Host coverage is separate: `crates/yebisu/src/board_tests.rs` uses private in-process peers for hidden-host snapshot updates and workspace/pane endpoint requests. It does not prove physical IME, hardware keyboard or device update latency.

## R3 review repairs (P5 and P4 check)

1. Locally unlock the login keychain in the system prompt, connect/unlock M5,
   then from this checkout run:
   `zsh -il -c '/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad'`.
   Do not send the password to a worker. Use only previously authorized sandbox
   hosts; do not connect to existing personal Herdr sessions.
2. On a disposable sandbox with an incompatible daemon, open its terminal and
   immediately lock/unlock the iPad. Repeat with Return: Automatic and Return:
   Tap reconnect. The toolbar must retain `Version mismatch:` and its daemon
   version/reason after return; tapping Reconnect must not dial that host.
   Check the sandbox connection log for no extra connection. Switch to a
   compatible saved sandbox and verify it still connects. Repeat with the
   incompatible host unselected in the board during lock/unlock.
3. Enter a new sandbox target with a pre-existing authorized yebisu key, Scan,
   compare its fingerprint on the sandbox, then Trust. Return to Hosts without
   restarting: the new target must already be in the list. Authenticate it and
   confirm the full list and selected target remain correct. Restart and check
   both remain saved. Repeat the save-failure check from P5: no host may vanish.
4. In a sandbox recording terminal input, compose Japanese text and press Esc:
   the composition disappears and neither text nor semantic Esc reaches the
   peer. Press Esc again without a composition and verify exactly one Esc.
   Repeat the P4 physical IME/hardware keyboard and P5 lock/network/no-replay
   checks above. Record device/iPadOS version and actual results in PR QA.

Host tests in `crates/yebisu/src/reconnect_tests.rs` inject a version mismatch
into the inbox, check visible reason persistence and that automatic return and
manual tap do not dial. `crates/yebisu/src/terminal_input_tests.rs` covers the
composition/cancel/commit sequence. These checks do not prove physical
IME/hardware keyboard behavior.

## R4: P6 review repairs

1. Locally unlock the login keychain without sharing its password. In the yebisu checkout run `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad` from `zsh -il`. Record the device model, iPadOS version and PR head.
2. Use disposable sandbox daemons only. Start with pane p1 focused and tap p2. Immediately focus p3 from another sandbox client. After the board shows p3, type a unique token: it must reach p3 exactly once, and another board move must remain available. Repeat while composing Japanese text; the old composition must not reach p3.
3. Keep a board row visible, restart its sandbox daemon (new boot, reuse the pane ID), and tap the old row before its redraw. It must refuse the old tap; after the redraw a fresh tap must work. Repeat after disconnect/reconnect with the same daemon boot to exercise connection-generation rejection.
4. With at least two workspaces and panes, tap a workspace other than the focused one, then a different agent. Confirm each move changes the highlighted daemon focus, terminal contents and the destination receiving a unique typed token. Repeat with each host, while the other host continues updating.
5. Repeat the P6 narrow-width, harness-mark and host-switch checks above. Record the results in PR QA; Simulator output is not proof of physical keyboard or IME behavior.

No new feel-based design fork was found for R4. Existing density and input variants remain in docs/variants.md.

## P7 — tabs, panes and hardware shortcuts (owner, not yet run)

1. Unlock the login keychain locally; never enter its password in this report or a remote prompt. In the yebisu checkout run:
   ```sh
   /Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad
   ```
   Use a disposable sandbox daemon and the already approved P2 trust flow. Do not use a running personal Herdr session for these destructive close checks.
2. Connect a hardware keyboard. Press Command-T once: one new tab appears and has focus. Hold it: there must not be repeated creation. Press Command-1 and Command-2, then tap the corresponding tab strip entries; title, terminal contents and typed text must agree. Add nine tabs and check Command-1 through Command-9 by position, including after closing an earlier tab.
3. Press Command-D and Command-Shift-D: split right and down respectively. Use Command-Option-arrow keys and Command-Option-[ / ] to focus panes. Type a unique label into each. Command-Shift-Enter toggles zoom. Command-W / Command-Shift-W close only the intended sandbox pane/tab.
4. Command-B hides/shows the board. Command-Shift-P opens/closes the action palette. Use its actions by touch; unavailable actions are grey. Escape closes it. Ordinary text or IME commits while it is open must never enter a terminal. P12 will add native menus and the Command-hold list; their absence here is expected.
5. In **Input options**, compare both P7 shortcut-priority variants described in `docs/variants.md`. With Command-as-Control plus Terminal priority, verify Command-B reaches your actual configured prefix and Command-D reaches the shell. With App priority, verify the app operations. In both modes, plain Control-B and your actual daemon prefix must reach the terminal exactly once; test your editor's own chords too.
6. Start Japanese composition, press shortcuts, cancel/commit, then change tab/pane. Confirm no leftover marked text or duplicated commit reaches the new target. Open a daemon popup and check its keys stay with the popup. Unplug/replug the hardware keyboard and repeat Command-T/B/Shift-P.
7. Against a deliberately slow sandbox peer, create a tab or split, immediately resize/rotate and type, and attempt another focus change before the reply. No input may leak to the old/new pane; after the reply, geometry updates and a fresh gesture enables typing. Disconnect or switch host during the request and confirm no stale reply changes the selected host.
8. Rotate with many tabs, toggle the board and palette, and check horizontal tab scrolling at narrow width. Record device/iPadOS version, keyboard model, prefix, preferred variant and each result separately from Simulator evidence.

Simulator evidence uses the private in-process peer only. The Simulator gate creates a tab, splits it, focuses the original tab, opens the palette, and verifies API receipts plus coherent display/input destinations. It cannot establish hardware-keyboard routing or real IME behavior.

## R5 — delayed move projection and delayed reader stop (owner)

1. Locally unlock the login keychain using the system prompt, connect/unlock M5,
   and run this command from the yebisu checkout. Never give the password to a worker:
   ```sh
   zsh -il -c '/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad'
   ```
   Record the PR head, device/iPadOS and hardware keyboard model. Use disposable,
   already authorized sandbox peers only; do not use personal Herdr sessions.
2. On a controlled sandbox peer, keep p1/revision 7 coherent. Tap p2 and let only
   its correlated success response arrive. Hold the new snapshot/surface, type a
   unique token, then deliver p2/revision 8 snapshot followed by its surface.
   Inspect the sandbox's received messages: the early token must not reach p1
   or be replayed. A fresh token must reach p2 exactly once after its display
   appears. Repeat with the surface arriving before its snapshot.
3. Repeat with p2 snapshot, success response, then p3 snapshot/surface all
   arriving before the next UI update. Typing must resume at p3, and another
   board move must work. Tap the already focused pane: its matching no-op ack
   must release input. Reject a move with an API error: show the error and allow
   a fresh gesture on the still focused pane. Repeat with Japanese composition;
   cancelled marked text must never reach another pane.
4. Keep Return: Automatic enabled. On the controlled sandbox, hold a version
   mismatch in the old connection's event stream; background then foreground
   the app, and release the mismatch only after foreground return starts.
   Check that the exact mismatch reason remains visible and the sandbox's
   connection counter has not increased. Repeat with this host hidden while
   another compatible host is selected. Reconnect must also refuse the stopped
   host; the compatible host must remain usable.
5. Repeat ordinary lock/unlock without mismatch: after the old reader finishes,
   automatic reconnect must recover. Check Tap reconnect as well. Repeat the
   existing P4/P5/P6 physical keyboard, IME, host-switch and no-replay checks.
   Record actual results in PR QA. Revert a device regression that cannot be
   repaired within one business day.

`crates/yebisu/src/review_r5_tests.rs` holds a reader that emits its mismatch
after the Automatic return attempt and checks that no dial follows, and
`crates/yebisu/src/board_tests.rs` checks focus/surface/input destinations and
private peer API receipts. The precise response/single-poll/key/late-projection
order is covered by the same host regression with a gated private wire peer.
None proves physical keyboard or Japanese IME.

## R6 — P7 UIKit symbol shortcuts and consumed Escape (owner)

1. Unlock the login keychain locally in the system prompt; never share its password.
   Connect/unlock M5, open an interactive login shell in the yebisu checkout and run:
   ```sh
   zsh -il -c 'cd /Users/shin1ohno/ManagedProjects/yebisu && /Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad'
   ```
   Record PR head, device/iPadOS version and hardware keyboard model/layout.
   Use an already authorized disposable sandbox only; do not use personal sessions
   or change real authorized_keys for this check.
2. Use a US hardware layout and App priority. Create three tabs with distinct
   names/content. Press Command-Shift-] and Command-Shift-[ once each: focus must
   move to the next/previous tab, wrap at the end and send one tab.focus per press.
   Hold each for at least two seconds: no additional action or terminal input may
   occur until release. Release and press again: exactly one new action must work.
3. Check Command-Shift-D (split down), Command-Shift-Enter (zoom),
   Command-Shift-P (palette), Command-Shift-W (close sandbox tab), and
   Command-Option-[ / ] (pane focus). Extra Control must not invoke app actions.
   Repeat the P7 prefix, Terminal priority/Command-as-Control, popup and composing
   Japanese isolation checks above. Those policies must retain their behavior.
4. In a sandbox recording semantic terminal input (test report-all both off/on),
   open the palette and hold Escape for at least two seconds. It must close once;
   the peer must receive no Escape press, repeats or release. Release Escape,
   then press/release it with the palette closed: the ordinary Escape must reach
   the terminal once, plus its release only when report-all is enabled. Repeat
   after Command-Shift-P and after opening the palette by touch.
5. Record each result in PR QA. The Simulator R6 controls inject the exact
   UIKit-shaped GPUI events and verify private-peer receipts; they do not prove
   physical key delivery or real IME behavior.

### R6 follow-up — lost release on Hosts

After the R6 Escape-hold check, open the palette, press and hold Escape, tap
Hosts while still holding it, then release on the setup screen. Return to the
same sandbox terminal. A fresh Escape must reach the terminal immediately;
its release is sent only in report-all mode. Repeat in both report-all modes,
then repeat the ordinary palette press/held-repeat/release no-wire sequence.
Record this result and device/keyboard details in PR #14 QA.

## SH1-146 / SH1-147 maintenance acceptance

herdr-uikit is pinned to main merge commit
`b2fa7811fa9fad9592f47b06d851fc0c33facb16`. Normal startup now enables a
bounded yebisu diagnostics file writer. Its single container-relative path
is in `crates/yebisu/src/log-location.txt`; Rust and device.sh read that file.
No existing old-app data is moved. See `docs/logging.md` for the privacy and
retention contract.

1. In the Mac mini's local terminal, unlock the login keychain yourself using
   `security unlock-keychain ~/Library/Keychains/login.keychain-db`. Never
   share the password. Connect and unlock the paired M5.
2. In an interactive login shell in this checkout, run
   `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad`.
   Record PR head, device model, iPadOS version and launch PID. Verify the
   summary says `state: running` and prints the copied local log path
   `target/ios-device/yebisu/yebisu.jsonl`.
3. Open that local JSONL file. Verify this launch's PID and a `startup` and
   `window_opened` event, with timestamps after this launch. Background and
   foreground the app, then connect and disconnect a disposable sandbox host;
   rerun log collection and verify corresponding state event codes. Arbitrary
   host errors, terminal output and typed/IME/clipboard content must not be
   present. Do not use live personal secrets for this check.
4. If startup could not yet produce the file, collection retries at most six
   times, with a 5-second timeout per copy and 1-second intervals. Verify the
   plain `log file does not exist yet` message and that the separate launched /
   running state is preserved. Other transfer errors are reported separately.
   Deterministic missing/delayed/transfer-error tests run without a device.
5. Record the actual physical results in PR QA. Simulator container/file and
   privacy tests do not prove device signing or hardware/IME behavior.

## P8 / M5 selection and clipboard (owner, physical M5)

Use an already authorized sandbox daemon; never an existing working Herdr session.
Unlock the login keychain locally, connect/unlock M5, then run the provided absolute
just binary with `ipad` in this repository. Record device/iPadOS and this PR head.

1. Print `日本語 ABC` in the sandbox. Tap **Select**, then drag with the trackpad
   across the text. Confirm highlighted cells match the drag, press **Copy**, and
   paste into Notes. Confirm CJK characters appear once and no terminal input ran.
2. Repeat with a finger. Compare **Start: Select / double tap** with **Start: Drag**.
   Turn **Copy: On selection** on/off and compare Notes' pasteboard result after
   releasing the drag. Choose the preferred feel without rebuilding.
3. End selection, focus the terminal and copy `P8-text-かな` in Notes. Use the native
   **Paste** edit menu, then Command-V; each action must paste exactly once. Confirm
   multiline text is sent as semantic paste, not individual key presses.
4. Copy an image in Photos/Files. Use **Paste image**. For an item offering both
   text and image, ordinary **Paste** prefers text and **Paste image** chooses image.
   A copied file comes before both (see "Copied files, TIFF and HEIC").
5. Copy a large PNG (encoded size above 16 MiB, below 128 MiB, dimensions below
   64 Mi pixels). Paste image; confirm the sandbox receives an image, UI stays
   responsive and subsequent typing follows the paste. Confirm transfer payload
   fits the protocol's 16 MiB cap after resizing. Copy malformed/unsupported data
   and confirm refusal without sending any path or opening a local file.
6. During image preparation switch hosts, panes, open Hosts or background the app.
   Confirm neither old paste nor held typing reaches the new target. Reconnect and
   paste fresh text successfully. A second paste during preparation must report busy.
7. Start IME composition, enter selection and copy; confirm no uncommitted text
   reaches the daemon. Print replacement output over a selection and confirm the
   selection clears. Display a Kitty image from the sandbox and check it renders.

Simulator receipt checks are separate from trackpad, touch, native menu and physical
large-image acceptance. No physical checks above have been marked complete.

### P8 review repairs: shortcut precedence and outside release

1. With a hardware keyboard, try all four combinations of **Command: Ctrl / Local**
   and **Shortcuts: Terminal priority / App priority**. With Ctrl and Terminal
   priority together, Command-C/V must reach the sandbox as Ctrl-C/V without
   reading or changing the clipboard. In the other combinations, Command-C copies
   the selection and Command-V pastes once; neither sends terminal key events.
2. Enable **Copy: On selection**, begin a trackpad selection and release outside
   the terminal. Paste into Notes and confirm the selected text was copied once.
   Move back over the terminal without pressing a button: selection must not grow.
   Repeat with automatic copy disabled: release still ends the drag, without copy.

### P8 second review: selection exit and SDK limitations

1. Show the software keyboard, start an IME composition, then enter Select mode.
   A commit delivered while selection is active must not reach the sandbox.
2. Press the app's **Paste** button without tapping the terminal again. Type plain
   text, then compose and commit Japanese text. Verify paste, plain text and IME
   commit arrive in that order. Repeat by turning **Select** off and typing.
3. In each combination of **Command: Ctrl / Local** and **Shortcuts: App / Terminal
   priority**, use native Paste and Copy. Paste must send clipboard text once;
   Copy must copy the selection. Neither may send Ctrl-V/C. Native Cut copies the
   selection; native Select All in an edit menu, and Command-A with Command: Local, take the
   terminal with its history. Physical Command-C/V still follow
   the precedence rules above.
4. An explicit Paste or Select-off ends the old composition. Any commit UIKit
   delivers afterward is accepted as new input, including a late prior commit.
   The SDK sends insertText and IME commits through the same
   `replace_text_in_range(None, text)` without composition identity. Confirm that
   commits during selection are rejected and commits after this boundary arrive.

### P8 extra-modifier regression

In each Command: Local / Ctrl × Shortcuts: App / Terminal priority combination,
check plain Command-C/V and Command-Shift-V, then add Option, Control and Function.
Only the exact clipboard chords may access the clipboard. With Command: Ctrl,
Option-Command-C/V must reach the sandbox as Ctrl-Alt-C/V, without copying or
pasting. Command-Shift-C is also an unmatched chord. With Command: Local, unmatched
Command chords remain platform-local. Native Copy/Paste must retain their separate
behavior. Record keyboard layout and the modifiers iPadOS actually delivers.

## P9 / M6 — Herdr 2 terminals

Worker validation uses a private socketpair core wire peer. It does not establish
physical keyboard/IME behavior or contact any running owner service. The current
UIKit pin is `b2fa7811fa9fad9592f47b06d851fc0c33facb16` (merged PR #7).

1. Unlock the login keychain locally, connect/unlock M5, then run from the yebisu
   checkout in an interactive login shell:
   `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad`.
   Never send the password to an agent. Record device model and iPadOS version.
2. Use an explicitly authorized disposable host with `herdr-core serve` running
   and the `hc connect` bridge available in its SSH command environment. Select
   its saved SSH target, verify its fingerprint through the existing Trust flow,
   and tap **Open Herdr 2**. Confirm the remote shell and host identity.
3. Type ASCII and Japanese through the software keyboard. Compose multiple
   clauses, move the selected clause, delete part of an emoji clause, commit once,
   and cancel composition with Escape. Confirm no uncommitted text reaches the
   shell. Rotate with a clause open: candidate position must track painted text.
4. Attach a hardware keyboard. Under **Input options**, exercise all combinations
   of Option Native/Alt, Command Local/Ctrl, Candidate Clause/Caret and Shortcuts
   App/Terminal priority. Check arrows, Escape, Control-G, Command-G, Option-X,
   repeats and release; confirm one delivery. Paste plain text using Command-V
   and the native Paste action; Command: Ctrl with Terminal priority must deliver
   Control-V instead of reading the clipboard. Herdr 2 supports text paste;
   image paste uses terminal.put in Herdr 2 (2 MiB PNG after downscale). Repeat with a program requesting
   kitty key reports and after unplug/replug. Candidate options are visual only.
5. Tap **Split pane** (formerly Split (2 panes)). Both remote terminals must remain visible. Tap
   **Pane 1** and **Pane 2**, type distinct markers, and confirm routing only to
   the selected pane. Toggle split direction to compare stacked and side-by-side
   layouts without rebuilding. Rotation must resize both programs.
6. Tap **Detach**. The remote programs must keep running. Tap **Reconnect** and
   confirm both saved terminal IDs, active pane and split direction are restored.
   Relaunch the app and open the same saved host; verify the same workspace.
7. During a slow connection to host A, return to **Hosts**, select disposable host
   B and tap **Open Herdr 2**. Complete/fail A's connection afterwards. B's text,
   status and input destination must remain B. Repeat A → B → A and detach while
   connecting; there must be no input replay or unexpected remote terminal spawn.
8. Background/lock then return. Compare the existing Automatic and Tap reconnect
   policies; verify fresh input after reattach and no replay of queued IME text.
   Also reopen a Herdr 1 host using its normal Connect control to check regression.

Record results and preferred split direction in PR QA. The two-pane P9 limit is
gone (N panes, `docs/panes.md` and the "N panes" section below). Splits use
client layout; remote terminals outlive detach.

### P9 review regression checks

1. In Herdr 2 with App shortcut priority, press Command-Shift-P. No hidden
   palette may open; immediately type text and use native Paste. Both must reach
   the selected pane. Also open Herdr 2 after leaving a Herdr 1 palette open.
2. On a disposable Herdr 1 host, delay a tab-create response. Return to Hosts
   and open Herdr 2 on the same host before that response arrives. After the
   first frame, type a marker and rotate: input and terminal resize must work.
3. Split two core panes and run `exit` in Pane 1. Its last output and the
   `ended: 1` status must remain visible. Select Pane 2, type a marker and rotate:
   the second program must receive input and redraw without Reconnect.

4. On a disposable host with an incompatible Herdr 1 daemon but a compatible
   core, open Herdr 2 after the Herdr 1 mismatch. Background and return with
   Automatic enabled; verify reconnection and fresh text input. Repeat while
   delaying the old Herdr 1 mismatch until after opening core. The old mismatch
   must not disable core Reconnect or background return.

## P10 — settings foundation

1. Locally unlock the login keychain, connect/unlock M5, then run
   `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad`
   from the yebisu checkout. No password is handled by the worker.
2. Confirm the Hosts/terminal/board look unchanged; P10 adds no settings sheet.
3. On an already-authorized disposable host, change the existing terminal density,
   shortcut precedence and board visibility. Immediately press Home, wait five
   seconds, reopen yebisu, then terminate/relaunch it. Confirm all three choices
   persist. Repeat with screen lock immediately after a change.
4. Confirm input/IME and Herdr 1/2 reconnect still work after return; record
   device/iPadOS, the three restored values and any visible settings error in PR QA.
5. P11 will expose the settings editor and key-regeneration confirmation. P10
   never regenerates a key. Simulator lifecycle/file evidence does not establish
   physical lock/suspension, IME or hardware keyboard behavior.

## SH1-150 — Herdr 1 CJK selection and copy

1. Locally unlock the login keychain and connect/unlock M5. In an interactive
   login shell, run the following command (the worker never handles a password):

   ```sh
   (cd /Users/shin1ohno/ManagedProjects/yebisu && /Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad)
   ```

2. Connect yebisu to an already-authorized disposable Herdr 1 terminal. Print
   `printf '\u65e5\u672c\u8a9e ABC\n'` in that terminal. Expected visible text:
   `日本語 ABC` (one real space before ABC).
3. Enable Select. Start the selection on the right half of 日 and drag through C.
   The highlight must cover the whole 日, 本 and 語. Tap Copy, paste into Notes
   or a disposable text field, and verify exactly `日本語 ABC` without an added
   space after any CJK character. Repeat in the reverse drag direction.
4. Start on 日 and stop on the right half of 本. Highlight and pasted text must
   include both whole characters: exactly `日本`. Select only the right half of
   本 and verify exactly `本`. Repeat with the trackpad and touch.
5. Redraw the terminal and then change part of the row to exercise full frames
   and retained patch rows. Repeat steps 3–4. Verify a real space after 語 stays.
6. On a Herdr 2 terminal, repeat the same copy check to confirm the existing
   skip-marker path. Record device/iPadOS, Herdr version, touch/trackpad results
   and pasted text in PR QA. Simulator evidence covers the production adapter
   and pasteboard; these physical feel checks remain owner acceptance.

Soft-wrap leading spacers, trimming trailing spaces on full-row selection and
wide-separator painter checks are separate follow-ups, not SH1-150 acceptance.

## SH1-151 selection defaults and persistence

The owner chose the common iPad interaction on the device on 2026-11-11:
Start: Drag and Copy: Manual. Simulator evidence does not prove touch/trackpad feel.

1. Locally unlock the login keychain, connect and unlock M5, then run from yebisu:
   `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad`.
2. On a fresh install with no existing settings file, open an authorized disposable
   terminal. Verify the strip says Start: Drag and Copy: Manual. Drag with a finger
   and a trackpad; verify selection starts and the clipboard changes only after Copy.
3. Tap Start: Drag to switch to Start: Select / double tap; tap Copy: Manual to
   switch to Copy: On selection. Verify both labels and the corresponding behavior.
4. Immediately background/lock, return, terminate and relaunch yebisu, reopen the
   terminal and verify both changed labels and behaviors persist.
5. Change each button separately and relaunch after each change; verify the other
   choice, density, shortcut priority and board visibility stay unchanged.
6. Restore Start: Drag and Copy: Manual. Record device/iPadOS and results in PR QA.

## SH1-153 — native Edit menu enabling

Physical-only checks are **unverified**. After locally unlocking the signing
keychain, run `just ipad` and record device/iPadOS/build revision. Connect to an
already authorized disposable Herdr 1 session; no new credential or host setup
is part of this check.

1. With software keyboard shown and terminal focused, open the menu bar Edit
   menu: Paste enabled, Copy disabled without selection. Select `日本語` and
   confirm Copy enabled, Copy puts exactly that text on the clipboard.
2. Attach the hardware keyboard, dismiss software input, reopen Edit and repeat.
   Capture a screenshot of enabled Paste/Copy in both modes. Menu Paste must
   produce one paste and no Command/Ctrl key bytes even with Command→Control and
   terminal shortcut priority enabled. Command-V retains its prior physical path.
3. Clear selection while the menu is open: Copy must no-op, never copy stale cells.
   Open the command palette, switch target, disconnect, or background before
   choosing Paste: no old-destination input, no replay on return. Refocus the
   terminal and confirm fresh Paste works.
4. Cut retains D3 copy-only semantics; Select All, offered only while an edit menu is open,
   takes the terminal with its history (parity #871).
   Setup fields retain the SDK default policy. Long-press UI itself (SH1-152)
   remains outside this task; it can reuse the standard selectors and policy.
5. On a quiet terminal, begin a large image paste, then select cells before
   preparation finishes. Once the cancelled worker exits, reopen Edit without
   typing or receiving terminal output: Paste must be enabled again. The old
   payload and any input held behind it must not arrive, even after refocusing.

Simulator gate after a controller build lease: `just check`, `just lint-ios`,
`just test`, `just guarded python3 scripts/ios/sh1-153-check.py`, and the existing
`just guarded python3 scripts/ios/p8-native-check.py`. The SH1-153 harness tests
text/drawing responders, no-selection and unfocused refusal, and selection loss
between validation and execution. Its case screenshots alone do not prove the
menu bar was visible. Capture an actual Edit menu screenshot separately, attempt
Simulator hardware-keyboard connection, and record any unavailable menu/keyboard
facility explicitly rather than substituting the harness for that visual gate.
Observed Simulator hardware-connection limitation (2026-11-12 UTC): on
`mini.home.local`, the selected Xcode 27.2 (27B52) at
`/Applications/Xcode-27.2.0.app/Contents/Developer` has no `Applications`
directory. A bounded search of `/Applications`, `/System/Applications`, and
`~/Applications` found no `Simulator.app`. An actual GUI launch request,
`open -b com.apple.iphonesimulator --args -CurrentDeviceUDID
C2348F15-A037-4111-8712-5926A51CFE7F`, exited 1 with
`LSCopyApplicationURLsForBundleIdentifier() failed` for that bundle identifier.
The iPad Pro 13-inch (M5), iOS 26.5 CoreSimulator device was Booted, so headless
native tests remain available. The Simulator GUI and its Connect Hardware
Keyboard menu could not be reached through this installed environment; its
connection state and connected hardware-key delivery are **unverified**. This
is not a claim that Simulator generally lacks hardware-keyboard simulation.
No software was installed and no permission/trust dialog was answered.

Owner follow-up: on a Mac with the Simulator GUI available, open that iPad
Simulator, choose I/O > Keyboard > Connect Hardware Keyboard, and capture the
menu checkmark (record the actual menu path if it differs). Run the same source
revision, focus the terminal, select `日本語`, then show the actual Edit menu and
capture enabled Copy/Paste. Choose Paste once and inspect the disposable peer
for one Paste and no Key; repeat with software input shown. Keep the screenshot,
revision, connection state and peer receipt together. The existing KeyOnly
responder checks and screenshots do not establish hardware connection. Physical
keyboard/IME behavior still requires the separate device sequence above.

The harness turns off the periodic smoke redraw after entering its first case.
`cancelled_paste_completion_notifies_with_quiet_peer` separately gates the real
paste worker, cancels it, drains notifications, and checks completion invalidation
with smoke mode off and a silent private peer. Its wire barrier rejects replay of
both the cancelled payload and held input. Removing the completion notification
must fail the invalidation assertion; restoring it must pass.

## SH1-155: keep the connection while inactive

Owner choice: 2026-11-11, SH1-155 option 1. Simulator checks do not prove physical suspension behavior.

1. Unlock the login keychain locally, connect/unlock M5, then run `/Users/shin1ohno/ManagedProjects/cos-ad147c708b1e42fb-1/tools/just ipad` in `~/ManagedProjects/yebisu` from an interactive login shell. Never send the password to the worker.
2. Connect to an authorized disposable Herdr 1 host with Return: Automatic. Copy an image, tap Paste image, and record the staged path. On the host, record UTC time and the file birth/mtime (Linux: `date -u; stat --format='%n birth=%w modified=%y' -- /the/staged/path`). Start a timestamped existence monitor: `while test -e /the/staged/path; do date -u +%FT%TZ; sleep 0.2; done; date -u +deleted-observed=%FT%TZ`. Keep its output.
3. Open the app switcher or move Stage Manager focus to another visible window, wait at least 5 seconds, return and send the pasted path. Confirm the host still has that exact file, record its original creation time and the return/send times. Confirm input and painting continue without a reconnect. Distinguish inactive-only from true Background in the lifecycle log: a full-screen app switch can background yebisu and is not covered by this retention guarantee. Repeat with Control Center and a system sheet.
4. Enter the Home screen (true Background). Confirm the connection closes and record the staged file's deletion observation time (including the monitor's 0.2-second resolution), as in the pro-dev monitor on 2026-11-11. Return and confirm Automatic reconnects and fresh input works; do not expect the old staged file to survive Background.
5. Repeat inactive-only and true-background transitions with Return: Tap reconnect: inactive keeps the connection; after Background, tap Reconnect to resume.
6. Repeat both policies with Herdr 2, confirming same-session input and paint after inactive-only, disconnect on Background, and automatic/manual recovery respectively (include Herdr 2 image paste through terminal.put). Include a hidden host where available.
7. Lock/unlock and switch networks. If iPadOS suspends or the transport dies while inactive, confirm the status reports the observed disconnect and Reconnect restores input/paint; no keep-alive or background grace period is promised. Record device/iPadOS, policy, phase log, connection identity, host file creation/deletion timestamps and outcomes in PR QA.

## P13 terminal search (owner acceptance pending)

Worker source/Simulator gates do not establish physical IME or keyboard input.
After the owner locally unlocks the keychain and runs the existing `just ipad`,
record device/iPadOS, host protocol/version and advertised `pane.copy_search`.
On an authorized capable host, search ASCII and Japanese, move to previous/next
matches, and compare peer requests with the highlighted/scrolled pane. While
composing Japanese, press Escape: the composition cancels, the field stays open,
and neither query bytes nor Escape reach terminal input. Then close search and
enter one fresh terminal key: only the current pane receives it once. Repeat
with native paste, rotation and the hardware keyboard. Change host/pane and
disconnect during an in-flight search; delayed replies must not revive the bar
or paint another pane. A host without the advertised method must explain the
missing capability without offering an actionable search command.

The leased Simulator gate is `just guarded python3 scripts/ios/p13-check.py
<new-evidence-directory> --run --expected-head <exact-head>`. It generates an
isolated XCTest project under the evidence directory and records actual
receiver, coherent paint, native UIKit paste/cut selectors and focus evidence.
Its offline validator fixtures prove the validator only. Physical results and
P11/P12 integration remain separate acceptance obligations.

### P13 D1-D4 correction acceptance

Hold the Escape that closes search through repeat and release in both daemon
keyboard-report modes. No part of that press may enter terminal input; a fresh
next press must reach only the current target. Delete a partial native selection
inside a marked Japanese/emoji clause, then replace another partial span: the
remaining marked span stays uncommitted and Escape cancels it without closing
search. Repeat with a nonzero mark offset and inspect candidate bounds.

The leased mutation batch is `just guarded python3 scripts/ios/p13-mutate.py
<new-evidence-directory> --expected-head <exact-head>`. It removes D1-D4 fixes
one at a time, requires each named runtime assertion to fail, restores bytes,
and requires the same targeted test to pass. Compile failures do not qualify
as runtime negative controls. Both host tests and iOS Simulator graph must
compile before acceptance. Delayed wrong-boot socket replies with colliding
connection IDs and an offscreen source-text match/scroll must also be observed.

For D4, start with `pre:変😀中:post`, marked UTF-16 range `4..8` and selected
range `5..7`. Both native Cut and Command-X must copy only `😀`, leave
`pre:変中:post` with marked range `4..6`, and allow the next Escape to cancel
the remaining mark while keeping search open and terminal input silent.
An ordinary IME commit with no explicit replacement range must still replace
the entire marked clause. The Simulator observes the real UIKit `cut:` selector;
host tests exercise its production callback and the hardware key branch.
## P11 settings owner acceptance

After the exact-head native runner and independent source review, locally unlock
and install through the existing `just ipad` workflow. On each supported window
size, open Settings from Hosts and the terminal, scroll every page, edit font
family/size, density, shortcut priority, board visibility and selection toggles;
background/lock/relaunch immediately and compare restored consumers. Check
native VoiceOver/FKA, keyboard Escape/focus return, floating keyboard and no
terminal input while the sheet or confirmation is open. Simulator is not this proof.

Compare both installed apps' signed entitlement groups. Record the old exact
public blob before intentionally replacing the yebisu key. Cancel once, then
confirm once, wait for worker termination, reopen the Hosts and keys page (it
reads/initializes the current key when it opens, as Add host does; Read is the
retry), and install that exact new blob on an authorized disposable host. Confirm a
fresh connection, back up and remove only the recorded old blob, confirm another
fresh connection, and verify other app/device keys still work. No worker may
perform these trust/keychain mutations. Record device/iPadOS, head and receipts.

## SH1-156 — hardware keyboard after composition discard

See [sh1-156-device-check.md](sh1-156-device-check.md).

## SH1-154 — Herdr 2 image paste (device QA pending)

These checks require a physical iPad; Simulator callbacks do not prove touch,
trackpad, hardware keyboard, native-menu, suspension, or network behavior.

- [ ] Paste PNG/JPEG/screenshots copied from Photos and Files with touch Paste,
  Paste image, trackpad, image-only Command-V, Command-Shift-V, and native Paste.
  Observe one path per gesture. Command-as-Control with Terminal priority must
  send Control-V without reading the clipboard or uploading an image.
- [ ] Inspect the returned path on the receiving host: stat state/files/terminal
  directories and file ownership/modes; file/identify (or sips) confirms PNG,
  dimensions and the receipt's byte count. In a fresh empty terminal, two images
  produce paste.png and paste-2.png without replacing the first. Have Claude Code
  read the actual returned path.
- [ ] Paste a 2732x2048 PNG and verify at most 2 MiB after downscale. Measure
  gesture-to-path latency and drawing stalls separately on LAN and LTE.
- [ ] Cancel during preparation/upload by changing terminal, split or host,
  beginning selection, or toggling Select. Confirm no stale path. Exact enqueue
  and partial-write boundaries are deterministic host tests, not manual claims.
- [ ] On a disposable host with spaces in XDG_STATE_HOME, pass the escaped path
  directly to zsh ls -l and Claude Code and verify both read the file.
- [ ] Inactive (Stage Manager/App Switcher) permits completion. Background closes
  the connection; Active creates no late input. Files remain after Background.
- [ ] On a disposable host, verify hc rm deletes the terminal's files. Separately
  start core with HC_RETAIN_MS=60000; record terminal parent and remove any live
  parent dependency, then exit the terminal. Record that both record and files
  remain before 60 seconds. After 60 seconds invoke hc ls to trigger pruning;
  verify hc ls --all lacks the record and its files directory is absent.
- [ ] Where available, paste to a machine/t7 terminal and verify storage on that
  machine. Record unavailable environments as unverified.

The app does not chmod or delete uploads. It uses the existing core connection,
keeps text priority, and preserves Herdr 1's 16 MiB image limit.

## Compose (owner, physical iPad)

The host tests send real touches and check what a private peer receives, on Herdr 1 and Herdr 2. They cannot show
UIKit, a Japanese IME, the photo library or a microphone. Use a disposable terminal; `cat -v` shows what arrives.

- [ ] **Japanese, software keyboard.** Tap Compose in the status bar. With the kana and the romaji keyboard type
  `にほんごのながいぶん` over three rows and convert it. The candidates stay next to the underlined text on every row,
  and nothing appears in the terminal behind the sheet.
- [ ] **Japanese, hardware keyboard.** The same with Control-Space to switch. Return confirms the candidate and adds no
  line; the next Return adds one line. Tap Send while text is still underlined: it arrives once.
- [ ] **Spelling.** Type `teh cat`: iPadOS corrects it and starts sentences with a capital. In the terminal it does
  neither.
- [ ] **One paste.** In `cat -v` send two lines with Return on: one paste, then one new line. In Claude Code and in
  Codex the message is submitted, not left in the input. Also send `2` while Claude Code asks for a permission.
- [ ] **Keyboard.** Command-E opens and closes the sheet. Command-Return sends. Shift-Return and Return make one line.
  Option with the arrows moves by word.
- [ ] **Held keys and quick taps.** While an agent works, close the sheet with Escape and keep the key down for two
  seconds: the agent goes on. Send with Command-Return and hold Return: one message, one Return. Tap Send twice,
  fast: one message, and no key of the status line is pressed. Tap Discard twice, fast: the text is still there.
- [ ] **On its way.** Send two camera photos, then tap the terminal, type a word and open Settings before they are up:
  the message still arrives, and the word after it. Send one more and turn on flight mode at once: the text is a draft.
- [ ] **Little room.** iPad on its side, software keyboard up, half of Split View, a long text and a photo: Close,
  Discard, Send and the other buttons are all on the screen, and the caret too.
- [ ] **Photo.** Tap Photo, type in the picker's own search field, choose a portrait photo from the camera and a HEIC
  photo, and send. On the host both files are upright, and the agent reads both paths. Repeat on Herdr 1 and Herdr 2.
  Swipe the picker down: nothing is added and the keyboard comes back.
- [ ] **Screenshot.** Tap Screenshot: only screenshots show, and one tap chooses. Then copy a screenshot and tap Paste.
- [ ] **Dictation.** Tap Dictate and allow both questions. Speak Japanese, wait two seconds, speak again: the first
  words stay. Edit a word by keyboard: the microphone stops (the orange dot goes). A notification sound still plays
  after dictation. Repeat after refusing in Settings: the sheet says what to allow.
- [ ] **Dictation language.** With English first in the iPad's languages and a Japanese and an English keyboard: change
  to the Japanese keyboard, tap Dictate and speak Japanese. Japanese is written, and `Japanese (Japan)` is beside Stop.
  Tap it: `English (United States)`, and English is heard; the words before stay. Repeat with the English keyboard, with
  the emoji keyboard up (the iPad's first language), and with only a hardware keyboard, after Control-Space.
- [ ] **Keyboard dictation.** The microphone key of the software keyboard writes into the sheet, too.
- [ ] **Quote (#1110, #691).** Copy a word in Notes. Drag over two lines of an agent's answer with a finger, then with
  the trackpad, and tap Quote: the sheet opens with the keyboard up and the caret below the quote, and Japanese typed
  there goes on under it. Close it, quote another line: it follows. Paste in Notes still gives the word. In the
  narrowest window Quote is in the … menu and Cancel is on the bar. Tap Quote twice fast: the sheet stays open with one
  quote. With the largest interface text, in a window half as wide as the iPad, Cancel is still on the bar.
- [ ] **Undo.** With a hardware keyboard write `fix it`, compose and confirm `漢字`, and press Command-Z three times:
  the converted word goes in one step, then `it`, then the rest; Shift-Command-Z brings them back. Press Command-Z while
  a word is still underlined: what iPadOS does then must not touch the text before it. Send, open the sheet again and
  press Command-Z: the sent message does not come back.
- [ ] **Away.** With text and a photo in the sheet, switch to another app for a minute and come back: both are there,
  and the message goes to the same pane.

## Pane map and watched tabs (owner, physical iPad; pending)

A Herdr 2 host with the herdr-app document open on the computer, a tab with three panes, one of them a working agent.
Watch the computer's window during every step: nothing there may change its size unless the row says so.

| # | Do | Expect |
|---|---|---|
| PM1 | Tap the current tab's small map; then close it and press Shift-Command-M | The map opens with every pane at its place and live text; Escape, Done and a tap beside it close it, and typing goes to the same terminal as before |
| PM2 | In the map tap another tab, then a pane of it | Its panes are live too; the tap goes to that tab and that pane |
| PM3 | Double-tap the tab's map | The tab's name can be edited; no map stays open |
| PM4 | Open the map, go to the Home Screen for a minute, come back; then open Settings over it | The text is live again within a second; Settings closes the map |
| PM5 | The map in portrait, in a third of Split View and in the narrowest Stage Manager window | Every pane can be tapped, names are cut and never overlap |
| PM6 | Tap a helper that is in no tab | A peek with Open as tab; nothing opens on the computer before that button |
| PM7 | On a Herdr 1 host open the map of a tab that was never on the iPad | It says how many panes the tab has; after the tab was open once, its layout |
| WT1 | Open a tab that the computer shows, and only look, scroll and tap in a program that reads the mouse | It is drawn whole at the computer's size, with `Computer's size, … × …` and Fit to iPad at the bottom right; the program gets the tap |
| WT2 | Tap Fit to iPad; open another such tab and type one letter, once with the software and once with a hardware keyboard | The tab takes the iPad's size, the letter arrives once and the button goes |
| WT3 | Then resize the official app's window on the computer | The tab has the computer's size again on both screens, and the button is back |
| WT4 | … menu, Always fit to iPad; open a third tab, then lock the iPad for a minute | It has the iPad's size at once, and again after the return; without the setting it keeps the computer's |

## Latches and the key editor (owner, physical iPad; pending)

`cat -v` in the terminal shows what arrives. Latches are ctrl, alt, shift and ⌘ of the key bar.

| # | Do | Expect |
|---|---|---|
| KE1 | Tap ctrl, then a on the software keyboard; tap ctrl twice, then a | `^A` once and the key is no longer lit; then a plain `a` |
| KE2 | Settings › Key bar, add shift; tap shift and Tab, then alt and Delete; in Claude Code on Herdr 2 tap shift and Return, then Return | `^[[Z` and `^[^?`, once each; in Claude Code a new line, then the message is sent |
| KE3 | Tap ctrl, compose `かな` with the Japanese keyboard and confirm it | The word arrives as it is; no letter of it becomes a control key |
| KE4 | Tap ctrl, go to another pane or another tab, and type a | A plain `a`; the key is not lit |
| KE5 | Move ctrl into ⋯, tap it there, look at ⋯, type a | ⋯ is lit while the latch waits; `^A` arrives |
| KE6 | Narrowest window, no keyboard, a tap in the sidebar first: tap `prefix` on the compact row, then `tab` (Shortcut style: Herdr prefix) | The status bar shows the prefix with `…` until the second key; the software keyboard stays down |
| KE7 | Key editor: type a label, then in turn Escape on a hardware keyboard, Cancel, a tap beside the sheet, another page | `This key is not saved.` under the title each time, above the keyboard; the same again or Discard goes on, Keep editing keeps the text |
| KE8 | The same with nothing typed | It closes at once |
| SW1 | … menu, Swipe for arrow keys, at a question of Claude Code: swipe up, down, and hold a swipe for two seconds; then tap, and touch and hold a word | One arrow for each swipe and a repeat while held, nothing scrolls or coasts; the tap raises the keyboard and the held finger selects, as before |
| SW2 | At a question again: a quick flick down and a tap on ⏎ in the status bar at once, also in the narrowest window (`Arrows ✕`) | The arrow and then Return: the tap is not lost, and ⏎ is whole on the screen |
| SW3 | Hold a swipe, open Settings with ⌘, on a hardware keyboard, lift, close Settings | The arrow does not go on |
| SW4 | Tap `Swipe: arrows ✕` in the status bar and swipe | It scrolls again; the mode is also off after a restart of the app |

## SH1-152

以下は owner が実機 iPad（M5）で行う14項目です。Simulator の成功では完了にしません。
実施日、iPadOS、入力機器、Herdr 1/2、送信先と受信結果を PR に記録します。

- [ ] 1. 指で500 ms長押ししたときの感触、メニュー位置、指による隠れ方、Pencil の挙動を確認します。
- [ ] 2. トラックパッドの副ボタンでメニューが開き、主ボタンの長押し・ドラッグは従来の選択になることを確認します。
- [ ] 3. Start: Drag と Start: Select / double tap の両方で、指の長押しが選択を作らず、1セルの選択が残らず、直後の入力が届くことを確認します。
- [ ] 4. software / hardware keyboard の両方で、メニューの Paste は1回、キー入力は0件になることを確認します。Command→Control と terminal priority を両方有効にしても同じ結果を確認します。
- [ ] 5. text clipboard の物理 Command-V は既定設定で Paste が1回、Command→Control と terminal priority を両方有効にすると Ctrl-V が届くことを確認します。image-only の仕様は SH1-154 の対象です。
- [ ] 6. メニューを開いたまま選択解除、送信先変更、切断、background 遷移を行い、古い Copy/Paste が実行されないことを確認します。
- [ ] 7. Stage Manager の2ウィンドウで、メニュー位置、Copy の選択、Paste の送信先が各ウィンドウに属することを確認します。
- [ ] 8. 指ドラッグで選択が始まるかを記録します。始まらない場合は別 issue を起票します。確認と必要な issue 起票でこの項目は完了です。
- [ ] 9. メニューバー Edit の Copy/Paste が従来どおり各1回動くことを確認します。Simulator E7 で UI に到達できなかった場合も、この項目で確認します。
- [ ] 10. メニューを出したまま Control Center / Notification Center を開いて戻し、古い操作は0回、新しい長押しの操作は1回になることを確認します。inactive-only と Background を区別します。
- [ ] 11. 設定シートなど端末に重なる UI の上では長押しが端末メニューを開かず、その UI の操作が残ることを確認します。
- [ ] 12. software keyboard の隠すキーで最小化し、端末をタップして開き直します。restart 到達、acquire の実戻り値、guard 終了時の両 responder の所有状態を記録します。失敗入力が成立したときは古い Paste 0回・clipboard 不変、新しい長押しは1回です。入力を作れなかった場合は未検証とします。hardware keyboard の抜き差しで内部切り替えが成功する場合は、保持メニューが1回動くことも確認します。
- [ ] 13. 選択なしの長押しでは Paste だけ、選択ありの長押しでは Copy と Paste だけが出ることを確認します。Copy が灰色で残る場合も規則違反として記録します（Simulator は無効な項目を隠すため、この表示は実機でしか確かめられません）。
- [ ] 14. 項目 6 の送信先変更と項目 7 の2ウィンドウの切り替えそれぞれの直後に、新しい送信先で長押ししてメニューが出ること、Paste がその送信先に1回届くことを確認します。メニューが出ない場合は、Herdr 1/2 の別と pane の大きさを記録します。

14項目が完了するまでは SH1-152 の実機受け入れを未完了とします。
# P15 candidate: terminal theme and unavailable host settings

Source integration is not device acceptance. After controller-authorized build and
owner installation, open Settings > appearance, choose High contrast, and observe
the next terminal paint. Background and relaunch; verify the selected theme and the
receiving `yebisu-settings.json` agree while Start: Drag / Copy: Manual, font and
other settings remain unchanged. Choose Owner default and compare original colors.
Simulator evidence does not prove physical IME, keyboard, suspension or trust.

Change the selected host while the sheet is open, then disconnect. The host label
and unavailable/disconnected state must follow current selection; no remote values
or guessed path may appear. The current provider cannot supply retained read
authority, so no remote read is dispatched. This check does not satisfy two-host
SSH read or R01-R16 receiving acceptance; those require separately reviewed APIs.

## SH1-157 layout (owner, physical M5, one step at a time)

Simulator and host tests cover the layout geometry and wiring, not touch feel,
the hardware-keyboard detection or the floating keyboard. Do one step, write its
result (pass, fail with a screenshot, or not possible with the reason) and only
then start the next. Record device model, iPadOS version and the main SHA.

1. Unlock the Mac mini login keychain locally, connect/unlock M5 and run
   `just ipad` from an up-to-date main checkout in an interactive login shell.
   Never send the password to an agent. Confirm the app launches.
2. Frame: the left sidebar shows `HOSTS`, the host rows, `Hide sidebar` and the
   footer (Hosts, Settings, New space); the status bar shows the connection
   name and `Shortcuts`. Rotate once and use narrow Split View; the sidebar
   becomes a rail and the terminal keeps at least 8 rows on the 13-inch screen.
3. Search: in every state (no hardware keyboard, after a hardware key,
   Herdr 1 and Herdr 2) the sidebar header has the magnifier (`Search spaces
   and agents`). Tapping it opens the native search panel (issue #138; the
   steps are in "Sidebar search (#138)" below); the magnifier itself never
   takes keys, and keys typed into the panel never reach the terminal.
4. Terminal input after the tap: the terminal does not stay at `Text input
   paused · tap terminal to type`, and ⌘B, hiding the sidebar and narrow
   Split View change nothing about where keys go.
5. Status bar: press a printable hardware key (a letter; arrows, Return and
   ⌘ shortcuts do not count); `Hardware keyboard` appears left of Shortcuts.
   Narrow the window; it disappears before the connection name and
   Shortcuts. Type with the software keyboard (including Return and Backspace)
   and close it; `Hardware keyboard` must not appear.
6. Keyboards: float the software keyboard; the terminal row count does not
   change. Dock it; the terminal gets shorter and is not covered.
7. Notifications: a toast is 340 pt wide in a wide window and stays inside a
   narrow one.
8. Herdr 2 host: within about one second of connecting, the sidebar shows
   `HOSTS`, the host row (`SSH · Herdr 2`), the session row `default`, and under
   `AGENTS` only terminals that report a status (shells are absent). The
   magnifier opens the search panel, and its rows include the Herdr 2 session
   and agents.
9. Herdr 2 frame: the tab row shows `1 · default`; Split pane, Pane 1,
   Pane 2, Toggle split direction and Detach are in the `…` menu; two panes
   have a one-cell divider with the focused half highlighted. With the software
   keyboard up, check whether the lowest `…` menu items are hidden.
10. Switch from the Herdr 2 host to another host and back, and Detach: no row or
    `AGENTS` entry of the old host stays. Disconnect: the session row and
    `AGENTS` disappear.
11. Long press in the terminal with the software keyboard down: record whether
    the edit menu stays open (the Simulator check E1 raises the keyboard first,
    so only the device sees this path).

## Sidebar search (#138) — owner, physical iPad

Install with `just ipad`. Japanese input is accepted only by D1, D2, D3, D12
and D13 here; the Simulator check (`just ios-search`) is evidence of the input
source and the paths, not of real IME behavior.

| # | Action | Expected |
|---|---|---|
| D1 | Magic Keyboard, Japanese romaji: type ぷろ, convert, commit | The committed text is in the field; nothing reaches the terminal |
| D2 | During D1's conversion press Return, then Return again | The first only commits; the second closes and keeps the filter |
| D3 | During a conversion press Escape, then Escape again | The first only cancels the conversion; the second closes and clears the filter |
| D4 | Type with the software keyboard (kana), then the search key | Closes and keeps the filter; no key band while open |
| D5 | The software keyboard's hide key | Only the keyboard hides; a tap on the field brings it back |
| D6 | Type with a floating or split keyboard | Into the field; nothing reaches the terminal |
| D7 | Hold Return while closing, release after 1 s; then hold another key and Return, tap Cancel, release one at a time | No Return reaches the terminal; a new Return after the release arrives once |
| D8 | Tap a space result (Herdr 1 and Herdr 2) | It opens, the panel closes, the filter and the magnifier's color stay |
| D9 | Tap an agent result on another host | The pane opens; the old host's terminal receives nothing |
| D10 | Paste a word copied on the Mac into the field (⌘V and the edit menu, Universal Clipboard) | Into the field; nothing reaches the terminal |
| D11 | Dictate into the field | Into the field; nothing reaches the terminal |
| D12 | Convert with a Korean or Chinese input source | Into the field; nothing reaches the terminal |
| D13 | Tap the magnifier while composing Japanese in the terminal | That text is not sent; the next input after closing arrives once |
| D14 | Leave for another app and return; with Stage Manager open two windows and search in one | The field stays first responder; the other window's terminal types normally |
| D15 | ⌘B, ⌘F, ⌘W while open | Nothing happens; ⌘A, ⌘C, ⌘V work in the field |
| D16 | Open in Slide Over or a 1/3 split (below 352 pt); swipe it down, then open it again and let a swipe go halfway | A sheet; the field stays visible with the keyboard up; swipe down closes it and keeps the filter; the abandoned swipe leaves it up |
| D17 | Disconnect a host, then tap its result | The panel stays and shows "This space is no longer available." |

## #277 — the terminal's bottom inset with a split keyboard (owner, physical iPad mini)

A split keyboard is full width and Undocked, a little above the screen's bottom edge (in the
iPad mini Simulator 11 pt in portrait, 89 pt in landscape, #276). herdr-uikit gives a full-width
Undocked keyboard within 120 pt of the bottom edge its overlap as the bottom inset, so the
terminal ends above it; a keyboard moved up farther (260 pt in the Simulator) leaves the terminal
as it is. The Simulator forces a split only through a private call in its
own build (split-inset-check.py, testKeyboardSplitInset); a device's split frame is unmeasured.

| # | Action | Expected |
|---|---|---|
| I1 | Portrait: tap the terminal, then split the keyboard | The terminal's last line and the prompt are above the keyboard halves, not between them; the pager band shows with two panes |
| I2 | Drag the split keyboard well up (more than about 120 pt) | The terminal keeps its size; the lines under the keyboard stay hidden, the last line stays visible |
| I3 | Join the halves while the keyboard is still at the bottom (undocked) | The terminal's last line stays above the keyboard |
| I4 | Landscape: split the keyboard | No "Window too small"; the prompt is above the keyboard |

## #229 — terminal keys on the keyboard's own bar (owner, physical iPad)

#276 layout D changed where these keys show; see the next section. K1–K7 still apply to the
keys wherever they are.

The keys (ctrl, alt, esc, tab, `` ` `` ^ \ [ ] < >, the arrows, ⌘, and a … menu with Paste,
the Herdr prefix, | ~ / - and Hide keyboard) are on the software keyboard's shortcuts bar. A
floating keyboard has no such bar, so the in-app band shows the same keys at the window's
bottom. The Simulator covers docked, floating and hardware-only (keyboard-bar-check.py); it
cannot make a split keyboard (herdr-uikit docs/keyboard-bar.md).

| # | Action | Expected |
|---|---|---|
| K1 | Split the keyboard, then tap ctrl on the bar and c | The keys are on the halves' bars; the terminal receives Control-C, and the latch clears |
| K2 | Split keyboard: alt, then x; the … menu's Paste | Alt-x arrives; Paste pastes |
| K3 | Docked keyboard with two panes | The keys are on the keyboard's bar, the pager band above the keyboard switches panes, no 76 pt key band |
| K4 | Float the keyboard; tap the band's ctrl, then c on the floating keyboard | The band is at the window's bottom; Control-C arrives |
| K5 | Magic Keyboard attached, no software keyboard | No yebisu keys on the minimized bar, no band |
| K6 | ⌘ on the bar, then t | The same as a hardware ⌘T (a new tab, or the terminal under Shortcut priority Terminal) |
| K7 | Japanese kana input: compose, then tap esc and an arrow on the bar | The composition is not disturbed by the bar's presence; the keys reach the terminal after the commit |
| K8 | Docked keyboard in a tab with one pane (#283) | No empty band between the status bar and the keyboard; the status bar sits right above the keyboard. Split the pane and the pager band (Pane 1 of 2) appears above the keyboard |

## #276 — keys layout D (owner, physical iPad)

Normally the keys are a full-width row of 15 equal keys above the keyboard (the text input's
`inputAccessoryView`): ctrl alt esc tab `` ` `` ^ \ [ ] < >, one arrow key, ⌘, ⋯ (Paste, the
Herdr prefix, | ~ / -) and ⌄ (Hide keyboard). A docked keyboard in a window under 800 pt tall
(an iPad mini in landscape) has the keyboard's shortcuts bar narrowed to ctrl ⌥ ⎋ ⇥ | the arrow
key ⌘ … instead, the symbols at the top of its … menu. The arrow key sends the arrow of the
side the finger is on (when it lands and while it moves), nothing from its centre, on release;
held about 0.5 s it repeats, faster the farther the finger is from the key. The Simulator
covers docked English and Japanese, floating, a split forced through a private API, and an
approximation of hardware-only (`keyboard-bar-check.py`); it proves no device behaviour.

| # | Action | Expected |
|---|---|---|
| LD1 | iPad mini portrait, docked English keyboard | The row of 15 keys above the keyboard, all the same width, none overlapping or cut; ctrl reads "ctrl", unlike ^ |
| LD2 | Japanese (romaji or kana): type a word, with and without candidates showing | The candidates stay in the keyboard's own top row, the row above them; tapping esc and flicking the arrow key leaves the composition as it was; after the commit, esc and the arrows reach the terminal |
| LD3 | iPad mini landscape, docked keyboard, English then Japanese | The seven-item bar (ctrl ⌥ ⎋ ⇥, the arrow key, ⌘, …) with the symbols at the top of …; with Japanese the terminal still shows (no Window too small) |
| LD4 | Split the keyboard (Settings → General → Keyboard → Split Keyboard, then spread it), in portrait and in landscape | The row spans the screen above both halves; the terminal's last line and the status bar are above the row, also in landscape, where the Simulator's split sits 89 pt above the bottom edge; ctrl then c sends Control-C |
| LD5 | Float the keyboard (pinch it) | The row is at the screen's bottom; the status bar and the terminal end above it; ctrl then c sends Control-C |
| LD6 | The arrow key: tap each side; flick from the centre out of each side; hold an arrow; lift in the centre | Each tap and flick sends one arrow of that side; a hold repeats after about half a second and faster farther out; lifting in the centre sends nothing |
| LD7 | Attach a Magic Keyboard, then detach it, also once while composing Japanese | Attached: no yebisu keys (no row, no bar items); detached: the row (or the bar) returns; the composition survives the switch |
| LD8 | Rotate the iPad mini with the keyboard up, both ways | Portrait has the row, landscape the bar; never both, never neither |

## Offline Herdr 2 document spaces (owner, physical iPad)

| # | Action | Expected | Observed |
|---|---|---|---|
| OD1 | Open host A's second Herdr 2 document space; switch to another host B using Herdr 1; reopen A's second row and type a unique marker | A's names, order and tab counts remain visible; the exact A terminal receives the marker once | Pending owner device QA: record device, OS, build and both host versions |
| OD2 | Repeat OD1 with B using Herdr 2 | The same rows remain visible and the marker reaches A's selected terminal once | Pending owner device QA: record device, OS, build and both host versions |

Simulator results do not establish real IME or hardware-keyboard behavior.

## SH1-399 Spotlight command palette — owner device acceptance (pending)

See the [SH1-399 / P12 owner device checklist](command-palette.md#sh1-399-spotlight-command-palette--owner-device-acceptance-pending). Both hosts and physical-device evidence remain required.

## Finger drag selection — physical acceptance pending

Record the iPad model, iPadOS version and commit. On both Herdr 1 and Herdr 2
with disposable destinations, check ordinary finger scrolling, momentum catch,
tap-to-type and stationary native long press. Choose overflow **Select text**,
then drag forward, backward and across lines; compare Copy and Copy as One Line
with the selected text, including CJK, emoji, both densities and split panes.
Check outside release, Cancel, Copy on selection enabled and disabled, and an
actual cancelled contact if available. Verify no stale range after a viewport,
target or lifecycle change. Repeat pointer drag, outside release, wheel,
secondary click and Command-click with a trackpad and keyboard, and on a Mac
running the iPad app. Simulator results do not establish physical touch feel,
Pencil, hardware keyboard, Stage Manager or actual OS cancellation.

Already covered without a device: host tests drive raw touches through GPUI's
recognizer for every case above except the hardware ones
(`handoff_view/touch_selection_*tests.rs`, `terminal_links_tests/touch_select.rs`),
and `scripts/ios/touch-selection-check.py` runs forward, reverse and hold
touches, Copy with pasteboard readback, and a pan after Select off on an iPad
Simulator, judging the wire peer's receipts. Neither replaces this section.

## Option B — touch and hold a link to open it (owner, physical iPad)

Record date, exact SHA, model, iPadOS, Herdr kind (1/2), observed result and evidence (screen
recording, receiving terminal log) for each row. Simulator runs of `scripts/ios/url-touch-check.py`
do not replace these.

| # | Action | Expected | Observed |
|---|---|---|---|
| D1 | Accessories disconnected: open the Command Palette and find the touch help; hold a plain and a dashed OSC 8 address on Herdr 1 and Herdr 2, read the card, lift, tap Open in Browser; include a long, a wide-character and a wrapped address and a link in an unfocused split pane | The card names the exact destination (OSC 8 label beside it); Safari opens that page; back in yebisu the pressed pane did not take focus | Pending owner device QA |
| D2 | A short tap and a slow reading touch on a link; hold then lift over Open; Cancel; a `mailto:` link; tap Open twice quickly | Nothing opens except one fresh tap on Open; no app switch, keyboard or terminal input otherwise (check the receiving terminal) | Pending owner device QA |
| D3 | Pan starting on a link; fling and catch; with a card open, pan outside; double tap, Select, drag a range, Copy on Select, Keep highlight; Copy/Paste… on the card; software keyboard shown and hidden | Scrolling and selection as before; the outside pan closes the card and scrolls once; the native menu appears on Copy/Paste… | Pending owner device QA |
| D4 | With a card waiting: switch host/tab/pane, let output change, open Find/settings/a popup, background and return, disconnect/reconnect, rotate | The card closes with "The screen changed…"; an old Open or a late Herdr answer never opens | Pending owner device QA |
| D5 | Reattach the keyboard and trackpad: Command click and Command + tap, hover underline, ordinary click/drag, secondary and Control-click, stale Command after Safari; repeat the pointer/keyboard rows on the Mac (Designed for iPad) | All as before this change | Pending owner device QA |
| D6 | Narrow Stage Manager / Split View, rotation, both densities, a long destination scrolled inside the card, Pencil where available | Every card button reachable and at least 44 pt; drawn and hit positions agree | Pending owner device QA (Pencil/Stage Manager unverified if unavailable) |

## N panes (owner, physical M5 and Mac Designed for iPad)

Disposable Herdr 2 host only. `docs/panes.md` states the behaviour; Linux and
Simulator evidence is in the task report. Record device, iPadOS/macOS version
and each result in PR QA.

1. Split right twice, then focus Pane 2 from the `…` menu and Split down: four
   panes, the middle one stacked. Type a distinct marker in each pane (also with
   Japanese IME in panes 3 and 4) and confirm it reaches only that pane.
2. ⌥⌘ arrows move to the neighbouring pane; ⌥⌘] / ⌥⌘[ visit all four and wrap.
3. Zoom (⇧⌘↩ and the `…` menu): one pane, then the four back unchanged.
4. Resize panes: drag the line between panes with a finger, the Pencil and the
   trackpad; the arrows in the bar step the focused pane; Done ends it. Outside
   Resize mode, terminal scroll, selection, the edit bar and link presses
   behave as before on the same spots.
5. Close pane… (⌘W and the `…` menu): Cancel ends nothing; Close ends only that
   terminal and its neighbours take its room.
6. Narrow the window (Stage Manager / Split View) and rotate: below the 280 ×
   206 pt per-pane minimum the focused pane takes the column; widening brings
   the tree back. Split while narrow still adds a pane.
7. Detach and Reconnect, then relaunch: the panes, their tree and the focused
   pane come back.
8. With the official app on the Mac, split a document tab past two panes on the
   iPad; the Mac shows the same tree. A stack or mod tab stays as it is, with
   every terminal reachable from the iPad.

## Enter with Control, Shift and Option (owner, Mac Designed for iPad and physical iPad)

Needs herdr-uikit 243d520 or later (`Cargo.toml`). On a Mac, AppKit took these
chords before the app: Control+Return typed the invisible U+2028, and Shift,
Option and Option+Shift with Return arrived as plain Return. The Simulator
cannot show this; only the signed app on a Mac can. Use a Herdr 2 terminal:
the bytes below are what its encoder writes after `CSI > 5u` (herdr-gpui
`sheprd-terminal` `input/kitty.rs`, `legacy_text` and `csi_u`). Record the
device, macOS or iPadOS version, the SHA and each result.

1. In a shell of the terminal run
   `printf '\e[>5u'; timeout --foreground 20 cat -v; printf '\e[<u'`.
   Press one key from the table, then plain Return to end the line, and read
   what `cat -v` printed. Ctrl+C does not end it, because the first `printf`
   changes what Ctrl+C sends; the 20 seconds do. Run it again for each row.

   | Key (the main Return key) | Expected line | Before the fix on a Mac |
   |---|---|---|
   | Return | empty line (the terminal turns `\r` into the line end) | same |
   | Control+Return | `^[[13;5u` | `M-bM-^@M-(` (U+2028) |
   | Control+Shift+Return | `^[[13;6u` | `M-bM-^@M-(` |
   | Shift+Return | `^[[13;2u` | empty line |
   | Option+Return | `^[[13;3u` | empty line |
   | Option+Shift+Return | `^[[13;4u` | empty line |

2. With a hardware keyboard on the iPad, repeat the table. The output must be
   the same as on the Mac; this change does not touch the iPad.
3. On the Mac with Japanese input, type a few characters so the text is still
   marked (underlined), then press Shift+Return. The text is confirmed once,
   not lost and not doubled, and no `^[[13;2u` follows. Repeat with
   Option+Return and with Control+Return; press the same key again with no
   marked text and the line shows its `^[[13;…u`.
4. In Claude Code, queue a message while a command runs and press
   Control+Return: it is sent. Shift+Return adds a line instead of sending.
5. On a Mac (needs herdr-uikit 9d0955f, herdr-uikit pull request 50), type
   some text and press Control+Return at once: the text arrives complete and
   in order, then the Control+Return key. Repeat with Shift+Return.

6. On the iPad with a hardware keyboard and no on-screen one, on a Herdr 2 host
   (herdr-app#1454): in Claude Code and in Codex type `a`, Shift+Return, `b`:
   two lines, nothing is sent; Command+V adds the copied text; Return sends.
   At a bash and a zsh prompt Shift+Return runs the line, and no `;2;13~`
   appears.

Known limits (herdr-uikit pull request 49):

- Keypad Enter with Shift or Option stays plain Enter. Keypad Enter with
  Control is read from U+2028 as Control+Return.
- If the app stalls and several keys pile up, a key command's press arrives
  before the characters typed earlier. Shift+Return right after the Return that
  confirms a composition then duplicates the confirmed text; the Control
  commands share this. The order of queued keys is a separate task.
- Holding Shift+Return past a composition it confirmed makes the repeat arrive
  as a new press, so Shift+Return is sent where plain Return was sent before.

## Reported keyboard failures (owner, physical iPad with a hardware keyboard)

The Linux tests send the events UIKit is expected to send. Only a device shows
what UIKit really sends. The numbers are the records in `docs/parity`; record
the device, iPadOS version, SHA and each result.

| Step | Do | Expected |
|---|---|---|
| RK1 (review 14771703970) | Run `cat` on Herdr 1 and on Herdr 2. Type 한글 with the Korean software keyboard, then with the hardware keyboard, and press Return | `한글` once in the echo and in cat's line; no loose jamo, nothing doubled |
| RK2 (#1403) | In a shell type `abcdefgh`, then hold Backspace on the hardware keyboard for two seconds, then lift | The characters go one after another until the lift; nothing is deleted after it |
| RK3 (#1356) | Press Control-Command-Space on the iPad and on the Mac Designed for iPad, with Command key on Local, then on Ctrl; pick an emoji | The system's emoji picker opens each time; the emoji is typed once and the program gets no Control-Space |
| RK4 (#4, #69) | Option: Native, German hardware layout: type `@`, `\`, `{`, `}` with Option, then the dead key ´ and e | `@\{}é`, each once, no Escape byte (`cat -v`) |
| RK5 (#76) | Rest the pointer on a sidebar row and press Back, then Forward, on a five-button mouse | Nothing under the pointer is clicked. Expected to fail until herdr-uikit maps the two buttons |
| RK6 (#2099, #1758) | In a pane that runs Claude Code, on Herdr 1 and on Herdr 2, copy text on the iPad and press Control-V; do the same with a screenshot copied; then press Control-V in Vim. Set Settings > Input > Control-V in an agent to To the program and press it in Claude Code again | The text, then the image's path, once each; Vim starts block selection; at the end nothing of the iPad is pasted |
| RK7 (#104) | Copy one image in Files, one in Safari and one on a Mac through Universal Clipboard, and press Command-V after each in a pane that runs an agent; then press it in a shell with the image from Safari | In the agent the image is uploaded and its path on the host is typed, not the name or address it was copied with. Note any copy that still types text. The shell gets the address if Safari copied one |
| RK8 (review 10018315133) | Hide the software keyboard with the row's Hide key, then tap the terminal, with Start: Drag and with Start: Select | The keyboard comes back at the first tap |
| RK9 (review 14725627305) | Tap the terminal so that the software keyboard comes up, and paste at once from the edit menu | The text arrives; "Paste refused" does not show |

## SSH options: jumps and HostKeyAlias (U1; owner, iPad Pro 13-inch M5 first, then the Mac Designed for iPad)

`docs/ssh-options.md` states the behaviour (C1.1-C1.8). Hosts named here are
examples from the plan: use the owner's own. Record device, iPadOS/macOS
version and each result in the U1 PR comments and here. D2 and D5 are the live
probe L6.

0. **D0** Every saved host opens as before: Herdr 1, Herdr 2 and Forward port….
1. **D1** Type `-J pro-dev` first: the summary says a jump is written as
   `user@host[:port]`. Then add a host reachable only from pro-dev with
   `-J sh1@pro-dev.home.local` (the pro-dev target as saved). The summary shows
   "Through sh1@pro-dev.home.local". Install the shown pro-dev line, Scan,
   compare the fingerprint on the host itself, turn on "I compared…", Trust,
   Sign in. Herdr opens. Typing and Japanese input work.
2. **D2** (L6) Before D1, keep pro-dev's line as plain `restrict`. Scan shows
   "sh1@pro-dev.home.local does not allow forwarding for this iPad…", and
   nothing connects directly. Install the line, and D1 succeeds.
3. **D3** Background the app for a minute and return. The routed host redials
   by itself (#337) and shows connected.
4. **D4** Forward port… on the routed host (`python3 -m http.server 8000`
   there). Safari opens the page.
5. **D5** (L6) With `sh1@work-pro.home.local` saved and trusted, Add
   `sh1@100.126.36.47` with SSH options `-o BatchMode=yes -o
   HostKeyAlias=work-pro.home.local -o ConnectTimeout=10`. Pass: the summary
   says "Direct · key checked as work-pro.home.local"; Scan shows "Pinned host
   key verified" with the same fingerprint as work-pro's; there is no Trust
   step; Sign in opens Herdr. Then Delete `sh1@work-pro.home.local`: the
   aliased host still connects with no Trust step. Then Delete the aliased host
   and Add `sh1@work-pro.home.local` again: the Trust step appears (the pin was
   forgotten with its last owner). If 100.126.36.47 is unreachable (the iPad
   not on the owner's tailnet), use work-pro's LAN address in its place, with
   the same options.
6. **D6** Two jumps (`-J sh1@pro-dev.home.local,<second target>` or a saved
   second jump that itself uses pro-dev). The summary lists both. It opens.
   Each jump's line lists only its next host.
7. **D7** Try to delete pro-dev while it is a jump. It is refused, naming the
   dependent target.
8. **D8** Stop sshd on the jump (or cut its network) while a routed terminal is
   open. The message names `sh1@pro-dev.home.local`. After restoring, the host
   reconnects.
9. **D9** Edit the SSH options of a connected host. The live terminal keeps
   running, and the next reconnect uses the new route.
   Also press Backspace in the SSH options field: the character before the
   cursor disappears (the CI Simulator did not show this).
10. **D10** Repeat D1, D4 and D5 on the Mac.
11. **D11** (B1 on device) On a test host: Edit, set `-o HostKeyAlias=<a name
    nobody uses>`, Scan (Trust step appears), Trust, Sign in; Delete the host;
    Add it again with no options: the Trust step appears, not "Pinned host key
    verified".
12. **Perf** Herdr 2 tap-to-first-frame through one jump, from a screen
    recording (frames from the row tap to the first terminal frame). Record the
    baseline first: the jump host itself opened directly, same iPad and LAN.
    Fails if the routed host exceeds the baseline + 1.5 s, or if any of 10
    discovery polls (~50 s) loses "connected" with the 3 s + 2 s budget.

## Typing from the issue list (owner, physical iPad)

Host tests cover what yebisu does with each callback. Only an iPad shows which
callbacks iPadOS sends. For each row run `cat` in a terminal and compare what it
shows. Use a hardware keyboard unless the row says otherwise.

- [ ] #1940: with a Chinese or Japanese IME type `1. 測試`, press Shift+Return,
      type `2`. No space may stand before the `2`. Repeat with Return and Tab.
- [ ] #93, #231: with Vietnamese Telex type `tieengs Vieetj`, on the hardware and
      on the software keyboard. Expect `tiếng Việt`.
- [ ] #392: with the Korean keyboard type `한글`, on the hardware and on the
      software keyboard, and switch languages with the keyboard's own key.
      Expect each syllable once and no lone jamo.
- [ ] #1461: convert `いま` to `今` and type `どういう` without confirming first.
      Expect `今どういう`. In Korean type `안녕`.
- [ ] #766: with a Japanese hardware keyboard press Control-J with and without
      marked text. With marked text no line break may reach `cat`.
- [ ] #562: type Japanese or Korean for 30 minutes over busy output, switching
      with Control-Space now and then. Composition must never stop working.
- [ ] #556: switch to Japanese, then open and close Settings, switch to another
      pane and back, and press Home and return. Type `ka` after each step without
      touching the input source. Expect a marked `か` every time.
- [ ] #555: compose text, discard it by switching the pane, then type on the
      software keyboard without a tap. At most the first characters may be lost.
- [ ] #1692: dictate several lines, with "new line" between them. The preview
      stays on one row and the app does not quit.
- [ ] #2078: in a compact window with the software keyboard up, open the menu and
      tap another agent. The menu closes, the keyboard stays, and typing reaches
      the new agent.

- [ ] #1795: with Command key set to Ctrl, press Globe-F on the iPad and
      Control-Command-F on the Mac in a windowed yebisu. The window fills the
      screen and `cat -v` shows nothing.
- [ ] #269: note the public key in Settings > Hosts and keys, tap Erase keys and
      hosts and confirm, delete and reinstall yebisu. The key shown is a new one.
      Do this on an iPad whose hosts you can add again.
- [ ] #1140, #275, #700: type `おはよう` in the middle of a shell line. The
      marked text stands on the cells it keeps after Return, the caret moves in
      it with the arrow keys, the text after it moves aside, and the candidate
      window stays under the clause.
- [ ] Composition at an edge: with the cursor two columns before the right edge
      type `にほんご` and press Space. The text moves left by whole cells and
      covers no scrollbar, the caret stands after its last character, and Return
      brings back what it covered. Repeat in the left pane of a split: nothing
      shows in the right pane.
- [ ] Long conversion: in a compact window type
      `きょうはいいてんきなのでさんぽにいきます` and press Space. The first
      clause, underlined, is in view with the candidate window under it; the
      right arrow key brings each next clause into view.
- [ ] Composition and the keyboard: with the cursor in the last row and text
      marked, dock and undock the software keyboard, then rotate. The marked
      text stays above the keyboard and nothing is sent.
- [ ] #239: with the 2-Set Korean keyboard, on the hardware and on the software
      keyboard, type `F12` in ABC, switch to Korean and type `가`. Expect
      `F12가`, not `F12ㄱㅏ` or `F12ㄱ가`; note the callbacks if it fails.
- [ ] #1252: with Zhuyin type Control-comma, and again with Pinyin and
      Japanese. Note whether iPadOS types `，` in a text field of another app,
      and what `cat -v` shows in yebisu.
- [ ] #1217: press Globe-F and Globe-Control-Left with the terminal focused and
      `cat -v` running. The window goes full screen and tiles; `cat -v` shows
      nothing.
- [ ] #1128: set Settings > Shortcuts > Control-J to Input method and press
      Control-J with a Japanese input method on. The input method gets it and
      `cat -v` shows nothing. The same on the Mac with an SKK input method.
      Then hold Control-J for two seconds with an English keyboard: no Return
      arrives. After letting go, Return on the software keyboard arrives.
- [ ] #890, #891: hold Option by itself: the agents get numbers, and they go on
      release. Press Option-Command-2: the second agent opens. Type `é` with
      Option-E, E: no number appears.
- [ ] #196: in the palette and in Add host type two words, then Control-W and
      Control-U. Each deletes once, on the iPad and on the Mac.
- [ ] #196: in Compose type two lines, then Control-A, Control-K, Control-B
      and Control-H, on the iPad and on the Mac. Each acts once, on the line
      with the caret. With a Japanese composition open, Control-H and
      Control-K do what they do in Notes. Close the sheet: the terminal got
      none of them.

## Pointer selection from the issue list (owner, physical iPad)

The host tests send GPUI's own mouse events; only an iPad shows what UIKit
reports for a trackpad with a hardware keyboard.

- [ ] #1407: drag over some words with the trackpad, then hold Shift and click a
      few lines below. The selection grows to the click, its start stays, and
      Command-C copies all of it.
- [ ] #1732, #1552, #1221: double-click `localhost:3000`, drag on with the button
      held, and triple-click a wrapped line. Repeat the double and triple press
      with a finger. Words and whole lines are selected.
- [ ] #1343: hold Option and drag over one column of `ls -l`. Command-C copies
      that column only.
- [ ] #2100: touch and hold the terminal, choose Select All, then Copy in the
      edit bar. Command-A without a menu still goes to the program.
- [ ] #2064: with Herdr 1's setting for right clicks to the pane, right-click a
      selection with a trackpad. It is copied and no menu opens.
- [ ] #373: on Herdr 2 allow Settings > Input > Programs read the clipboard, copy
      a word in Safari and run Neovim's `"+p` with its osc52 provider. Note
      whether iPadOS asks each time. With Never, nothing is pasted.
- [ ] #465: in a shell type a line with Japanese in it, then hold Option and
      click a character with the trackpad. The caret goes there. A click on an
      old row of output changes nothing; in Vim it goes to that row.
- [ ] With Settings > Input > Start a selection on Double tap, hold Option,
      double-click inside a word with the trackpad and drag. The selection starts
      at that character. Without Option it takes whole words.

## Connection failures (owner, physical iPad)

| # | Action | Expected | Observed |
|---|---|---|---|
| CF1 | In iPadOS Settings turn Local Network off for yebisu; connect to a host saved as a `.local` name or a private address, then add one as a new host | The sidebar says "No answer", not "Host key mismatch"; the status and the Add host notice say the host is unreachable and name Local Network in iPadOS Settings | Pending |
| CF2 | Allow Local Network again and connect | The host connects without a new trust question | Pending |
| CF3 | With a host whose login shell is fish or nushell: open its Herdr 2 space, open New space, and start a link over EternalTerminal | Herdr 2 is offered, its spaces are listed, and the link starts | Pending |
| CF4 | In a pane run `while :; do date; sleep 1; done`; lock the iPad for 60 s and unlock | The clock moves within 1 s and a typed key echoes, without a relaunch | Pending |
| CF5 | The same pane on an external monitor under Stage Manager: turn the monitor off and on | As CF4 | Pending |
| CF6 | Add a host three times: with a name that does not exist, with a port nothing listens on, and with an address that is off | The notice names the name lookup, the port that accepts nothing, and the port that did not answer | Pending |
| CF7 | On a Linux host with no Herdr 2 server running and `PATH="$HOME/.local/bin:$PATH"` in `~/.profile` only: open a new Herdr 2 space, then run `env` in a new tab | `~/.local/bin` is in `PATH`; no `SSH_CONNECTION`, `SSH_CLIENT`, `SSH_TTY` or `CLAUDE_CODE_*` is there; the other variables are those of a space opened with the earlier build | Pending |
| CF8 | Keep two Herdr 2 spaces of one host open for 5 minutes; on the host count the sign-ins in the sshd log and create a space from another client | One sign-in per link and one for discovery, not one every 5 s; the new space comes to the sidebar within 6 s | Pending |
| CF9 | Connect to a host whose herdr-core is older than 0.1.13 and was installed with Nix or Homebrew | The status names the version and the package manager, not `hc update`; the sidebar says "Version mismatch" | Pending |

## Known limit: stretched window on the iPad mini (A20 Pro) with a beta iPadOS

A TestFlight build looks stretched on this iPad when its window has another
shape than the screen, on the built-in screen as well as on an external display.
iPadOS gives the app the screen of the iPad mini (A17 Pro), 744 x 1133 pt in
place of 756 x 1158, and scales the picture to the window. Both of these must
be true:

- iPadOS is a beta release, and
- the app has the entitlement `beta-reports-active`, which TestFlight needs.

The iOS 27.2 Simulator showed this with the release type `Beta` injected; with
one of the two missing, the app got its real size. On the owner's iPad mini the
fault was gone after the update to iPadOS 27.3 RC (2026-12-08, TestFlight
build 51). Expect it again on a later beta: for a TestFlight app the test in
SpringBoard 27.2 fails whatever SDK the app was built with, and none of the
Info.plist and launch screen settings tried changed the result. On such a beta,
use yebisu in full screen or install a release of iPadOS. Do not delete yebisu:
its hosts and keys would be lost.

Settings > About in yebisu tells this fault from another one:

| About, in a resized window | Meaning |
|---|---|
| Scene and Screen both 744 x 1133 or 1133 x 744 on the iPad mini (A20 Pro) | This limit, if iPadOS is a beta; on a release, redo the diagnosis |
| Scene at the new size, Window at the old size or scaling not 1 x 1 | The window was put back behind the scene: a fault of the app |
| All sizes new and the picture stretched | A fault of the drawing |

## Inbox, unread dots and row swipes (owner, physical iPad; pending)

Host tests send raw touches through GPUI's recognizer; they do not prove how a
swipe feels, nor a real daemon's answer to Esc.

| ID | Do | Pass |
|---|---|---|
| IN1 | Swipe an AGENTS row and an Inbox row to the right, slowly and as a flick; then pan the list up from a row | The row follows the finger; past the middle it opens or runs; the pan only scrolls |
| IN2 | Swipe a working agent of another space to the left (Herdr 1) | That agent stops; the open terminal, the keyboard and a half-written Japanese composition stay |
| IN3 | The same for a Herdr 2 agent in another tab, and in another space of the host | The agent stops; the row says Esc sent; the terminal on the computer keeps its size |
| IN4 | Let an agent finish while another one is open, then open it | A blue dot, also on the rail's Inbox button; it goes when the agent is on screen |
| IN5 | At Slide Over and at a Split View third, open the Inbox | The drawer, or the list beside the rail, opens and closes |

## Tab row swipe, pull to search, heat, idle window (owner, physical iPad; pending)

Host tests cover which pane a swipe goes to (`shell/header_swipe_tests.rs`), how
far the list is pulled (`shell/search_tests/jump.rs`) and that an idle redraw
moves nothing in yebisu's own layout (`issue_1857_*`). They show neither the feel
of a finger, nor heat, nor what the display does with a frame.

| ID | Do | Pass |
|---|---|---|
| TS1 | In a tab with three panes swipe across the free part of the tab row, to the left and to the right, slowly and as a flick; the same with two fingers on a trackpad | One swipe goes one pane: left to the next, right to the one before. The terminal under it does not scroll and gets no key |
| TS2 | With more tabs than fit, drag the tabs themselves sideways, to the end and beyond it | The tabs scroll, and no swipe over them changes the pane |
| TS3 | Write half a Japanese word with the software keyboard, then swipe on the tab row | The pane stays, and the composition goes on |
| SP1 | At the top of the sidebar's list pull down slowly past the first rows; go back up before the lift; then pull again and lift | The line above the list follows the finger and says `Release to search`. Without the lift there nothing opens; after the second one search is open with the keyboard |
| SP2 | Scroll the list up with a flick and let it run to its top; do the same in the drawer of a narrow window | Search does not open by itself |
| HT1 | Unplugged, at the usual brightness, use yebisu for 30 minutes with an agent at work in view; note the percent of battery before and after, and feel the back | Warm at most; the display does not dim by itself and typing stays as quick as at the start. Write down the percent |
| HT2 | Leave yebisu in front for 10 minutes with nothing running, then 10 minutes with one agent whose status changes; note the percent after each | The back is as cool as before the first ten minutes. Write down both numbers |
| ID1 | Settings › Display & Brightness › Display Zoom: More Space, then an external display at a scaled size (herdr-app#1857). Record the screen for 30 seconds while nothing is touched and one agent's status changes | In the recording, frame by frame, the tab titles and the terminal's first column stay at the same pixel |

## Terminal font (owner, physical iPad; pending)

Settings › Display, with a connected terminal that shows
`printf 'il1 0O ag \033[1mBOLD ag\033[0m 日本語 ┌──┐\n'`.

1. Text weight Bold, then Regular; Bold weight Regular, then Bold. Check that each changes
   only its own text and stays after the app is closed and opened.
2. Character shapes: turn on `0`, `g` and `1`. Check the terminal draws them in regular and
   bold text.
3. Letter spacing 80%, 100% and 130%. Check that the column count changes, box lines join,
   Japanese text does not overlap, a tap selects the character under it, and the Japanese
   candidate window opens at the caret.
4. Family (a build with `SHOWN = true` in `settings_sheet/view/family.rs`): open the list.
   Check that it opens without a visible pause and lists only fixed-pitch fonts, then choose
   Menlo and Courier New and repeat the check of step 3 at 100%. If both hold, the switch
   can stay on.

## Hosts and New space (owner, physical iPad)

| # | Action | Expected | Observed |
|---|---|---|---|
| HN1 | On a host whose only Herdr 2 is a mise install (`mise which hc` answers, `~/.local/bin/hc` does not exist), add it and sign in | It opens Herdr 2; New space offers Herdr 2 for it | Pending |
| HN2 | Turn Wi-Fi off, open New space and pick a host that is not connected | "Unable to check Herdr versions" with the reason; with Wi-Fi on, a tap on the host checks again | Pending |
| HN3 | Remove this iPad's line from `~/.ssh/authorized_keys` of a saved host and open it | The notice says the host refused this iPad's key and names `~/.ssh/authorized_keys` | Pending |

## A network outage longer than the redials (herdr-app#1349, physical iPad)

`crates/yebisu/src/network_path.rs` looks up the route the iPad would use every
3 seconds, without sending anything. Host tests report the paths themselves, so
the lookup on iPadOS needs a real device.

| # | Do | Expect |
|---|---|---|
| N1 | Return: Automatic. Connect a Herdr 2 host, keep yebisu in front, and turn Airplane Mode on (Wi-Fi off) for 4 minutes | The host turns Disconnected; its redials end after about 2 minutes |
| N2 | Turn Airplane Mode off and touch nothing | It connects again within about 10 seconds, without Reconnect |
| N3 | On an iPad with cellular: repeat N1 on Wi-Fi, then return with cellular only | As N2 |
| N4 | Return: Tap reconnect. Repeat N1 and N2 | It stays Disconnected until Reconnect |

## The empty terminal area (App Store review 6708509296, physical iPad)

| # | Do | Expect |
|---|---|---|
| E1 | Turn the host off, force quit yebisu and open it | The terminal area shows the host, `Not connected`, the reason and Reconnect, not a black area |
| E2 | Turn the host on and tap that Reconnect | One connection; the card leaves with the first frame and the keyboard types into the terminal |
| E3 | Repeat E1 in the narrowest Stage Manager window and with the app zoom at its largest | The card stays inside the terminal area |

## Add host on the first run (herdr-app#796, physical iPad)

| # | Do | Expect |
|---|---|---|
| F1 | Install yebisu afresh, open it, and press Escape on a hardware keyboard with the Name field in use | The sheet closes; the empty frame has its Add host button |
| F2 | Force quit and open it again | No sheet opens by itself; Add host opens it |
| F3 | Compose Japanese text in the Name field and press Escape | Only the composition is cancelled |

## Hosts, suggestions and other connections (parity, physical iPad)

| # | Do | Expect | Result |
|---|---|---|---|
| PC1 | Forward port 3389 of a Windows host with Windows App installed and tap the forward's row | Windows App opens a connection to `127.0.0.1`; the status line names an RDP app. Without Windows App nothing opens and the line still says so | Pending |
| PC2 | Restore the iPad's backup onto another iPad and open Hosts | "This iPad's key is new" names the saved hosts beside the key line; a host leaves the text once it accepts the key | Pending |
| PC3 | Edit a host, turn on "Connect only to a running Herdr 2", stop herdr-core there and tap Reconnect | The status says the space is not running; no `herdr-core` process appears on the host. Started by hand, Reconnect connects; the status also names the switch in Edit host | Pending |
| PC4 | Add a Linux or Mac host without any Herdr | The notice is followed by text that names the host, `~/.local/bin` and the installer command to run there yourself; no button installs anything | Pending |
| PC5 | On a host whose core has a `--via` machine with a plain shell, connect | `machine/t…` has a row under the host and in Search; a tap opens it in that host's session | Pending |
| PC6 | Connected to a host with Tailscale and added machines, open Add host, tap Look on a saved host… and the host | Nothing is asked before the second tap. Its SSH config's, Tailscale's and Herdr's machines are one list, each once, with who named it and whether it is online; a `--via` machine is below it and opens a shell through the host. While it looks, the button is Cancel and ends it at once; then the host has a line with its result | Pending |
| PC7 | On a Herdr 2 host with telnet, type `telnet <address> <port>` in the palette and press Return | A tab runs telnet on the host. Without telnet on the host the status says it was not found | Pending |
| PC8 | Turn Remote Login off on a Mac in the tailnet and add it by its MagicDNS name | The notice names System Settings > General > Sharing | Pending |

## A launch after a crash (herdr-app#1683, #2123, physical iPad)

A mark in the state directory stays from launch until the app has run 30 s
with the same connections or was left. Return: Automatic, a terminal open.
iPadOS tells the app that it is inactive, in the background or that its window
closed, and gives it time to take the mark away; it says nothing when it ends
the app later. Host tests send those phases; only an iPad shows that they come
in time and what a real swipe, update or memory kill does.

| # | Do | Expect |
|---|---|---|
| G1 | Open yebisu and, within 30 s and with yebisu in front, end the process from Xcode or Instruments; open it again | Nothing is dialed. The terminal area shows the host and `The last launch did not finish · tap Reconnect`; Hosts and Settings open |
| G2 | Tap Reconnect, wait 40 s, end the process the same way, open yebisu again | It connects by itself |
| G3 | Open yebisu and force quit it from the app switcher within 10 s; open it again. On a Mac, quit with Command-Q instead | It connects by itself |
| G4 | After G1, with nothing tapped, force quit yebisu from the app switcher and open it again | It connects by itself |
| G5 | Open yebisu, go to the Home Screen at once (within 1 s), force quit; also: install an update while it is in the background; also: open yebisu, then heavy apps until iPadOS ends it. Open it again each time | It connects by itself each time |

## Which hosts answer (App Store review 12581314086, physical iPad)

| # | Do | Expect |
|---|---|---|
| R1 | Save one host that is on and one that is off; tap Hosts | `Checking…`, then `Reachable` with a green dot and, after the connect timeout, `No answer`; no terminal opens and the hosts' logs show no sign-in |
| R2 | Return: Tap reconnect, force quit, open yebisu with no terminal | The list that opens by itself asks nobody; close it and tap Hosts, and it asks |
| R3 | Save a host behind a jump; tap Hosts with no connection, then again with the jump connected | First its row says nothing and the jump's log shows no sign-in; then it says `Reachable` or `No answer` |

## Hide a space of an unreachable host (herdr-app#497, physical iPad)

| # | Do | Expect |
|---|---|---|
| H1 | Turn a Herdr 2 host off, long-press one of its space rows and tap Hide on this iPad | Only that row leaves the sidebar and the rail |
| H2 | Turn the host on, reconnect, force quit and open yebisu again | The row stays away; the space still runs on the computer and in the official app |
| H3 | Long-press the host row and tap Show hidden spaces | The row is back |

## The host list on a second iPad (App Store review 10988304163, two iPads)

| # | Do | Expect |
|---|---|---|
| L1 | iPad A: Hosts, Copy list. iPad B with the same Apple Account, Handoff on: Hosts, Paste list | iPadOS may ask to allow the paste; the hosts appear with their names and SSH options, and the status says how many |
| L2 | iPad B: Open on one of them | It is refused with `Check the host key`; that opens Edit host, and Scan shows the fingerprint to compare |
| L3 | Copy any other text and tap Paste list | `The clipboard has no yebisu host list.` or `No host was added: …`; the list is unchanged |
| L4 | iPad A has one computer under two addresses, both with `-o HostKeyAlias=studio`; move the list to an iPad without hosts and Scan one | Both came. Above Trust key: `This key will also be trusted for` the other. After Trust key both open |

## One machine under two addresses (herdr-app#1987, physical iPad)

Two saved hosts are drawn as one when both were trusted, both have exactly the
same pinned host keys and the same user, and both report the same Herdr 2 core
id or Herdr 1 boot ID. An id alone is only the host's claim.
A machine copied with its disk has the same keys and the same core id: it stays
a host of its own once both list a terminal of one address with other processes.

| # | Do | Expect |
|---|---|---|
| W1 | Save one Mac as `me@<LAN address>` and `me@<tailnet name>`, trust both and connect both | One host row; every space and agent stands once in the sidebar, the rail and Search. The Hosts sheet still lists both |
| W2 | With the LAN address on screen, turn Wi-Fi off and leave cellular on | When that link ends, the rows go to the tailnet address; a tap on a space opens it there |
| W3 | Turn Wi-Fi on and open the LAN address from Hosts | Its rows lead again; opening another space of it does not move them to the other address |
| W4 | Let an agent finish in the background, both connected, notifications on | One notification |
| W5 | Save the same Mac with another user | Two host rows |
| W6 | Read one finished agent in the Inbox, leave another unread, then turn Wi-Fi off and on | Each agent stands once; the read one stays read and the unread one unread over either address; a banner's tap opens the agent over the address that is connected |
| W7 | With both connected, read one finished agent and delete the address on screen | The agent stays, read, under the other address; no banner comes again |

## Machines of a connected host's SSH config (herdr-app#586, physical iPad)

| # | Do | Expect |
|---|---|---|
| C1 | On a connected host write `Include config.d/*` first in `~/.ssh/config`, a `Host` there and one in the main file; in Add host tap Look on a saved host… and the host | Both are listed with `SSH config` and the address; `Host *` is not |
| C2 | Tap a machine whose config has `ProxyJump` to a saved host | Host and SSH options are filled and the host key is read to compare; nothing is trusted |

## Resume at a shared prompt (herdr-app#288, physical iPad)

Run claude in a Herdr 2 terminal, restart the host, open the terminal on the
iPad and, for the second typist, in the official app on the computer.

| # | Do | Expect |
|---|---|---|
| S1 | With bash, zsh and fish, each with its default prompt and with the theme in daily use: … > Resume claude at the empty prompt | `claude --continue` runs. A prompt that yebisu does not know is refused with `Not resumed: clear the terminal's line first` |
| S2 | At a refused prompt press Ctrl-C and tap Resume again; in fish type a letter first, as its Ctrl-C does nothing on an empty line | It runs |
| S3 | On the computer type `echo half` without Return; also move the cursor to its start. Tap Resume on the iPad each time | Refused; nothing is added to the line, and the row is still in the menu |
| S4 | Scroll the terminal back and tap Resume | `Not resumed: scroll down to the prompt first` |

## Pictures on Herdr 2 (F39; owner, physical iPad and a real host; pending)

Host tests print pictures from a private peer and from a real herdr-core
0.1.13 on Linux, which passes the Kitty graphics commands of a program on and
takes the size of a cell. They do not show the pictures on an iPad.

| ID | Do | Pass |
|---|---|---|
| PI1 | On a Herdr 2 host: `printf 'a\n\033_Ga=T,f=24,s=1,v=1,c=8,r=4,i=1;/wAA\033\\\nb\n'` | A red block of 8 x 4 cells between `a` and `b` |
| PI2 | Scroll it away with output and back by touch; split the pane, turn the iPad, change the text size | It stays with its line and inside its pane |
| PI3 | `kitten icat photo.png`, then a file manager with image previews; go through large photos quickly | The picture has its proportions; no empty flash between two; typing stays quick |
| PI4 | Leave the tab and return; then press a key | The text is back, the picture is not; the status says so until the key |
| PI5 | Leave a program that prints pictures running for ten minutes, app in front | Memory stays bounded; the app is not ended |
| PI6 | Settings › Display, Pictures in Herdr 2 terminals: Off; open the tab again and repeat PI1; then On and again | Off: no block, `b` right below `a`; On: as PI1 |

## An agent that a host restart ended (herdr-app#99, physical iPad)

| # | Do | Expect |
|---|---|---|
| R1 | Herdr 2: run `claude` in a project's folder in a tab, wait 5 s, restart the host's computer, connect again | The tab is a shell. AGENTS has `claude ended, open to resume` under Unknown, and nothing was typed |
| R2 | Tap that row, then … › Resume claude | `claude --continue` runs once and the conversation goes on; the row is the agent's own again |
| R3 | As R1, but `cd /` in the shell before Resume | Nothing is typed; the status line names the project's folder. After `cd` to it Resume works |

## What judging the handled reports left to a device (physical iPad)

Host tests hold what yebisu reports to iPadOS, not what iPadOS makes of it.

| # | Do | Expect |
|---|---|---|
| JD1 | With a hardware keyboard, switch between English and Japanese input at a prompt, then move the cursor with the arrow keys and type a line (herdr-app#1752) | The mark of the input language shows at the cursor and goes with it |
| JD2 | With a hardware keyboard, Option set to Alt, press Option-P in Claude Code (herdr-app#1321) | Its model picker opens; no `π` is typed |
| JD3 | Dictate a sentence into a prompt with a dictation keyboard of another maker (herdr-app#203, review 13769222693) | The sentence arrives once and whole |

## Copied files, TIFF and HEIC (herdr-app#1867, #47, #629, #810, App Store review 9918424168, physical iPad)

Host tests read files and TIFF pictures for real, but stand in for the iPad's
pasteboard, for UIImage and for SSH. What Photos, Files and the screenshot
editor write is taken from what is known of them. Run each row at a shell
prompt of a Herdr 1 and of a Herdr 2 host, unless it names one.

| # | Do | Expect | Result |
|---|---|---|---|
| PF1 | In Files, copy a PDF of about 1 MiB with spaces and Japanese in its name. In yebisu press Paste, then Command-V, then Control-V in an agent's pane, then **Paste image** | `Sending files`, then one path at the prompt, spaces escaped, no Return. It ends in the file's own name on Herdr 2 (`pasted-file.pdf` when iPadOS does not give the name) and in `file-1.pdf` on Herdr 1. The file there has the same `sha256sum`. iPadOS asks at most its own paste question, and none before the Paste | Pending |
| PF2 | Copy in Photos and paste: a JPEG, a HEIC photo, a portrait HEIC, a Live Photo and two photos at once. Copy a screenshot from its thumbnail and one from Photos, and paste each. Do the same with the build before this one | Both builds paste the same: one upright PNG, named `paste` on Herdr 2 and typed by the bridge on Herdr 1. Never `IMG_….HEIC` or `file-1` | Pending |
| PF3 | Paste into an agent: a HEIC photo copied in Files, and an app's TIFF-only copy | Each is an upright PNG on the host; the agent describes the right picture | Pending |
| PF4 | Copy three files at once in Files, one of them a text file and one a JPEG, and paste; then ten; then eleven | One paste with the paths in the order of Files, one space between them; the JPEG is identical. Eleven: `Paste refused: 11 files; 10 at most` | Pending |
| PF5 | Copy and paste: a folder; a Pages document that is a package; a file of 3 MiB and one of 6 MiB; a 100 MB video; an empty file; a file that was deleted after the copy | Nothing is typed. A notice over the terminal names the file and the reason for 8 seconds, also in a narrow window. The 3 MiB file is refused on Herdr 2 only (`is too large; 2 MiB at most`) and pasted on Herdr 1. A Pages document stored as one file is pasted | Pending |
| PF6 | Copy an iCloud Drive file with a cloud badge and paste, once online and once in Airplane Mode with the host over a USB or LAN link that stays up | Online the path comes after the download and the app stays responsive. Offline a notice within 30 seconds says that it is still in iCloud, is not downloaded or cannot be read; nothing is sent | Pending |
| PF7 | Copy a PDF and a file with an extension that no app knows (`a.xyzzy`) together, and paste | Either both arrive, or `Paste refused: iPadOS does not offer the contents of a.xyzzy` and nothing is sent. Note which | Pending |
| PF8 | On a slow link, paste several files and switch the pane, then the host, then lock the iPad, each during its own paste | `Paste cancelled: the terminal changed`; at most the file being sent arrives, no path reaches any pane, and a fresh paste works afterwards | Pending |
| PF9 | On Herdr 1, paste ten files of 4 MiB over a link of about 5 Mbit/s, and scroll and type meanwhile | Scrolling works while they are sent, and what was typed follows the ten paths, though it takes longer than a minute | Pending |
| PF10 | Copy text, rich text from Notes, and a link in Safari, and paste each | As before: the text, the address; a link that has no text is refused, with the notice | Pending |
| PF11 | Copy a PDF in Files, open a message and tap Paste | `A message takes text and pictures. Paste files into the terminal`; a file in iCloud is not downloaded | Pending |
| PF12 | Copy and paste each: a contact, a calendar entry, a place in Maps, a password from a password manager, a picture in Safari, a photo and a video together in Photos, and a PDF whose name has a point before its last digits (`report v1.2`) | Text when the app gives text, one PNG for the picture, otherwise a file such as `.vcf` or `.ics` with its own name; a password is never a file on the host. Note the types when something else comes, and whether the video of the pair is left out without a word. The PDF ends in `report v1.2.pdf` | Pending |

## Copy lines from Changes (herdr-app#62, physical iPad)

Open Changes from a space's menu and choose a file with added and removed
lines, one with tabs, and one longer than the screen.

| # | Do | Expect | Result |
|---|---|---|---|
| CC1 | Hold a line with a finger for half a second, move down and lift | The line is marked while the finger is down, then every line up to the finger. After the lift a bar says how many lines there are; nothing of it shows before | Pending |
| CC2 | Tap Copy and paste in Notes; then choose only removed, only added, and both kinds | The code without + and -, tabs as tabs; with both kinds each line has its sign, and the bar says `With + and -` | Pending |
| CC3 | Hold a line and move to the lower and the upper edge, and stay there | The list goes on by itself, at a speed one can stop at a line with, and the marked lines follow | Pending |
| CC4 | Flick and drag the list with a finger, also sideways on a long line | It scrolls as before and marks nothing | Pending |
| CC5 | With a trackpad press and drag over lines, then ⌘C on the hardware keyboard; again, then Escape twice | ⌘C copies and the bar goes. The first Escape ends the marking, the second closes Changes. The terminal behind got nothing | Pending |
| CC6 | The same in a narrow window (Split View), in portrait, and in a light theme | The bar fits, is not over the marked lines where there is room, and the marked lines read | Pending |
