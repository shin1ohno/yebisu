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
   only when the input source composes, or for a composition at the cursor.
   The core hears of every key first, also in a composition: a Return behind
   letters that are on their way, or a key behind a Delete that may empty the
   composition, waits in the core, because UIKit loses it or them (F74, F75).
   A field for digits never asks UIKit; wide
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
   shortcut, Control-C or Control-D at a terminal, Return behind a letter that
   is on its way, or a paste waits for the block for the same reason. A paste
   ends the composition with the text it has and goes in behind it, whether a
   key, a menu or a button asked for it. A shortcut that waited may open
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
   It is over, and its accent typed, when another input source or keyboard
   types (F70): the app compares and says so (`source_changes`).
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
  hardware key down) before each callback and with each frame, after `sync`.
- `Effect::AskQuiet` asks for a block on the main queue. In it, in one task and
  each step outside any borrow of the app or the view:
  1. If `Core::drains` says so, the app tells UIKit that the text changed
     (`textWillChange:` and `textDidChange:`, always both). UIKit calls back
     synchronously with the text it still has.
  2. `Core::quiet`. The app does what it answers, and calls `sync`, as that can
     have opened or closed something.
  3. If `Core::tells` says so, the app tells UIKit once more. A composition
     that outlived the first time ends with this one (F12, F13).
  If `drains` says no, a composition goes on here and telling UIKit would end
  it (F9).
- herdr-uikit asks `marked_text_range` to decide where a press goes, once for
  each press and before anything else. While a press is being routed the app
  answers that nothing is marked, so that the core hears of every key and
  passes on what is for the composition. UIKit's own questions get the
  document's range. The app knows a press by the count of keys down in
  herdr-uikit's ledger, which is entered before the question: it is higher
  than the presses that were asked about or told (`KeysDown`).
- A repeat of a held key waits for one frame (16 ms). It counts only if no
  other key event and no text came since and the key is still down: after a
  stall herdr-uikit's timer fires before the release behind it is seen.
- The caret a person sets in a field, or a name selected to be replaced, is
  `Core::select_in`; `Core::select` is UIKit's caret.
- After `Core::set_text` the app calls `Core::sync` at once, so that UIKit is
  told: until then it can only speak of the old text, and is not listened to.
  A word that was composed in the old text and that UIKit marks once more after
  that (F78) is not taken either.
- UIKit reads the document of the place before until the block ran, but its
  candidates go to the cursor that is drawn.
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
- `kept.rs` keeps an act of the person that meets the reader thread while it
  holds the connection's state (Herdr 1): a shortcut, a tap on a row, a tab, a
  pane's dot or a notification, a close, a rename or Find. The UI thread never
  waits for that lock, as the next key and the frame would wait with it. In go
  the act and its aim (host, connection, selection); if it leads to another
  terminal it asks for its switch at once, so `dest` is `Expected(n)` and what
  is typed next waits. Each frame runs it again until the state is free, and
  its request then answers the same `n`. If its aim changes, its connection
  ends or 5 s pass, it is refused aloud with that text. This replaces the error
  "Host state busy", which dropped the act and let the text go to the terminal
  the person meant to leave, and the retry Find had for itself.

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
| A4 | The app's block runs before the next key event or touch is handed on, also after a stall of the main thread | By construction: `run_before_next_input` in herdr-uikit ([herdr-uikit-hook.md](herdr-uikit-hook.md)). Searched as `stall` |
| A5 | On a Mac the text of a press comes from a block on the main queue, in the order typed, and telling works as in A2 | herdr-uikit `key_queue.rs`; an iPad app on a Mac cannot be recorded in the Simulator |
| A6 | A key held down repeats only while it is the last one pressed. UIKit repeats letters in a Japanese or Chinese composition only; a plain letter that the app took from its press is repeated by herdr-uikit | F37, F38, herdr-uikit `keys.rs` |
| A7 | On a Mac the main queue runs between two key events. After a stall it does not, and then a key can be taken for the one behind it | Not searched on a Mac |
| A8 | The app is asked about every key that is pressed, also while text is marked, and not about the repeats of a key that UIKit has | `key_routing.rs`; the app answers that nothing is marked while a press is routed |
| A9 | A change of input source ends a composition as Return does, when Control is released (Korean: without a callback). Caps Lock changes nothing. Escape drops a Japanese or Pinyin composition and commits a Zhuyin one | F20, F47, F48 |
| A10 | UIKit loses a Space that is pressed in Pinyin while letters are on their way, and the app is not told. No more than 34 texts are on their way at once | F86. The core goes on counting it, and only waits too long by that: a Return, Escape or arrow for the composition can wait for the block, which ends the composition with its text. When a Delete did its work before a text that was typed before it, the count is known to be wrong. Then UIKit is made to deliver all it has, once nothing is composed, and the count begins anew |
| A11 | A Delete that finds nothing to delete comes back as a key | docs/herdr-uikit-hook.md, in the pinned fork. So a Delete that is still counted when later text comes did its work unseen, such as one more of a Delete that is held down, and is forgotten. The core never sends one again |

