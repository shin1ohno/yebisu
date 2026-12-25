# P8 handoff contract

Reference: shin1ohno/herdr-gpui at 398c132a06723a0cc1494842a34666d173ec0200,
`docs/ios.md:88-91` (main-thread UIKit acquisition, background preparation,
limits and stale-target cancellation) and
`crates/sheprd-gpui/src/window/pending_input.rs:1-43` (FIFO and cancellation;
line 39 bounds held events). These are model sources, not live checkout lines.

Selection is local, scoped to a displayed surface and destination. Dragging
never sends terminal input. Copy emits only bounded UTF-8. Changing host, boot,
pane, popup, connection or leaving the terminal ends the selection. A paste in
preparation goes on to the terminal it was asked for, or is refused aloud.
Program output that leaves the selected cells as they were (a status line, a
spinner, the cursor) keeps the selection on the new frame; output over those
cells or a resize ends it, and the frame that draws the change no longer shows
the edit bar.

Pastes reserve FIFO order before acquisition. Normal paste prefers text;
image-only paste ignores text. UIKit access stays on the main thread. Image
decoding/encoding and transfer execute off-thread. One outstanding paste preparation (below the reference ceiling of four) and
256 held input events are accepted. A second paste is visibly refused while busy; only input after that refusal is discarded. Keys made after an unfinished
paste wait behind it. Failed or cancelled paste discards its following held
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
cells are unchanged, and a Cancelled contact discards it without copying. A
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
Select All is a no-op. Neither edge of a native action sends terminal keys.
Physical Command-C/V retain the runtime Command/priority rule. Selection keeps
native editing focus; text callbacks themselves enforce selection/input isolation.

Physical clipboard chords match exact modifier sets: Command-C copies;
Command-V pastes text (falling back to image); Command-Shift-V pastes only an
image. Command-Shift-C is not a clipboard chord. Adding Option, Control or Function
to any chord bypasses clipboard access and follows the existing terminal path.
The Command: Ctrl plus Terminal priority exclusion still applies to all physical
clipboard chords. Native edit actions retain their independent SDK-origin route.


## Typing beside a selection (SH1-156)

[input-core.md](input-core.md) says where typed text goes. No state needs a tap
before typing: nothing is fenced and no text view is replaced any more
([the earlier way](input-retirement-integration.md)). For this strip it means:

- A tap or pointer click on the terminal, also with **Start: Drag**, leaves a
  passive, copyable highlight of one cell and asks UIKit for the text responder
  (`request_virtual_keyboard`). Turning Select off does the same.
- The first text or fresh key for the terminal ends the selection and is sent
  once. Copy, native edit commands and app shortcuts are resolved first; a
  repeat of an earlier press ends nothing.
- A composition that loses its place to Select, Settings, a switch or a popup
  arrives once in the terminal it was begun in. If that one is gone, the status
  line says so ("Not typed: ...").
- A paste keeps its place among what is typed. One that fails takes nothing
  with it.
- A native Edit command with a menu's token is refused once something covers
  the terminal or the selection is another one.

The handoff strip offers **Typing: Clear highlight** (default) and **Typing: Keep
highlight**. The latter keeps the highlight copyable while typing, until its
cells or the destination change. This preference is session-local.

Host tests: `input_port/tests/recovery.rs` and `past.rs`. Their negative
controls are `scripts/input-app-mutations.py`. Neither shows what UIKit
delivers; `scripts/ios/real-input` and the device steps do.
