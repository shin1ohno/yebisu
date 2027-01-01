# P8 handoff contract

Reference: shin1ohno/herdr-gpui at 398c132a06723a0cc1494842a34666d173ec0200,
`docs/ios.md:88-91` (main-thread UIKit acquisition, background preparation,
limits and stale-target cancellation) and
`crates/sheprd-gpui/src/window/pending_input.rs:1-43` (FIFO and cancellation;
line 39 bounds held events). These are model sources, not live checkout lines.

Selection is local, scoped to a displayed surface and destination. Starting
selection cancels composition and queued input; dragging never sends terminal
input. Copy emits only bounded UTF-8. Changing host, boot, pane, popup, connection
or leaving the terminal invalidates selection and asynchronous paste work.
Program output that leaves the selected cells as they were (a status line, a
spinner, the cursor) keeps the selection on the new frame; output over those
cells or a resize ends it, and the frame that draws the change no longer shows
the edit bar.
A sheet, a field, Find or the palette over the terminal hides the selection; it
comes back with the same destination and unchanged cells, as a highlight that
Copy reads and that does not pause typing (`terminal_view/kept_selection.rs`,
issue 1521). Paste from a menu opened over an unfocused pane focuses that pane
first (`edit_menu_target.rs`, issue 6).

Pastes reserve FIFO order before acquisition. Normal paste prefers text. Only in a
pane whose host reports an agent, text that only names the image beside it (one
path, file URL, web address or file name of an image) gives way to that image. Paste image ignores text while there
is an image. When there is none it pastes the text into a pane that runs an agent
(#1285); elsewhere it says that there is no image and sends nothing. UIKit access stays on the main thread. Image
decoding/encoding and transfer execute off-thread. One outstanding paste preparation (below the reference ceiling of four) and
256 held input events are accepted. A second paste is visibly refused while busy; only input after that refusal is discarded. Keys made after an unfinished
paste wait behind it. While the terminal waits for a frame of its new size, a
text paste takes its place in the queue of typed keys; an image, or on Herdr 1
text over 64 KiB, is refused then only if typed keys already wait. Failed or cancelled paste discards its following held
input. No completion can borrow the newly selected host's handle. Before
publication, recheck host selection epoch and reader destination; cancellation
also revokes the original client's reservation. Disconnect and navigation never
replay old input.

Limits from the reference image_source.rs: 128 MiB encoded acquisition,
64 Mi pixels decoded, 256 MiB decoder allocation; wire payload limit is
sheprd_client::protocol::MAX_CLIPBOARD_IMAGE_PAYLOAD. Larger supported images
are resized/recompressed within the wire limit; malformed or excessive images
are refused visibly. Text acquisition/copy is capped at 2 MiB.

SurfaceImages enters pending_surface_images and is attached only when a coherent
surface is committed, following `state/projection.rs:127-129`. Never open a
GraphicsFile path. OSC 52 remains the existing bounded UTF-8-only, one-shot queue.

Runtime choices: explicit Select mode versus double-click/drag initiation;
manual Copy versus Copy on selection. Both remain local and share cancellation.

A drag past the top or bottom edge of its pane scrolls the pane until it comes
back or ends, faster the farther it is, and the rows that pass stay selected
(handoff_view/long_selection.rs, parity #183). Copy takes them all. It needs a
pane with history whose program does not read the mouse; it ends when a selected
row changes, and stops growing at 500,000 cells.

In explicit Select mode, a finger drag starting on an eligible terminal cell
selects immediately; movement extends the range and release includes its final
position. Cancelled contacts discard the in-progress range without copying.
Outside Select mode, finger pans retain scrolling and a stationary long press
retains the native edit menu. Touch and hold, then drag selects without Select
mode or a keyboard, in both Start modes (handoff_view/hold_selection.rs): once
the held finger travels past the 8 px touch slop onto another cell, the hold's
menu is dismissed and a range from the held cell follows the finger; the lift
ends it (Copy on selection copies then) and presents the edit menu there. It
is a pointer range, not a claimed one: output elsewhere keeps it while its
cells are unchanged, and a Cancelled contact discards it without copying. An
inactive scene discards every range still being dragged, by a finger or a
pointer (`terminal_controls/unfinished.rs`); a finished one stays while the link does. A
hold that starts a link card never selects. A contact that catches an existing fling stops
that fling; the following fresh contact can start a selection. Trackpad pointer
drags use the existing pointer path. Copy on selection runs on release only.

A claimed finger owns its range until it lifts. The range is dropped without
copying, and the contact's later phases change nothing, when the cells under it
change meaning (a resize, a font or density change, a smooth-scroll slide
still moving, a new frame or destination), when a front layer appears over the
start, on window deactivation or an inactive scene, on Cancel or Select off, or
when a pointer press starts its own selection. A fresh key resumes typing and
ends the drag as for a pointer selection (Keep highlight keeps it passive).
While a finger owns the range, pointer moves and releases do not alter it, and
a second finger cannot take it over. Command held on a keyboard the window
trusts declines the claim, so a Command tap still opens a link; a stale
Command from before the scene became active does not.

The canvas uses a content mask, not an enclosing paint layer: the painter owns
its background/text/image layers, so images must not inherit an earlier parent
draw order below the backgrounds.

Explicit paste or turning Select off ends the old composition and resumes input.
A commit UIKit delivers after that boundary is accepted, even if it originated
from the preceding composition. The SDK routes insertText and IME commits through
the same `replace_text_in_range(None, text)` without composition identity, so the
consumer cannot distinguish them. Commits while selection is active remain
rejected. This is the settled P8 input contract, not a missing stale-commit check.

While the destination is undecided on a live connection (the snapshot names a
focused pane whose matching surface has not arrived) and nothing is fenced or
waits for a tap, the native text input stays first responder, so the software
keyboard does not close and reopen (SH1-420). Text and keys typed then are
dropped and never replayed, and no status text is shown. A composition started
then fences and releases native input. A disconnect, a version mismatch, a
Herdr 2 session with no tab, a suspended app, a fence or a tap hold release it
as before.

Native edit actions use the SDK's scoped origin, independent of Command mapping
and shortcut priority: Paste starts normal paste; Copy and Cut copy the selection;
Select All, offered only while an edit menu is open, and Command-A, unless
Command types Control, take the terminal with its history
(handoff_view/select_all.rs, parity #871). The pane stays highlighted whole while
it prints. Copy then asks the host: Herdr 1 with `pane.selection.read`, Herdr 2
with a second view that types nothing and reads the newest 10,000 rows at most;
the status says when that is not all. A pane without a history, one the menu was
opened on beside the focused one, and a host that cannot read it give what is
drawn, and the edit bar offers Copy. Neither edge of a native action sends
terminal keys.
Copy mode (`handoff_view/copy_mode.rs`, parity #1287) starts from the palette,
Shift-Command-C or Herdr's `prefix [` and selects by keys: h j k l and arrows, w b e,
0 ^ $, gg G, Page Up/Down and Control-U/D/B/F, v, V and Control-V to mark, o for the
other end, y or Return to copy, Escape or q to leave. No key reaches the terminal
until it ends; the pane then returns to where it was scrolled.
Physical Command-C/V retain the runtime Command/priority rule. Selection keeps
native editing focus; text callbacks themselves enforce selection/input isolation.

Physical clipboard chords match exact modifier sets: Command-C copies;
Command-V is the normal paste above; Command-Shift-V is Paste image.
Control-V alone, also from the key row, is the normal paste in a pane whose host
reports an agent, unless the clipboard is empty or Settings > Input, Control-V in
an agent, says To the program; in every other pane it is the key ^V. Command-Shift-C is not a clipboard chord. Adding Option, Control or Function
to any chord bypasses clipboard access and follows the existing terminal path.
The Command: Ctrl plus Terminal priority exclusion still applies to all physical
clipboard chords. Native edit actions retain their independent SDK-origin route.


## SH1-156 app repair

A tap or pointer click on the terminal is a typing gesture under the contract
above, also with **Start: Drag**: a press released on its own cell without Select
leaves a passive one-cell highlight, resumes input and asks UIKit for the text
responder again (`request_virtual_keyboard`). That highlight only shows where the
tap was: Copy, Command-C and Copy: On selection leave the clipboard alone (issues
217 and 276). A cell chosen by a drag, a double tap or in Select mode does copy.

A double tap or click takes the word or link under it and a triple one the whole
line, joined where the terminal wrapped it; a pointer drag from either grows by
the same unit. `:`, `/` and `=` are parts of a word, so `localhost:3000` comes
whole and no setting is needed. Option + drag with a pointer selects a block, the
same columns on every row (`terminal_view/selection_shape.rs`); with **Start:
Double tap** a drag starts no selection, and so none with Option. There a double
press and drag with Option held selects from the character pressed, inside a word
too; without a drag it takes the word, as without Option. Control-Shift-C
and Control-Insert copy a selection too; without one the program gets them.

A right click on a pane whose Herdr 1 setting sends right clicks to the pane
copies a selection in that pane and ends it, or goes to a program that reads the mouse.
Shift + right click still opens the menu (`edit_menu_gestures.rs`, issue 2064).
Shift + click extends the selection shown from its anchor, in the anchor's pane;
with nothing to extend it is an ordinary press (issue 1407). Turning Select off does the same.
Before this, a tap with Start: Drag (the default) left a selection that dropped
every key and commit, and its Select control read "Select" while input was
blocked, so pressing it turned Select on (P13 owner device check, steps 7-13 and
21-25). A hardware key press does not release a discard fence: the key reaches
the terminal, and only text commits stay refused until a gesture above or the
SDK native retirement.

On a pane whose program reads the mouse, a press released on its own cell is also
that program's click: Down and Up go to the pane under it and no highlight stays.
A press that leaves its cell, Shift, Select mode and the second press of Start:
Double tap still select on the iPad (`terminal_tap.rs`).

The settings sheet fences late native commits too, but that fence holds no
discarded composition: the next fresh key press releases it before UIKit types
the key, so the first letter after the sheet closes arrives. A held key from the
sheet does not release it, and a real discard fence is unchanged (SH1-156 review
F1, `sh1_156_first_letter_after_settings_sheet_reaches_the_terminal`).

Closing Settings onto the terminal also asks UIKit for the text responder, as a
tap does, and asks the SDK to retire the sheet-time text session. On the owner's
device (153c583, R7) keys typed after Settings closed were lost until a tap; the
retirement releases the sheet's fence for a software keyboard, which sends no
key press (`sh1_156_settings_close_returns_keyboard_focus_to_the_terminal`).

A token-bearing native Edit command on an unfocused terminal is refused, as on
the P12 route: `native_menu_action` dismisses the menu ticket when the terminal
lost focus (`edit_menu_check`), so no edit runs (SH1-156 review F2,
`sh1_156_unfocused_terminal_refuses_token_edit_on_the_base_route`).

A destination/stamp change closes Select mode and removes the old highlight.
A fresh terminal-owned semantic key (for example Ctrl-A or Left) ends selection
and is sent once. Copy/native edit/app shortcuts are resolved first; a repeat
from an earlier press does not end selection. The key does not acknowledge native
composition cancellation, so later injected discarded commits remain fenced.
Pending paste is not cancelled by the key. P7 navigation and P9 destination
checks remain in place; this repair adds no buffering, replay or text comparison.

The handoff strip offers **Typing: Clear highlight** (default) and **Typing: Keep
highlight**. The latter retains a copyable, passive highlight until its cells or the
destination change; it does not block keys or weaken the IME fence. New selection
begins an active input block again. This preference is session-local.

Status keeps the P13 texts (the line sits in the toolbar's wrapping row, and a
longer text shrank the terminal and cleared a selection in the SH1-152 Simulator
check, CI run 44048410658); only an active discard fence shows its reason, for
example "Text input paused · tap terminal to type". Paused text is not evidence that
all hardware keys are refused. A successful semantic key does not hide a still
active text-input refusal.

Full SH1-156 without a gesture depends on native retirement: hardware printable
keys can go to UIKit before GPUI KeyDown, and new software compositions are still
rejected while cancelled. At herdr-uikit 99d7928 the SDK refuses a request only
while a key is held (held-press ledger, PR 16), not for hardware history. The app
submits the request from a foreground task, never from inside the touch, button
or key entry the SDK refuses, and again after a key release.
Injected old callbacks test the consumer fence; they do not show that physical
UIKit delivers those callbacks after cancellation. No blanket impossibility or
mandatory SDK change follows from injection alone. The ignored new-composition
regression remains; original Z1-Z7 acceptance is unchanged.

Run the new real-adapter suite with `cargo test --locked --workspace sh1_156_ --
--nocapture --test-threads=1`. On an exclusively owned Mac checkout, use `just
guarded python3 scripts/check-discard-mutations.py` for mutation negatives.
Compile failures do not count as successful negatives. The script restores each
source and reruns its test. These checks do not establish native UIKit delivery.

### D1 clean-state correction

A clean connect/detach/barrier no longer creates a fictitious composition discard.
Ordinary direct text stays eligible when no actual discarded or rejected mark
requires a fence. Actual discards survive repeated detach, writer failure and
host changes, including marked setup text entering the terminal. Rejected marks
while selected, blurred or behind a barrier also preserve the fence. This does
not clear a real fence on a key and does not implement U1 native retirement.
See [the consumer integration requirements](input-retirement-integration.md).
