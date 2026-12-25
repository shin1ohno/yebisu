# Selection with no hardware keyboard: device checks

The owner reported that range selection did nothing unless a hardware
keyboard was attached. These checks are kept apart from
[device-check.md](device-check.md) because that file is past 1,000 lines.
The finger drag selection and SH1-152 checks there still hold.

Disconnect every keyboard and trackpad before the first row. For each row,
record the iPad model, the iPadOS version, the commit SHA and the Herdr kind
(1 or 2).

| # | Action | Expected | Observed |
|---|---|---|---|
| HW1 | On the terminal with Select off, in Start: Drag and in Start: Select, touch and hold a word until the menu shows. Without lifting, drag along the row, then lift. | The menu closes when the finger leaves its cell, and no menu shows while the finger drags. The highlight follows the finger. At the lift exactly one menu shows: the edit bar with Copy, Copy as One Line, Paste, Paste image and Cancel. No iPadOS Copy/Paste bubble shows with it (SH1-758). Copy writes exactly the highlighted text. | Pending owner device QA |
| HW2 | Hold still, then lift. Hold with a small tremble, then lift. | Each hold shows only the menu with Paste and leaves no highlight. The next typed key reaches the terminal (SH1-152 item 3). | Pending owner device QA |
| HW3 | Hold and drag while a host prints elsewhere on the screen, for example a spinner line or `top` in another pane. | The range stays while its own cells are unchanged. | Pending owner device QA |
| HW4 | Choose overflow **Select text**, then drag a finger with no hold, once on a quiet host and once on a busy one. | The quiet host selects. Record whether the busy host drops the drag. | Pending owner device QA |
| HW5 | In Add host and Edit host, type text in Name and in SSH options. Select part of it with two fingers on the software keyboard, which acts as its trackpad, or with any selection gesture iPadOS offers. Type a letter. | The letter replaces the selected part. Record which selection gestures iPadOS offered there. | Pending owner device QA |
| HW6 | Repeat HW1 on a row in the middle of the terminal, on the first row, near the left and right edges, with the docked software keyboard up and with a floating keyboard. | The edit bar sits where the iPadOS edit menu sits for a text selection: centred over the range and just above it, or just below it when there is no room above, and never past the terminal's edges or under the docked keyboard. Record a screenshot of each, and whether a floating keyboard covers the bar. | Pending owner device QA |
| HW7 | Make a selection as in HW1 and lift. Then touch and hold inside the terminal, and, with a trackpad or mouse connected, secondary-click inside it. Repeat in Select mode after dragging a range. | Each time exactly one menu shows: the edit bar with yebisu's items, moved next to the selection as in HW6. No iPadOS Copy/Paste bubble shows with it, and the selection stays (SH1-758). This replaces the selection half of SH1-152 item 13 in device-check.md; there, the Copy of items 6 and 7 is now the edit bar's Copy, and clearing the selection in item 6 closes the bar. With no selection a touch and hold still shows the iPadOS menu with Paste alone. Record whether the bar stays at the terminal's top after a Select-mode drag, which this change does not move. | Pending owner device QA |
| HW8 | With a hardware keyboard, press Shift-Command-C over a pane with a long history, once with the Japanese input source on. Press k k v l l y, then again g v G y. Paste both elsewhere. | A block cursor shows and moves by whole characters. No letter reaches the terminal or the input method. Both copies are the marked text, and the pane returns to where it was. | Pending owner device QA |

Host tests cover HW1 to HW3 in `crates/yebisu/src/handoff_view/hold_selection_tests.rs`,
the single menu and its placement (HW1, HW6) in
`crates/yebisu/src/handoff_view/hold_menu_tests.rs` and
`crates/yebisu/src/shell/edit_bar_tests/place.rs`, the one menu for a long press or a
secondary click on a selection (HW7) in `crates/yebisu/src/handoff_view/selection_menu_tests.rs`
and in the simulator's SH1-152 E2, E3c, E3f and E5 cases (`scripts/ios/smoke-qa/Tests/EditMenuQA.swift`), and the HW5 handler in `crates/yebisu/src/shell/hosts_sheet/field_selection_tests.rs`.
Only a device shows whether UIKit sends `setSelectedTextRange:` to these
fields when no hardware keyboard is attached, and how the bar's place
compares with the iPadOS menu's on the screen (HW6).
