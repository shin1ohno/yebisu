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
   only when the input source composes, or when there is marked text at the
   cursor (`Core::holds_press`). A field for digits never asks UIKit; wide
   digits from the software keyboard become plain ones.
3. UIKit edits the document of one place, the front. It is the place that
   shows the cursor, except after a place change while UIKit can still have
   text, a composition or a Korean syllable: then the front stays the OLD
   place, with its document, until the app's block has made UIKit deliver.
   So whatever UIKit says belongs to the front, and nothing it says has to be
   recognised as old. Keys pressed in the new place meanwhile act there at
   once; a letter that an input source should have converted arrives as it is.
4. In the block, in this order: UIKit delivers into the document it knows;
   the keys that waited run; what is composed at the front is given to it,
   once; the front follows the place; UIKit is told of the new document. The
   core changes text that UIKit works on only between those two messages. A
   shortcut, Control-C, Return behind a letter that is on its way, or a paste
   waits for the block for the same reason. A shortcut that waited may open
   something: what waits behind it is for the place it leads to.
5. Korean is never marked: UIKit inserts a syllable, takes it back and inserts
   a longer one. At a terminal the core keeps the word (32 characters at most)
   as the document UIKit reads. The open syllable waits at the cursor, drawn
   like a composition; the program gets it when the next syllable, a key or
   another place ends it. If UIKit takes back what the program has, the
   program gets Delete keys. A field simply holds the text.
6. A dead key stays in the core on an iPad. The key translation puts its
   accent on the next letter wherever that is typed, so the accent belongs to
   the place its key was pressed in: together with a letter there, alone if
   the next key is no letter, a Space or a letter somewhere else, which then
   arrives plain. UIKit never sees the dead key.
7. What waits for a terminal is kept in the order it was typed, a paste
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
- `Effect::AskQuiet` asks for a block on the main queue. In it, in one task and
  each step outside any borrow of the app or the view:
  1. If `Core::drains` says so, the app tells UIKit that the text changed
     (`textWillChange:` and `textDidChange:`, always both). UIKit calls back
     synchronously with the text it still has.
  2. `Core::quiet`. The app does what it answers, and calls `sync` if that
     opened or closed something.
  3. If `Core::tells` says so, the app tells UIKit once more. A composition
     that outlived the first time ends with this one (F12, F13).
  If `drains` says no, a composition goes on here and telling UIKit would end
  it (F9).
- herdr-uikit asks `marked_text_range` to decide where a press goes. While a
  press is being routed, the app answers with nothing unless
  `Core::holds_press`; UIKit's own questions get the document's range.
- The caret a person sets in a field, or a name selected to be replaced, is
  `Core::select_in`; `Core::select` is UIKit's caret.
- What the terminal shows at the cursor is `Core::waiting`: text and its
  offset in the document UIKit reads. Drawing and candidate bounds subtract
  the same offset.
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
the core against. The numbers F name recordings in `docs/uikit-facts.md`.
They were made in the iPadOS Simulator; a device is still to confirm them,
by the counters below and by the owner's session.

| | Assumption | Evidence |
|---|---|---|
| A1 | On an iPad the text of a press comes later, after 13 ms in the middle and 440 ms at most, from a queue of UIKit's own, after blocks on the main queue, in the order typed. At once come: Return, Escape and Space (Japanese, Pinyin) that end or convert a composition, and the accent of a dead key. Delete does not, nor a Return outside a composition | F1 to F6 |
| A2 | Telling UIKit of a change delivers the text of every pending press before it returns. With nothing pending it ends the composition; with something pending the composition survives, so the core has it told until nothing comes. In Korean it closes the syllable only if the text before the cursor changed or a key was pending | F7 to F13 |
| A3 | Nobody types on the software keyboard while a hardware key is down | |
| A4 | The app's block runs before the next key event | F2 for normal typing; after a stalled main thread not recorded, and searched without it as `stall` |
| A5 | On a Mac the text of a press comes from a block on the main queue, in the order typed, and telling works as in A2 | herdr-uikit `key_queue.rs`; an iPad app on a Mac cannot be recorded in the Simulator |
| A6 | A key held down repeats only while it is the last one pressed. UIKit repeats letters in a Japanese or Chinese composition only; a plain letter that the app took from its press is repeated by herdr-uikit | F37, F38, herdr-uikit `keys.rs` |
| A7 | On a Mac the main queue runs between two key events. After a stall it does not, and a key UIKit types or repeats without asking the app cannot be told from the next one | needs herdr-uikit to say when it hands UIKit such a press (`Core::forwarded_press`); searched as `burst`, which is not clean: see below |
| A8 | While text is marked, herdr-uikit gives every key but Command and Control chords to UIKit without asking the app | `key_routing.rs` |
| A9 | A change of input source ends a composition as Return does, when Control is released (Korean: without a callback). Caps Lock changes nothing. Escape drops a Japanese or Pinyin composition and commits a Zhuyin one | F20, F47, F48 |

