//! What the UI asks the Herdr 2 worker for, in one bounded FIFO.
#[cfg(test)]
use super::publication_probe;
use super::{Session, pane_tree, vacate};
use crate::{input_target::Target, terminal_input::Destination};
use sheprd_backend::{ClientPaneInputEvent, Size};
use std::sync::{
    atomic::Ordering,
    mpsc::{SyncSender, TrySendError},
};
use yebisu_input::Why;

pub(crate) enum Command {
    /// For the terminal it names, whichever pane has the focus by then.
    Input(Target, ClientPaneInputEvent),
    /// Wheel input for `pane`, which need not be the focused pane; the
    /// focused `destination` proves the layout it was aimed at is current.
    Wheel {
        destination: Destination,
        pane: String,
        event: ClientPaneInputEvent,
    },
    PutImage {
        destination: Destination,
        ticket: crate::handoff_ticket::PasteTicket,
        bytes: Vec<u8>,
        reply: SyncSender<PasteOutcome>,
    },
    Resize(Size),
    Split,
    SplitInDirection(bool),
    NewTab,
    SelectTab(String),
    CloseTab(String),
    FocusAddress(String),
    /// Draws a document space of the `default` session, or the iPad-only
    /// tabs for `None` (#144 D2, owner answer D2-1).
    SelectDocSpace(Option<String>),
    /// Herdr 2's New space: a space in the `default` core's document, never
    /// another session (#144 decision 10).
    NewDocSpace,
    /// Renames a space of the `default` core's document; "" is the
    /// automatic name (#144 D3, Design E).
    RenameSpace {
        id: String,
        name: String,
    },
    /// Close Space (#231): space `id` leaves the `default` core's document
    /// and its terminals end.
    CloseDocSpace(String),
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
    Orientation,
    /// Zoom (N panes): the focused pane alone, or the tiled panes back.
    ToggleZoom,
    /// Close Pane, after the user confirmed it: terminal `0` ends and its
    /// neighbours take its room. The last pane closes the tab.
    ClosePane(String),
    /// A step of Resize Left/Right/Up/Down on the focused pane.
    ResizePane(pane_tree::Direction),
    /// Resize mode's drag: the line after child `index` of the split at
    /// `path` moves to frame cell `at`.
    MoveDivider {
        path: Vec<usize>,
        index: usize,
        at: u16,
    },
    #[cfg(test)]
    PauseInput(crate::handoff::PublicationGate),
    #[cfg(test)]
    ArmPublicationProbe(Box<publication_probe::AfterCompare>),
    #[cfg(test)]
    FinishPublicationProbe(publication_probe::Key, SyncSender<publication_probe::Key>),
}

pub(super) struct Queued {
    pub(super) command: Command,
    pub(super) input_epoch: u64,
}

pub(crate) struct PasteOutcome {
    pub serial: u64,
    pub result: Result<crate::handoff_ticket::Queued, String>,
}

impl Session {
    pub fn send(&self, command: Command) -> crate::Result<()> {
        self.queue
            .try_send(Queued {
                command,
                input_epoch: self.input_epoch.load(Ordering::Acquire),
            })
            .map_err(|_| crate::Error::CoreQueue)
    }

    /// Queues `event` for `target`, behind everything sent before it. The
    /// worker looks for the terminal when it gets there; one it cannot
    /// deliver counts in `refused`.
    pub(crate) fn send_to(
        &self,
        target: &Target,
        event: ClientPaneInputEvent,
    ) -> crate::Result<()> {
        self.queue
            .try_send(Queued {
                command: Command::Input(target.clone(), event),
                input_epoch: self.input_epoch.load(Ordering::Acquire),
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => crate::Error::InputQueue,
                TrySendError::Disconnected(_) => crate::Error::InputGone,
            })
    }
    /// What the worker refused since the last call.
    pub(crate) fn refused(&self) -> Vec<(Why, u32)> {
        self.refused.take()
    }
}
