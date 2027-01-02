# What is still open, and who must act

**Written on 2026-12-25 and not brought up to date since.** All four branches under "Waits to land" have landed, and the fault
named below is repaired. The owner answered on 2026-12-25: herdr-gpui may be changed for the SSH connection (F31, F33), if
host-key checks are not weakened and passwords are neither stored nor logged. The list is made anew when the lanes are done.

As of 2026-12-25, commit 0a733ba8, with the branches of 13:45 UTC. "Open" is a row of `issues.json` or `reviews.json` that
applies and has no `state`, or a row of `features.json` whose `now` is not "yes". Numbers are issues of herdr-app, `R` is
an App Store review, `F` is a row of `features.json`. Each open row is counted once, where the next step is; a second step
is named in the text.

## Counts

| Group | Issues | Reviews | Functions | Rows |
|---|---|---|---|---|
| Waits to land (written, in a branch) | 100 | 3 | 1 | 104 |
| 1 You decide | 57 | 6 | 1 | 64 |
| 2 A pinned dependency must change first | 58 | 5 | 2 | 65 |
| 3 Only a Mac or an iPad can settle it | 19 | 3 | 2 | 24 |
| 4 Not written, or not seen in this repository | 104 | 5 | 2 | 111 |
| 5 In no group: the code is there, the record is not | 34 | 6 | 0 | 40 |
| 6 Answered already by a rule or by your request | 2 | 0 | 0 | 2 |
| **All open rows** | **374** | **28** | **8** | **410** |

38 of the 46 functions are "yes". Without the rows that wait to land, 306 rows stay open.

## A fault that no record names

Read in the code of 0a733ba8, not run: a Herdr 2 tab opens at the computer's size, and as long as it has that size nothing
typed in it leaves the iPad, a Compose message neither. `TerminalInput::sync` (`terminal_input.rs:196-204`) lets input go only
when the frame has the iPad's size; the tab takes that size only when a key arrives (`core/keep.rs`). The tests of
`core/keep_tests.rs` send the key past that gate. A text Paste waits there too; a tap on Fit to iPad gets through. Commit
2c5fd08 did not keep the computer's size, so this takes something away that yebisu had. `QUEUE.md` asks lane terminal for
the repair; no branch here has it. It comes before every row below, and F23 is right only after it.

## The five answers that would help most

1. **May the four pinned repositories be changed?** (herdr-gpui, herdr-uikit, gpui-pre, yebisu-modhost). A yes opens the
   65 rows of group 2, with F31 and F33. Without it nothing from the Files app can be picked or dropped, and nobody can sign
   in once with a password.
2. **May AGENTS list an agent that reports no status, as "Unknown"?** It answers 15 issues, more than any other question
   about how yebisu behaves.