## What the search leaves out

"No fault" holds within these limits (`choices.rs`, `explore.rs`). An order
outside them has not been tried.

| | Left out | Why |
|---|---|---|
| L1 | More than two characters on their way to one place, more than two keys whose text is late, more than two keys down | The states grow too many. `fast` takes three and four of the first two, and does not close |
| L2 | A second key that types nothing while the first has not arrived | The same. Two letters and one such key are searched |
| L3 | More than two groups of events in one search | The same. Some faults need three: the prefix key, a composition and a popup |
| L4 | A second switch, a popup or a change by another client before a switch is answered | `World` has one open request. The second switch is still to be modelled |
| L5 | A touch, or anything else done by hand, while something is on the main queue or the app's block is to run | A touch gets a turn of its own (A4); key presses are searched there as `stall` and `burst` |
| L6 | On a Mac, more from the host once the place changed with something on the main queue | More than that does not fit in one turn of the queue |
| L7 | Typing on the software keyboard with a hardware key down, and on a Mac at all | A3; a Mac has none |
| L8 | Option with a letter in a composition, or while text is late | What an input source makes of it is not recorded |
| L9 | A plain quote with an input source that composes, and the accent key behind the prefix key | Not recorded |
| L10 | The prefix key after a stall (`stall`, `burst`) | The letter is given to UIKit before the shortcuts have seen the prefix key: a known fault, which the fork would have to mend |
| L11 | A key release that is lost with the keyboard still attached | The lab takes the app's count of keys that are down as right. A keyboard that goes away is searched |
| L12 | UIKit committing a composition when it is told, on an iPad | Never seen there (F7). Searched on a Mac |
| L13 | A repeat of a letter that UIKit types outside a composition, or of any key while text is late on an iPad | UIKit does not repeat it, and a repeat begins after 0.4 s (F37) |

The search takes these orders, but its record (`ghost.rs`) reports no fault in
them. E1, E2 and E9 are real losses that are known. In the others either outcome
is accepted, because it is not settled which one is right.

| | Not judged | Why |
|---|---|---|
| E1 | Escape, an arrow, Tab or a function key behind a Delete that empties the composition | **Lost.** UIKit still counts the composition as open and uses the key up, and herdr-uikit tells nobody |
| E2 | A Delete in a composition whose place is left before its turn comes | **It may do nothing.** UIKit has the key, and the app is not told of it |
| E3 | Whether a letter still arrives when a Delete behind it comes before its text, or takes a Korean syllable apart | One character can stand for two letters, and the program may have it already |
| E4 | A held letter that repeats just as its place changes, and Return, Escape or Delete right behind such a repeat | Before or after the change: nobody can tell. So the key may end the composition the repeat began, or act by itself |
| E5 | The character of an accent key that is pressed with no first responder | What it would have typed is not known |
| E6 | Letters in front of a Control-C that waits, once their place is left | It comes too late for what it was to stop |
| E7 | The key after a prefix key that waited, when its place was left and came back | A command or a letter |
| E8 | A shortcut that waited while its place was left | It may act |
| E9 | A held Delete in a composition, once the text the app shows is gone | **It may do nothing.** herdr-uikit finds nothing to delete and tells nobody |

Keys pressed after a stall on a Mac (`burst`) have known faults, so CI does
not run that search. Of 1224 searches with 1000 states each, 52 showed one at
6c4ff0d. The kinds, each with a shortest order:

- `press:quote press:return`, or Tab or Command-V instead: the quote goes to
  UIKit and the key overtakes it. In a field, `press:quote press:delete` loses
  the Delete.
- `press:interrupt popup press:letter`: the letter goes to the wrong place.
- `switch-source press:letter lift:letter popup press:letter`, then the word is
  accepted: the first letter arrives in the old place and in the new one. In
  Korean two letters before the popup give backspace, the first, then both.
- `switch-source press:letter press:open:find lift:letter press:letter`: the
  second letter is typed as it is and not composed.

They are there although `burst` takes it that herdr-uikit announces each press
it gives to UIKit, which it does not do yet (A7).

## What a device reports

Counts and static codes only, never a key or text: how often input was refused
and why (`Why::code`), text that came after UIKit was told (A2), a key that
came before the block (A4), a first responder that had to be asked back. The
diagnostics page can copy a trace of event kinds; the lab replays it with
made-up letters.

## Not covered here

Dictation's own user interface, press-and-hold accents and the character
picker reach the core as ordinary insertions. Text in web content or in
UIKit's own dialogs is UIKit's.
