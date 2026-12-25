# Opening web addresses from the terminal (L66)

With a hardware keyboard, hold Command and tap, or click with the pointer, on a
web address in a terminal pane: yebisu opens it in the iPad's default browser.
This works on Herdr 1 and Herdr 2 panes.

## What opens

| Under the press | Result |
|---|---|
| A plain `http://` or `https://` address in the text | Opens, exactly as shown |
| An address that meets a row's edge: it may have been wrapped into the next row, or the line may have ended there (see below) | Herdr 1: opens what Herdr says the address covers, the whole wrapped address shown in the status line (`Opening https://…`). Herdr 2: nothing; `Not opened: the address meets the line edge and may go on · Herdr cannot say where it ends` |
| An address on the host itself (`http://localhost:5173/a`) | Opens through that host's port forward, or asks for one (`port-forward.md`) |
| An explicit OSC 8 hyperlink whose target is `http` or `https` | Opens its target, once the person saw it: the pane draws the address itself, over as many rows as it takes, or the preview below shows it beside the pointer. Otherwise the link card (below) names it and asks |
| A web address with a user name or password (`https://user@host/`) | Nothing; `Not opened: the address has a user name or password in it` |
| Another scheme (`mailto:`, `ssh://`, `javascript:` ...), as text or as an OSC 8 target | Nothing; the status line says `Not opened: <scheme>: link · only http and https addresses open` |
| A file path (`/etc/hosts`, `~/a`, `./b`, `src/c.rs:12`, `c.rs:12:5`) or a `file:` address | The file, read only, at the line named (below); a link whose text is not the path shows the card first. Without a known folder a relative path opens nothing and says so |
| A Windows path (`C:\a.txt`, `\\server\share`) | Nothing; `Not opened: a file path is on the host · only web addresses open` |
| The address of another live Herdr 2 terminal of this host, as a whole word (`t1q`, `box/t7`) | The link card names the terminal and offers Go to Terminal; nothing moves before that tap |
| An OSC 8 hyperlink with no readable target | Nothing; `Not opened: the link names no web address` |
| Anything else | The press is an ordinary tap or click |

The reason is the terminal status, which the status bar shows in its
detail, behind the ▸ after the connection state, where other terminal
status such as `Paste queued` appears.

Command counts as held only as the keyboard last reported it. A key
released while another app is in front, as after an open puts Safari there,
never reaches yebisu, so when the window becomes active again the held
Command it remembers is not believed until the keyboard reports a modifier
again (review F2). Until then a tap is an ordinary tap.

A tap or click without Command is unchanged: it focuses the terminal, starts a
selection or asks for the keyboard as before. A press with Command over text
that is no link is an ordinary press too. A press that opens or refuses a link
reaches nothing else: no focus change, no selection, no keyboard request and no
byte for the terminal.

