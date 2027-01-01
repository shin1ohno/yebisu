# What the owner checks on a real iPad (29.5 minutes)

Linux tests and the Simulator cannot show what is here: the Japanese input of a real iPad, the microphone, the photo
picker, a finger, sleep, and real SSH, whose calls are compiled for the iPad only (`parity/accepted-now.md`). The steps
were chosen by two questions: what hurts daily use most when it is wrong, and what is held least by tests.

Written on 2026-12-25 against commit 0a733ba8. **None of these steps has been run yet.** The minutes are estimates for a
step that passes. When a step fails, write down its number and what you saw, and go on; do not look for the cause. The
results then go into the rows named here.

**Do not start with a build of 0a733ba8.** Read in the code, not run: a Herdr 2 tab opens at the computer's size, and until
it has the iPad's size nothing you type there leaves the iPad, a Compose message neither. `TerminalInput::sync`
(`terminal_input.rs:196-204`) waits for a frame of the iPad's size, and only a key that arrives would ask for that size
(`core/keep.rs`). The build must hold the repair; steps 1 and 11 show whether it does. If a letter does not appear in a
Herdr 2 tab, write that down, tap `Fit to iPad` at the bottom right, and go on: the letters then arrive.

If there are only 15 minutes: steps 1, 3, 4, 5, 7, 13, 14, 16 and 17 (13 minutes); read the answer of step 7 at the end.

"Row" names a row of [device-check.md](device-check.md) unless another file is named. "Part" means that the row asks for
more than the step does, so it stays open.

## Before you start (once, about 15 minutes, not counted)

| | Prepare | Why |
|---|---|---|
| a | A TestFlight build of this work, installed **over** the yebisu you use. Never delete yebisu first: its hosts and keys would be lost | Step 1 checks that nothing is lost. TestFlight builds come from `main` only ([testflight.md](testflight.md)), and on 2026-12-25 `main` does not hold this work yet. The build holds the repair named above |
| b | One Herdr 1 host and one Herdr 2 host, both saved and trusted in the old build. The Herdr 2 computer also answers at a second address, for example LAN and tailnet, and runs no Herdr 1: Connect opens Herdr 1 first where both run | Steps 1, 2, 8, 9 |
| c | On paper or on the computer's screen: `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` of the Herdr 2 computer | Step 2 |
| d | On Herdr 2, one space with three tabs: `work` with two panes side by side (a shell on the left, the script `busy.sh` below on the right), `agent` with Claude Code, and `wide` with `vim -c 'set mouse=a'` on a scratch file. The official app on the computer is open and shows `wide` | Steps 1 to 18 |
| e | Claude Code in a pane of the Herdr 1 host. When an agent asks whether it may read a picture you sent, allow it once | Steps 7 to 9 |
| f | In Photos: a portrait photo taken with the camera (HEIC), a landscape one, two screenshots. As the very last thing copy one of the two screenshots there, and copy nothing else before step 8 | Steps 7, 8 |
| g | iPad Settings: Dictation on (General › Keyboard), an English, the romaji and the kana keyboard added, and the language you will speak **first** under General › Language & Region. Dictate in Compose takes the first language there that Apple's recognizer knows, not the keyboard's (`choose_locale`) | Steps 3 to 6 |
| h | yebisu Settings › Connection › Return: Automatic; the other settings as you use them. The iPad unplugged; note the battery's percentage | Steps 16 to 19 |
| i | The hardware keyboard within reach, but **not** attached | Step 13 |

The scripts, in the home folder of the Herdr 2 host:

```sh
# busy.sh: a clock and long output, for the whole half hour
n=0; while :; do n=$((n + 1)); printf '%s %s 日本語の行\n' "$(date +%T)" "$n"; sleep 0.05; done
# pic.sh: a red picture of 8 x 4 cells, then 300 lines
printf 'a\n\033_Ga=T,f=24,s=1,v=1,c=8,r=4,i=1;/wAA\033\\\nb\n'; seq 1 300
# edge.sh: the cursor two columns before the right edge
printf '%*s' "$(($(tput cols) - 2))" '' | tr ' ' .; cat
```

