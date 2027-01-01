//! Settings › Shortcuts and gestures: every touch gesture the app answers, and the pointer
//! gesture that nothing on the screen tells of. A new gesture
//! gets one row in `GESTURES`; the test fails for a source file that listens
//! for touches and has no row here.

pub(crate) struct Gesture {
    /// Where the finger goes.
    pub(crate) place: &'static str,
    pub(crate) gesture: &'static str,
    pub(crate) result: &'static str,
    /// The source file that handles it.
    #[allow(dead_code, reason = "the test compares the rows with the sources")]
    pub(crate) handled_in: &'static str,
}

const fn row(
    place: &'static str,
    gesture: &'static str,
    result: &'static str,
    handled_in: &'static str,
) -> Gesture {
    Gesture {
        place,
        gesture,
        result,
        handled_in,
    }
}

const TERMINAL: &str = "TERMINAL";
const PANES: &str = "PANES";
const MODS: &str = "MODS";
const SIDEBAR: &str = "SIDEBAR";
const HOSTS: &str = "HOSTS";
const CHANGES: &str = "CHANGES";
const KEYS: &str = "TERMINAL KEYS";

/// The rows in drawing order; rows of one place stay together.
pub(crate) const GESTURES: &[Gesture] = &[
    row(TERMINAL, "Swipe up or down", "Scrolls", "terminal_wheel.rs"),
    row(
        TERMINAL,
        "Touch and hold the scroll bar, then drag",
        "Moves through the history",
        "terminal_wheel/scrollbar.rs",
    ),
    row(
        TERMINAL,
        "Tap a button that a program draws",
        "Presses it",
        "terminal_tap.rs",
    ),
    row(
        TERMINAL,
        "Touch and hold",
        "Opens the edit menu",
        "edit_menu_gestures.rs",
    ),
    row(
        TERMINAL,
        "Touch and hold, then drag",
        "Selects text",
        "handoff_view/hold_selection.rs",
    ),
    row(
        TERMINAL,
        "Drag after choosing Select text",
        "Selects text",
        "handoff_view/touch_selection.rs",
    ),
    row(
        TERMINAL,
        "Double-click and drag with Option held",
        "Selects from the character pressed, not by word",
        "terminal_view/selection_shape.rs",
    ),
    row(
        TERMINAL,
        "Touch and hold a link",
        "Shows where it goes, and Open",
        "terminal_links/touch.rs",
    ),
    row(
        PANES,
        "Swipe left or right on the pane dots",
        "Shows the next or previous pane",
        "shell/compact/pager.rs",
    ),
    row(
        PANES,
        "Swipe left across the tabs or the top bar",
        "Shows the next pane",
        "shell/header_swipe.rs",
    ),
    // The same swipe; `swipe.rs` reads the touches for it.
    row(
        PANES,
        "Swipe right across the tabs or the top bar",
        "Shows the previous pane",
        "shell/swipe.rs",
    ),
    row(
        PANES,
        "Drag a divider in Resize Panes",
        "Resizes the panes beside it",
        "shell/pane_controls.rs",
    ),
    row(
        PANES,
        "Drag a pane by the top edge of its frame",
        "Moves the pane beside another one",
        "shell/pane_grip.rs",
    ),
    row(
        MODS,
        "Touch and hold text, then drag",
        "Selects it, to copy",
        "mod_view/draw/pointer.rs",
    ),
    row(
        MODS,
        "Touch and hold a link",
        "Shows where it goes, and Open",
        "shell/mod_links.rs",
    ),
    row(
        MODS,
        "Drag the title or a corner of a mod's window",
        "Moves or resizes it",
        "shell/mod_windows.rs",
    ),
    row(
        SIDEBAR,
        "Touch and hold a host, space or agent",
        "Opens its menu",
        "shell/sidebar/long_press.rs",
    ),
    row(
        SIDEBAR,
        "Touch and hold an item of the narrow sidebar",
        "Opens its menu",
        "shell/rail/menu.rs",
    ),
    row(
        SIDEBAR,
        "Swipe an agent right",
        "Shows Pin, or Mark Read; a long swipe runs it",
        "shell/inbox.rs",
    ),
    row(
        SIDEBAR,
        "Swipe an agent left",
        "Shows Send Esc; a long swipe sends it",
        "shell/inbox/gesture.rs",
    ),
    row(
        SIDEBAR,
        "Pull the list down past its top",
        "Opens search",
        "shell/search/pull.rs",
    ),
    row(
        HOSTS,
        "Swipe a host left",
        "Shows Delete",
        "shell/hosts_sheet/delete_view.rs",
    ),
    row(
        CHANGES,
        "Touch and hold a line, then move",
        "Marks lines to copy",
        "shell/changes/select_view.rs",
    ),
    row(
        KEYS,
        "Flick the arrow key up, down, left or right",
        "Sends that arrow",
        "shell/key_band/bar.rs",
    ),
    row(
        KEYS,
        "Hold an arrow key",
        "Repeats the arrow",
        "shell/key_band/hold.rs",
    ),
    row(
        KEYS,
        "Flick or hold the arrow key in the status bar",
        "Sends that arrow, or repeats it",
        "shell/key_band/quick.rs",
    ),
    row(
        KEYS,
        "Swipe on the terminal, after Swipe for arrow keys in the … menu",
        "Sends that arrow; held, repeats it",
        "shell/key_band/swipe.rs",
    ),
];

#[cfg(test)]
#[path = "gestures_tests.rs"]
mod tests;