A secondary click (a trackpad's two-finger tap, or Control and click) on a
link shows the same link card at once, with Copy/Paste… for the edit menu it
replaces there. Elsewhere it opens the edit menu, as before.

The status line names only the host of an opened address (`Opening example.com
in the browser`), since a path or query may hold a token.

A quick double click or double tap on a link is one press: the page opens
once, and the second press reaches nothing, whatever the first one put there
(the link card, the Forward port sheet, or the terminal behind a card that
closed). This also holds for the card's buttons, the palette's links and a
forward's Open (`terminal_links/repeat.rs`). In a mod's text that can be
selected the second press still selects the word. A single press never waits.

## Touch and hold, without a keyboard or trackpad (option B)

A finger carries no Command, so a tap cannot open a link that way. Instead,
touch and hold a web address (a dashed OSC 8 link, or a plain `https://`
address) until a small card appears, lift your finger, and tap **Open in
Browser**. The Command Palette says so (`Touch and hold a link to open
it`), with or without a keyboard attached. Owner decision 2026-12-01.

| The card | What it does |
|---|---|
| The destination | The exact address that would open, drawn whole (it wraps inside the card and scrolls). For an OSC 8 link the label it is drawn as is shown beside it as `Link text: …`, never used as the address |
| Open in Browser | Enabled only after the finger lifted and the address is proven; a fresh tap opens it once and closes the card |
| Copy Link | Writes the whole address to the clipboard, never the label, and closes the card. Enabled after the lift, for a proven address and for a whole link yebisu does not open (`ssh://`, `mailto:`), which the person may take elsewhere |
| Copy Path | In its place for a file path: the path as a terminal on the host finds it. A relative path goes on from the folder of the pane's foreground program, as the host last reported it; without one it is copied as shown. The `:12:3` after it is left out. A path with a control character is not copied, nor one whose end is not proven: the card names it whole and leaves the button off |
| Show File | In place of Open in Browser for a file path: reads that file from the pane's host and shows it |
| Go to Terminal | In place of Open in Browser for a terminal's address: the view moves there, as a tap on its AGENTS row moves it. A word is an address only while the host lists a live terminal with exactly that address; the pane's own is none, nor is one that touches the pane's right edge or ends a word that wrapped |
| Copy/Paste… | Closes the card and opens the native edit menu where the press was, as a long press elsewhere does |
| Cancel | Closes the card; nothing else changes |

Holding, lifting over where Open is drawn, an answer from Herdr, or a return
to the app never opens anything. A refused link (another scheme, a path, a
malformed or missing OSC 8 target, an unproven row edge) shows the same
reason the Command press gives, with Open disabled. A Herdr 1 address at a
row edge shows `Checking where the address ends…` while Herdr is asked in
preview; its answer fills the card and never opens by itself. Herdr 2's
proven wraps are ready at once; what its soft-wrap marks cannot settle is
refused.

Nothing changes when the press is not on a link (the native edit menu, as
before), during Select mode or a selection a drag or double tap started (the
native menu and the edit bar keep it), or with Command (a Command click or
Command + tap opens at once, as before). A passive highlight left by an
ordinary tap does not block the card. Showing, opening or cancelling the card
never focuses another pane, moves the selection, asks for the keyboard or
sends the terminal anything.

The card is tied to the screen it was shown on: the host, board, connection,
input destination, frame and pane revisions, the pressed cell and point, the
geometry and the link. Any change (new output, scrolling, a resize or
rotation, a switch, Find, a sheet, the palette, a
rename field, a disconnect, the app leaving the front) closes it, and the
status line says `The screen changed; touch and hold the link again`. This is
deliberately strict; busy output can close a card early. A tap elsewhere on
the terminal only closes the card (neither its press nor its release reaches
the terminal), a scroll elsewhere closes it and scrolls as usual, Escape only
closes it, and another key closes it and is typed as usual.

## Links in a mod's text

A link in the text of a mod follows the same rule, in the dock, over the
terminal and in the mod's own windows (`shell/mod_links.rs`); its words can
name another address than it has. A plain tap or click opens nothing: it is a
tap on the mod's text as on any other word, so a box around it that takes taps
gets it, as a plain tap on a link in a pane is the terminal's. Command and
press opens the address once the preview below shows it, and shows the card
otherwise. That is so for words that are the address too, unlike in a pane: a
mod can cut, cover or fade its own words. Touch and hold, or a secondary click,
shows the card. An address with a user name or password is refused with the
same words.

The card has no Copy/Paste…, which is the terminal's edit menu. It is tied to
the mod's publication: any new one, a refusal, a closed window or panel, or a
switch to another space closes it, so a mod that publishes often can close a
card early. The reasons that keep a card off the terminal (Find, a sheet, a
lost connection and so on) keep it off a mod too; the press then selects the
word, where the text can be selected, as off a link.

The palette's LINKS ON SCREEN list has no links of mods. It reads the
terminal's shown frame; a mod's text also holds what is scrolled out of sight.

## Where a labelled link goes

An OSC 8 hyperlink can be drawn as one address and open another. While
Command is held and the pointer rests on a link whose text is not its address,
a small box under the pointer shows the address (at most three rows). It takes
no press and no layout room. A finger has no hover, so its Command tap on such
a link shows the link card instead of opening; so does a click on one whose
address is too long for the box.

## Links from the keyboard

The Command Palette lists the web links on the screen after its commands,
under LINKS ON SCREEN, top to bottom, each address once (at most 100). Typing
`link`, a link's text or part of its address finds them; Return opens the
chosen one. A row shows the whole address and, for a labelled link, its text.
The list is read when the palette opens, and what opens is the address the row
shows. An address whose end is not proven is not listed: Herdr 1 is asked only
about a press.

## Links into yebisu

Not registered yet: a URL scheme is a contract with other apps, and the owner
has not agreed to it (`deep_link::REGISTERED`). Until then the system hands
yebisu no link and the menu has no Copy Link.

`yebisu://open?machine=<saved host>&terminal=<address or name>` brings one
terminal to the front, for an alert, a note or a shortcut. Copy Link in an
AGENTS row's menu makes one, by the names a person gave when each names one
thing. `machine` is a saved host's name or destination; `session` names a
Herdr 2 session other than `default`; anything else in a link is not read
(`deep_link.rs`).

A terminal without a name is linked by its address and a mark of eight digits,
`yebisu://open?machine=studio&terminal=t1&herdr=1f3a9c02`, since another Herdr
gives out `t1` anew. The mark is the start of the SHA-256 of what tells one set
of addresses from the next:

- Herdr 1: its boot ID, as its panes are numbered anew at each start.
- Herdr 2: the core's ID. Addresses there outlive a restart, and start over only
  when the core's state is wiped, which gives it a new ID (the pinned
  `sheprd-remote-control`, `hub/core.rs`, does the same). The boot ID that
  yebisu gives a Herdr 2 connection is new after every reconnect, so it would
  end every link and tell nothing.

