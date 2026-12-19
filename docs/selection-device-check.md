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
| HW1 | On the terminal with Select off, in Start: Drag and in Start: Select, touch and hold a word until the menu shows. Without lifting, drag along the row, then lift. | The menu closes when the finger leaves its cell. The highlight follows the finger. At the lift, a menu offers Copy, and Copy writes exactly the highlighted text. | Pending owner device QA |
| HW2 | Hold still, then lift. Hold with a small tremble, then lift. | Each hold shows only the menu with Paste and leaves no highlight. The next typed key reaches the terminal (SH1-152 item 3). | Pending owner device QA |
| HW3 | Hold and drag while a host prints elsewhere on the screen, for example a spinner line or `top` in another pane. | The range stays while its own cells are unchanged. | Pending owner device QA |
| HW4 | Choose overflow **Select text**, then drag a finger with no hold, once on a quiet host and once on a busy one. | The quiet host selects. Record whether the busy host drops the drag. | Pending owner device QA |
| HW5 | In Add host and Edit host, type text in Name and in SSH options. Select part of it with two fingers on the software keyboard, which acts as its trackpad, or with any selection gesture iPadOS offers. Type a letter. | The letter replaces the selected part. Record which selection gestures iPadOS offered there. | Pending owner device QA |

Host tests cover HW1 to HW3 in `crates/yebisu/src/handoff_view/hold_selection_tests.rs`
and the HW5 handler in `crates/yebisu/src/shell/hosts_sheet/field_selection_tests.rs`.
Only a device shows whether UIKit sends `setSelectedTextRange:` to these
fields when no hardware keyboard is attached.
