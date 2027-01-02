# Device session: one guided hour instead of 310 written steps

The written device checks (`docs/*device-check.md` and the owner sections of
other documents) are split into single observations. Each observation gets a
dated result from the cheapest evidence that proves its exact wording. What
only a hand on a real iPad can produce is asked for once, inside the app, in an
order that changes the hardware as rarely as possible. The app watches what
happens and writes the result itself. What the hour's iPad cannot show (an iPad
mini, a Mac, a prepared host) has a short session of its own ("Sessions").

## Rules

1. A result names its environment: `device`, `mac`, `simulator`, `host_test` or
   `browser`. An observation about Japanese input, a hardware keyboard, touch
   feel, the Pencil or a trackpad accepts `device` only, and one about the app
   on a Mac `mac` only. `ingest.py` refuses every other environment, and
   `status.py` counts none.
2. A check answers `pass` only after it saw the stimulus it is about. Without
   the stimulus it stays `pending` and ends as `not_observed`, never as a pass.
   With the stimulus, silence is a failure ("Conditions and silence" below).
3. What a terminal received is read on the receiving side (the practice host),
   never from what the app meant to send.
4. A question to the owner is a choice between descriptions and never says which
   one is right.
5. The session records the text of a terminal only from its own practice hosts and
   from the two ends of the prepared host, which it calls `x1` and `x2`. Their
   addresses, and who signs in there, are the owner's and never recorded.
   What is typed into one of yebisu's own fields is recorded too, unless it
   names a saved host of the owner or begins to; in a form for a host's address
   or a file only the session's own prompt and text without Latin letters and
   digits are (`recorder_privacy.rs`). A saved host is never recorded by name or
   content, and the log in `docs/logging.md` keeps its rule of static codes
   only.
6. The recorder, the practice hosts and the session screen exist only in builds
   with the `device-check` feature. TestFlight and `just ipad` builds have none
   of them.

## Parts

| Name | Responsibility | Input | Output | Relation to what exists |
|---|---|---|---|---|
| `device-check/inventory/*.json` | Every written step and its single observations, with the verbatim quote and line range | the documents | items with stable ids | replaces no document; `inventory.py` fails when a quoted line changes |
| `device-check/proofs/*.json` | For each item, how it is proven and by what | tests, CI checks, session checks | proof records with a deliberate break and a reviewer's verdict | points at existing tests and checks by name |
| `crates/yebisu-check` | Event format, checks, catalog of gestures, session state, result format. No GPUI, no UIKit, no clock | events, answers, time | progress, results | new; used by the app, the host tests and the try-it page |
| `crates/yebisu/src/device_check/recorder` | Turns input callbacks, key routing, geometry, focus and lifecycle into events; what was painted (`parts`, `canvas`), what the fields hold (`fields`), what UIKit and the system say (`native`, `trace`, `system`) | taps in the input and the paint path | bounded queue of events | additive calls that compile to nothing without the feature |
| `crates/yebisu/src/device_check/practice` | Herdr 1 and Herdr 2 hosts inside the app with a small shell ("Practice hosts" below) | the real client wire, acts | receipts as events | same wire crates as `mock_peer` and `core_mock` |
| `crates/yebisu/src/device_check/runner`, `runner_step`, `runner_arrange`, `runner_end`, `runner_pages` | One poll every 33 ms: takes the recorded events, does what the gesture's cues ask, turns a cycle, closes a settled gesture, borrows and returns the owner's hosts and settings | taps, buttons | session progress, acts | first in the app's own poll; a mutable hook in `app.rs` for the field, the launch, the poll and the draw |
| `crates/yebisu/src/device_check/acts`, `acts_run`, `auto`, `auto_*` | What the app does itself: open a practice host, set an option, fill the pasteboard, run one of its own commands or a check alone | acts | events | the same functions a tap or the settings sheet uses |
| `crates/yebisu/src/device_check/acts_fill`, `guard`, `prepared` | Texts in yebisu's own fields, a selected text and a link card without a hand; what yebisu must not do meanwhile (open an address, replace the key) and the call back; the two ends of the prepared host | acts, `host.json` | the same functions a hand reaches | `check_guard!` in the app, `false` without the feature |
| `crates/yebisu/src/device_check/view`, `view_step`, `view_drawing`, `view_pages`, `view_place`, `view_read`, `view_words` | The card with the current instruction, the running evidence, the questions and the ways on; the pages before and after; where the card lies; from when on a tap counts | session progress | answers | never takes text focus; never changes the terminal's size |
| `crates/yebisu/src/device_check/store` | The session's files (see below), resumed after a relaunch | results, events | files | off the UI thread, bounded queue |
| `crates/yebisu/src/device_check/hand_tests` | A scripted hand that plays every gesture of the catalog on the real app in a host test, and the faults each claim must notice | the catalog | claims that pass or fail, marked `host_test` | the counterpart of `device-check/page/hands.js`; a new gesture needs a play and a fault there. `interrupted` plays the hour with pauses, skips and crashes at places that a seed chooses |
| `scripts/ios/session-check.py` | Runs the session in the iPad Simulator with an XCUITest, which shows that it works under UIKit and nothing else | a build for the Simulator | a verdict, the record and a picture of each step | dispatch of `ci.yml` with `scope=session`; docs/ci-simulator.md, "Guided device session" |
| `scripts/device_check/*.py` | `mac_checks.py` says what the install settles, `scopes.py` which items a record of results is about, `inventory.py` checks the inventory against the documents, `breaks.py` runs the deliberate breaks, `ingest.py` takes a session's results into the repository, `status.py` merges everything into the state of every item | inventory, proofs, results | `device-check/results/`, the page | new |

## Events