## Part 1: fingers and the software keyboard (18 minutes)

### Connections and trust, first half

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 1 | 1.5 | Open the updated yebisu. Open the Herdr 1 host and type `ls`, then the tab `work` on Herdr 2, and type `ls` there. | Every host, name and setting is still there. No question about a host key and no new key for this iPad. Both terminals draw and answer once. In `work` the button `Computer's size, … × …  Fit to iPad` goes with the first letter. | SSH options D0 (without the port forward); WT2 (software half); testflight.md, the owner's check after an upload (line 60) |
| 2 | 2 | In Hosts tap Add host. Type the same user at the second address of the Herdr 2 computer, tap Scan, compare the fingerprint with c, tap Trust key and then Connect. | The whole fingerprint is the one of c, and nothing signs in before Trust key. Then it connects, and the computer is still **one** host row with each space and agent once; the Hosts sheet lists both addresses. | P2 4 and 5; W1 |

### Japanese input, software keyboard

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 3 | 1 | In `work`, left pane, run `cat`. Type `にほんごのてすと` with the romaji keyboard, convert, confirm, Return; then `かな` with the kana keyboard. | The underlined text stands on the terminal's cells above the key row. Nothing arrives before you confirm; then each word arrives once. | P9 3 (part), #276 LD2 (part) |
| 4 | 1.5 | Tap Compose in the status bar. Write a Japanese text over three rows, converting on each row, and tap Send while the last word is still underlined. | The underlined text and the caret stay in view on every row. The terminal behind stays empty until Send; then the whole text arrives once, the last word too. | Compose: "Japanese, software keyboard", and the Send half of "hardware keyboard" |

### Voice

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 5 | 1.5 | Compose, Dictate; allow both questions. Say a sentence, wait two seconds, say another, correct a word with the keyboard, then Send. | While it listens the button says Stop dictation. Both sentences stay, in the language you spoke. The orange dot goes when you type, and the button says Dictate again. | Compose: "Dictation" (part); features.json F15 |
| 6 | 1 | With the microphone key of the software keyboard, dictate two lines into `cat`, with "new line" (in Japanese 「改行」) between them. | The preview stays on one row, each line arrives once, and yebisu does not close. | Typing #1692; Compose: "Keyboard dictation" (part) |

### Photos

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 7 | 2 | In `agent` (Herdr 2) tap Compose, then Photo. Type a word in the picker's search field, clear it and tap the portrait photo. Tap Photo again, choose the landscape one and Add. Tap Photo a third time and swipe the picker down. Write "describe both", Send. Do not wait for the answer. | The first picker closes at the first tap; the later ones let you choose several. After each the keyboard comes back, and the swipe adds nothing. Both pictures are upright in the sheet. The agent gets one message with two paths and starts; its answer, which you read in step 15, describes the right pictures. | Compose: "Photo" on Herdr 2 (part); features.json F13 |
| 8 | 1.5 | On the Herdr 1 host's agent tap Compose, Screenshot, choose the one you did not copy, then Paste; write "describe both, then count to 3000, one number per line", Send. | Screenshot shows screenshots only, and one tap chooses. Both files arrive on Herdr 1, the agent describes them and starts to count. | Compose: "Screenshot", "Photo" on Herdr 1 (part) |

