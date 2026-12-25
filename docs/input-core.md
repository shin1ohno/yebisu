# The input core

Every key and every piece of text goes once to the place that shows the
cursor. `crates/yebisu-input` decides that for every surface;
`crates/yebisu-input-lab` runs it against every order of events. This file is
the contract between the core, the app around it and UIKit.

## The place

The place is a function of one value the app hands over, `World`:

- `layers`: the open surfaces, top one last, each with its text fields;
- `dest`: the terminal under them: `Gone`, `Expected(request)`,
  `Pending(target)` or `Live(target)`.

The top surface's field with the cursor is the place; with no surface open it
is the terminal. Nothing else can change the place, so no state exists that a
tap on the terminal would have to end. There is no fence, no ticket and no
flag to give keys back.

| `dest` | When | What is typed now |
|---|---|---|
| `Gone` | not connected, no pane, window too small | is refused and the person is told |
| `Expected(n)` | the person asked for another terminal, the host has not answered | waits for the terminal that answers request `n` |
| `Pending(t)` | the terminal is known, its frame or its size is on the way | waits, then goes to `t` |
| `Live(t)` | the frame with the cursor is drawn | goes to `t` |

A target is the connection generation, the daemon's boot and the pane or popup
id. It holds no revision and no epoch: a sibling pane that ends or a zoom does
not make the same terminal another place. Input typed for one target never
reaches another; if its target is gone it is refused with a static reason.

`dest` comes from the frame that is drawn, not from the newest reader state.

## What the core does with a key

1. A press is claimed when it goes down, by the place that shows the cursor
   then. Repeats and the release follow the claim. When the place changes, the
   old terminal gets the release it was promised and the key is spent: it does
   nothing until it is pressed again.
2. A hardware key that types a plain character is sent from the press itself.
   UIKit is not asked, so no late callback exists for it. UIKit gets the press
   only when the input source composes, when the key may be a dead key, or when
   there is marked text.
3. Text from UIKit belongs to the oldest press whose text is still to come,
   else to the composition it ends, else to the place now.
4. When a composition loses its place, its text is given to that place, once.
   The core then recognises what UIKit still says about it (the same text
   again, or the same text in front of new text) until UIKit has been told
   that the text changed.
5. What waits for a terminal is kept in the order it was typed, a paste
   included. A failed paste drops the paste only.

## The app's side

The app has exactly one focus handle for typing, one input handler and one set
of key listeners, all at the root of the window.

- `Smoke::input_world(&self)` builds `World` from what is open. It is called
  before every key and text callback and once per frame, followed by
  `Core::sync`. A surface takes part by appearing there; it has no input code.
- Key down, key up, modifiers and the `InputHandler` methods call the core and
  carry out its effects. `prefers_ime_for_printable_keys` is `Core::ime_press`.
- `Core::observe` gets the native text view's state (first responder, a
  hardware key down) before each callback and with each frame.
- `Effect::AskQuiet` is answered with `Core::quiet` from a task queued on the
  main queue. `Effect::AskTold` is answered with `Core::told` after the next
  frame and one more turn of the main queue: by then herdr-uikit has told
  UIKit that the text changed.
- `accepts_text_input` is true while the place takes text, while a live
  terminal is only hidden because the window is too small, and always while a
  hardware keyboard is attached. A window that is too small because of the
  keyboard would otherwise close it, fit again and open it again without end
  (F52, 6bae5a8). What is typed there is refused aloud and never sent later.
  With a hardware keyboard the text view stays first responder, so no press
  meets a gap between two responders. If the view should have first
  responder and does not, the app asks for it with the next frame.
- A field is drawn by one element, `InputField`, from `Core::field(id)`. It
  records its geometry so that candidate bounds and drawing share coordinates.
- A long press or a secondary click in a field shows UIKit's edit menu. What
  is chosen comes back as the key it stands for, and the core handles it.
- An open surface with a text cursor is closed by the person only. If its
  object goes away, or the connection does, it stays open, says so, and closes
  with the next Return, Escape or tap. So typing meant for a field never
  falls through to a shell.
- In-app menus take no keys. Only the link card uses Escape.

`Effect::Send` goes to the transport, which checks that the target still
exists. It does not have to be the focused one: the wire names the pane
(Herdr 1) or the terminal's channel (Herdr 2).

## What UIKit is taken to do

The lab's model (`uikit.rs`) and these assumptions are what the search proves
the core against. Each has to be confirmed by a recording
(`scripts/ios/uikit-probe`) and, on a device, by the counters below.

| | Assumption | Evidence so far |
|---|---|---|
| A1 | On an iPad the text of a press comes inside the press; on a Mac from a block on the main queue, in the order typed | herdr-uikit `key_queue.rs` for the Mac; the iPad is not recorded yet |
| A2 | Text of a press comes before a block queued on the main queue after that press | follows from A1 |
| A3 | Nobody types on the software keyboard while a hardware key is down | |
| A4 | Between a change of text by the app and the frame that tells UIKit, a person does at most one thing | a frame is 1/60 s |
| A5 | When UIKit hears of the change it forgets its composition or commits it; it does not go on with it | not recorded yet |
| A6 | A key held down repeats only while it is the last one pressed | herdr-uikit `keys.rs` for keys the app took |
| A7 | On a Mac the main queue runs between two key events. After a stall it does not, and a key UIKit types or repeats without asking the app cannot be told from the next one | needs herdr-uikit to say when it hands UIKit such a press (`Core::forwarded_press`); searched as `burst` |

## What a device reports

Counts and static codes only, never a key or text: how often input was refused
and why (`Why::code`), text that came after its marker (A2), a composition
that went on after UIKit was told (A5), a first responder that had to be asked
back. The diagnostics page can copy a trace of event kinds; the lab replays it
with made-up letters.

## Not covered here

Dictation's own user interface, press-and-hold accents and the character
picker reach the core as ordinary insertions. Text in web content or in
UIKit's own dialogs is UIKit's.