An address with another mark or without one is refused and says to copy the
link again; a name never needs a mark. No link is made to an unnamed terminal of
a machine that the core added (`box/t7`) or of a session that is not connected,
as yebisu does not know which core gave out that address: `No link: give this
terminal a name first`.

Any app or web page can open such a link, so all it can do is show a terminal
that already exists on a saved host that is already connected. It never
connects, trusts or saves a host, opens another session, types, pastes, runs
or closes anything. It is refused, with the reason in the status overlay and
the view unmoved, for an unknown or unconnected host, an unknown terminal, a
name two of them share, an open panel, or a value that is empty, given twice,
over 256 bytes or not wholly visible. The title a program gives itself is no
name.

After a cold launch or a return to the app its hosts connect on their own. A
link then waits up to 20 s for its host, but only while the shown terminal is
itself not connected, or for the list of terminals of a connected host. Typing
or going to another host ends the wait, so a view someone uses is never taken
away late.

The scheme is yebisu's own; the official app's `herdr://` is not claimed. A
`yebisu://` link printed in a terminal is refused like any other scheme.

## The Command underline

While Command is held and the pointer rests on a web address that would
open, the address is underlined: one point, solid, in each cell's text
colour, two points above the row's bottom. That is where an explicit hyperlink's dashes sit at rest
(4 points on, 3 off), so on an OSC 8 link the line replaces the dashes. It is
the fork's hovered-link line, `TerminalPainter::paint_link`. Links that open
nothing, an address at a row edge whose end Herdr must still say, a drag,
and a finger (which has no hover) show no underline. The
owner delegated this design (2026-11-24); the artboard `OpenUrl` records it.

## Safety

Terminal content is untrusted (AGENTS.md):

- Only `http` and `https` addresses with a host open. Anything else is refused
  by name, never handed to the system, which could open another app for it.
- The address opened is the text the pane shows, or the target the hyperlink
  names, byte for byte. Nothing is resolved, completed, unescaped or run, and
  no shell is involved. Blanks and control characters end an address; an
  address with one inside it is not opened.