### Swipes and taps

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 9 | 1.5 | Go back to `work`. In AGENTS swipe the counting Herdr 1 agent to the **left** over most of the row, and the finished Herdr 2 agent to the **right**. Then open Inbox and scroll the list with a finger that starts on a row. At its top pull the list down until it says `Release to search`, let go, and tap Cancel. | The row follows the finger. Left: that agent stops, the row says `Esc sent`, and the terminal in front stays. Right: the blue dot goes. Scrolling runs nothing. The pull opens the search, and nothing opens by itself. | IN1, IN2, IN4, SP1 (parts) |
| 10 | 2 | Swipe across the free part of the tab row, left and right. End `cat` with ctrl and c of the key row and run `sh pic.sh`, flick back up to the red block and stop the page with a finger; then hold a word, drag along the row, lift and tap Copy. | One swipe, one pane. The red block stands between `a` and `b`. The page stops under the finger, and nothing is typed or marked. After the lift there is one menu only, and the marked cells are the ones under the finger. | PI1, PI2 (part); "Finger drag selection" (scrolling and catch); selection-device-check.md HW1; TS1 (finger) |
| 11 | 1.5 | Open `wide`, only look and tap a word; then type `x` once. Then tap the small map on the current tab, tap `work` in it and then its left pane. | The tab is drawn whole with `Computer's size, … × …`, vim's cursor goes to the word, and the window on the computer keeps its size. `x` deletes one character and gives the tab the iPad's size. The map moves with the clock and leads to that pane. | WT1, WT2 (software half), PM1 and PM2 (parts) |

### Keys and shortcuts, key row

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 12 | 1 | In `work`, left pane, run `cat -v`. With the English keyboard tap ctrl, then a; with the kana keyboard tap ctrl and confirm `かな`; flick the arrow key to each side and hold it once; tap the key that hides the keyboard, then the terminal. End with ctrl and c. | `^A` once, and ctrl is no longer lit. `かな` as it is. One arrow for a flick, more while you hold, none after the lift. The first tap brings the keyboard back. | KE1 (part), KE3, LD6 (part), RK8 (only the way of Settings › Input › Start a selection that you use) |

## Part 2: attach the hardware keyboard (5 minutes)

### Japanese input, hardware keyboard, and the place of the candidates

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 13 | 2 | At the prompt in `work` type `echo ab`, go back one character and type `きょうはにほんごをにゅうりょくする`; press Space, go to a middle clause with the arrow keys, choose another candidate, Return. Type `いま`, convert, go on with `どういう` without confirming, Return. Press Control-C, run `sh edge.sh` in English, then `にほんご`, Space, Return. Control-C ends the script. | The candidates open at the clause you are in and never cover the text. `b` moves aside and stands right after the text at the end. At the edge the text moves left by whole cells, and nothing shows in the right pane. Each text arrives once, `今どういう` too. The mark of the input language stands at the cursor. | P4 5; Typing #1140 / #275 / #700, "Composition at an edge", #1461; JD1; issues.json #1487 |
| 14 | 1 | Stay in Japanese and do not touch the input source. Type `ka` and Escape after each of these: open and close Settings; go to the other pane and back; ten seconds on the Home Screen. | An underlined `か` every time, at the first key; Escape takes it away and nothing of it arrives. After the Home Screen there is no Connecting. | Typing #556; R3 4 (part); background-grace-device-check.md 1 |

### Keys and shortcuts, hardware keyboard

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 15 | 2 | In `agent` type `a`, Shift-Return, `b`; press Control-V (the word from step 10); hold Backspace for two seconds. Then ⌘T, ⌘D, ⌥⌘←, ⇧⌘↩ twice, ⌘W and Close pane, ⌘1. | The answer of step 7 fits the photos. Two lines and nothing sent; the word once; deleting ends when you lift. Each shortcut acts once, ⌘W asks first, and no letter of a shortcut reaches a terminal. | Enter 6, RK6, P7 2 and 3, N panes 2, 3 and 5 (parts); RK2 |

## Part 3: away and back (6.5 minutes)

### Coming back from the background

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 16 | 2 | In `work`, left pane, press ⌘E and write a line. Lock the iPad for one minute, unlock it, wait until the terminal behind the sheet moves again, then tap Send. | It connects without a tap, and the clock runs again within seconds. The line is still in the sheet and arrives once, in the same pane. | CF4; Compose: "Away" (part); background-grace-device-check.md 3 (part) |
| 17 | 0.5 | Force quit yebisu, open it, force quit it again within ten seconds, and open it. | It connects by itself both times, and `The last launch did not finish` never shows. | G3 |

