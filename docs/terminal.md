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
matching pending correlation ID; CommandRejected and a rejected navigation are
kept apart from the state as the reason of the user's act (below); VersionMismatch is
retained through Disconnected and does not reconnect; Disconnected clears the
surface and shows the reason; Message retains keyboard-report-all and bounded
OSC52 UTF-8 clipboard writes. All other messages are explicitly ignored.
Clipboard side effects have a separate eight-item queue, drained exactly once.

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

## The status line

The bar at the bottom says `connection · Herdr 1/2 · state`. What else there is to say
about the terminal on the screen is behind the ▸ after it: a tap opens the text above
the bar, another press closes it. `Paste queued`, `Detached`, `Paused` and why a
connection ended are such texts. They are the newest state, so the next one replaces them.

A **reason** needs no tap (owner, 2027-01-01, device-check/questions.json, q4). It is what
the user has to read to understand why what they just did had no effect: a host refused
the act, or yebisu did. Some are `Navigation rejected: …`, `Paste refused: …`,
`Could not close Herdr 2 pane: …`, `Not opened: …`, and `The screen changed; touch and
hold the link again`, which tells why the link's card closed. A host whose version does
not fit gives its reason the same way.

| Question | Rule |
|---|---|
| Where | In the same panel, above the bar, in every window size. It lies over the terminal's last rows and takes no press |
| Until when | Until the user's next act: a press or a touch and hold anywhere, a finger that selects, swipes to another pane or drags a line between two, a key, typed text (also in Find), a menu command, another host. A scroll is none. The host's output never ends it, and the next reason replaces it |
| Which host | Only the one on the screen. One that comes for a hidden host waits until that host is shown. The row of a hidden host has fixed words only, such as `Version mismatch`, never a text from the host |
| Under a sheet, the palette or a field | It waits, and is drawn once that is closed |
| While a move is on its way, or Find has something to say about the keyboard | That text has the line; the reason comes after it |
| A version that does not fit | It stands for as long as it is so: drawn again each time its host is shown, the app comes back or Reconnect is pressed, and behind the ▸ in between |
| The app leaves the front | The reason of a closed card waits for the return, also on a new connection |

**Herdr 2: one act and the connection.** A host can refuse what the user does with a
tab, a pane or a space, or leave it unanswered for ten seconds. That act alone ends
(`core/worker/acts.rs`): the tabs and panes are those from before, a terminal that was
started for it is ended again, the reason is said (`Could not split the Herdr 2 pane: …`),
and what was typed meanwhile reaches the pane that is still there. Only a lost link ends
the connection. A layout file that cannot be written says so in the same way. A change of
the herdr-app document whose panes the host refuses leaves the layout before it, says why
once, and is taken again after 5 s and then ever more rarely.

What follows a tap on Herdr 2 obeys one rule for a tab, a pane, a space and an agent. A tap
on what is on the screen already moves nothing, so the next word goes to the pane that is
seen. After a tap that shows another pane, nothing typed, composed or pasted before that
pane is drawn arrives anywhere; a paste then says `Paste cancelled: target changed`. On
Herdr 1 every such tap asks the host, because another client can have moved on there, and
what is made before the answer arrives nowhere.

A reason can quote a host, so it is data: one line of at most 300 characters, control
characters become spaces, characters that reorder text are dropped, and nothing in it can
be pressed. `crates/yebisu/src/reason.rs` keeps it, one for each terminal view;
`shell/status_detail.rs` draws it.