- An address with a user name or password before its host never opens: they
  would leave the app with it, and `https://bank.example@evil.example/` reads
  as the first site. An address with zero-width or direction-changing
  characters is no address, and the card draws `U+FFFD` for each.
- The person sees the real target before anything leaves the app. Copying
  writes to the clipboard only, after a tap on the card.
- The open is GPUI's platform open. On iPadOS that is UIKit's
  `openURL:options:completionHandler:` on the main thread (herdr-uikit
  `platform/system.rs`), which returns at once, so rendering never waits.
- At most 16 rows and 32 KiB of text are read around a press.

## How the address is found

`crates/yebisu/src/terminal_links.rs` ports the fork's
`crates/sheprd-gpui/src/terminal/links.rs` (`pane_link_at`,
`pane_hyperlink_at`, `frame_link`, `plain_url`) and `links/wrap.rs`:

- A link never leaves its pane. While a popup is shown, no link is read.
- An explicit hyperlink is authoritative and covers its run of cells, wide
  glyph continuations included.
- Plain text is read as the fork reads it: an address starts wherever
  `http://` or `https://` stands and ends at a blank, a control character or
  one of `<>"'` and the backtick; prose punctuation after it (`.,;:!?`) and
  closing brackets it did not open are left out.
- Chinese, Japanese or Korean text right after a letter or digit ends an
  address or path too, as in `https://example.com/pathを参照`, and so do `、`
  and `。`. Such text stays where it starts a path segment or a value
  (`/wiki/日本語`) or is part of a host name (`terminal_links/text_end.rs`).
  It also stays after a letter where the address visibly goes on
  (`/API仕様書.html`), and in a query, a fragment or a wiki's page name
  (`/wiki/C言語`), unless it starts as a sentence goes on: with hiragana, a
  Korean particle or punctuation.
  Herdr 1's answer for a wrapped address is cut the same way.
- A word is a path only with the shape of one: it starts with `~/`, `./` or
  `../`, is absolute with two folders or names, or ends in a file name with an
  extension. `/help`, `and/or` and `example.com/docs` are ordinary text.
- A path that fills its Herdr 2 row and goes on at the start of the next is one
  path, also without the emulator's wrap mark, as a program that breaks its own
  lines leaves none. The touch card names it whole, and Copy Path stays off, as
  this is a guess. It is not made where the emulator wrapped the path's own line
  or the next one (a program that breaks its lines leaves no such line), nor
  where the next row starts in another colour or style: the path then ends at
  the edge and can be copied. Web addresses need the mark.
- Wide characters are read by their lead cell, with either continuation shape
  Herdr 1 sends (a blank or an empty cell, `skip` false) and Herdr 2's.

Differences from the fork:

- Herdr 1's surface carries no soft-wrap flag, so there a line the
  terminal wrapped and a line that happened to end at the right edge look
  the same (review F1: an address ending at the edge was opened joined with
  the next line's first word, an address the screen never shows). An
  address is only a candidate (`Link::unproven`) when it is read across
  rows, when it runs into the right edge of a row whose next row is not
  certainly a new line (a next row starting with a blank is one, as a
  wrapped address would go on with its next character there), or when its
  rows run past 16. A candidate is never opened as read. As the fork does,
  yebisu asks the Herdr 1 daemon (`pane.link.resolve`,
  `terminal_links/resolve.rs`), whose terminal knows its soft wraps, and
  opens what the cells it names show: the whole wrapped address, which the
  status line shows whole as it opens, or only the row's address when the
  line ended at the edge. A stale screen, an error or no answer within 5 s
  opens nothing and says so.
- Herdr 2's terminal is emulated in the app (`sheprd-terminal`), whose frames
  carry the emulator's `WRAPLINE` as `CellData::modifier` bit 9 (`SOFT_WRAP`,
  fork `sheprd-terminal` `cells.rs`, #141) on the last cell of a row it
  wrapped. The mark proves both a wrap and a line end, so a wrapped address
  opens whole (status `Opening {whole}`), and an address ending at the edge
  above a new line opens as shown. Only what the marks cannot settle stays a
  candidate, which opens nothing and says why (Herdr 2 has no
  `pane.link.resolve`): an address starting at the pane's top-left cell
  (it may go on from a row the frame does not show; it is read as Herdr 1
  reads it), one read past 16 rows, and a pane whose emulator frame is not
  yet the pane's width (the composer marks it `UNMARKED`, a yebisu-only bit
  never on the wire, as after a reconnect its first frames are 80 x 24).
  Herdr 1 frames never set bit 9, and yebisu reads it only on Herdr 2.