### Connections and trust, second half, with a long text

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 18 | 3.5 | Open Compose in `work`, then turn Airplane Mode on in Control Center (Wi-Fi off, Bluetooth on). For two and a half minutes write `きょうはいいてんきなのでさんぽにいきます` again and again over three rows, with Space, arrows and Return. Turn Airplane Mode off, touch nothing until it is connected, then tap Send. | On every row the candidates stand at the clause. Return confirms and adds no line; the next Return adds one. The status bar turns to Disconnected, and about ten seconds after the network is back it is connected without Reconnect. The text arrives once. | N1 and N2 (2.5 minutes in place of 4); Compose: "Japanese, hardware keyboard" |

### Memory and heat

| # | Min | Do | You must see | Row |
|---|---|---|---|---|
| 19 | 0.5 | Feel the back of the iPad and look at the battery. In iPad Settings open Privacy & Security › Analytics & Improvements › Analytics Data. | yebisu never closed by itself in the half hour, and the iPad is warm at most. No file of today begins with `yebisu`. Write down the percent of battery used, and the name of a `JetsamEvent` file with a time in this half hour, if there is one; do not read it now. | PI5 and the ship gate of scrollback.md (small parts); HT1 |

Sum: 18 + 5 + 6.5 = 29.5 minutes, 19 steps.

Afterwards you may delete the second address of step 2 in Hosts; the computer stays under its first address.

## Left out, for a later day

No step above settles what is here, and device-check.md has no recorded pass for it. The first three lines come first on
the next day.