One JSON object per line: `ms` (monotonic, from the session's start), `seq`
(grows by one) and `k` (the kind), then the fields of the kind in
`crates/yebisu-check/src/event.rs`. `yebisu-check` reads the same file
(`parse_record`) and can judge it again without the app, so a failure on the
iPad can be worked on without asking the owner again. A field that came later
has a default, so an older record stays readable. A Pencil is told from a finger by
a gesture recogniser of the session's own (`recorder_observer.rs`), which looks at
every touch and every press and takes part in none. A pointer that moves without a
press is the phase `hover`; a contact names the cell under it only where nothing
lies over the terminal.

What an item calls shown, drawn or gone is judged on `drawn` and `frame`, which
come from the paint pass or are read back from UIKit. A `screen` fact says what
yebisu believes, so it can only show a condition. What nobody writes yet is
listed below ("Reads that are missing"): `catalog_tests` names every claim that
reads it, because "it never happened" would be true of each.

| Event | What it says |
|---|---|
| `drawn` | a part was painted like this: text, rectangle inside its clip, `whole`, `covered`, cells. Once without a rectangle when it is gone |
| `frame` | a terminal surface of this host and link generation was painted; `kept` is the retained one under the veil. A surface that is painted again after a reconnect keeps the generation it came with. `marks` are the marker lines the running gesture names in a claim, as far as they can be read from end to end |
| `scrolled` | by the host: told to scroll by so many lines, more than 0 towards older rows. By the app: the first painted row, counted from the oldest |
| `opened` | an address or a notification was handed to the system. Whether iPadOS took it is known of a notification only; a refused address becomes the fact `open_refused` |
| `pasteboard_read` | yebisu itself read the pasteboard's content |
| `clipboard` | the pasteboard changed: `own` by yebisu, `put` by the session for a gesture, with neither by iPadOS or another app. Of a key of a cycle the last is a failure, because iPadOS has copy and paste commands on the same chords |
| `log` | the line is in the diagnostics log |
| `picture` | iPadOS reported a screenshot; `parts` are those that could be seen then |
| `header` | the owner's turn began under these conditions: date, commits, the host on the screen with its kind, version, protocol and prefix, keyboard and language, report-all on both sides, what typing does to a selection, whether text was composed before, the focused pane's size and filled rows, the options. What could not be read is missing |
| `round` | the card asks for a round of a cycle (`what`, and how many are `left`), or the hand did it (`over`) |
| `modifiers` | which modifier keys are down, with `origin`, as a key has it |
| `reopened` | the window was closed and the same process opened another one (on a Mac) |
| `hello` | what a practice host said of itself when yebisu connected, once for each link |
| `auto` | a check of the app alone passed, failed, or (`open`) found nothing to judge |
| `nothing_happened` | the owner says that the hand did its part and nothing came of it |

Parts of `drawn`:

- in the terminal `composition`, `caret`, `highlight` (the selection),
  `underline` (a link), `find.match` (the current one), `find.matches`,
  `copy_cursor`. Composition and caret name their field, because the palette and
  Find have theirs. Both are left out with a text that is withheld, and its
  `selection` is withheld too: they tell how long it is. yebisu lets no clause
  stand out: one line runs under the whole composition, so there is no part
  `clause`;
- a button that a gesture names, so that the card keeps clear of it and a finger is
  known to have hit it: `sidebar.collapse .hosts .search .settings`, `status_shortcuts`,
  `compact_menu`, `jump_bottom`, `hosts_screen.settings`, `dialog:hosts.add .close`,
  `dialog:add_host.cancel .connect .scan .trust .reject` and its fields `.host .name
  .ssh_options`, `dialog:close_pane.cancel .confirm`, `forward_sheet.close`,
  `palette.settings .hint`, `settings.done`, `settings.section:ID` (`input`),
  `settings.key_replace .key_cancel .key_confirm .key_copy`, `settings.path`,
  `search.cancel .clear`. `window_controls` is the corner that UIKit keeps free for the
  buttons of an iPadOS window, as far as it moves content aside and down. The question about a pane says its number
  (`dialog:close_pane`, "Close pane 3?"); `settings.key_confirm` is there while the
  question about a new key is open;
- in Resize mode `resize_line:0` for the line behind the first pane of a row or column,
  `resize_line:1.0` for the first one inside the second pane; `on` while it is dragged;
- a part that is painted twice in one frame has a second name, `edit_bar#2`: "exactly
  one" is `never drawn edit_bar#2`;
- around it `status_bar` (the whole bar), `status_line`, `status_more` (the mark behind the line
  that there is more to read, with that text, such as "Text input paused · tap terminal to type"),
  `status_detail` (the same once it is open), `status_selection` ("Typing is paused"), `reconnect`, `hardware_keyboard`, `too_small`, `pager`, `edit_bar`,
  `find`, `key_row` with `:KEY` (UIKit's row above the keyboard, or yebisu's own
  in a narrow window, by the same names, such as `ctrl`; UIKit's row has one key
  `arrows` for the four; `text` is the word on the key, and `whole` is false when
  UIKit had no room for all of it);
- `sidebar` (text `full` or `rail`) with `row:HOST`, `row:HOST/SPACE` and
  `row:HOST/agent/PANE`, and `tab:HOST/TAB`. The rows of a saved host are not
  recorded at all;
- `link_card` with `.address .label .open .copy .cancel`, `palette` with `.field
  .row:COMMAND .notice .footer .close`, `search.field`, `settings` with
  `setting:ID` for each side of a choice (`on` = drawn selected), for `setting:board`,
  `setting:font-larger`, `setting:zoom-larger` (and `-smaller`) and for
  `setting:theme-high-contrast`, and
  `settings.last` (the
  end of the page), `forward_sheet`, `dialog:NAME` (`hosts`, `add_host`,
  `space_close`, `close_pane`), `device_key` (`the whole line` when the text given
  to the field is the line yebisu would copy, never the key), `menu:NAME` (`tab`, `row`, `agent`, `forward`,
  `rail`, `overflow`). All of these menus but `forward` also have `menu` events
  with their entries, the pick and the end, as the edit menu of UIKit (`edit`),
  the edit bar and the link card have. The edit bar stays open behind a pick, so its
  pick comes with the entries and its end later.

`covered` means that an opaque panel of yebisu's, painted later, lies over the
middle of the part. The veil behind a dialog is none, because one can read
through it, and neither is the session's own card: there another place of the
part is taken. The edit bar lies over the first rows of the terminal, so a text
to be selected has to be printed below it. A view of UIKit's is cut off at the
window like every other part. What only moves with a list or with running output
(rows, tabs, settings, the matches of Find, `mode.settings.scroll`) is recorded
every 100 ms and where it rests, every other part at once.

`text` is what yebisu gives the part to show. A name that is too long is drawn
with `…` and recorded in full, as `whole`.

Text that could name a saved host is `withheld`, which decides nothing: a check
that would have to know it is undecided, and two withheld texts are not the same.

Groups of `screen` facts: `layout.*` (from the frame that is painted: `spaces`,
`space`, `tabs`, `tab`, `panes` with id and rectangle, `pane`, `zoomed`,
`single`, `popup`, `input`; the picture of a Herdr 2 host names panes only, and
its tab and space are those that hold the painted pane), `palette.*`, `find.*`, `search.*`, `rename.*` and
`form.FIELD.*` (each `open`, `query`, `marked`, `selection`, `rows`, `selected`,
`reason`, `closed_by`; Find also `match`, counted from 1, and `matches`; the text
of a form is `other` unless the session named it), `sidebar.filter`,
`mode.*` (`options.KEY`, `select_mode`, `input_paused`, `report_keys`,
`settings.section`, `settings.scroll`, `settings.status` (`saved`, `saving`,
`failed`), `native_menus`, `attached`, `heard.HOST`,
which is counted once a second while the app is not active, `status`, all that the
status line has to say, and from UIKit `key_row`, the number of keys in the row, and
`assistant.groups` and `.items`, what yebisu has in the keyboard's own bar),
`search.style` (`page_sheet`, `popover`) and `search.going` (the finger pulls the
panel away), `link_card.cut_above` and `.cut_below` (points of a long address that the
card does not show), and
`dialed.practice`, `dialed.prepared` and `dialed.other`: how many links yebisu dialed
since the recording began. An address of the owner's is only counted.

Facts that iPadOS makes, so that a claim may rest on them: `system.wifi` (its Wi-Fi has
an address; looked at twice a second), `system.locked` (its protected files are closed:
about ten seconds after a lock with a passcode, and never for Home). yebisu's own count
of the text clients that it had replaced after it threw a composition away is
`text_client.requested`, `.completed` and `.refused`; `.old` is the client that has to go,
and `.behind` is more than 0 when an older request ended the pause than the newest one.
`key_kept` says that the owner touched "Confirm replacement", which does nothing while a
session records. A pattern compares a fact whole (`{"is":"screen","key":"form.name.query",
"value":"x momo"}`), so name each text that the hand may leave, with `any_of`.

UIKit's views are read at every poll while a finger is down, and ten times a second
otherwise, so a menu that flashes under it is in `native_menus`.

What lasts is recorded again when any field of it changes. A `focus` event may
follow another one for a new text client alone, and a `keyboard` event for a new
language.

Rows and columns count from 0 on the whole painted grid, not inside a pane. A
practice host that prints a text to be selected records `block` with the cell it
begins at, the width of its pane and the text; `selects`, `on_cells` and
`touched` on `text:TEXT` compute the rest from it.

GPUI delivers every step of a finger's pan at the place where the pan began. The
record adds up its distances instead, so a `touch` lies where the finger was, on
the axis of the pan; at the lift of a flick it may be off by the few points that
iPadOS had predicted.

### How UIKit is read

`recorder_native.rs` looks at the app's own views at every frame and every 100 ms
between two: the class of the first responder and its input language
(`textInputMode`), the keyboard layout guide of the drawing view, the text, marked
text and place of herdr-uikit's two native fields, the keys of its row
(`inputAccessoryView`), the number of edit menu views, and `GCMouse`. These are
public properties, and nothing is set. Where a docked keyboard is comes from
the inset herdr-uikit animates: the guide tells the end of the movement at once,
while the keyboard still rises. Of a floating or an undocked one only the guide
knows.

`recorder_trace.rs` learns who made a text callback. The session's build sets
`HERDR_IOS_COMPOSITION_DIAGNOSTICS` before anything else runs, and herdr-uikit
then traces each callback just before it asks the app: the client's number,
whether that client had been replaced, the operation and whether it was first
responder. No text and no range is in the trace. It goes to the record only,
never to the diagnostics log. A replaced client is fenced by the SDK, so its call
never reaches yebisu: it is recorded from the trace, as `retired`, not accepted
and with its text `withheld`. UIKit also calls `unmarkText` when nothing is
marked, and the trace of a replaced client does not tell that apart; a claim about
a late confirmation asks for `via: insert`.

UIKit closes its edit menu on a touch beside it, and herdr-uikit's delegate hears
nothing of that: the token stays `Current`. So the menu has `ended: gone` half a
second after its last view went, unless a pick came. A menu that ended for a
reason of the SDK's has that reason (`inactive`, `resigned_outside`, ...), and
`dismissed` when yebisu took it away.

### Reads that are missing

| What | Why it stays empty | What would give it |
|---|---|---|
| the edit menu that has no responder any more (`NativeEditMenuSwitchObservation`) | herdr-uikit has the observation in a build for the Simulator only | the same function in every build, and an event |
| the … menu of the keyboard's own bar (an iPad mini) | UIKit shows it itself and calls nobody; only the number of items is known | an event from herdr-uikit when the item's menu is built, or the owner's answer |
| direction and distance of a wheel | a scroll is recorded as a contact that moved, without its delta | the delta in `touch`; until then begin with the history in the middle, so both ways can be seen |
| a name that was shortened with `…` | GPUI cuts the line inside the element | the painted line from GPUI |
| whether iPadOS opened an address | the completion handler only warns | the answer as an event; the refusal is traced today |
| `drawn clause` | yebisu paints none | nothing: no item asks for it |
| `search.selected`, `search.reason` | the panel and its rows are the SDK's | the highlighted row in `NativeSearchEvent` |
| `form.FIELD.reason`, `.closed_by` | the lines of a sheet may name a host | a static code for each |
| `picture` by the app | the window's picture would show the owner's hosts in the sidebar (rule 5), and nobody has tried whether UIKit draws the terminal's Metal layer into it | a decision about cutting it to the practice terminal, and a try on an iPad |

`scrolled` by the host is written on Herdr 1 only: on Herdr 2 the app scrolls.

### To confirm on the first run

No test on Linux shows how UIKit answers. The first run of the session's build on
a Simulator, and then on an iPad, has to confirm each of these in `events.jsonl`:

1. Type a letter on the software keyboard and one on a hardware keyboard: each
   `commit` has a `client`, the same as the `focus` event, and `via` is `insert`.
   Confirm a composition with Return: note which `via` comes.
2. Compose, then change the pane: a `focus` with another `client` follows. If a
   late call of the old client comes, it has `retired`.
3. Press the globe key: a `keyboard` event with another `language` within 0.2 s,
   also while nothing is drawn. With the focus away from the text it is missing.
4. `focus.responder` is `text` while the terminal takes text, `drawing` without
   it, `search` in the search panel and `inline` in a rename. `other` means that a
   class has another name than expected.
5. Float the keyboard and drag it, then undock and split it: `frame` follows and
   lies where the keyboard is seen. Dock it: `frame` rises with the keyboard, and
   `key_row` lies on top of it, also in a window that does not fill the screen.
6. `key_row:KEY` is there once for each key, under the name yebisu's own band
   uses (`key_row:ctrl`), and its `on` follows Control. Hide the keyboard: the
   row goes, and is never seen below the window.
7. Type Japanese in the search panel: `search.marked` and `search.query` change
   before the word is confirmed, and `drawn search.field` lies over the field.
8. Open the edit menu by a long press, tap outside, open it again and pick Paste:
   two `menu` events with different `id`, the first `ended: gone` before the second
   opens, the second `picked`. `mode.native_menus` is more than 0 while it shows and
   0 after; if it stays above 0, `gone` never comes.
9. Take a screenshot: one `picture`, whose `parts` name what was on the screen.
10. Connect a trackpad: `mode.attached` has `pointer: true`, a secondary click has
    `button: secondary`, and moving the pointer gives `hover`.
11. Copy a text in another app and return: a `clipboard` event with `types`,
    `own: false` and `put: false`, and iPadOS does not ask for anything. What a gesture
    puts there is one event with `put: true`, and none without it comes later: in the
    stage `clip` that would read as a copy that iPadOS made.
12. `geometry.screen` equals the window's size in full screen only.
13. No `stall` comes that the normal build does not have: the views are read at
    every frame.
14. Touch the terminal with a Pencil and then with a finger: `pointer` is `pencil` and
    then `finger`. Hold the arrow key of the row and slide: `touch` events from its
    place, and the arrows still come out.
15. Press C, Control-C and ! on a hardware keyboard: `usage` is 6, 6 and 30, and
    `characters` has what UIKit says. Without them the recogniser gets no presses.
    ⌘C and ⌥⌘V have their `up` too, also when ⌘ goes up first: without it no round of
    the stage `clip` ends by itself.
16. `run hide_keyboard`, and then the keyboard's own hide key: the same `keyboard` and
    `focus` events. In a free window a finger on a key of the row lies on `key_row:KEY`.
17. `call_back` with 5 s, then Home: the notification comes, and opening yebisu with it
    changes nothing on the screen.
18. Turn Wi-Fi off in Control Center: `system.wifi` is false within a second. Lock the
    iPad for 15 s: `system.locked` is true, and false after the return.
19. `run close_search` while the panel is open: it goes, and `search.closed_by` is
    `requested`.
20. In a free window `drawn window_controls` lies over iPadOS's three buttons; in full
    screen there is none.
21. Attach a hardware keyboard: `mode.assistant.items` falls to 0 or to what the keyboard
    shows; `search.style` is `page_sheet` under 352 pt and `popover` above.

## A gesture

A gesture is one thing the hand does, for example "type this sentence, move to
the middle clause, turn the iPad twice, confirm". It has

- `prepare`: what the app arranges first (open a practice host, set an option);
- `cues`: what the practice host does when something happens (switch the pane
  from outside when a composition starts), which replaces a second person;
- `claims`: the observations it settles, each with one or more checks;
- `steps`: what the card says, at most two short sentences. What holds for the
  whole stage, such as how to correct a typing mistake, stands on its setup page;
- `questions`: what the app cannot see, such as where iPadOS drew the candidate
  window. One with `when` is asked at that moment, while the owner still sees the
  thing, and can be answered until `holds_until`; the next `when` asks anew, and
  then only the new answer counts.

Each stage has a file of its own in `crates/yebisu-check/catalog/`; `index.json`
names the sessions and their stages, and `src/catalog/program.rs` names each file
once more, so that it is compiled in.

A gesture with `"alone": true` needs nobody: its claims have the source `auto`,
and it ends by itself once every check has answered, also when one failed or found
nothing to judge, or ten seconds after its planned time. `seconds` is then the
longest its checks take. What yebisu owes then, such as an image that did not arrive,
fails ten seconds later, for the app did the hand's part itself; a check that never
answered, or an act that could not be done, leaves the claim open. A stage whose
`setup` is empty has no page and begins by itself. So the stages `alone` and `end`
cost the owner no tap. `start.build` is not alone: a build that belongs to no commit
has to be seen before the hour begins.

### Sessions

`index.json` names them, each with its device (`for`: `ipad`, `ipad_mini`, `mac`)
and its stages:

```json
{ "id": "mini", "title": "iPad mini での確認", "for": "ipad_mini", "stages": ["mini"] }
```

The start page offers the first session of this device, with its number of gestures
and its time, and a button for each further one. `results.json` names it in
`catalog`. A stage may stand in several sessions. A claim counts on every iPad;
`"for": ["ipad_mini"]` keeps it for one device, so what an iPad mini does alone
settles nothing that is about the large one. Where an item is asked for in two
sessions, `status.py` wants both.

Eight items are the sum of others ("every P5 lock claim still holds"). `JOINED` in
`scopes.py` lists of which; they pass when all of them have, by a machine or on the
device, and need no gesture.

### Gestures that belong together

| Field | What it is for | Example |
|---|---|---|
| `goes_on` | goes on where the gesture before ended, with nothing arranged and no pause. `prepare` is done only when it is repeated alone, or when the one before did not pass | `"goes_on": true, "prepare": [{"do":"open","host":"h1"}, {"do":"run","command":"find"}]` |
| `keeps` | lets a later gesture ask about this one, by the fact `{"kept":"GESTURE/NAME"}`: a fact at a moment (`at`), an answer (`question`) or how an item went (`item`: `pass`, `fail`, `open`). It is gone with `until`. A gesture of which every claim asks for something that is not there is passed over, and the last page says which one has to be done first. Where only some do, the card closes without them | in `mini.split`: `"keeps": [{"name":"halves","what":{"question":"halves"},"until":{"is":"keyboard","placement":"docked"}}]`, later `"only_if": [{"check":"is","fact":{"kept":"mini.split/halves"},"value":"two","given":{"is":"start"}}]` |
| `words` | `{word}` in the gesture stands for the first of them in the first attempt, the second in the next: a text the owner did not see before, or a simpler case after a failure | `"words": ["links long 150", "links plain"]`, `{"do":"shell","host":"h2","line":"{word}"}` |
| `instead_of` (of a claim) | counts only where the named gesture decided nothing about the item | `"instead_of": "float.soft_detach"` |
| `hints` | a line on the card (`say`), or a ring around the last place of a part (`at`), from `when` to `until`. A finger goes through the ring | `{"say":"元のメニューの Paste を選びます。", "when":{"is":"lifecycle","phase":"active"}, "until":{"is":"menu","name":"edit","picked":"paste"}}`, `{"at":"link_card.open"}` |
| a step with `done` | ticks it off and shows the next one on the strip | `{"say":"Return を押します。","done":{"is":"key","chord":"enter","phase":"up"}}` |

An item that several gestures name passes only when each of them passed.

### Cycles

The same motion again and again, while the app changes what it is done under. The
card shows the key, the two marks or the word, large, with how many are left, and
goes on by itself. A round begins when the app is through with its part. What the hand
missed or did twice comes again, marks at once and a key behind the others, and
neither spoils the next. What yebisu did wrong in any of these presses stays a
failure, and the card goes on with the rest: 「失敗として記録して次へ」 comes only
behind the last round. Where nothing came at all, because iPadOS kept the key for
itself, 「操作したのに反応がない」 leads on to the next one, and that key comes once
more at the end.

```json
"cycle": {"host": "h1",
  "vary": [{"option": "key_reports", "values": [false, true]},
           {"option": "option_key", "values": ["native", "alt"]}],
  "keys": [
    {"press": "up", "gives": [{"when": {"key_reports": true}, "input": "<up><up:up>"}, {"input": "<up>"}]},
    {"press": "alt-x", "in": {"option_key": "alt"}, "repeats": 5, "gives": [{"input": "<alt-x>{repeats}"}]},
    {"press": "cmd-c", "label": "fn ⌘C", "gives": [{"copies": "abc", "reads": false, "runs": "copy"}]}]}
```

- `keys` are pressed once in every combination of `vary` (or in each of `states`),
  or only where `in` holds. `gives` says all that one press may do: what the host
  receives, what is copied, whether the pasteboard is read, which command runs, and
  with `"image": [40, 30]` how large a pasted image is. What iPadOS may do or leave is
  written as `"input": "{maybe:<ctrl-c><c:up>}"`.
  `key_reports` is the host's, every other name an option. Judged by
  `{"check":"key_cycle","press":"up","in":{"option_key":"alt"}}`, one claim for each
  item, or without `press` for all of them.
- `targets` are texts to be selected from one mark to another by `finger` or
  `trackpad`: `{"name":"wrapped","by":"trackpad","block":"…","from":{"row":0},"to":{"row":-1,"column":3},"ends":{"is":"selected"}}`.
  Judged by `{"check":"in_round","round":"wrapped","checks":[{"check":"selects","pointer":"trackpad","block":"…"}]}`.
- `asks` are single words, such as the controls of a sheet, or ロック as the last:
  `{"name":"compact","say":"Compact","hand":{"is":"touched","on":"setting:density-Compact","phase":"ended"},"done":{"is":"drawn","part":"setting:density-Compact","on":true}}`.
  Judged by `in_round` too. Where the word has the host receive something, such as a
  Paste, `done` is `{"is":"pasted","text":"clip-a"}`, and `hand` has to come before it: of
  a menu that is the key that UIKit's command comes as,
  `{"is":"key","chord":"cmd-v","origin":"menu","phase":"down"}`, for the menu itself closes
  later. Each round needs a text of its own. When something else comes instead, the round
  has failed after `settle_ms`, and the card goes on.
- `slip` of such a word is what a hand does by mistake with the same effect: the same once
  more, or the Paste of the edit bar that a trembling finger gets,
  `{"is":"any_of","of":[{"is":"menu","name":"edit_bar","picked":"Paste"},{"is":"key","chord":"cmd-v","origin":"menu","phase":"down"}]}`.
  The round comes again then and blames nobody, also when the hand was ahead of the card.
  What the first of two gave is judged all the same, and when it had given nothing before
  the second, the round has failed. Without `slip` a second Paste reads as a doubled one.
- The number on the card goes down when the app is through with the round, `rest_ms`
  included: the setup page can say "go on when it is lower". Behind a slip it stays, so
  the page also has to say "if not, once more".
- A mark is one cell. `near` lets so many columns beside it count: a finger needs 1 or
  2, and no `near` is for an item about the very half of a character
  (`"from":{"column":1,"near":1}`). A finger has to rest for half a second before it
  moves, unless Select text is on; a tap, a scroll and a click are no selection and
  leave the round open. A text that `print` prints lies on the first rows, where the
  edit bar comes: print empty lines before it, `{"do":"print","host":"h1","text":"\n\n\n\n"}`.
- An end with Copy of the edit bar is `{"is":"menu","name":"edit_bar","picked":"Copy"}`,
  by the word on the button; any copy is `{"is":"copied"}`. Without `set`, `copy_on_select`,
  `drag_select`, `command_key` and `terminal_priority` are the owner's.
- A control that is chosen already shows nothing when it is touched. So `before` or
  `prepare` sets another value, also for the second attempt:
  `"before":[{"do":"set","option":"compact","value":false}]`. The sides of a choice are
  `setting:density-Compact`, `density-Regular`, `sidebar-Dense` and `sidebar-Roomy`, and
  of `option-key`, `command-key`, `shortcut-priority`, `japanese-candidates`,
  `start-selection`, `copy` and `return` the one with `-1` is Alt, Ctrl, Terminal, At the
  caret, Drag, On selection and Automatic, the one with `-0` the other.
- `before` arranges something for the rounds of a state, before its options are set;
  `before` and `after` of a target or a word do it for that one. The range that one text
  left still stands at the next, and a hold inside it selects nothing: print the text
  anew for each. `rest_ms` waits for what must not come.
- `noted` with `"what": "rounds"` writes down which chords came for each key.

### What a claim can ask

Besides what the sections above name. The comments in `checks.rs`, `facts.rs` and
`pattern.rs` say more.

| Pattern | Example |
|---|---|
| a contact that moved, by distance and time | `{"is":"dragged","pointer":"trackpad","on":"text:https://a.example","at_least":44,"within":600}` |
| a double tap | `{"is":"twice","of":{"is":"touched","on":"terminal","phase":"began"}}` |
| the n-th time | `{"is":"nth","n":2,"of":{"is":"lifecycle","phase":"background"}}` |
| a contact on a printed text, near the middle of a part, or that ended beside one | `{"is":"touched","on":"text:beta"}`, `{"is":"touched","on":"tab:h1/t2","within":12}`, `{"is":"touched","on":"terminal","ended_off":"terminal"}` |
| modifier keys that are down | `{"is":"modifiers","cmd":true}` |
| a word that is complete, by letters or in one piece | `{"is":"typed","text":"mikan","at":"h1/p1"}` |
| the software keyboard by its place and size | `{"is":"keyboard","raised_over":1,"raised_up_to":40}`, `{"is":"keyboard","wide":false}`, `{"is":"keyboard","high":300}` |
| a picture that another app copied, with no text beside it | `{"is":"copied","own":false,"image_only":true}` |
| any key with Option, any code that begins like this | `{"is":"key","chord":"alt-*"}`, `{"is":"log","code":"grace_*"}` |
| a window that was opened again, a round of a cycle, the end of all of them, those that came again too | `{"is":"reopened"}`, `{"is":"round","what":"compact","over":true}`, `{"is":"round","what":"*","over":true,"left":0}` |

| Fact | Value |
|---|---|
| `{"text":"status_line"}`, `{"painted":"key_row:*"}` | the text a part was painted with; how many parts of this name can be seen |
| `{"first_of":"palette.rows"}`, `{"last_of":"palette.rows"}` | the ends of a list, to compare with `same_as` |
| `window_kind`, `terminal_height`, `modifiers`, `reopened` | `full`, `beside` or `free`; points; the keys that are down; true after a window that was opened again |

| Check | Passes when |
|---|---|
| `was` | the fact had this value right before the moment, as a condition on what the hand met: `{"check":"was","fact":{"screen":"find.open"},"value":true,"moment":{"is":"key","chord":"escape"}}` |
| `between`, `grows`, `faster` | a number stayed in its bounds; went on growing with no gap longer than `gap_ms` (`mode.heard.h1`); events came closer together after `across` than before (key repeats after a finger moved outwards) |
| `panes_resized` | one side gained what the other gave up, and every other pane stayed: `{"check":"panes_resized","across":{"is":"touched","phase":"ended"},"gone":"p2"}` |
| `on_cells` | the part lay exactly on the cells of a printed text: `{"check":"on_cells","part":"underline","text":"https://a.example","given":…}` |
| `aims` | every finger on a row or tab made one request for just that one: `{"check":"aims","on":"row:h1/w*","method":"space.focus"}` |
| `arrives` | of many quick presses, `complete`, `in_order` or `chord_in_place`: three claims that fail apart where `each_press_once` fails as one |
| `image_of_the_screen`, `joined_emoji` | an image that came has the shape of the iPad's screen; a field holds one emoji joined out of several |
| `placed` | also `below`, `left_of`, `spans`, `centred_on` with `off`, and the part may be `last_row`, `terminal`, `window` or `keyboard`: `{"check":"placed","part":"last_row","above":"keyboard","gap":20,"given":…}` |

`noted` can write down `{"presses":["focus"]}` (every hardware key, what came of it
and what each of these facts was then), `{"values":"language"}`, `longest_stall`,
`rounds` and `layout` (the keyboard's, from the keys that typed `(` and `)`). An
expected line may hold `{one}` (any one character), `{last_commit}`, and `{repeats}`
behind a letter too.

A hand that gets no answer does it again, within a second or two. Over the whole gesture
the second try makes up for the first one that was lost, and two right answers read as a
doubled one. So judge what each act gave, not the sum:
`{"check":"during","from":{"is":"key","chord":"e","origin":"hardware","phase":"down"},"each":true,"times":{"at_least":1},"checks":[{"check":"receives","stream":"e","at":"h1/p1"}]}`.

### The card of a busy hand

- While a hint, a round or a step with `done` stands, a card that had to shrink is a
  strip with just that line, large.
- A question with more than three choices has them in two columns. `"drawing":
  "sample"` puts a box, an underlined line and an image beside it, drawn by GPUI on
  this screen; `{"parts":["key_row","terminal"]}` draws where the parts lay.
- `text` is set in the terminal's font.
- A setup page with `ready_when` begins by itself once that is so by what was recorded
  since the session was begun or gone on with, and `copy` puts a
  text on the pasteboard for another app:
  `"ready_when": {"check":"is","fact":"hardware_keyboard","value":true,"given":{"is":"start"}}`.

### Playing it in a test

Each gesture has a play in `hand_tests`, a few lines that do what the card says:

```rust
fn drag(hand: &mut Hand<'_>) {
    let (from, to) = hand.ipad.text("beta gamma"); // the cells it is drawn on
    hand.ipad.pointer_drag(&[from, to]);
}
```

`glass.rs` has `finger_drag`, `hold_and_drag`, `hover`, `click`, `secondary_click`,
`pointer_scroll`, `finger_on_part`, `chord("ctrl-shift-c", 600)` and
`soft_keyboard(Soft::Docked(400.))`, `pencil`, `key_row(400., &["ctrl", "arrows"])` and
`pull_key("arrows", 1000, 60.)`; `ipad.rs` has `leave`, `come_back`, `turn`, `idle`,
`lock(27_000)` and `wifi(false)`. `hand.cycle(|ipad, name| …)` goes through every round by itself and asks the
play only for what no card can tell it, such as the lock. `moves.rs` shows each.
`native.rs` has what UIKit does by itself: `sees_the_edit_menu` (which entries are dimmed),
`picks_in_the_menu_bar(EditAction::Paste)`, `has_edit_menus` and `picks_in_the_long_press`,
`takes_a_picture` and `copies_the_picture`. The keyboard is attached when the page of a
stage that `needs` one is confirmed.

Each stage has its plays and its faults in two files of its own, such as `clip.rs` and
`clip_faults.rs`, and a line in `STAGES` and in `STAGE_FAULTS` of `hand_tests.rs`.
`clip_slips.rs` has a hand that slips on an app that is right. Its good
records for the judge's own breaks are in `crates/yebisu-check/tests/shipped_good/`.

### Conditions and silence

`only_if` of a claim lists what has to be so for it to be about anything: the
hand did this, iPadOS did that, an option is set. While one of them is not a pass
the claim is open and ends as `not_observed`, whatever its checks say, and the
result names the condition.

A condition reads the hand, iPadOS or the practice host, never yebisu: one that
yebisu can spoil would turn its fault into "not observed". The validator refuses
such a condition, and such a `given`, `first`, `across`, `from`, `after` or
`gone_after`, unless a claim of the gesture that does not wait for it fails
without it. Marked text is a condition only with
`"refused_too": true`, and a touch on a part that yebisu paints only when a claim
says that the part was painted.

Silence is a failure. A claim names an act of the hand, by `only_if` or by
`given`, `first`, `across` or `from`; once that happened and nothing more did for
`settle_ms` (4 s; the first real session has to confirm it), a check that still
waits for yebisu fails: "wanted ..., nothing came". An effect that comes later
does not take that back. The time yebisu is not on the screen does not count, and
`nothing_happened` ends the wait at once. A gesture whose host holds an answer
back for longer needs a longer `settle_ms`, or a cue that has the host go on
(`let_go`), or the catalog is refused; while a host holds a dial back, silence
says nothing. Nothing
fails while the hand is not through: when a check of the claim waits for the
hand, silence says nothing. So

- put an early act into `only_if` and the hand's last one (the Return that
  confirms) among `checks`. With the last act in `only_if` the claim could not
  fail before it; without it among the checks, a hand that pauses to read would
  look like a dead app;
- name an event of iPadOS that may not come (a late callback, a cancelled touch)
  in `only_if`.

`Catalog::shipped` refuses a claim of the hand or the eye that silence would leave
open for good.

### Checks that are not about one moment

| Check | Use |
|---|---|
| `during` | `checks` hold on the part from `from` to `until`; with `each`, on every such part. What is missing when a part ends is a failure, so end it with a key going up or a picture, not with a press whose own effect comes after it. Input outside every part is stray |
| `noted` | writes a value into the result, "none" included. Alone it settles only items of the kind `record`; beside checks that ask something of yebisu it only adds the value. The report says "recorded: ..." and never a bare pass |
| `selects` | a drag over a printed text: what is highlighted, selected and copied |
| `scrolls` | the history `follows` the finger, `coasts` after it, or is `caught`. A pan that runs into an end of the history says nothing |
| `placed` | where a part was painted: inside, above or clear of something, at the end or `always` |
| `painted_as_marked` | the painted composition is the marked one, and gone with it |
| `key_cycle`, `in_round` | the rounds of a cycle ("Cycles") |

After the host moved the focus, a Return that should have confirmed the old text
is a key and may reach the new pane without a tap (docs/variants.md). So
`dc-p4/7.2` is judged on the old text alone, and the Return is a note.

A confirmation that UIKit delivers late, after an explicit Paste or Select off,
settles nothing: whether it is new input is open (dc-log-p8/p8r2-4.6).

What `prepare` causes is no evidence. The app arranges the gesture, waits until
nothing moves (0.4 s, at most 3 s), and only then begins the owner's turn: the
session begins the gesture again under the same attempt, so the record has more
than one `gesture` event for it and only what follows the last one is judged.
The same holds for whatever happens while a stage's setup page is shown. One
thing is not forgotten: text, a paste or a key that a practice host receives
while the app arranges was asked for by nobody, so it fails the attempt.

The app's own checks (`auto`) run in the owner's turn, and a result that comes
after the attempt is over is dropped. An option set for one gesture goes back
before the next, also one that a command of `run` changed (`toggle_sidebar`, the
app zoom) or the hand, because the card said so. An option that is not set has the owner's value, so a gesture that
depends on one sets it, also to its default. An act that cannot be done, also
one of which its host says so later (`failed print on p9`), or whose effect is
not there within 20 seconds (a practice host on the screen, an arrangement
drawn, a picture on the pasteboard, a command of yebisu that ran), ends the
attempt as something the app could not arrange: nothing of it passes, and only
what had failed before in the owner's turn stays failed.

Time alone can decide as well: a key that yebisu took and no host received
within 1.5 s is lost. An open claim is therefore judged again every second,
although nothing new was recorded, and once more when the owner ends the
gesture.

What a gesture begins with can be arranged without a hand:

| Act | Does | Example |
|---|---|---|
| `run` `settings:PAGE`, `settings_end` | opens the settings at a page (`fonts`, `appearance`, `sidebar`, `keyboard`, `ipad-key`, `general`, `notifications`, `input`, `connection`), or turns it; scrolls it to its end | `{"do":"run","command":"settings:input"}` |
| `run` `hosts`, `close_hosts`, `hosts_screen` | the Hosts sheet; the screen without a terminal | `{"do":"run","command":"hosts"}` |
| `run` `show_host:HOST` | puts a host in front that was opened before, as a tap on its row does, and dials nothing; also `x1` and `x2` | `{"do":"run","command":"show_host:h1b"}` |
| `run` `select_text_on`, `select_text_off` | Select text, whatever it was | `{"do":"run","command":"select_text_on"}` |
| `run` `hide_keyboard` | the software keyboard goes and the terminal keeps the focus, as with its own hide key, and stays away until a tap, also in the next gesture on that host; `release_focus` takes the focus too | `{"do":"run","command":"hide_keyboard"}` |
| `run` `link_card` | the card of the practice address that was printed last; after a pick give it some 800 ms | `{"do":"run","command":"link_card","after_ms":800}` |
| `run` `toggle_split_direction`, `close_search` | the entry of the … menu; the search panel goes | |
| `fill` | a text in Find, the palette or the form of a host (`find`, `palette`, `form_host`, `form_name`, `form_ssh_options`), with the focus and the caret at its end. `@x1` is the address of the prepared host | `{"do":"fill","field":"find","text":"pre:"}` |
| `select` | all of a printed text, as a pointer that was let go | `{"do":"select","host":"h1","text":"日本語 ABC"}` |
| `call_back` | once yebisu is in the background iPadOS counts the time and shows a notification. Without the owner's permission for yebisu's notifications the act fails before he leaves | `{"do":"call_back","after_ms":25000}` |
| `stay_here` | in this gesture an address, also of a forward, is recorded (`opened` with `accepted: false`) and not opened | `{"do":"stay_here"}` |

All of it is recorded as the synthetic key `run` with its name, a filled text is no
`commit`, and all but the hidden keyboard is undone with the gesture, when it is repeated,
and by a new launch. In a chain `stay_here` and `call_back` hold for the gestures that name
them in their own `prepare`. The `asks` of a cycle name one control of the
settings after the other; what turns the page is `run settings:PAGE` in their `before`.

`open` also lets a text input go on that the gesture before left paused, and closes an
edit menu of iPadOS and the search panel. With `"away": true` nobody answers the dial
until `restore`; `h1c` is for a host that yebisu was never connected to.

`run` has yebisu run one of its own commands (`next_tab`, `split_right`,
`command_palette`, `find` and the others of its catalog) or open a sheet
(`settings`, `add_host`, `edit_host`), focus a pane of a Herdr 2 tab
(`focus_pane_1` to `focus_pane_4`), or take the focus from the terminal and give
it back (`release_focus`, `focus_terminal`). It is recorded as a `synthetic` key
`run`, so it never counts as the hand's, and one that yebisu refuses fails the
act. `copy_image` with `noise` makes a picture no encoder can shrink (2700 by 2700
is over 16 MiB); with `text` the same copy also has that text.

The card must not hide what a gesture looks at. It keeps clear of the row with
the cursor, so a practice program shows what the owner has to read near it:
`edit` has its mode on the first row, not on the last as vi does. It also keeps
clear of every part that a claim or a question of the gesture names (`part`,
`on`, `ended_on`, `above`, `clear_of`), that a cycle has the hand touch, that ends a
step or that a hint has a ring around, where that was painted last; `terminal`
and `pane:ID` are none, because the card has to lie on something. So name the
part in a claim, or the card may cover it.

A gesture ends when all its claims are settled and nothing more arrived for its
quiet time: 0.9 s when a claim minds what comes later (`receives`, `never`, a
count with `exactly` or `at_most`), 1 s after a cycle, none for a gesture that has
only `auto` checks, and 0.5 s otherwise. `quiet_ms` says another one. A text the practice host receives that the running gesture did not
ask for fails the session's `no stray input` claim, so a late or doubled
delivery cannot hide between two gestures.

## Practice hosts

`h1` and `h1b` speak Herdr 1, `h2` and `h2b` Herdr 2. Each is a thread in the app
behind a socket pair, so the production clients, the host list, reconnect and
launch restore treat it as any saved host; only the dial ends there. Its address
is in the reserved domain `practice.invalid`, which no network resolves. Nothing
in a host waits for the app's window, so it answers as long as iPadOS lets the
app run, also during the 20 s grace; that has not been tried on an iPad.

### What they do on cue

| Act | Effect |
|---|---|
| `open` | the state every gesture starts with: an empty prompt in `p1`, which has the focus, no agent and no pin, nothing delayed or refused. A command that still waits is answered before it, or ends with its link. It undoes every act on the host before it. With `prefix` (`ctrl-a`) the host's own Herdr config names that key, and the app reads it as the host's file |
| `arrange` | 1 to 6 `spaces`, 1 to 9 `tabs`, 1 to 4 `panes`, up to 12 `agents` and 12,000 `lines`. The first space has the tabs and its first tab the panes; every other one has a single pane. Panes are numbered from the front: those of the first tab, then one for each further tab, then one for each further space. Four panes stand as `1 \| 2 over 3 \| 4`. Names are longer than a sidebar from the third on. It comes after `open`, and the next act waits until the app shows it. It looks the same in every attempt, whatever size the host had before |
| `shell`, `print` | runs a line in the practice shell or prints a text, in front or in `pane` |
| `agent` | an agent takes the state `idle`, `working`, `blocked` or `done`; a pane without one gets one |
| `fault` | `slow_dial` holds every dial back (at most a minute), also over a `restart`, until the next `open` or the end of the session, which also let a dial go on that still waits. On Herdr 1, for the next command only: `snapshot_first` shows the change at once and sends only the reply after the `delay`, `burst` sends the snapshot, the reply and the next snapshot with its surface (the focus on the pane after) in one write, `ack_only` answers and changes nothing |
| `let_go` | what `slow_dial` and `delay` hold back goes on, and nothing is held back any more. As a cue on the hand, such as the first letter typed under "Connecting…". A `drop` refuses every dial until `restore`, so a link that is lost and comes back late is three cues of one moment: `drop`, `slow_dial`, `restore` |
| `delay`, `refuse`, `drop`, `restore`, `restart`, `incompatible`, `report_keys`, `indent`, `focus_pane`, `popup` | as `crates/yebisu-check/src/catalog/act.rs` says |

The two Herdrs have different commands, requests, arguments and receipts.
`catalog_tests` refuses an act or a claim that names what only the other one
has, a pane that no act before it made, and an act that a later `open` undoes.

A marker word stands between 【 and 】 and counts only with both of them:
`h1/t2` and `h1/p3` after an `arrange`, and the word at the end of `count`.
`practice::marks::words` finds them in a row, for `frame`.

The shell has, besides `echo`, `printf`, `cat`, `edit`, `keys`, `glyphs`, `flood`,
`clear` and `exit`:

| Command | Prints |
|---|---|
| `lines 300 [links]` | numbered lines; with `links` every third one holds an address, with `links2` two of them, the second from the middle of the pane on |
| `block NAME` | a text to be selected (`numbers`, `wide`, `path`, `emoji`, `mixed`, and `all`, in which one of two Japanese lines leaves the last column blank on every width) on a cleared screen, below the 48 pt of the edit bar; `block NAME last` ends above the prompt, so more output moves it. The host says where it lies (`block`), and again whenever a resize or more output moved it. `print` does the same for a text without control sequences |
| `links [KIND]` | an address of each kind: `plain` in a sentence, `kana` with Japanese in its path, `osc8` behind other words, `wide` among wide characters, `mailto`, and `long`, which no iPad shows in one row; `links long 150` has that many characters |
| `flood 30s` | output as fast as the app takes it, for that long |
| `count 60 [WORD]` | one line a second, and at the end WORD as a marker that only the screen shows |
| `full [2]` | the whole screen again and again, one number on every row inside a closed frame; 2 s after the last change of size it holds still, until `full` runs again |
| `returns` | asks for the kitty flags 1 and 4 (`CSI > 5 u`) and shows each input as the bytes that came |

`print` has a place: `"at": {"row": "middle", "column": "right"}`. A row is `free` (the
first below the edit bar), `first`, `middle`, `last`, `beside_keyboard` (the free one
nearest to the software keyboard), `{"at": 3}` or `{"over": "TEXT"}`, the row that shows
TEXT; a column is `left`, `centre` or `right`. The screen is cleared and the text can be
selected. With `"keep": true` the screen and the text to be selected stay, for marks
beside it or other words over a row.

`arrange` takes `names`: `{"s2": "プロ", "t1": "mikan", "p3": "mikan momo"}`, which count
as given by a hand (a pane has a name on Herdr 1 only). `cat` shows Option as a terminal does, `^[p`.

Faults besides those of an answer's order: `slow_dial` and, on Herdr 2, `hold_upload`
hold a dial or the answer to the next image back for up to a minute, or until `let_go`;
`lose_upload` never answers the next image; `silent` is a host that hangs: its links
stand and say nothing, and new ones work.

The pages behind the links come from a small server on `127.0.0.1:47156`, which
runs from the first act on that prints a link. The app's port forwards listen in
the same way, so the build needs no other entitlement, and no other device
reaches it. A page that is opened is a `request` of the host `pages`; any other
path is recorded as `other`. Whether iPadOS lets the app answer while the browser
is in front has not been tried on an iPad: without that request, ask the owner
what the browser showed.

### What they record

Receipts name the connection they came over: `link` grows with every dial, also
over a relaunch. Herdr 2 has the `bytes` of each input; Herdr 1 hands keys and
texts over by name, so it has none. Requests have `direction`, `label`, `mode`,
`query`, `offset` and `lines`, and `columns`, `rows` and `history` where a size
or a history is asked for; `attach` has `link`. A command is followed by
`answered` or `refused` with its name when the reply goes out, and on Herdr 1
each snapshot by `sent snapshot`. That and `notified` say that somebody was
connected to hear it. Herdr 1 records how far it was told to scroll; Herdr 2 is
told nothing, so there only the app knows.

### Where they are simpler than a real host

| Practice host | Real host |
|---|---|
| Ids are `p1`, `t1`, `w1` | Herdr 1 writes `w1:p1`; to the app both are opaque |
| The shell reads what the host recorded, not a pty | a shell behind a terminal; line editing is enough for the steps and no more |
| Bracketed paste is on in every program | only where the program asks |
| No SSH: no open ports, no list of running spaces, and one space (`default`) on Herdr 2 | read over SSH beside the dial. The Herdr config is the exception: the app gets it where it would read the file |
| Every command of Herdr 1 publishes a snapshot before its reply, unless a fault says otherwise | the daemon publishes what changed, in an order that the client may not rely on |
| An agent keeps `done` until an act changes it | Herdr 1 calls a finished agent idle once its tab was looked at |
| A notification is withheld while a viewer has its tab in front and reports the focus, and is not sent later (`withheld finished`). That is how the written steps describe it | the daemon's own rule, whose source was not read |
| The app alone lays out the panes of Herdr 2, so the host computes a block's place from the document and the sizes. It is right while the panes of the tab share the screen | nobody asks a real host |
| `terminal.put` keeps nothing; the path is fixed | writes the file |
| `silent` goes on reading and recording what arrives on the silent link | a machine that hangs reads nothing, and the app's sockets fill up in the end |
| `hold_upload` holds the reply only; the image counts as received at once | the reply comes when the file is written |
| `away` refuses before anything is said | a machine that is off gives no answer, and the dial ends by its own limit |
| On Herdr 1 a pane of which nothing was asked yet is printed anew for a new size | folds its lines over |
| A core that starts again has the first document, with a version after the last | keeps the document |
| A Herdr 2 receipt does not say in which direction a tab was split or what a name became: the app writes both into the document. Read `layout.*` | the same |
| Joined emoji take two columns for each part, as in the app's own emulator | Herdr 1's emulator may count otherwise |
| 12,000 lines of history in every pane | configured on the host |

A host waits for nobody: a viewer that takes no bytes for 5 s, or leaves 8 MiB of
output unused, loses its own link and no other.

### What is given back

| Changed | Back |
|---|---|
| The practice host | with the next `open`, and at the end of the session, when its thread stops |
| The app's tab, pane, zoom and split direction on a Herdr 2 host | with the next `open`: the host is then opened as for the first time |
| Settings, command palette, Find, rename, search, the host sheets, the forward sheet, New space, the menus of a row, iPadOS's edit menu, the link card, Resize panes, Select text, a selection | with the next `open`, after a gesture with `run`, `fill` or `select`, and at the end |
| The focus that `release_focus` or the hand took from the terminal | with the next `open` |
| A setting that a command of `run` or the hand changed | before the next gesture is arranged |
| The tabs of a Herdr 2 practice host, which the app writes into its container like those of any other (`core-…-default.json`), and agents pinned on a practice host | at the end or a pause of the session, and at the next launch when the app was killed in the middle; the pins also with the next `open` |
| The pasteboard | never ("Running it" below) |

On a Mac the hosts outlive a closed window, with everything typed into them, until
the session ends or is paused.

## Order

Conditions that need the owner's hands on something else come once each:
hardware keyboard on, off and on again, software keyboard docked, floating and
split, a full and a narrow window, Wi-Fi off, lock, Home, force quit. The stages in the
catalog follow that order.

## Running it

On the Mac, with the iPad connected and unlocked:

1. `just ipad-session` builds the app with the session, signs and installs it
   like `just ipad`, under the same identifier, so saved hosts and the key stay.
   The build knows its commit; with uncommitted changes the results say
   `-dirty`, and the build's own check fails.
2. On the iPad the app opens to a start page: begin (「実機確認を始める」), go on
   with an unfinished session (「続きから」), or use the app without one
   (「普通に使う」) until the next launch.
3. `just ipad-session-results` copies every session on the iPad into
   `target/device-check/<start time>/` and prints one line for each. It can run
   at any time, also in the middle of a session. A session's results then go
   into the repository with
   `python3 scripts/device_check/ingest.py target/device-check/<start time>`.
4. `just ipad` puts the normal app back. Finish or pause the session first: only
   a build with the session can give back the settings one still holds.

On the card:

- Its first line has the number of the gesture and the minutes left: the plan of
  the gestures ahead at the pace of those the owner did so far. The bar under it
  is the part of the planned hour that is done.
- A stage begins with a page that lists what to connect or change. 「準備できた」
  begins its first gesture; 「今は準備できない」 asks for a reason and records
  every gesture of the stage as not possible.
- A gesture closes by itself once every claim was seen. When one is wrong the
  card waits: 「もう一度」 repeats the gesture (the failure stays in the record),
  「失敗として記録して次へ」 keeps it and goes on. 「今はできない」 asks for a reason.
  What was wrong is said in Japanese (`view_words.rs`), with the record's own
  reason behind it. While an image is on its way these buttons wait for it, 3 s at most:
  it belongs to the attempt in which it was pasted.
- 「操作したのに反応がない」 is for an act that had no effect. It is judged at once, or as
  soon as an image that is on its way has arrived:
  what the hand did counts, and what is missing fails. When the record has
  nothing of the hand either, nothing fails, and the card asks to do it again.
  When it has all of it and only an answer is missing, the card asks for that.
- An attempt that nothing can settle any more says so: the owner was not looking,
  a question's moment passed without an answer, marked text went when the app left
  the screen in a gesture that is not about that, or the record has nothing of what
  the hand did. 「見られなかったと記録して次へ」 goes on, and the claim ends as
  `not_observed`.
- A question that asks about a moment is on the card only then, and the pill
  lights up. The first answer to a question counts. What a claim about it says is
  on the card only after the answer, so only 「もう一度」, or the next such moment,
  asks again.
- A claim that only writes something down says 「記録した」 and the value, never
  that it was right. The last page counts such items apart.
- A touch on the card is recorded as one on the card (`on: card`), so it never
  passes for one on the app.
- A tap counts only after the card looked the same for half a second. After a tap
  another button may lie under the finger, and the second one of a double tap
  would skip a stage or answer a question that nobody read.
- ↑ and ↓ move the card to the other edge, － makes it a pill. It leaves the row
  where text is being composed and the parts the gesture is about by itself, and
  becomes a pill when there is no room. A tap on the pill opens it all the same,
  over the parts, or over the row where nothing else has room: above a docked
  keyboard the pill is often the only way to the steps and the buttons. It never
  lies under a floating keyboard while there is a place beside it.
- 「中断」 pauses at once: the owner's hosts and settings come back, and the start
  page opens. 「いったん端末を使う」 leaves it for the terminal; a pill at the edge
  leads back. 「続きから」 begins at the setup page of the same gesture. An attempt
  that had failed by then stays in the results, also when the owner closes the
  app instead, and also when the app could not do its part after that. What
  closing it does to an open attempt, such as ending a composition, is no failure.
- The start page of an unfinished session and the last page list what failed, each
  gesture with the recorded reason, then what could not be done or was not seen,
  and the gesture done last, also when it passed: a finger may have slipped onto an
  answer. 「やり直す」 does one again as a new attempt,
  and the session goes on where it stood. Only the build that recorded it can.
- 「ここで終える」 on the start page ends the session for good and asks first.
- While a page lies over the app, nothing typed reaches a host, and no keyboard
  comes up. After the session or a pause, and on the first setup page, the owner's
  own terminal takes no input before a tap on it: the hand may still type.
- The pasteboard is not given back. A gesture that puts something there replaces
  what the owner had copied; iPadOS would ask before yebisu could read and keep
  that. The start page says so when the catalog has such a gesture.

Whatever ends a session before its last gesture gives every claim ahead a result
"not reached": 「ここで終える」, a new session in its place, and a new build, under
which the old record is closed with its own build's name.

A gesture that asks for a relaunch (its catalog entry names `relaunched`) goes
on by itself when the app is opened again within ten minutes, without the start
page. After any other end of the process the start page asks: after a pause, or
when the app ended while it was on the screen, which no owner does by closing
it. In the owner's turn such an end is a crash: when the session goes on, the
attempt is recorded as a failure of every claim that was still open, and the
gesture begins again. A
window that is closed and opened again in the same process is no relaunch
either. A new build never goes on in the old record: its results name one
commit, so 「続きから」 ends that and begins a new session at the gesture where it
stopped.

### Files

`Documents/device-check/<start time, UTC>/` in the app's container:

| File | Content |
|---|---|
| `events.jsonl` | every event, in order and without a gap in the numbers. One that could not be written, because the disk stood still for more than a minute or refused for long, is a `lost` in its place |
| `state.json` | `yebisu_check::session::Saved`, and for the next launch `hands` (the running gesture had come to the owner's turn), `left` (the app had left the screen) and `failed` (the running attempt had failed before that; its claims are among those of `results.json`); replaced at every gesture and whenever the app leaves the foreground; gone once the session ended, and of no use beside results that are `finished` |
| `results.json` | `build` (with the commits of herdr-uikit and of the Herdr fork), `session` (the start time in UTC), `started` (the same where the iPad is, with its offset), `catalog` (the session by its name in `index.json`), `finished` (true or false), `claims` (with the `notes` of what was only recorded; at the end of the session also every claim of a gesture that was "not reached") and `items` (an item that a gesture ahead names too has not passed yet) |
| `old-key.pub` | the old app's public key, once the owner copied it. It stays in `target/` |
| `key.pub` | this installation's own (`key_file`). It stays in `target/` |
| `hosts.secret` | makes the mark of the saved hosts one that nobody can try out |
| `host_log.json`, `host_keys` | added on the Mac by `host.sh log --into` ("The prepared host") |
| `mac.json` | added on the Mac ("What the Mac settles") |
| `owner/` | the owner's settings while the session changes them; removed when they are back, never collected. Half a copy counts as none: nothing is changed before the whole one is there |

`environment` in `build` is decided by the build: `device` only from the iPadOS
device target, `mac` when that build runs on a Mac, `simulator` from the
Simulator target and `host_test` in tests. Nothing at run time can raise it.

When the disk refuses, the card says so, and a session whose worker cannot keep
up records `lost`, over which no claim passes. Of several sessions the newest
one that passed or failed an item counts; one that skipped the item takes
nothing back.

### Checks the app runs alone

A gesture's `prepare` names them (`{"do":"auto","name":"log"}`) and a claim reads
the result (`{"check":"auto","name":"log"}`). What a check measured is its detail,
with the unit, and goes into the results as a note of the claim. A check that finds
nothing to judge answers `open`: the claim ends as `not_observed` with that reason.
Nothing waits on the UI thread, and every check ends before its gesture's planned
time is over: two seconds before that for the files of the session (and after 10 s
at the latest, unless something still has to appear on the screen), after 6 s for a
painted row, 10 s for the copied key and 1.5 s for the log.

| Name | Passes when |
|---|---|
| `build` | the build names a commit without uncommitted changes |
| `bundle_files` | the four bundled fonts and the license texts are in the app |
| `bundle_id` | the identifier is com.shin1ohno.yebisu |
| `cell_size`, `row_size` | the size of a `Cell` and a `Row` in this build is written down; open on anything but an iPad |
| `cell_widths` | the row 日本語 かな カナ 漢字 is painted with two cells for each character, and the font iPadOS chose draws each more than one and at most two cells wide, inside them (half a point allowed) |
| `device` | it is a real device, with a model identifier and a system version |
| `fonts` | the bundled family is registered with four different faces, and each has the Nerd Font symbols the terminal draws |
| `fork_pin` | the Herdr fork in Cargo.lock is the one Cargo.toml pins |
| `fresh_settings` | a directory without a settings file is read without an error and gives the settings in force; the gesture sets `all` to `default` first |
| `hosts_file` | the saved hosts are the listed ones, and no practice host is among them |
| `hosts_listed` | the Hosts sheet on the screen has painted a row for each saved host, in their order, and no other. Its detail is a mark of the list, which says nothing outside this session |
| `hosts_mark`, `hosts_same` | take such a mark without the sheet; it is the one of the first `hosts_listed` or `hosts_mark` of the session, also after a relaunch |
| `trusted_x1`, `trusted_x2` | the host key that yebisu trusts for the prepared host is the one that `host.sh` made |
| `key_file` | writes this installation's public key as `key.pub` into the session's folder, for the host and for the Mac |
| `memory_peak` | the largest `phys_footprint` of three seconds |
| `key_line`, `key_comment`, `key_enclave`, `key_group` | the line of this installation is a restricted P-256 key whose point is the one in the Keychain; its comment is `yebisu` or `yebisu-NAME`; the item has the Secure Enclave's token and its private half is not handed out; it lies in the app's own group. A Simulator has a software key and fails |
| `key_copied` | Copy put the whole line on the pasteboard |
| `key_same` | the key is the one `key_line` read before the app was started again |
| `key_mark`, `key_kept` | takes a mark of the key at the beginning of a gesture that could replace it; the key is still that one, in the same process. `key_kept` is a cue behind the last act of the hand |
| `key_apart` | it is not the old app's, which `old_key` took |
| `old_key` | the pasteboard holds one line with a P-256 key that is not yebisu's: it goes into `old-key.pub`, its fingerprint into the record. For a hand's gesture: iPadOS asks whether yebisu may read what another app copied |
| `local_network`, `same_pin`, `same_path` | for the gestures with the prepared host: a host key came from a private address and the search nearby is neither waiting for permission nor unavailable; no other saved host shares the pin of the one on the screen; the saved path is the text on the card, byte for byte |
| `log` | the diagnostics log, with its rotated half, holds this launch's `startup` and `window_opened`, no `panic`, and nothing but its four documented fields and static codes |
| `log_pid`, `log_startup`, `log_window`, `log_times` | it has lines of this process; `startup` once and first; `window_opened` and no `window_error`; both from after the moment iPadOS started the process |
| `log_has:CODE`, `log_lacks:CODE` | this process logged CODE, or did not, since the owner's turn began; judged after 1.5 s. Only in a cue: in `prepare` it would look before the hand did anything. The log names no host, so CODE may come from a saved host that is connected in the background; what is about one practice host reads its `link` events instead. `log_lacks:grace_*` is about every code that begins so |
| `memory_metric`, `memory_tool` | `phys_footprint` is read; the build that reads it names its commit |
| `option:NAME=VALUE` | the setting NAME of the settings file has VALUE in force and in the file, for example after a relaunch |
| `painted_row:TEXT` | a row of the practice terminal on the screen reads exactly TEXT |
| `profile` | the profile in the bundle covers the app and has not expired; open without one |
| `return_automatic` | every open practice host reconnects by itself |
| `settings_file` | the settings file holds exactly the settings in force |
| `settings_round_trip` | settings that differ from every default come back from a file unchanged |

No key, no comment, no team and no address is in a detail, nor how long a text of
the owner's is. `key_line` writes a
mark that is made of the key and the session's name, so two readings of one session
can be compared and nothing else.

These read the session's own files back (`crates/yebisu-check/src/review`). ITEMS
are item ids or groups of them (`dc-p4/`, `dc-p4/4.`), separated by commas. They look
at every attempt of a gesture of the hand or the eye about these items that ended
with a pass or a failure, and are open while there is none.

| Name | Passes when |
|---|---|
| `date:`, `commit:`, `sdk:`, `model:`, `system:ITEMS` | each attempt has it; the model and the system fit the environment |
| `started:ITEMS` | the results' date is that of the first of these gestures |
| `kind:`, `protocol:`, `herdr2:`, `prefix:ITEMS` | the host on the screen named its kind and its version, and every host that got input is of a known kind; it was a Herdr 2 (open when it was no practice host); its prefix is the one it was started with |
| `keyboard:`, `language:`, `report_all:`, `reports_on:`, `settings:`, `composed:`, `empty_start:ITEMS` | the condition is in the header and agrees with the events after it |
| `hold_kind:`, `hold_size:ITEMS` | the host's kind, and the size of the painted pane under the finger, for each finger that was held for half a second, with a menu or without |
| `copies:`, `devices:`, `destinations:ITEMS` | every copy of yebisu's has its text in the record; which pointers and which keys took part; every input has its host and pane, with their numbers. Each is open for an attempt in which nothing of the kind happened |
| `facts:KEY+KEY@ITEMS` | each attempt has these facts, known before the turn or in it, such as `facts:mode.status+layout.pane@s156/d1-`. What they were is the detail |
| `first_screen:launch` | writes down what yebisu painted first after this launch: the last terminal, the Hosts sheet or the screen with the hosts |
| `receipts:`, `whole_to:ITEMS` | every receipt lies inside the events that the results name; nothing was lost up to `after-156` |
| `trip_kind:`, `trip_phases:`, `trip_times:`, `trip_policy:`, `trip_links:`, `trip_log:ITEMS` | each trip away is inactive only or in the background, and has its times by the wall clock, the Return policy, the links before and after, its log lines. `trip_times` is open until a Return went to the terminal after the last trip |
| `restored:`, `settings_state:ITEMS` | density, shortcut priority and sidebar are the same after a relaunch; the settings file was saved, or failed, on each return, as this process says it |
| `only_practice:ITEMS` | no other address was dialed and no other host was on the screen meanwhile |
| `only_prepared:ITEMS` | the same, where the prepared host may be dialed too. An older record, which does not count that one apart, leaves it open |
| `results_complete:ITEM`, `results_decided:ITEM` | each item that ITEM is about (`crates/yebisu-check/scopes.json`, written by `scripts/device_check/scopes.py`) has a dated result from this device, and a failure its reason; with `decided` each is a pass or a failure. An item that no gesture asks for yet leaves it open |
| `kept:fork`, `kept:version`, `kept:launch` | the results name the fork's commit, the version with the bundle's number, and the process of the first launch |
| `arranged:PART+PART` | `link=h1`, `frame=h1`, `receives=h1`, `row=h1`, `tabs=h1:3`, `mark=h1/t1`, `did=h1:shell cat`, `agent=h1:p1:working`: connected, painted from that link, asked by the app, a row that can be seen, tabs with names of their own, a marker painted, an act done, an agent shown in that state |
| `host_hello:h1`, `host_search:h1`, `host_prefix:h1=ctrl-a` | the host named its version and protocol; it offers `pane.copy_search`; yebisu applies the prefix of the host's own file |
| `reports_follow:h1` | the app followed each switch of the key reports, and a key it sent gave a release only while they were on |
| `delays:h1/p1=10` | each of ten changes of the agent was painted within 5 s; the detail has all of them |
| `quiet:h1,h2` | each of these sessions is new and stood for a second, two seconds after it was painted, without a status that asks for a tap, in the bar or behind its mark. A host test fails: only UIKit gives the input back after the Hosts sheet |
| `image_read:WxH`, `image_sent:WxH` | yebisu read the picture of this size that the gesture had put there, of between 16 and 128 MiB; one of at most 16 MiB and fewer pixels arrived |
| `key_row:LOOK` | `on_keyboard`, `pager`, `no_gap`, `status`, and for an iPad mini with the English keyboard `mini_on_keyboard`, `mini_widths`, `mini_apart`, `mini_whole`, `mini_ctrl`: 15 keys, edges that touch within 1 pt while the row is at the keyboard. Open without a docked software keyboard, in landscape or on another iPad |

`run` sends a key of its own with `key:ctrl-enter` and opens a practice host while
the Hosts sheet is over the terminal with `open_from_sheet:h1b`. Both are recorded
as `synthetic`. `set` takes `notification_delivery`, and `all` with the value
`default`.

### What the Mac settles

`just ipad-session` keeps the facts of the install in
`target/device-check/install.json`, and `just ipad-session-results` puts them as
`mac.json` beside the session that this install started (the same process number),
with what that install printed into `target/disk.log` (an install that was tried
later says nothing of it) and whether the old app is still on the iPad. `scripts/ios/device_session.py` reads the build's
own output, `launch.json`, the copied log and the signatures of the two bundles,
and keeps only answers: no UDID, no name, no team, no identifier of the old app. No
script is told the keychain's password; that a hand unlocked it is the owner's
answer (`dc-p0p1/p1.2`), and without it that item stays open. `ingest.py` adds the
items that `scripts/device_check/mac_checks.py` settles from it.

Once, before the first session: `just ipad-session-old-app ID BUNDLE` names the app
that yebisu replaces and its last signed bundle. Without it the items about the old
app stay open, and so do those about its signature when the bundle is of another
version than the iPad has.

A log in which another guarded command wrote in between says nothing about the
install: those items stay open.

On the owner's Mac `just mac-results` does the same for `just mac` and
`just mac-register` (`scripts/ios/mac_runs.py`): what each run in `target/disk.log`
moved, signed and installed, whether the profile lists this Mac, how many things of
yebisu's name Finder has in the Trash, and the owner's answers to four questions
about the dialogs of macOS, which no script can see. Enter means that he does not
remember, and leaves the item open. It makes a directory like that of a session, and
`ingest.py` takes it in.

`status.py` counts an item that is about a whole section ("recorded before each
sequence", "every host of this run") as passed only when nothing of that section
waits for a result any more: what it is about is the ITEMS of its checks. It prints
a section for a comment with `--section dc-ssh/`.

## What still needs a person outside the hour

The signing keychain and the install. Hosts named in the older documents are examples
and are not used.

### The prepared host

`just ipad-session-host` makes a throw-away host on the Mac (`scripts/device_check/host.sh
prepare`), tells the iPad about it and starts yebisu anew; `just ipad-session-host-end`
keeps what it received beside the newest collected session and takes all of it away. So
collect the session first: one that never dialed the host is refused, and the host stays.
The same script runs on Linux.

- Two private sshds behind ports 4722 (`x1`, offers a Herdr 1) and 4723 (`x2`, a Herdr
  2), each with a host key and a home directory of its own below `/private/tmp/yb`. The
  programs are copies, and no command sees the owner's `~/.ssh`, his Herdr or its
  sockets: the runtime and the temporary directory are in the home too. It asks for no password: only the keys that were given may sign in, by
  default the newest `key.pub` and `old-key.pub` of the collected sessions.
- A relay counts what comes in over each connection (`received.jsonl`: time, number,
  bytes). The shell of `x1` shows what is typed and writes every piece of it down with
  the number of the connection; Control-D leads to an ordinary shell.
- `/private/tmp/yb/a b  c-d.json` is the path to be typed: a blank, two in a row, a
  hyphen, no link.
- `host.sh remove` ends every process that runs from that directory and no other, and
  deletes it. It refuses a directory that it did not make.
- It prints no address, name or key. Only the file for the iPad has them, in `target/`.

`host_checks.py` answers what only that log can (`ingest.py` adds it): whether the host
was given yebisu's key, and whether after a lost network exactly the new text came over
the new connection.