## What the search leaves out

"No fault" holds within these limits (`choices.rs`, `explore.rs`). An order
outside them has not been tried.

| | Left out | Why |
|---|---|---|
| L1 | More than two characters on their way to one place, more than two keys whose text is late, more than two keys down | The states grow too many. `fast` takes three and four of the first two |
| L2 | A second key that types nothing while the first has not arrived | The same. Two letters and one such key are searched |
| L3 | More than two groups of events in one search, but for 15 sets of three and two of four (`NAMED` in `sweep.rs`). Those have one surface, without Settings over it | The same. They are those in which a fault was found that no pair shows |
| L4 | A popup, or a change by another client, before a switch is answered | The states grow too many. A second switch before the first answer is searched |
| L5 | A touch, or anything else done by hand, while something is on the main queue or the app's block is to run | The block comes before it (A4), so it is the same as the block and then the touch. `stall` has both as one step |
| L6 | On a Mac, more from the host once the place changed with something on the main queue | More than that does not fit in one turn of the queue |
| L7 | Typing on the software keyboard with a hardware key down, and on a Mac at all | A3; a Mac has none |
| L8 | Option with a letter in a composition, or while text is late. Where Option is not Alt, also with any input source that composes | What an input source makes of it is not recorded |
| L9 | A plain quote or a dead key with an input source that composes, and the accent key behind the prefix key. On a Mac also, behind a dead key: a change of the source, a lost first responder, a detached keyboard, Space and comma | Not recorded |
| L11 | A key release that is lost with the keyboard still attached | The lab takes the app's count of keys that are down as right. A keyboard that goes away is searched. That a program gets the lost release as the key is pressed again is a test of the core (`lost_release.rs`) |
| L12 | UIKit committing a composition when it is told, on an iPad | Never seen there (F7). Searched on a Mac |
| L13 | A repeat of a letter that UIKit types outside a composition, or of any key while text is late on an iPad | UIKit does not repeat it, and a repeat begins after 0.4 s (F37) |
| L14 | Two languages that compose in one search | Japanese, Pinyin and Zhuyin differ in what ends a word (F5, F18 to F20), and each has a group |
| L15 | A word accepted in parts, but for Japanese | F21 |
| L16 | The full stop for two spaces | F36: not at a terminal, nor where the view types the space |
| L17 | A Korean Delete that reaches from one syllable into the one before it with a letter left over | It needs four letters in one place (F50) |
| L18 | More than one syllable of a Korean word before the open one | UIKit remembers all of them; without a bound no search closes |
| L20 | **One letter can be lost.** The text of a letter that repeats comes behind the press of the next letter, and Return follows before that letter's own text. And UIKit marking a word once more (F78) that a repeat ended whose key was up before its text came | The app is not told of repeats, so the core takes that text for the next letter's, or for a touch, and gives Return to UIKit, which loses the letter (F74). It takes the repeat of a letter held for 0.4 s, the next letter and a Return before one text has come, 13 ms in the middle. Keeping every Return that follows such a letter from UIKit would cure it, and is not done: people press the next letter before the last one is up in most words, and UIKit learns from the Returns it gets. The search takes the first kind, and the record excuses that one letter and nothing else |
| L21 | A job that ends while something is on the main queue | It talks to another computer, which takes longer than the letters that were on their way |
| L22 | The same word typed by a touch right behind the one that keys typed | UIKit can mark that word once more by itself (F78), and nothing tells the two apart |
| L23 | With an accent that waits, a change between two layouts of one language, or to another source and back with no key and no frame in between | The dead key is over then (F70), and nobody tells the app. It compares the language of the input source (F54) and whether a keyboard is attached, before each key and with each frame while an accent waits, and there these look the same. A letter says by its text that it has no accent. A Space does not, so it is taken for the key that types the accent alone: **one Space can be lost**. herdr-uikit could pass on `characters` of a Space, which is the accent while the dead key is open (F69) |

