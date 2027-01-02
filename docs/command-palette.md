# Command palette

The owner chose the Spotlight-style option A for Herdr 1 and Herdr 2. The
catalog supplies command IDs, translated labels, key labels, availability and
execution; the palette does not add a second command registry. The selected
D1 behavior routes the status Shortcuts control and Command-/ to this same
palette. D2 adds the shortcut style and host keybinding source plus a link to
Settings › Input.

The query is text of the input core (`docs/input-core.md`), read from it and
never kept by the palette. The palette is closed by what the person does:
Escape, Return on a command, the close control, a tap outside, the same toggle,
or opening something else; a window too small to draw it closes it too. Another
app in front does not. If another terminal takes the place of the one under it,
or the connection ends, it stays open, says so, runs nothing more and closes
with Return, Escape or a tap on a row or outside.

Browse groups tabs, panes, and space/app commands, and folds only the missing
numbered-tab tail. Search ranks a full label prefix before matching word
prefixes and then substrings; availability breaks a score tie. Disabled rows
stay selectable and explain why they cannot run. A successful action closes the
palette, while a refused action keeps the field and its reason visible.

Local checks and Simulator acceptance must observe the painted session and its
field as well as the receiving peer, focus and fresh terminal input after close.
A Simulator pass is not physical keyboard or IME proof. The owner device
procedure, including the repeated native menu selections needed for P12 Owner
QA item 2, is below.

Device acceptance is pending. Record the exact build, host, iPad model, iPadOS,
keyboard and receiver evidence there or in the PR; do not infer a device pass
from host tests or Simulator runs.

## SH1-399 Spotlight command palette — owner device acceptance (pending)

Record the tested commit and build, iPad model and iPadOS version, attached
keyboard, host kind, effective host prefix and settings. Use disposable Herdr 1
and Herdr 2 destinations, with receiver logs. The owner chose D1 and D2: the
status Shortcuts button and Command-/ open the same palette, and its footer
links to Settings › Input. Simulator results are not physical-device results.

1. On each host, focus the terminal and choose yebisu › Command Palette from
   the actual OS menu. Record the visible field, host chip and rows; type a
   distinctive query and verify that the peer receives no query text. Choose
   the menu item again and type a fresh terminal sentinel without touching the
   terminal. The peer must receive it exactly once. Herdr 2's open and fresh
   input are the direct SH1-399 acceptance evidence.
2. On each host select Sidebar twice from the native menu and verify exactly one
   toggle per selection and no terminal key or text. Together with both hosts'
   repeated Palette selection in step 1, this is P12 Owner QA item 2.
3. On both hosts and shortcut styles use Command-Shift-P, search, Up/Down and
   Return. Verify wrapping, scroll, one action and direct terminal typing.
   Hold, repeat and release opening, activation and closing keys; verify one
   action per fresh press and no leaked Return/Escape. Recheck effective host
   prefix chords and P12 terminal-priority / Command-as-Control behavior.
4. On both hosts open from overflow, status Shortcuts and Command-/. Close via
   Escape, close control, outside tap and the same toggle. Verify no input leak,
   no backdrop fall-through, and terminal typing resumes without a tap.
5. On Herdr 2 test one and multiple tabs/panes, both orientations, focused
   panes, missing numbered tabs, unsupported commands and rename limitations.
   Read disabled reasons and keycaps; disabled Return/tap sends nothing. A
   successful Sidebar closes the palette. On Herdr 1 verify Find and rename
   take focus and return it after their normal close. Test offline and a held
   request: local Sidebar/Palette remain available where their context permits.
6. In the palette use Japanese marked text, candidate selection, middle-clause
   editing, emoji and commit. Return commits marked text without running a row;
   Escape cancels the marked clause before a later Escape closes. Check caret
   and candidate position after rotation and keyboard changes. Use native field
   Cut/Copy/Paste/Select All; no query or paste reaches the terminal. Close and
   type/compose in the terminal without a tap.
7. Exercise portrait, landscape and Stage Manager/narrow windows, docked and
   floating or split software keyboards where available, and attached hardware
   keyboard with software keyboard visible and hidden. Verify usable field,
   footer, close, 44 pt rows, wrapped reasons and selected-row scrolling; with
   the same keyboard footprint the terminal frame does not change. Test
   background/foreground, host switch, disconnect/reconnect and sheet, Find,
   rename and sidebar-search transitions for stale sessions or callbacks.
8. Check the current shortcut style and host keybindings footer, open Settings
   › Input from it, close Settings and type immediately in the terminal. Verify
   Settings receives focus without a terminal focus flash during the transfer.

Close SH1-399 only after the owner's device evidence and the selected lifecycle
regressions pass. Do not mark P12 item 2 complete until steps 1–2 pass on both
hosts. The Command-hold HUD and unrelated stale-generation and independent
review gates remain separate.