- A wide glyph that does not fit in a row's last cell goes to the next row,
  and both terminals leave a blank in that cell (Herdr 1: ghostty's spacer
  head, `src/pane/terminal.rs` writes `" "`; Herdr 2: alacritty's leading
  wide-char spacer, `sheprd-terminal` `cells.rs:102`). Such a row may go on
  too (review F3): text reaching the cell before the blank, under a row that
  starts with a wide glyph, is a candidate, and the blank is no part of it.
  On Herdr 2 the spacer carries the wrap mark, which proves the row goes on;
  a blank without it is a real line end. A wide glyph that fills the row
  carries the mark on its second (`skip`) cell, where alacritty puts it.
- The fork opens files and some other schemes on the machine that runs the
  pane. The iPad does not run the pane, so yebisu refuses them.

Herdr 2 terminals number their OSC 8 hyperlinks into their own tables. The
composed Herdr 2 frame (`core/screen.rs`) now carries every pane's table and
moves each pane's cell indexes past the panes before it, so a hyperlink keeps
its own pane's target.

## Checks

- Host: `cargo test --locked -p yebisu -- terminal_links core::screen::tests`.
  `terminal_links_tests/tap.rs` presses through GPUI's real mouse and touch
  dispatch on the Herdr 1 wire peer and reads GPUI's platform open and the
  peer's received input. Herdr 2's marks: `terminal_links::tests::marked`
  (hand-built marked frames), `terminal_links::tests::core_open` (the same
  dispatch on a view switched to Herdr 2) and `core::screen::tests::wrap`
  (composition keeps each pane's marks, `UNMARKED`, and the pinned
  `sheprd-terminal` emulator's own marks on the Herdr 2 fixture).
- Double presses: `terminal_links::tests::double_press`,
  `a_double_tap_on_open_opens_the_page_once` (the Forward port sheet) and
  `a_double_tap_opens_the_report_once` (Settings, feedback).
- The Herdr 1 wire peer answers `pane.link.resolve` as a terminal that knows
  its wraps (`qa::mock_regions`): the fixture's wrapped address spans its
  rows, the address ending at the edge of row 18 (`EDGE`, above `tail` on
  row 19) only its own.
- Simulator: `SmokeQA/testUrlCommandTapHerdr1` and
  `SmokeQA/testUrlCommandTapHerdr2` (`scripts/ios/smoke-qa/Tests/SmokeQA+Url.swift`)
  launch with `YEBISU_URL_TAP_QA`, press each fixture link with the
  Simulator's hardware Command held, and check the app's own open receipt in
  `qa.state` (`url_open`, `url_open_last`), Safari in front, and the peer's
  input count; on Herdr 2 `core_wrapped`, which the emulator wraps, opens
  whole (#141). `SmokeQA/testUrlCommandUnderlineShot` launches with
  `YEBISU_URL_TAP_QA=hover`, which takes the pointer to rest on the plain
  address with Command held, and saves a screenshot of the underline; XCTest
  cannot hover a pointer on iPad. None of them is in the CI job selection.
- Screenshots (`docs/screenshots/w6-open-url/`, iPadOS 26.5 Simulator,
  landscape): `herdr1-fixture.png` and `herdr2-fixture.png` (the fixtures),
  `plain-safari.png`, `edge-safari.png`, `wrapped-safari.png`,
  `osc8-safari.png`, `core-osc8-safari.png` (Safari in front after each
  Command + tap), `mailto-refused.png`, `path-refused.png` and
  `core-wrapped-refused.png` (yebisu still in front after a refused press;
  the `core-wrapped` one predates #141, which opens that address),
  `command-underline.png` (the Command underline on the plain address) and
  `artboard-open-url.png` (the design record).
- Back from Safari, a Herdr 2 session reconnects with a new boot and its
  first frames are 80 x 24 until the resize, so the test presses a link only
  once its point and frame (`url_targets.surface`) held for two seconds, and
  `qa.state` `url_press` records the cell and row text each press read.

- `yebisu://` links: `cargo test --locked -p yebisu deep_link`; the mark of an
  address is `deep_link::tests::address`. The system
  handing a link over is not tested here: O7, O8 and O11 below.

## Device checks (owner)

Hardware keyboard and trackpad on the owner's iPad; Simulator checks do not
prove them (AGENTS.md). Herdr 2 checks print the address below the pane's
first row, as an address from its top-left cell stays refused.

| Check | What | Date | iPad model | iPadOS | Herdr | Result |
|---|---|---|---|---|---|---|
| O1 | A URL longer than the row: Command + finger tap and Command + pointer click on each row open the whole URL in Safari; status `Opening {whole}` | | | | 2 | not run |
| O2 | An address exactly the row width, then another word on the next line: Command + tap opens only the address | | | | 2 | not run |
| O3 | Rotate the iPad (width change), then O1 and O2 again | | | | 2 | not run |
| O4 | An address with Japanese (wide) characters that meets the row edge opens whole, with no stray space | | | | 2 | not run |
| O5 | Back from Safari, a tap without Command opens nothing (focus and selection as before) | | | | 2 | not run |
| O7 | Copy Link on an AGENTS row, paste it in Notes, tap it with yebisu in the background: that terminal is in front | | | | 2 | not run |
| O11 | Copy Link on a terminal without a name; open it after a reconnect, after a restart of Herdr 2, and, on a sandbox host, after its state was wiped: the terminal is in front twice, then `may be another terminal now` | | | | 2 | not run |
| O8 | The same with yebisu closed: it starts, connects as always, then shows the terminal | | | | 2 | not run |
| O9 | Trackpad: Command held over a labelled link shows its address; a two-finger tap on a link shows the card | | | | 2 | not run |
| O10 | A build with `YEBISU_MOD_FIXTURE=text`: touch and hold the link in the mod's text, lift, Open: Safari shows the card's address. A tap on the link opens nothing | | | | any | not run |
| O11 | The same with a trackpad and hardware keyboard: Command held over the link shows its address, Command and click opens it, a two-finger tap shows the card; Command and a finger tap shows the card | | | | any | not run |
| O12 | A quick double Command + click, and a quick double tap on the card's Open and on a mod's card: Safari has one new page each time; a double click on a plain word still selects it | | | | 2 | not run |
| O6 | A Herdr 1 pane behaves as before (the daemon's `pane.link.resolve`) | | | | 1 | not run |

## Files on the host (parity #958, #452, #228, #1577)

A Command press on a path, or Show File on the card, opens the read-only files
sheet at the line named (docs/host-files.md). Only that tap reads anything.

- A relative path starts at the folder of the program in the pane. Without a
  known one it is refused, as is a Windows path.
- The line after a path is marked: `a.rs:12`, `a.rs:12:3`, `a.rs#L12`,
  `a.rs#L12-L20`, and `#12` after a `file:` address. A Markdown file opens
  formatted, or as its source when a line is named.
- Only the pane's own host is read, and only when it is saved. A pane of a
  machine that the Herdr core added (`box/t7`), or that shows such a terminal
  (`hc attach`), is refused.
- A shell that went on to another computer with `ssh` cannot be told apart; the
  sheet names the host it read. A `file:` address that names another machine
  shows the card with that name first, also on a Command press.