`cargo run --release -p yebisu-input-lab --bin roam -- SECONDS THREADS` is for
L3. It plays random runs of 40 to 200 steps with every group at once and every
timing, within the other limits, and prints a short order for each kind of
fault it meets. What it does not meet proves nothing.

The search takes these orders, but its record (`ghost.rs`) reports no fault in
them: either outcome is accepted, because nobody can say which one is right. No
loss is among them that the core or herdr-uikit could still mend; the numbers
that are missing here were such, and are judged now.

| | Not judged | Why |
|---|---|---|
| E3 | A letter that a Delete took back before it arrived at a terminal | It may arrive all the same. Then the Delete has to follow it, in its place, and that is judged |
| E4 | A held letter or Delete that repeats just as its place changes, or after its place was left and is back. An accent typed while a held Delete repeats. Return, Escape or Delete right behind such a repeat. And once a Delete or another key of the input source was pressed in a composition while a repeat was on its way: until that composition is over, a Return, Escape, arrow, Tab, function or Control key | The app is not told of repeats, so the core can count one Delete too few or too many. The key may act on the composition or by itself, or do nothing. The letters are judged all the same |
| E5 | The character of an accent key that is pressed with no first responder, and whether it is refused aloud | What it would have typed is not known |
| E6 | Letters in front of a Control-C that waits, once their place is left | It comes too late for what it was to stop |
| E7 | The key or the touch after a prefix key that waited, when its place was left and came back, and the repeats of that key | A command or a letter |
| E8 | A shortcut that waited while its place was left | The core does nothing with it, and refuses the keys behind it aloud. The record would take it as well if it acted |
| E11 | In Pinyin, a Space behind letters that are on their way and a comma or a Delete that ends their word. And an arrow, Tab, function or Control key behind such a comma | UIKit drops the Space and the arrow itself, in its own text field too (F90, F91), and the app never hears of it: **one Space, or one arrow, can be lost**. Tab arrives as text behind the sign (F90), and is the key again in the core. Function and Control keys were not recorded: the core does not know which key UIKit got first, so it takes the comma for a letter and lets UIKit have the key |
| E12 | After UIKit dropped a Space (F86), until the block made it deliver: what a Return, Escape, arrow, Tab, function or Control key for the composition does | The core still counts the Space, so it keeps the key until the block, which ends the composition with its text. An arrow goes to the program or moves in the field then. The letters are judged all the same |

## What a device reports

Numbers and static codes, never text, and of the keys only the space by its
name. The app
holds the core as `Recorder`, a type around `Core` with the same methods: the
core can be read through it and changed only by it, so no call can go
unrecorded. It keeps the last 512 calls, each reduced to its kind, and
`trace().record().to_string()` is the text the diagnostics page copies. The
types of an entry (`trace::word`) are capped numbers and fixed names; none can
hold a character. Two texts of the same structure leave the same trace.

