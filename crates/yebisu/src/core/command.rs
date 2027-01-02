//! What the app asks of a Herdr 2 worker, in the order it was asked.
#[cfg(test)]
use super::publication_probe;
use super::{
    Start, escape, find, find_all,
    herdr_doc_move::{Moved, Side},
    pane_tree,
    paste::Upload,
    read_all, tab_program, vacate,
};
use crate::terminal_input::Destination;
use sheprd_backend::{ClientPaneInputEvent, Size};
use std::sync::mpsc::SyncSender;

pub(crate) enum Command {
    Input(Destination, ClientPaneInputEvent),
    /// Wheel input for `pane`, which need not be the focused pane; the
    /// focused `destination` proves the layout it was aimed at is current.
    Wheel {
        destination: Destination,
        pane: String,
        event: ClientPaneInputEvent,
    },
    /// Esc to a terminal of this session, drawn or not (`escape.rs`). No
    /// input epoch cancels it: it is aimed at an address, not at the focus.
    SendEscape {
        address: String,
        reply: escape::Reply,
    },
    PutImage {
        destination: Destination,
        ticket: crate::handoff_ticket::PasteTicket,
        upload: Upload,
        reply: SyncSender<PasteOutcome>,
    },
    Resize(Size),
    /// Fit to iPad: the drawn tab takes this iPad's size (`keep.rs`).
    TakeSize,
    /// The app, its window or this host is in front again (`keep.rs`).
    Returned,
    /// The size this view would be drawn at, while another host is on screen.
    Refit(Size),
    /// The view is on screen from now on (`worker/view.rs`).
    Show,
    Split,
    SplitInDirection(bool),
    NewTab,
    /// A new tab that runs `tab_program`'s program.
    RunTab(tab_program::TabProgram),
    /// New tab with a name, a program or a space of its own.
    Open(Start),
    SelectTab(String),
    /// Closes a tab that hides no pane; `CloseTabHiding` when it does.
    CloseTab(String),
    /// Closes the tab `id` with the panes it hides, which are `hidden`: the
    /// person was asked about them. Another one there ends nothing.
    CloseTabHiding {
        id: String,
        hidden: Vec<String>,
    },
    /// The tab of this id moves one place, to the right for `true` (#1003).
    MoveTab(String, bool),
    /// The tab or pane closed last comes back (`closed.rs`).
    Reopen,
    FocusAddress(String),
    /// Draws a document space of the `default` session, or the iPad-only
    /// tabs for `None` (#144 D2, owner answer D2-1).
    SelectDocSpace(Option<String>),
    /// Herdr 2's New space: a space in the `default` core's document, never
    /// another session (#144 decision 10). `DocCatalog::made` names it.
    NewDocSpace(u64),
    /// The same, in this folder of the host.
    NewDocSpaceIn(u64, String),
    /// Renames a space of the `default` core's document; "" is the
    /// automatic name (#144 D3, Design E).
    RenameSpace {
        id: String,
        name: String,
    },
    /// Close Space (#231): space `id` leaves the `default` core's document
    /// and its terminals end.
    CloseDocSpace(String),
    /// Searches a pane's history and screen, for the open find bar.
    Find(find::Ask),
    /// Searches every terminal of the connection.
    FindAll(find_all::AskAll),
    /// Select All, then Copy (parity #871).
    ReadAll(read_all::Ask),
    /// Close Space on the connected `space-<ms>` session (#249): its live
    /// terminals end, then its server is stopped as an empty space is
    /// (`vacate.rs`). `asked` are the busy terminals the user agreed to end;
    /// another busy one refuses the close (`named_close.rs`).
    CloseNamedSpace {
        asked: Vec<String>,
    },
    /// Close Space on a `space-<ms>` row this connection does not serve
    /// (#249 B): the checked stop ends the terminals `expect.end` names, on
    /// a thread of the worker's (`named_close::close_listed`).
    CloseListedSpace {
        name: String,
        expect: vacate::Expect,
    },
    /// Renames a tab of the `default` core's document; "" is its position.
    RenameTab {
        id: String,
        name: String,
    },
    Focus(usize),
    /// Next, Previous or an arrow, from the pane focused when it runs.
    FocusPane(pane_tree::PaneStep),
    Orientation,
    /// Zoom (N panes): the focused pane alone, or the tiled panes back.
    ToggleZoom,
    /// Close Pane, after the user confirmed it: terminal `0` ends and its
    /// neighbours take its room. The last pane closes the tab.
    ClosePane(String),
    /// Close Terminal (F26), after its question: like `ClosePane`, for a
    /// terminal of any tab or space of this core.
    CloseTerminal(String),
    /// A step of Resize Left/Right/Up/Down on the focused pane.
    ResizePane(pane_tree::Direction),
    /// Resize mode's drag: the line after child `index` of the split at
    /// `path` moves to frame cell `at`.
    MoveDivider {
        path: Vec<usize>,
        index: usize,
        at: u16,
    },
    /// A tab or a pane goes to the side of terminal `beside`'s pane, with
    /// everything running in it.
    Move {
        what: Moved,
        beside: String,
        side: Side,
    },
    /// `command`, pressed while `pane` was the one in use: refused when it
    /// is not any more (`worker/aim.rs`).
    At {
        pane: String,
        command: Box<Command>,
    },
    #[cfg(test)]
    PauseInput(crate::handoff::PublicationGate),
    #[cfg(test)]
    ArmPublicationProbe(Box<publication_probe::AfterCompare>),
    #[cfg(test)]
    FinishPublicationProbe(publication_probe::Key, SyncSender<publication_probe::Key>),
}

/// A command as it waits for the worker, with the input epoch it was sent in.
pub(super) struct Queued {
    pub(super) command: Command,
    pub(super) input_epoch: u64,
}

pub(crate) struct PasteOutcome {
    pub serial: u64,
    pub result: Result<crate::handoff_ticket::Queued, crate::handoff_ticket::PasteError>,
}
