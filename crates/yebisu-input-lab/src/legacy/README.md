# The input code of 2c5fd08 in the lab

`Legacy` is the input code of crates/yebisu at 2c5fd08 as a `Machine`. It is a
port, not a description: each function names the file and lines it comes from,
and the pure parts (`text.rs`, `terminal.rs`, `gate.rs`) are the original code
with other types. It follows a Herdr 1 host with the default settings.

## How it was compared with the application

`record.rs` writes every call the lab makes on the port: a press, a text
callback, a tap, what the host did, a task on the main queue, the SDK's answer,
the frames after a step. A host test in a private checkout of 2c5fd08 repeated
those calls on the real `Smoke` view, through `Window::dispatch_event` and the
input handler GPUI had installed at the last draw, with a connected client on
an in-process peer that says only what the test tells it. After every step it
compared:

- whether the app took a press, and whether the input source sees it first;
- everything the peer received, in order, with pane and connection;
- the text of every field, the marked text, the text before the caret, the
  composition;
- `accepts_text_input`, the focused element, the destination, `ready`;
- the fence, tap hold, Find's `paused` and `needs_request`, the closing press,
  `palette.retiring`, `retirement.reason`, `navigating`, `restore_keys`,
  `needs_focus`, `consumed`, `preparing`, the status line;
- what waits behind a paste or a size, and the latch of the key band;
- requests for the software keyboard and for a new text view.

The iOS-only code ran too: native_retirement.rs, the iOS half of
find/retirement.rs and the palette's `retired_origin` were compiled for the
host against a stand-in for the two retirement calls of herdr-uikit.

| Runs | Agree | Calls compared |
|---|---|---|
| A shortest run to each distinct outcome of a search, all on `Timing::Pad` | 4738 of 4738 | 42051 |
| Random, 4 to 25 steps; 2694 on `Pad`, 643 on `Queued`, 663 on `AtOnce` | 3997 of 4000 | 113017 |
| Random, on a seed first used after the last correction | 1497 of 1500 | 43111 |

The six that differ:

- Three times Command-V is held while a field opens. The application pastes
  into the field with each repeat, and the lab has no paste into a field.
- Two resizes before a switch to the other host. A resize in the lab always
  gives a new size; the test's window has two heights and came back to the one
  the other host knew. With one or three resizes they agree.
- A name is sent while a tab switch has no answer. The client library keeps a
  second request, and all input behind it, until the first is answered
  (sheprd-client/src/session.rs:458-466), so the test cannot read on. All calls
  up to there agree. The port knows nothing of that wait.
- Text goes to the other host while a paste given up for the switch is still
  being prepared. The test does not read a host's input during that, and the run
  had gone back by then. With the paste answered first they agree.

`legacy record <steps>`, `legacy walks <count> <seed> <longest>` and
`legacy outcomes <limit>` print the runs: `walks 4000 90210 20`,
`walks 1500 555001 20` and `outcomes 30000`. The numbers belong to the lab as of
adebfb8; another lab makes other runs. The checkout is not part of the
repository.

The test sees small mistakes. Thirteen wrong versions of the port, each with
one rule of 2c5fd08 left out or changed (the fence, the refused view, the held
paste, the tap hold, the consumed Escape and others), were compared on 600 runs
each. Every one was caught, by 1 to 19 of the 600.

## What the comparison corrected

- A hardware keyboard, a native field or a missing software keyboard takes the
  key band away, and the latch of its Control with it.
- The release of Return on a focused name, port or path field is a click in
  GPUI and asks for the keyboard again.
- An unchanged name closes the rename field without a commit, so nothing is
  held until a tap.
- The palette refuses a text with a line break whole and the port field submits
  on one. UIKit inserts such a text for Return after a dead key.
- A window too small for the terminal asks the host for no size.
- A snapshot that names another tab drops the frame of the old one. Keys until
  the new frame are refused and never sent; the port had sent them to the old
  tab.

Two mistakes of the lab made this version look wrong or right where it is not,
and are repaired: `Letters` offered the key band although a hardware keyboard
hides it, and `Machine::drains` makes UIKit deliver what it holds unless a
version says no. Nothing in 2c5fd08 does that.

## What the comparison cannot show

A wrong assumption that the port and the test share passes unseen. One did: both
let a tap end the latch, until reading the draw order showed that it does not.
They still share these:

- **UIKit and herdr-uikit are models.** The order of callbacks comes from
  `sim.rs` and docs/uikit-facts.md. The stand-in for the SDK refuses a new view
  only while a key is held, or, for Find, inside a callback; it never reports a
  stale press ledger or a request interrupted by another callback, and the
  release of a held key always reaches GPUI.
- **Korean.** 2c5fd08 keeps no text of the terminal, so UIKit finds no syllable
  before the caret. In the lab herdr-uikit then sends Backspace to the program
  and the longer syllable after it (F23, F24). That is right wherever the
  program deletes one character for a Backspace.
- **Frames settle.** Between two steps several frames are drawn and the 33 ms
  poll has run. What happens inside those 10 to 50 ms is not shown: the reader
  and the drawn copy disagreeing, Find's one or two frames until its
  acknowledgement, the two or three frames before the rename field exists.
- **A native field** (search, rename) is presenting, then open, then restoring,
  each change one task on the main queue. Editing in it is UIKit's and was not
  compared.

## What it leaves out

Each of these exists in 2c5fd08 and not in the lab, so nothing here says
anything about it.

- Herdr 2, and with it the worker that drops input of an old epoch in silence.
- Select mode, text selections, the link card, the edit menu, the native Copy
  and Paste commands, the Herdr prefix style, Option as Alt.
- Palette rows: Return in the palette runs a command that changes nothing.
- A paste into a field.
- The app asking to hide the software keyboard: Return or Escape in the name
  and path fields, a tap on a tab, New space. The latch of the key band also
  outlives a keyboard the person puts away, which it does not in the app.
- An answer to a tab switch that comes before the snapshot. `answer` brings
  snapshot and frame, `answer-early` the snapshot. After the answer alone the
  app has the old tab as its place again and is ready to send to it. Which order
  a host uses is not recorded.
- Option, the prefix key and the quote key, which the lab offers only to the
  new core.
- The size the app asks for when the Find bar opens or closes is answered at
  once.
- Background keeps the link, as inside the 20 s grace on an iPad.
- In a window without room for the terminal (`App::tight`): Find, the palette,
  search and rename.

Settings opens on Appearance, the page with the path field. Over a sheet, the
palette or a native field its button cannot be reached: the tap closes the
palette or the field and does nothing else.

One fault outside the lab was run on the real application by hand: Return on the
palette's Find row, then Escape in Find. After that the app takes every key and
sends none, the status line says "Connected", and a tap on the terminal changes
nothing; opening and closing Settings does.

## Before calling a run a fault of 2c5fd08

- `accept-twice` and `told:commits` are not what an iPad did in any recording
  (docs/uikit-facts.md F19, F7). They may happen on a Mac.
- On `Timing::Pad` a key can overtake the letter before it. That needs both
  within the delay of a key's text, 13 ms in the median and under 79 ms for 95%
  on the Simulator (F3). Nobody measured a real keyboard.
- The first hardware letter after `hide-keyboard` or `resign` is lost if UIKit
  has to type it. Without a first responder a press gives no text (F43); what
  herdr-uikit's own recovery makes of that press is not recorded.