| Count | |
|---|---|
| `input_refused_*` | input was refused aloud, by reason (`Why::code`) |
| `input_text_after_told` | UIKit was told, and text of a press or of the old composition came after that (A2) |
| `input_key_before_block` | a key came before the block of `AskQuiet` (A4) |
| `input_composition_came_back` | UIKit marked a composition again whose place was left (F11) |
| `input_responder_asked_back` | the place took text and the text view was not first responder |
| `input_text_unasked` | text for which no press waited; each letter of the software keyboard is one |
| `input_text_dropped` | text that was taken for old and went nowhere |

### The text of a trace

```
yebisu-input-trace/1
see:0 begin
live:t1 reach:t1 shown 2see:1 ime=y 1mark:-:1latin 3see:0 2see:1
1mark:-:1kana surfaces:0 surface:s1:f1 field:f1 shown? 1drains=y
mark:-:m1 quiet>t1.1 tells=y 2see:0 2see:1 ime=y 1mark:-:o1
```

A version, the counts that are not 0 (`input_text_unasked=3`), the calls that bring a new core to the state the trace
begins with, `begin`, and one word for each call, apart by any white space.
A long trace begins where the core held nothing; an empty `insert:-:0` there
says that UIKit has spoken since it last had to deliver. If the core never held
nothing, typing is stuck: the first 256 calls stay, and `lost:n` stands for the
ones left out.

`3key:letter/s:h0|r=y>t1.1#2!field?` has every part a word can have:

| Part | |
|---|---|
| `3` | time since the call before: none below 1 ms, `1` below 20 ms, `2` below 100 ms, `3` below 500 ms, `4` longer |
| `key:letter/s:h0` | the call and its arguments |
| `\|r` | what the app's shortcuts said: `t` type, `r` run, `R` run with each repeat, `s` swallow; `*` a chord waits |
| `=y` | the answer: the app took the key, UIKit gets the press first (`ime`), the app is to tell UIKit (`drains`, `tells`) |
| `>t1.1#2` | what arrived: place, characters of text, keys; `+` another place got something too |
| `!field` | the first refusal, without `input_refused_` |
| `?` | the core asked for the block |

| Call | Word |
|---|---|
| `sync` | what changed, then `shown`: `gone`, `expected:r1`, `pending:t1`, `live:t1`; `surfaces:n` (n stay open), `surface:s1:f1` (`f1` has the cursor), `field:f1:digits:off`; `answer:r1:t2`, `owed:r1`, `reach:t1` (each with `:off`), `options:acrn` (Option is Alt, Command is Control, releases, a Mac) |
| `key_down`, repeat, `key_up`, `tap` | `key:`, `again:`, `up`, `tap:` with a class, `/` and modifiers `csamf`, and `:h0` or `:w0` for the key at that place among those held or waiting. Behind the class: `~` a letter without its text, or a key with one; `^` it types something else than its name, as an accent on it (`^2`: two characters); `^^` the accent that waits, so the dead key again; `^+` that accent and then what the key is for |
| `ime_press`, latches | `ime`, `latch:c`, `unlatch`. `keeps:2` is `keep_syllables`, in the lab only. A press in a composition that the app is not asked about shows only as `see` |
| `insert`, `mark`, `unmark`, `select` | `insert:RANGE:TEXT`, `mark:RANGE:TEXT:SELECTION`, `unmark`, `select:RANGE`. A range is `-`, `marked`, `back2` (before the caret) or `3+2` (start and length) |
| `observe`, `inactive` | `see:KEYS` and `:away` if not first responder, `inactive`. A look that changes nothing leaves no word |
| `source_changes` | `source`, only if that ended a dead key. Which source it was is not known to the core |
| the block of `AskQuiet` | `drains`, `quiet`, `tells`. What UIKit delivers because it is told stands behind the answer that tells it |
| `focus`, pastes, `set_text`, `select_in` | `focus:f1`, `paste:p1`, `pasted:p1`, `paste-text:f1:TEXT`, `fill:f1:TEXT`, `caret:f1:3+2` |

