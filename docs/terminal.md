# P3 terminal contract

The connection button preserves P2's scan/trust gate. It never trusts a host
implicitly. The in-process SSH implementation verifies the pinned host key on
the actual connection. P3 sends viewport updates but no terminal key input.

`Link` owns a connection generation, one reader, an inbox and a drained flag.
The reader continuously consumes the client's ordered receiver on its own
thread. The UI uses `try_lock` to take a latest coherent state; no UI poll or
paint callback waits for network I/O or joins a thread. Reset disconnects the
old handle and replaces both inbox and drained flag. Deferred startup and
paint callbacks check the generation. Old readers can only update old inboxes.

`Live` handles all nine ClientEvent variants explicitly. Connected retains
capabilities/version; Snapshot/Surface pass through the projection reducer;
SurfaceImages is explicitly discarded until P8; Response clears only the
matching pending correlation ID; CommandRejected is shown; VersionMismatch is
retained through Disconnected and does not reconnect; Disconnected clears the
surface and shows the reason; Message retains keyboard-report-all and bounded
OSC52 UTF-8 clipboard writes. All other messages are explicitly ignored.
Clipboard side effects have a separate eight-item queue, drained exactly once.
On Herdr 2, `core/clipboard.rs` reads the same writes from the connection's
output bytes, under the same limits and queue: herdr-core forwards the escape
raw and the pinned emulator drops it. Panes of the drawn tab copy; observers,
hidden hosts and a closed terminal do not. What arrives while the app is in
the background is dropped on both generations (`terminal_view/copies.rs`).

On Herdr 2, `core/pictures/` reads the Kitty graphics commands of a program
and `core/pictures/terminal.rs` runs them between the text before and after
them. Marks in the emulator's grid carry where a picture is, so a picture goes
when a program overwrites the first cell of all its rows, which kitty itself
does not do. Not supported and refused: files and shared memory, animation,
relative placements. The host keeps no pictures: after an attach they are gone.
Programs that ask get an answer only from an active viewer whose terminal is
open: never from an observer, a hidden host or the first paint of an attach. A
program with two active viewers that both read graphics, such as this iPad and
a terminal on the computer, is answered by both; that is the program's and the
host's matter. A pane that is only watched shows pictures as well; when the
computer gives it another size, the host paints it anew and they are gone.
Settings › Display, Pictures in Herdr 2 terminals, Off attaches tabs opened from
then on with the pinned client's own terminal, without any of this.
Text without pictures gives the pinned emulator's screen, history, modes and
input (`core/pictures/same_tests.rs`). A read stops carrying out commands after
30 ms and the next goes on, so that one terminal does not hold up the others.

A program's request for the clipboard (OSC 52 `?`) gets no answer unless the user
sets Settings > Input > Programs read the clipboard to Allow (off by default).
Then a Herdr 2 pane that is drawn gets the text, at most four times a second; a
pane behind a zoomed one, a hidden host, a closed or covered terminal and an app
that is inactive, minimised or in the background never do
(`terminal_view/clipboard_reads.rs`). Herdr 1 does not pass these requests on.

Uncommitted IME text is drawn on the cells it will have once committed, with
the caret, and the text after the cursor moves aside for it up to the first gap
that is wide enough. Text that does not fit before the pane's last column moves
back by whole cells, over what stands before the cursor; when it is wider than
the pane, the clause being converted, else the end, stays in view. Painting,
candidate bounds and hit testing share that layout and stay in the cells of the
pane that takes input, without its scrollbar column
(`terminal_view/composition_cells.rs`).

The displayed snapshot and surface must match both boot and projection
revision. A metadata-only revision waits while the old coherent pair remains
visible; a changed input target invalidates it. A future surface waits for its
snapshot. Old boot and regressing revisions are rejected. The dependency keeps
its own wire validation. The `HeldInput` preparation for P4 has boot and
Pane/Popup targets and a 64-event FIFO; it has no sending path in P3.

The painter closure includes images.rs with an empty image catalog, the pruned
terminal helpers, the bold-weight function, Theme and OSC52. Integration-test
performance branches are removed. PROVENANCE.tsv records copied tests and
fixtures as well as the state/connection models. Image delivery returns in P8.

Run `just ios-p3` from an interactive login shell. The QA peer is a private
UnixStream pair that speaks the real protocol through sheprd-client. Its launch
switch exists only in Simulator builds and selects no external endpoint. It is
inert without YEBISU_TERMINAL_QA; device builds contain no peer. The screenshot
oracle checks colours defined by theme.rs/mock_peer.rs and paint receipts from
both density settings; rotation is reported separately. It rejects a blank dark screen and missing
or incoherent receipts. Simulator evidence does not establish device IME or
hardware-keyboard behavior.

On the Mac mini's current headless Simulator, XCTest orientation requests did
not change the app viewport. The default `ios-p3` gate reports rotation as
UNVERIFIED; it verifies display, colours, density switching and wire resize.
Use `python3 scripts/ios/p3-check.py --require-rotation` under `just guarded`
when a Simulator with working rotation is available. This strict option fails
unless a landscape viewport is actually painted. The owner must still perform
the physical rotation steps in device-check.md. Both `open -a Simulator` and the current Xcode standard Simulator.app path
failed; this task does not install external software.