3. **May the interface have more languages, and may a translation ship before it is complete?** 6 issues and a review.
4. **May yebisu register `yebisu://`?** It is built and tested; one commit closes 2 issues.
5. **May keys typed while a terminal is still connecting be sent when the same terminal comes back?** (#2152) Today they are
   lost without a word; it is one report, but it can happen every day.

Next would be picture files that a program names on the host (3 issues).

## Waits to land (104)

These have tests in their branch and need no decision, unless group 1 names their default.

- `wip/p-terminal` (47 issues, 3 reviews): 8 22 30 66 138 160 212 226 273 277 292 417 512 604 653 661 694 699 756 794 851
  875 905 937 957 985 1048 1121 1166 1173 1218 1240 1293 1457 1493 1689 1700 1737 1759 1830 1836 1837 1844 2057 2106 2140
  2145, R14501267525 R14733968688 R14829732830.
- `wip/p-layout` (40 issues): 208 618 631 655 855 883 981 1003 1044 1107 1210 1243 1251 1260 1399 1401 1455 1477 1513 1517
  1568 1589 1593 1596 1604 1606 1639 1648 1766 1791 1875 1901 1933 1942 1960 1976 1980 2000 2059 2069.
- `wip/p-machines2` (11 issues, 1 function): 73 183 228 259 452 871 958 1049 1188 1287 1577 F28. The files of a host in a
  sheet, a selection past the edge of the screen, Command-A over the history, and copy mode. F28 was checked there with a
  real herdr-core 0.1.13.
- `wip/p-spaces5` (2 issues): 47 1867. Afterwards an iPad must show which types the Files app puts on the clipboard and that
  iPadOS decodes HEIC.

#1309 (group 1) and #1653 (group 2) are also built in `wip/p-layout`; they need the answer or the change named there.

## 1. You decide

### 1a. Questions that an open report waits for (64 rows)

"Yes" and "no" answer the question as it is written. Order: how many reports it settles, then daily use.
`QUEUE.md` names 305, 755, 804, 1198, 1406 and 1707 as questions of lane terminal, whose next 17 commits are in review; I
could not read them.

| Question | Today | I recommend | Settles |
|---|---|---|---|
| List an agent that reports no status, as "Unknown"? | It is left out: no status means a plain shell (`shell/sidebar_status.rs:71`) | Yes, for programs yebisu knows by name; shells stay out. QUEUE.md says lane inbox has written it | 98 109 125 158 343 442 488 538 613 736 785 826 921 1131 1711 |
| More languages, also when a translation is not complete? | English only (`i18n.rs`) | Yes, Japanese first; what is missing shows in English. Chinese and Korean need a person who reads them | 187 525 1096 1126 1559 1576 R10377248072 |
| Fetch a picture file that a program names on the host (Kitty `t=f`)? | Refused; only data in the command is read (`core/pictures.rs`) | Yes, regular files with a size limit; the program could read the file itself, so it learns nothing new | 302 1724 1944 |
| Send keys typed before the terminal is connected, if the same terminal comes back within 10 s? | They are dropped without a word (`docs/p8-contract.md:94`) | Yes; for another terminal they are dropped with a notice | 2152 |
| Register `yebisu://`, so that a link brings one terminal to the front? | Built, not registered (`deep_link.rs`) | Yes; it never types and never connects. First put the boot into links to unnamed terminals | 1712 1826 |
| Open `cursor`, `vscode`, `vscode-insiders` and `zed` links after a tap on the link card? | Refused; the card shows and copies them | Yes, only these four; every other scheme stays refused | 938 2115 |
| Keep folder and session id of running agents on the iPad, so that Resume names the exact conversation? | Resume types a fixed command and only in the same folder | Yes; it holds no secret and stays on this iPad | 429 974 |
| Show "Background" between Done and Idle for an agent that only waits for its own background work? | It shows as Working for hours | Yes; Working should mean that you wait for it | 1228 1647 |
| Draw right-to-left text in its own order by default? | Letters stand in the wrong order | Yes; it changes only rows that hold such letters. QUEUE.md: lane terminal has the setting, off | 804 1198 |
| Make a light set of colours? | Dark only; the system's parts are dark too | No, not now: a second palette for every surface. Later it also brings light themes to the palette | 84 1093 |
| A coloured mark for a space or a machine? | No colour; Herdr sends none | One small mark for machines, none for spaces: two marks per row make the calm list busy | 266 1224 |
| A pointer's press reaches a program that reads the mouse with Control held, or always? | Only a tap's press and release (`wip/p-terminal`) | With Control. "Always" would take away the drag that selects text today, which your request rules out | 1406 |
| Watch Only: the terminal refuses keys and Close until Take Control? | An opened tab is only watched until the first key | Yes, on Herdr 2; Herdr 1's protocol cannot do it | 1707 |
| Command-C without a selection: send nothing, or a key to programs that ask for it? | Nothing is sent | Nothing; a program would get a key nobody meant | 216 |
| Show typed characters before the host answers? | Shown after the answer | Yes as a setting, off by default; a wrong guess flickers | 305 |
| Moving mark for working agents on by default? | A still dot; `wip/p-terminal` has a turning ring, off | Off: less movement, less battery. The setting stays | 1002 |
| Save a host file to the iPad with the share sheet? | Not possible | Yes, from the file view only. Then herdr-uikit needs the sheet | 1705 |
| Edit and write host files from Changes? | Read only | No, not now: an agent may change the same file at that moment | 62 |
| May Add host run Herdr's installer after a tap? | It shows the command to copy (`shell/hosts_sheet/install_guide.rs`) | Yes, with the whole command shown first and only after Trust | 1505 |
| May yebisu run its own fixed `wsl.exe -d <distro>` command? Q1 of `docs/ssh-options.md:29` is silent on it | Not possible | Yes, the distro only from the host's own list. Then herdr-gpui's sign-in check needs the distro | 153 |
| A page of a forwarded port beside the terminal (about 4.5 working days for a person)? | Safari opens it; the forward pauses when yebisu leaves the screen | Later. If yes: only the forward's own address, no other site (`docs/web-view.md`) | 853 R9039121340 |
| May a signing key live outside the Secure Enclave (a key file, P-384, RSA)? | Only the iPad's own P-256 key | No: the private half would be in the app's memory. "Copy setup command" covers most uses | 1722 R1350604254 |
| Face ID before the key signs: may a reconnect in the background wait until you unlock? | No Face ID | Yes, as an option; it signs nothing while locked. Needs both forks | R13033855070 |
| Send a saved sudo password although an imitation of the prompt cannot be told apart? | Not possible | No, until herdr-core reports that a terminal does not echo | R13408590621 |
| May a host use the iPad's key by agent forwarding? | Refused; `-J` reaches further hosts | No: root on that host could sign in elsewhere as you | R13597859198 |
| Accept the Keychain service `com.shin1ohno.yebisu.host-variables` for a host's environment variables? | Built and switched off (`wip/p-layout`) | Yes; variables often hold secrets | 1309 |
| A picture behind the terminal? | One plain colour | Yes, off by default. QUEUE.md: lane terminal | 755 |
| Your own rules that make words such as PROJ-123 links: written in Settings, or none? | None | In Settings, never from the host, which could then choose the target | 1645 |
| A saved choice that hides spaces, also when an agent in one waits for you? | Groups fold, and no agent that waits is hidden. Your decision of 2026-11-20 is about the order of agents (`shell/sidebar_status.rs:122`), so it does not answer this | No; a filter that still shows waiting agents needs no answer | 1666 |
| Draw Mermaid diagrams, for about 48 new crates? | The source is shown as a code block | No; the cost is high and the report is about mods | 1400 |
| Tailscale inside the app (a Go library and a second device per iPad)? | The system VPN works | No | 1760 |
| Which signing method for an IPA on GitHub Releases? (`docs/ipa-signing-options.md`) | TestFlight only | TestFlight only for now; notes and tags can start without it | 395 |
| Accept that looking at a Herdr 1 terminal still resizes it (F23)? | Herdr 2 keeps the computer's size (but see the fault above), Herdr 1 does not | Accept; Herdr 1 sends a client only what fits the size it asked for, and AGENTS.md says "Do not modify Herdr" | F23 |

### 1b. Defaults chosen without you

No open row waits for these. Silence keeps them; name the ones you want changed. (L) marks one that is not on `wip/owner` yet.

- **Alerts.** Delivery "Off" does not silence Herdr 1's own sounds; Herdr 2's alerts make none. Muted agents still count in
  the badge, and a repeated bell counts once a minute (L, inbox).
- **Typing.** Page Up and Page Down go to the program (L). In an agent's pane Control-V pastes the iPad's clipboard. A held
  key in Resize mode resizes once. A composition at the right edge moves left and does not wrap. "Pane keys in Vim" is
  on Herdr, not on Vim.
- **Clipboard.** Any pane of the tab on the screen may copy. "Programs read the clipboard": Never.
- **Compose.** Drafts are only in memory, because they can hold secrets. Quote puts text of another pane into the draft of
  the pane in use.
- **Closing and starting.** A look at a helper asks before it ends. Closing a space goes to the last used one of the same
  machine. After one launch that did not finish, the next opens nothing by itself (#2123 proposed two).
- **Hosts.** The list goes to another iPad by copy and paste, not by iCloud. The shell chosen for a host is in a plain file (L).
- **Look.** Contrast of at least 3:1 is always on, there is no colour editor, and "Typing pulse" is off. The cursor looks as
  before until you choose its shape or blink (L). No full-screen switch hides the tab row and the status bar (#2106).
- **Layout.** The top 21 pt of a pane's frame moves the pane, and there are four new default keys (L). Worktrees are not
  nested when two spaces share a checkout (L, inbox).
- **Mods.** A mod's own key needs Control with Shift or Option. Zero-width letters show as signs, also the one Persian needs.
- **Links.** `/tags/C言語` ends at `C`; Japanese right after a host name is kept.
- **Permission texts** for microphone and speech are in `scripts/ios/Info.plist:47-50`.

## 2. A pinned dependency must change first (65)

AGENTS.md says "Do not modify Herdr", and `docs/ssh-options.md:54-58` asks for your decision on every such change. What is
named here as built is on yebisu's side. Paths are those of the pinned revisions. `ssh-client-changes.md` holds F31 and F33.

### herdr-uikit 70a6c3a (35 rows)

| File | Change | Settles |
|---|---|---|
| `platform/mod.rs:249` `prompt_for_paths` | Present a document picker and return copies in the chosen order. Sending files is built. From the host back: #1705 in group 1 | 629 R9918424168 R11353167347 R7760522417 |
| `window/` (new `UIDropInteraction`) | Copy each dropped item into the app and send `FileDropEvent`; text and addresses too | 222 326 389 420 487 732 |
| `window/convert.rs`, key routing | Left and right Option apart; Globe chords; Control with punctuation to a CJK input method first; Caps Lock as Escape; mouse buttons 4 and 5 (used by #1653 in `wip/p-layout`) | 76 1178 1217 1252 1653 R6932082677 |
| `window/requests.rs:28`, `window/scene.rs` | A window that the person opens is closed as `Unwanted`: let the app fill it. Then more than a day in yebisu (one owner for settings, connections and restore) | 367 475 948 1322 1347 1507 |
| `window/text_input/view_class.rs:66`, `window/platform_window.rs` | Give VoiceOver the cursor's row, and publish GPUI's accessibility tree | 68 1802 2056 |
| `text_system/mod.rs:158`, `text_system/fonts.rs:245` | Slant a face that has no italic; find colour fonts by their traits; stem width of small Hangul | 559 652 1906 |
| `window/` (new pinch recogniser) | Pinch to zoom a pane or its view | 249 790 |
| `platform/` (new, PDFKit) | Draw the pages of a PDF. Markdown and pictures of a host's files are built in `wip/p-machines2` | 91 |
| `platform/system.rs:39` `open_url` | Return whether the system opened the address | 585 |
| `platform/pasteboard.rs` | Write `public.html` beside the text | 1585 |
| `platform/scene_delegate/` | A minimal style for the window controls | 1079 |
| `platform/mod.rs`, `renderer/` | Pass `use_display_p3` on to the layer | 2136 |

### herdr-gpui 23a1c60 (16 rows)

| File | Change | Settles |
|---|---|---|
| `herdr-ssh`: `handler.rs`, `exec/legs.rs`, new `install_key`; `sheprd-client/src/ssh/in_process.rs` | Show the approval link of Tailscale SSH; sign in once with a password | F31 F33 |
| `sheprd-core-client`: `wire.rs:9` `Terminal`, `method.rs` | Read `turn`, `reported` and `records`, and write labels. Then read marks are shared with the computer | 264 627 641 1132 1196 2130 |
| `sheprd-terminal/src/cells.rs` | Two columns for an emoji with U+FE0F; underline style and colour | 242 584 |
| `sheprd-core-client/src/method.rs` | `machine.list`, so that a pane of an unreachable machine says so | 1277 |
| `sheprd-client/src/ssh/in_process.rs` | Try again through PowerShell when a Windows host has no `/bin/sh` | 440 |
| `herdr-ssh/src/config.rs:28,55`, `classify.rs` | NIST ECDH, AES-GCM-128 and AES-CTR, and an own error for "no common algorithm" | R1479864748 |
| `herdr-ssh/src/target.rs:84` | User names with letters outside ASCII | 2138 |
| `sheprd-core-client`: `put` | Send a file in parts, with progress and cancel; herdr-core must help for a clean cancel | 1831 |
| `sheprd-client`: method list | `pane.get`, for the session of a Herdr 1 agent | 1667 |

### yebisu-modhost eaa462b (13 rows) and gpui-pre fb53487 (1 row)

No line to a mod runner exists in yebisu yet, so a mod gets nothing from these rows before that line is built.

| File | Change | Settles |
|---|---|---|
| `yebisu-mod-wire/src/message.rs:185` `ActionKind`, `Action` | `Hover`, `Size`, `Visibility`, `TextLayout`, and the tab a tap came from. yebisu queues all of them already | 5 23 597 1123 1155 1372 1652 |
| the same, and `CopyInfo` | A mod's commands and its default keys | 211 385 1806 |
| `yebisu-mod-wire`: `Node` of a TextView | A list of pictures with their sources | 148 |
| `yebisu-mod-wire/src/limits.rs:26` | More than 10,000 rows in a list | 1743 |
| `yebisu-modhost`: publication | A slot under each machine's header | 1924 |
| gpui-pre, and herdr-uikit's renderer | Blur what lies behind an element | 644 |

## 3. Only a Mac or an iPad can settle it (24)

All of these are written, except where the row says so. The iPad rows need a TestFlight build: that needs your merge of the
pull request and your approval of the distribution. The steps are in `docs/device-check.md`. A screen recording of the
official app, about 15 minutes, would replace the tap counts that are now estimated from its public pages.

| Where | What must be seen | Rows |
|---|---|---|
| iPad | Compose: Photo picker and Dictate (section "Compose") | F13 F15 |
| iPad, hardware keyboard | Korean, Vietnamese and Chinese input arrive once and whole, also after 30 minutes and after Return | 93 231 392 562 1940 R14771703970 |
| iPad, hardware keyboard | Control-J to the input method; emoji picker; held Backspace; the hidden keyboard comes back at a tap | 1128 1356 1403 R10018315133 |
| iPad | The list of installed fonts. It is built and switched off (`settings_sheet/view/family.rs`) | 82 |
| iPad and external display | Lock, unlock, display off and on (CF4, CF5); an idle window does not move. #1857 has no row in the list yet | 1768 1857 |
| iPad and Mac | A dictation tool of another maker accepts the terminal | 1567 |
| Simulator | Five drawn-text tests in `SmokeQA+Drawn.swift` (`wip/p-terminal`); no Mac has compiled them | 270 345 844 1022 1069 |
| Simulator | Input source after quick changes of focus; the Simulator test is not written, the iPad step is in the list | 556 |
| Simulator | The terminal draws after each return. The test is there (`SmokeQA+Return.swift`), but no check script runs it, and `wip/p-terminal` had taken it out | 2107 |
| Simulator, iPadOS 26.0 | The app starts. The first run stopped after 36 minutes without a log | R946992656 |

## 4. Not written, or not seen in this repository (111)

### 4a. Given to a lane that works outside this repository (96)

I could read only `QUEUE.md` (the integrator's list, not in this repository) and the work lists of 2026-12-24 about these,
not the code, so I cannot say which rows a lane has finished. "Done there" and "in work" are what `QUEUE.md` says of a
whole list.

| Lane | What | Rows |
|---|---|---|
| inbox (45 commits, not merged) | Alerts: no frame that says "Disabled" when alerts are off, a choice of corner, joined and delayed alerts, a stronger edge, mute one agent, badge on the icon, bell, OSC 9 and 777, a helper that waits, a false "finished" during compaction, a tap after a return, no repeated sound | 74 312 397 419 430 552 749 999 1021 1026 1601 1780 1789 1808 R14508582021 R7773661454 |
| inbox | Rows: status at once and not after up to 1 s, an ended agent leaves the list, a row does not move under you, message, badge and program of a terminal, exit code, more icons, menu at the window's edge | 214 330 379 502 693 767 773 814 918 1508 1597 1981 |
| inbox | Lists: order and menu of machines, worktrees under their repository, move with the keys, name beside the rail, find a saved host, more search words, hide an agent in the + menu | 573 724 857 863 1163 1824 1947 R12491498136 |
| inbox | Right already by reading; only a test is missing | 151 448 685 852 879 1039 1278 1371 1565 R14849838548 |
| layout ("done there") | New space (Command-N) on the machine in use, also on Herdr 2; a number past the last tab goes to the last one | 165 184 300 |
| layout ("done there") | Panes: even sizes, swap, rotate, presets, larger or smaller, split along the longer side or to the left and up, fade the others, moving preview, menu on a mod's pane | 541 542 551 758 836 910 1060 1408 1516 1535 1873 2038 2095 |
| layout ("done there") | Move a tab to another space, or a pane to a tab of its own or another tab; Codex without its daemon | 192 619 1233 1429 |
| layout ("done there") | Worktrees: branch name optional, remove without waiting | 147 606 |
| layout ("in work") | Even sizes, move to an edge, a web pane as a card, rename a pane from here, focus follows the pointer, try a layout and take it back, order of spaces | 17 179 218 322 415 605 2063 |
| layout ("in work") | Reopen a closed space, place terminals by label or from "Not in a space", drag tabs, set-up scripts and safe removal of worktrees, group terminals, zoom one pane | 103 313 382 669 1191 1430 1486 1815 |
| layout (planned after these) | Pins shared through the machine's document, move a pane to another tab or space by drag, a floating terminal for a command, balance on adoption | 38 434 677 775 867 913 1452 |
| terminal | Moving Kitty pictures (the first frame shows), the answer to XTVERSION, less drawing under fast output, jump between prompts | 224 413 789 1249 |
| machines | What `wip/p-machines2` leaves open: a bare name such as `Cargo.toml` as a link, and the picture behind a plain `[Image #1]` | 365 1785 |

#724 has a part that nobody can write: no host says from which space a worktree was made.

### 4b. Nobody has it (15)

| What | Note | Rows |
|---|---|---|
| Banners on for a new installation | Small: one default (`notifications.rs:76`). You asked for every function, and the official app shows them by itself. An iPad that has yebisu keeps its choice | F05 |
| Dictate with a speech model that yebisu downloads (Parakeet or Whisper) | Large. You asked for every function, so it stays on the list. `docs/parity.md` says that a model is not part of yebisu, but I found no decision of yours. The iPad check of F15 comes first | F16 |
| Tell Herdr 2 programs the colours in use | The ledger names the fork, but yebisu's own attach (`core/pictures/terminal.rs:242`) already sends a `Display` and could add them. Herdr 1: may I read its server's source, to learn whether one client's colours change another's screen? | 122 285 |
| First Korean key after a switch; words before the cursor for conversion | In `terminal_input.rs` and `input.rs`; an iPad check follows | 239 1964 |
| Compose: colours for Markdown, long texts without a pause, suggestions from earlier commands | The sheet exists now; the records still say that it does not | 858 1081 2128 R13456440441 |
| Read theme files from the host; sync layouts and mods | Import from the clipboard works | 1100 |
| Say how many rows came while you were scrolled up | Small | 944 |
| Test that the window follows a larger display and a new scale | Small; the behaviour is right by reading | 1175 |
| Put a space to sleep: end its programs and keep its place | Large | 1562 |
| An icon for a space | The shared document has no field for it; the official app must define one first | 1183 |

## 5. In no group: the code is there, the record is not (40)

Someone must compare each with its `spec`, name the test and set `state`. I read the code named here, and ran nothing.

| Where | Rows |
|---|---|
| Ask before a tab closes: `shell/close_ask.rs` | 35 |
| Menu of a tab by a secondary click: `shell/tab_row.rs:458` | 78 |
| Go to an agent or space by number or step: `shell/jump.rs:16` | 167 181 1518 1961 |
| Banners for Herdr 2 with the agent's name: `shell/inbox/banner.rs` (Delivery is Off at first) | 120 306 1772 |
| Helpers under their agent: `yebisu-parity/src/family.rs:202`. #1296 wants a helper with its own tab at the top level; it is nested | 460 534 1296 1298 2068 2118 |
| A given name before the title: `core/status.rs`, `shell/sidebar/model.rs:380` | 888 1881 |
| A look at a helper closes with Escape: `shell/pane_map/sheet.rs:496` | 170 |
| Pictures on Herdr 2: `core/pictures/` | 110 500 533 956 1147 |
| A tab drawn at the computer's size: `core/keep.rs` | 978 |
| Find on Herdr 2: `core/find.rs` | 1762 |
| Copy from a mod's text: `mod_view/draw/pointer.rs` | 1122 |
| Launch after a crash: `launch_restore/guard.rs`; feedback: `settings_sheet/view/feedback.rs` (without screenshots) | 1642 2073 |
| Own keys, Paste key and snippets: `shell/key_band/custom.rs`, `yebisu-parity/src/key_rows/` | R1244358099 R1282194412 R10023153413 R12477768869 R14890694349 |
| "Loading" and Reload: `terminal_view/loading.rs` | R14751665083 |
| In `wip/p-layout`, not marked there: agents in the + menu (57), live preview while a pane moves (18), names of panes (1211, 1990), New worktree always in the menu (1574, 1897) | 18 57 1211 1574 1897 1990 |

## 6. Answered already by a rule or by your request (2)

Nobody needs to ask you; the record must say why. Name the row if you want the rule itself changed.

| Question | Answered by | Rows |
|---|---|---|
| May a Files extension share the device key and the pins? | No. AGENTS.md: "Keep [...] Keychain access isolated" | 291 |
| Pass pointer movement without a press to programs, although it takes a shared terminal's size? | No. "Watching never resizes anything on the computer" is a function of the official app (F23). Without the size it needs a change in herdr-core, and AGENTS.md says "Do not modify Herdr" | 157 |

## Not looked at

- The code of the lanes in 4a, the sealed specifications, and herdr-app's own change log.
- `spec` of every row: I matched titles, reasons and code, so a row of group 4 can be partly done. A second reading compared
  all of group 1 and 30 other rows, drawn at random, with their records.