Terminals, requests, surfaces, fields and pastes are numbered as they appear.
A class is `letter`, `digit`, `sign`, `space`, `accent` (a sign some layout
holds back), `dead`, `dead-letter` (Option-e: its name is not its accent) and
`silent` (nobody can say what its accent looks like),
or the name of a key that types nothing. Five chords are
kept for what they do: `stop` (Control-C, -D), `all`, `copy`, `cut`, `paste`.

A text is told by what the core holds as it comes, because that is all the
core can compare it with: `m2+1kana` is the first two characters of the marked
text and a new one. `m` is what is marked in the document UIKit works on, `v`
what UIKit still has marked and is over here, `r` the rest of a commit in
parts, `a` the accent of a dead key that UIKit has on a Mac, `g` what the
program has of a Korean word. The core compares some texts more loosely, and
there the piece says how it came out: `c3` is what is marked, shorter, with the
gaps between its syllables not counted (a Delete), `b5` all of it without its
gaps, and `t2` the first two jamo of what UIKit took back, with more to come. `o` is the composition UIKit spoke
of last and the core has forgotten: seeing it is a sign that A2 is wrong. The
recorder keeps that one text in memory to compare, outside the trace
(`before:TEXT` is its structure as a trace begins). New
characters have a number, 99 at most, and one script for all of them: `latin`,
`digit`, `kana`, `han`, `hangul`, `pair` (an emoji), `control`, `mixed` (some
are digits), `gap` (the thin space Pinyin draws between syllables, which the
core does not send), `other`. `nl` and `cr` are a line end.

A trace does show how many characters were typed and which of them were
capitals, digits, signs or spaces, so also the length and shape of a password,
and roughly how fast. `accent` narrows a sign to a few. It shows how long a
text was that a field opened with or that was pasted into one.

### Playing it

`cargo run --release -p yebisu-input-lab --bin trace -- FILE` makes the same
calls into this version of the core with made-up letters, prints what went
where and names the first call after which a letter was lost, doubled, in
another place, overtaken, refused by a place that is there, or kept for
nothing. `PARTED` names the first call that came to something else here than
on the device, and what follows it is not judged: a trace of a fault that is
mended since says `RIGHT` up to the call where it was. The text is somebody
else's: an unknown word refuses all of it, and its length is bounded.

It cannot say:
- whether `World` was right: a wrong place told by the app is the place;
- what UIKit did not say: a press that brought no text is only seen as one;
- where text belongs that UIKit brings after the place changed and before it
  was quiet: any place shown since then is taken for right;
- whether an input source should have had a letter (`ime=n`), whether the
  modifiers and releases of a key arrived, or whether the drawing was right;
- whether one letter that came again was typed again;
- whether a Delete that UIKit was given (`key:delete=n`) took anything, or came
  too late;
- whether a key was rightly refused that waited behind a shortcut whose place
  was left;
- what depends on the content: a field that is full, word steps in text with
  spaces, more than 99 characters at once.

It takes eight answers of the app's shortcuts for one call. More keys than that
can wait after a long stall, and the call is `PARTED` then.

`scripts/input-mutations.py --trace` puts each past fault back into the core,
records its order there and plays the trace. The cases in `TRACED` have to show:
22 of the 42. The others are the app's, take back or repeat one letter as a
person can, leave no letter in a wrong place, or do no harm in the order they
are played in (F06, F07.1, F15).

## Not covered here

Dictation's own user interface, press-and-hold accents and the character
picker reach the core as ordinary insertions. Text in web content or in
UIKit's own dialogs is UIKit's.