| Left out | Rows | Why not in this half hour |
|---|---|---|
| What waits in branches | `wip/p-terminal`: a tap on an answer or button of a program (review 14733968688), the scroll thumb (#277), a tap that hides the keyboard (#1173), output drawn as it arrives (#794, #699), one new size after a window moved (#2140, #1293), the size back to the device in use (review 14501267525). `wip/p-layout`: a pane dragged by its top edge (#2059), Back and Forward (#1653), typing held when another client moves the focus (#883). `wip/p-spaces5`: PF1 to PF11. `wip/p-machines2`: a selection dragged past the edge (#183), Command-A over the history (#871), copy mode (HW8 of selection-device-check.md), files of the host in a sheet (#958, #452, #1577) | Not in commit 0a733ba8. The first two branches add no row to device-check.md, the last one only HW8; rows are needed when they land |
| A changed host key is refused | P2 7, P5 6, SSH options D11 | Needs an SSH server whose key may be changed. The rule has host tests (`issue_100_a_changed_key_names_the_way_out_and_stays_refused`) |
| Files copied in Files, other pictures | P1 to P8 of "Paste files copied in Files", P8 / M5 4 to 6, SH1-154, RK7, PI3, PI4, PI6 | Many file types, sizes and slow links; needs its own sitting. PF1 to PF11 will replace P1 to P8 |
| Jumps, key aliases, forwards, host edits | SSH options D1 to D10 and Perf, D0's port forward and the owner checks of port-forward.md, W2 to W7, C1, C2, L1 to L4, PC1 to PC8, HN1 to HN3, R1 to R3 of "Which hosts answer", H1 to H3 | Each needs hosts or a second iPad set up for it. The rules have host tests; one real way in is steps 1 and 2 |
| Failures made on purpose | CF1 to CF3, CF6 to CF9, N3, N4, E1 to E3, G1, G2, G4, G5, P5 3 to 5, 7 and 8, R3 2 and 3, P9 review 1 to 4, issues.json #494 | Rare, and slow to bring about: hosts off, old versions, Local Network off, a process ended from a Mac |
| First run, erasing keys, the change from the old app | F1 to F3, Typing #269, P2 1 to 3 and 6 to 8, P11's key exchange | They need a fresh install or destroy the keys in daily use |
| Agents after a host restart | R1 to R3 of herdr-app#99, S1 to S4 | The host must be restarted |
| More of Compose | "Keyboard", "Spelling" (issues.json #1498), "One paste", "Held keys and quick taps", "On its way", "Little room", "Quote", "Undo", a notification sound after dictation, refused permissions | Host tests hold the rules, with real touches through GPUI's recognizer; the daily way is steps 4 to 8, 16 and 18 |
| More of the maps and the computer's tabs | PM3 to PM7, WT3, WT4, OD1, OD2 | The daily way is step 11 |
| More of the key row and its editor | KE2, KE4 to KE8, SW1, SW2, #229 K1 to K8, LD1, LD3 to LD5, LD7, LD8 | Set up once or off by default; split and floating keyboards and an iPad mini need their own sitting |
| Split keyboard on an iPad mini, stretched window | #277 I1 to I4, "Known limit: stretched window" | Another iPad, or a beta iPadOS |
| Composing while the target changes | P4 6 to 10, R2, R4, R5, P7 5 to 8, P8 second review, Typing #555, #2078, "Long conversion", "Composition and the keyboard", all of sh1-156-device-check.md | The moment is too short to hit by hand. Host tests set the exact order; what they cannot show is UIKit's own order |
| Japanese for 30 minutes without a break | Typing #562 | Takes the whole half hour. Daily use shows it |
| Other languages, layouts and input methods | RK1, RK3, RK4, Typing #1940, #93, #231, #392, #239, #766, #1252, #1128; issues.json #4, review 11048544912; a dictation keyboard of another maker (JD3) | Need Korean, Chinese, Vietnamese or German input, or SKK |
| Trackpad, mouse and Pencil | RK5, all of "Pointer selection", SH1-152 2, P8 review repairs, secondary click | Needs a trackpad or mouse; a host test sends the same events |
| Links | Option B D1 to D6, terminal-links.md O1 to O6 and O9 | Touch and hold was in yebisu before this work, and the rules have host tests. O7, O8 and O13 wait for the owner's yes to `yebisu://`, O10 and O11 for a build with a fixture |
| More of selection and the edit menu | selection-device-check.md HW2 to HW7, the rest of "Finger drag selection", P8 / M5 1 to 3 and 7, SH1-150, SH1-151, SH1-152 1 and 3 to 14, SH1-153, RK9 | In yebisu before this work; step 10 takes the most used way |
| Search, Find and the palette | #138 D1 to D17, P13, command-palette.md, Typing #196 | Simulator checks exist for the fields; a failure there loses a search, not text |
| More keys | P4 2 to 4, P7 4, R6, P8 extra-modifier regression, Enter 1 to 5, JD2, Typing #1795, #1217, #890, #891 | Rare chords or settings; Enter 1 to 5 also need a Mac |
| Settings and looks | P10, P11, P15, "Terminal font" 1 to 4, SH1-157, VoiceOver | Cheap to notice in use and easy to set back. The font list (step 4) is still switched off |
| More splits, narrow windows, the Mac | N panes 1, 4, 6 to 8, P9 4 to 8, IN3, IN5, mac-check.md | The daily splits are in step 15; the rest needs a Mac or Stage Manager |
| Notifications and sounds | W4, p14-notifications.md, p14-native-qa.md | The banner is off until you turn it on in Settings › Notifications |
| Time in the background, in detail | background-grace-device-check.md 2 and 4 to 7, SH1-155, CF5 | Needs the log, a second host or a monitor; steps 14, 16 and 17 take the daily ways |
| Long memory runs | PI5 for ten minutes, scrollback.md "Ship gate" | Needs measuring tools on a Mac; the tool that drives it is not finished |
| The first screens of the project | P0, P1, P3, P4 1, 11 and 12, P5 1 and 2, P6, R1, SH1-146 / SH1-147 | Written for the first builds; the steps above use what is left of them |
| Reports still open that name a device | issues.json #1567, #1802, #1964, #2056, #2136 | Not repaired or not complete yet; a check comes with the repair |
| Idle window, heat without use, the rest of the swipes | ID1 (#1857), HT2, TS2, TS3, SP2 | ID1 needs Display Zoom changed or an external display, HT2 takes 20 minutes |
| A web page beside the terminal | web-view.md | Designed, not built |
