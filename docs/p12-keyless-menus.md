# P12 keyless menus (SH1-179)

The Terminal native menu uses `NativeCommand { name }` with no registered
KeyBinding. Shortcut strings are part of the label (for example, `⌘D`).
The pinned SDK emits UICommand without a key input, so selection enters the
action handler. Hardware keys retain the terminal adapter and never borrow a
menu action's identity. Command-hold is deferred by the owner decision.

`actions::presentation::command_rows` applies the shared UI context to the
catalog: scene and logical terminal-command focus, terminal-priority policy,
and the width-forced sidebar restriction. The OS menu and Settings project the
same command availability and reason; Settings projects the terminal context it
returns to, while the real OS menu stays disabled under a Settings sheet. The
palette field is logical terminal-command focus for its own live terminal, so a
second native Palette selection can close it.

Settings reports command availability separately from displayed-key eligibility.
Under Herdr prefix style a prefix chord holds no ⌘ and bypasses the
Command-as-Control priority mask; the OS menu keeps that mask. The app keys
⌘⇧P and ⌘/ open the palette in either style, subject to the app-key policy.
Local Sidebar/Palette remain usable offline when their UI context exists;
remote commands require their actual host capabilities and target. RPC
execution revalidates the inbox snapshot and capability before sending. The
expanded three-surface and focused mutation verification is required before
claiming this change complete; see [command-palette.md](command-palette.md).

Menu selection checks the installed scope against current host, boot, link
generation, input epoch, pane/tab/workspace, focus, palette and availability.
After reinstallation the SDK rejects obsolete native tags. The consumer action
is deliberately not a captured generation ticket. Changes that return to the
same state without rendering follow options-2 section 3.3. A physical key is a
new intent and skips the installed-scope check, as required by section 6.1.
Recognition precedes availability; unavailable recognized shortcuts are consumed.
IME, popup, prefix and priority exclusions keep the existing terminal path.
SH1-153 native Edit selectors and clipboard shortcuts are unchanged.

## Review findings applied

The design review is `b18a1d5191744e06/review-2.md` (the brief's review-1 path is
missing; the directory's artifact index identifies review-2). B1/B2 concern
keyed menus and SDK rewrites, neither of which this change uses. B3 is addressed
by separate expectations: remote positive = one request, local positive = one
state toggle, refusal = no request/input, priority = normal terminal input.
Oracle tests reject all-refused positives and duplicate callbacks. S1 is handled
by splitting shared UI conditions from remote transport conditions.

## Verification and remaining gates

Hosted CI checks the exact PR head rather than a merge commit. `check` covers
`check-linux` (`just check`, `just test`) and `check-ios` (`just lint-ios`);
`p12-mutations` runs the real source mutations. `simulator-smoke` runs P0 smoke
and installed P12 native menu selection with peer receipts and screenshots.
Native evidence records the compiler/bundle/installed binary UUID and hash.
The Simulator fixture freezes menu installation only to test pre-render scope
mismatch. Boot/host/pane/focus/capability negatives are injected independently.
These do not prove SDK stale-tag generation handling or physical key delivery.
Local commands are tested while a remote pane.split is held at the peer, and the
pinned client fails the link when a request is 60 s old. Each hold therefore
covers one local case (Remote holds for Sidebar, Rearm for Palette), each with
its own Release control, and the XCTest finds every fixture control by its QA
identifier (`qa.p12.*`) before the first hold and confirms each press in
`qa.state` (UI test redesign S5). The oracle rejects a hold that reaches 60 s.

Settings and Find (the terminal search) are covered by a second launch of the
installed app, `P12QA.testModalMenus` with `YEBISU_P12_QA=modal`, judged by
`p12-oracle.py validate_modal` and reported as `p11_p13_modal_integration` in
the verdict. The fixture panel opens and closes each modal through the entry
points a tap or the shortcut uses (it stays above the Settings sheet); only OS
menu picks execute commands. With a modal open, Springboard lists Toggle Sidebar
as a disabled button, the app's receiver is never called and the peer sees no
request or input; after the modal closes the same pick runs once in the pane,
link generation and input target it began in. The pass ends with the Finish
step's FIFO fence, which must reach the peer before the app is stopped, and
`validate_modal_wire` rejects any request or terminal input across the whole
pass except that one fence (a late delivery outside a pick window included); the
modal pass's resends and retries are counted in the verdict (`modal_resends`,
`resends`). This does not drive the sidebar's
native search panel (a presented UIKit controller that XCTest cannot query).
Independent review is a controller gate; this worker cannot create reviewers.

## Owner QA

- [ ] Record device model and iPadOS version.
- [ ] Select Split Right once: exactly one pane split and no terminal input.
- [ ] Select Sidebar and Palette twice: each selection toggles once.
- [ ] Hold/repeat/release Command-D; then press again with Command held.
- [ ] With terminal priority and Command-as-Control enabled, verify Ctrl-D input.
- [ ] Verify prefix keys and Japanese composition retain the previous behavior.
- [ ] Verify native Copy/Paste with software and hardware keyboards.
- [ ] With Settings open, then with Find open, the Terminal menu's items are grey and a hardware Command-D types nothing; after closing, the keys and the menu work once.
- [ ] Observe the Command-hold display; implementing the HUD is a separate task.

No SDK change, merge, signing, or gesture expansion is included.
