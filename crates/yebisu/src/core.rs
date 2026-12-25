//! Herdr 2 workspace. Each connection owns an immutable mailbox and bounded FIFO.
mod adopt;
#[cfg(test)]
mod adopt_tests;
pub(crate) mod agent_labels;
mod attach;
#[cfg(all(test, unix))]
mod attach_size_tests;
#[cfg(test)]
mod attach_tests;
pub(crate) mod clipboard;
pub(crate) mod closed;
#[cfg(target_os = "ios")]
mod dial;
mod discovery;
#[cfg(test)]
use discovery::DISCOVER;
#[cfg(all(target_os = "ios", not(test)))]
use discovery::start_discovery;
#[cfg(target_os = "ios")]
pub(crate) use discovery::{probe_running_spaces, probe_spaces};
#[cfg(test)]
mod discovery_tests;
mod doc_panes;
mod doc_recent;
mod doc_rows;
mod doc_tabs;
#[cfg(test)]
mod doc_tabs_tests;
#[cfg(all(test, unix))]
mod empty_space_tests;
mod ended;
mod ended_spaces;
#[cfg(test)]
mod ended_spaces_tests;
pub(crate) mod escape;
#[cfg(test)]
mod initial_selection_doc_sync_tests;
#[cfg(test)]
mod initial_selection_tests;
mod session_lists;
use session_lists::{SessionList, SessionLists, merged_sessions, sort_sessions};
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod start_failure;
pub(crate) use start_failure::StartFailure;
mod start;
mod start_selection;
// The document write path (#144 D4) uses `apply`, `check_write` and `new_id`.
mod folder;
#[cfg_attr(not(test), allow(dead_code))]
mod herdr_doc;
pub(crate) mod herdr_doc_blocks;
#[cfg(test)]
mod herdr_doc_close_tests;
mod herdr_doc_move;
mod herdr_doc_prune;
#[cfg(test)]
mod herdr_doc_prune_tests;
#[cfg(test)]
mod herdr_doc_remove_tests;
pub(crate) mod herdr_doc_sync;
mod herdr_doc_tabs;
#[cfg(test)]
mod herdr_doc_tests;
mod herdr_doc_tree;
#[cfg_attr(not(test), allow(dead_code))]
mod herdr_doc_twins;
pub(crate) mod history;
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) mod host_check;
#[cfg(test)]
pub(crate) use host_check::HERDR1_CHECK;
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
#[allow(dead_code)]
mod history_device;
#[cfg(all(test, unix))]
mod history_fixture_tests;
#[cfg(all(test, unix))]
mod history_normal_launch_tests;
#[cfg(test)]
mod history_tests;
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
#[allow(dead_code)]
mod history_transport;
#[cfg(test)]
mod image_tests;
mod keep;
pub(crate) use keep::rule as size_rule;
pub(crate) mod kin;
#[cfg(test)]
mod leftover_space_tests;
#[cfg(all(test, unix))]
mod live_core_tests;
pub(crate) mod liveness;
mod named_close;
#[cfg(all(test, unix))]
mod named_close_live_tests;
mod observer;
mod openers;
#[cfg(test)]
mod pane_faults_tests;
#[cfg(test)]
mod pane_store_tests;
mod pane_titles;
pub(crate) mod pane_tree;
#[cfg(test)]
mod pane_tree_tests;
#[cfg(test)]
mod pane_worker_tests;
mod paste;
pub(crate) use paste::{Render, Upload};
mod paste_path;
#[cfg(test)]
pub(crate) mod paste_test_support;
#[cfg(any(target_os = "ios", test))]
mod poll;
pub(crate) mod preview;
#[cfg(test)]
pub(crate) mod publication_probe;
#[cfg(test)]
mod quit_tests;
#[cfg(test)]
mod regression_tests;
#[cfg(any(target_os = "ios", test))]
pub(crate) mod remote;
pub(crate) mod remote_core;
pub(crate) mod resume;
mod running;
pub(crate) mod running_only;
#[cfg(all(test, unix))]
mod saved_space_tests;
mod screen;
mod seen;
#[cfg(all(test, unix))]
mod space_fleet;
#[cfg(target_os = "ios")]
mod ssh_stream;
pub(crate) mod status;
#[cfg(all(test, unix))]
mod stop_guard_tests;
mod store;
mod stranded;
#[cfg(all(test, unix))]
mod sync_update_tests;
pub(crate) mod tab_program;
#[cfg(test)]
mod tests;
// The dial: ET or SSH (E2a).
#[cfg(target_os = "ios")]
mod transport;
#[cfg(target_os = "ios")]
pub(crate) use transport::connect;
pub(crate) mod vacate;
#[cfg(test)]
mod vacate_tests;
mod worker;

use crate::{live::Live, terminal_input::Destination};
pub(crate) use doc_tabs::{NO_CLOSE_DOCUMENT, UNPLACED};
pub(crate) use herdr_doc_move::{Moved, Side};
pub(crate) use named_close::{
    Listed, NOT_ANSWERING as NAMED_CLOSE_NOT_ANSWERING, PROTECTED as NAMED_CLOSE_PROTECTED,
    STARTED_SINCE as NAMED_CLOSE_STARTED_SINCE, listed_closable,
};
use sheprd_backend::{ClientPaneInputEvent, Size};
pub(crate) use start::{Start, line, words};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, SyncSender},
};
pub(crate) use worker::{ONE_SHOWN, PROTECTED, aimed};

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
    Split,
    SplitInDirection(bool),
    NewTab,
    /// A new tab that runs `tab_program`'s program.
    RunTab(tab_program::TabProgram),
    /// New tab with a name, a program or a space of its own.
    Open(Start),
    SelectTab(String),
    CloseTab(String),
    /// Tab `id` moves one place to the right (`forward`) or left, round the
    /// end (herdr-app #1003).
    MoveTab {
        id: String,
        forward: bool,
    },
    /// The tab or pane closed last comes back (`closed.rs`, herdr-app #1243).
    Reopen,
    FocusAddress(String),
    /// Draws a document space of the `default` session, or the iPad-only
    /// tabs for `None` (#144 D2, owner answer D2-1).
    SelectDocSpace(Option<String>),
    /// Herdr 2's New space: a space in the `default` core's document, never
    /// another session (#144 decision 10).
    NewDocSpace,
    /// The same, in this folder of the host.
    NewDocSpaceIn(String),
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

pub(super) struct Queued {
    command: Command,
    input_epoch: u64,
}

pub(crate) struct PasteOutcome {
    pub serial: u64,
    pub result: Result<crate::handoff_ticket::Queued, crate::handoff_ticket::PasteError>,
}

/// The terminal panes and title that C2's tab row can draw for one tab.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TabInfo {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) panes: Vec<String>,
    pub(crate) active: bool,
    pub(crate) focused_pane: usize,
    pub(crate) vertical: bool,
    /// A document tab without a name: `label` is its position (#144).
    pub(crate) auto_name: bool,
    /// The rows and columns of `panes` (N panes); `None` for a flat row or
    /// column of them, as `vertical` says.
    pub(crate) tree: Option<pane_tree::Node>,
    pub(crate) zoomed: bool,
    /// A document layout yebisu cannot edit: no split, close or resize.
    pub(crate) protected: bool,
    /// The names given to its panes, and its panes without a terminal.
    pub(crate) blocks: herdr_doc_blocks::Blocks,
}

impl TabInfo {
    /// The tab's tree: `tree`, or the flat row (column) of `panes`.
    pub(crate) fn layout(&self) -> Option<pane_tree::Node> {
        let panes = self.panes.iter().map(String::as_str).collect::<Vec<_>>();
        if panes.is_empty() {
            return None;
        }
        match &self.tree {
            Some(tree) if tree.terminals() == panes => Some(tree.clone()),
            _ => Some(pane_tree::Node::flat(&panes, self.vertical)),
        }
    }
}

/// What the `herdr-app` document adds to the `default` session's row
/// (#144 D2). `None` on `SessionInfo` until the first read answered, and
/// for every other session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DocCatalog {
    pub(crate) state: DocRows,
    /// The document space drawn; `None` while the iPad-only tabs are.
    pub(crate) selected: Option<String>,
    /// The terminals of each iPad-only tab: they are in no document block.
    pub(crate) local: Vec<Vec<String>>,
    /// The terminals in no space at all, one tab each (`UNPLACED`).
    pub(crate) unplaced: Option<DocSpace>,
    /// The version of the document read: a rename's name counts as shown
    /// once a later version is read (#144 D3, the optimistic label).
    pub(crate) version: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum DocRows {
    /// The document's spaces in its order.
    Readable(Vec<DocSpace>),
    Unreadable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DocSpace {
    pub(crate) id: String,
    pub(crate) name: String,
    /// No name of its own: `name` is the folder's checkout (decision 9).
    pub(crate) auto_name: bool,
    pub(crate) folder: String,
    /// The last list did not say where the terminal `name` comes from is.
    pub(crate) unconfirmed: bool,
    /// Every tab of the space; `panes` are all its terminals in order.
    pub(crate) tabs: Vec<TabInfo>,
    /// Its live terminals that run a program or an agent: Close Space
    /// asks first when there is one (#231).
    pub(crate) busy: Vec<String>,
}

/// The machine and its own terminal address, for a terminal of another
/// machine this core added (`box/t7`); `None` for this core's own.
pub(crate) fn other_machine(address: &str) -> Option<(&str, &str)> {
    address.split_once('/')
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SessionInfo {
    pub(crate) name: String,
    pub(crate) tabs: Vec<TabInfo>,
    pub(crate) confirmed: bool,
    pub(crate) core_id: Option<String>,
    pub(crate) statuses: Vec<crate::shell::herdr2_frame::CoreStatus>,
    pub(crate) created: u64,
    pub(crate) doc: Option<DocCatalog>,
}

impl SessionInfo {
    fn mark_unconfirmed(&mut self) {
        self.confirmed = false;
        self.core_id = None;
        self.statuses.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InitialDocSelection {
    Space(String),
    Local,
}

pub(crate) struct SessionTarget {
    pub(crate) host: String,
    pub(crate) name: String,
    pub(crate) focus: Option<String>,
    pub(crate) expected_core_id: Option<String>,
    pub(crate) initial_doc_selection: Option<InitialDocSelection>,
}

#[derive(Clone, Default)]
pub(crate) struct Discovery {
    rows: Option<Vec<SessionInfo>>,
    failed: bool,
    /// Spaces the poll found vacant, to stop once they stay so (`vacate.rs`).
    vacancies: vacate::Vacancies,
    /// Spaces stopped here, with the pid of the server stopped: kept off the
    /// rows while their server does not answer (or is that same server), and
    /// back once another client has started it again and it runs a terminal.
    removed: std::collections::BTreeMap<String, Option<u64>>,
    /// Spaces the last successful poll found absent (no socket, nothing
    /// listening) though their state remains: two in a row delete the layout.
    unanswered: std::collections::BTreeSet<String>,
    /// The answering `space-<ms>` spaces, for Close Space (#249 B).
    listed: std::collections::BTreeMap<String, Listed>,
    /// What the last list of each answering space says of its terminals.
    facts: kin::SessionFacts,
    /// The answering sessions' terminals that a Herdr client pinned.
    pinned: std::collections::BTreeMap<String, agent_labels::Pinned>,
}

pub(crate) struct Session {
    queue: SyncSender<Queued>,
    input_epoch: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    /// Herdr 2's terminal statuses for the sidebar (`status::StatusPoll`).
    statuses: status::StatusMailbox,
    host: String,
    name: String,
    sessions: SessionList,
    /// Set once by the worker when it removed its own space.
    removal: Arc<Mutex<Option<vacate::Removal>>>,
    /// Set by the worker thread when it returns, after any failure reason
    /// is in `live`.
    pub finished: Arc<AtomicBool>,
    /// The diagnostics code of the failure that ended the worker; unset
    /// while it runs and when it stopped without one (`ended_code`).
    ended: Arc<OnceLock<&'static str>>,
    /// Carries the latest size asked for to the worker's first attach.
    column: crate::shell::single_pane::Mailbox,
    /// The worker's connection once dialed, for `check_liveness`.
    connection: liveness::Connection,
}
impl Drop for Session {
    fn drop(&mut self) {
        // The worker retires the connection's key copy when it stops.
        self.stop.store(true, Ordering::Release);
    }
}
impl Session {
    #[cfg(test)]
    pub fn start(
        host: String,
        generation: u64,
        inbox: Arc<Mutex<Live>>,
        connect: impl FnOnce() -> crate::Result<sheprd_core_client::CoreBackend> + Send + 'static,
        root: Option<std::path::PathBuf>,
        column: crate::shell::single_pane::Mailbox,
    ) -> crate::Result<Self> {
        Self::start_with(
            host,
            generation,
            inbox,
            connect,
            root,
            column,
            status::PollPlan::default(),
        )
    }

    /// `start` with the status poll `poll`: the application lists through
    /// the session's connection; tests choose their own listing.
    #[cfg(test)]
    pub(crate) fn start_with(
        host: String,
        generation: u64,
        inbox: Arc<Mutex<Live>>,
        connect: impl FnOnce() -> crate::Result<sheprd_core_client::CoreBackend> + Send + 'static,
        root: Option<std::path::PathBuf>,
        column: crate::shell::single_pane::Mailbox,
        poll: status::PollPlan,
    ) -> crate::Result<Self> {
        Self::start_worker(
            SessionTarget {
                host,
                name: "default".into(),
                focus: None,
                expected_core_id: None,
                initial_doc_selection: None,
            },
            (generation, inbox),
            connect,
            root,
            column,
            (poll, herdr_doc_sync::DocPlan::default()),
            Discovery::default(),
        )
    }

    /// `start` for the `default` session with the document reads `doc`.
    #[cfg(test)]
    pub(crate) fn start_doc(
        host: String,
        generation: u64,
        inbox: Arc<Mutex<Live>>,
        connect: impl FnOnce() -> crate::Result<sheprd_core_client::CoreBackend> + Send + 'static,
        root: Option<std::path::PathBuf>,
        column: crate::shell::single_pane::Mailbox,
        doc: herdr_doc_sync::DocPlan,
    ) -> crate::Result<Self> {
        Self::start_worker(
            SessionTarget {
                host,
                name: "default".into(),
                focus: None,
                expected_core_id: None,
                initial_doc_selection: None,
            },
            (generation, inbox),
            connect,
            root,
            column,
            (status::PollPlan::default(), doc),
            Discovery::default(),
        )
    }

    pub(crate) fn start_named(
        target: SessionTarget,
        generation: u64,
        inbox: Arc<Mutex<Live>>,
        connect: impl FnOnce() -> crate::Result<sheprd_core_client::CoreBackend> + Send + 'static,
        root: Option<std::path::PathBuf>,
        column: crate::shell::single_pane::Mailbox,
        discovery: Discovery,
    ) -> crate::Result<Self> {
        let mut doc = herdr_doc_sync::DocPlan::default();
        let mut poll = status::PollPlan::default();
        // As the application does everywhere: a test's demo is the real one.
        let demo = crate::shell::demo::is(&target.host);
        if demo {
            poll.source = status::StatusSource::Core;
        }
        if demo || target.initial_doc_selection.is_some() {
            doc.source = herdr_doc_sync::DocSource::Core;
        }
        Self::start_worker(
            target,
            (generation, inbox),
            connect,
            root,
            column,
            (poll, doc),
            discovery,
        )
    }

    fn start_worker(
        target: SessionTarget,
        (generation, inbox): (u64, Arc<Mutex<Live>>),
        connect: impl FnOnce() -> crate::Result<sheprd_core_client::CoreBackend> + Send + 'static,
        root: Option<std::path::PathBuf>,
        column: crate::shell::single_pane::Mailbox,
        (poll, doc): (status::PollPlan, herdr_doc_sync::DocPlan),
        discovery: Discovery,
    ) -> crate::Result<Self> {
        let host = target.host.clone();
        let name = target.name.clone();
        let screens = preview::PreviewMailbox::default();
        let statuses = status::StatusMailbox::default();
        let sessions = Arc::new(Mutex::new(SessionLists {
            published: Default::default(),
            discovery,
            current: name.clone(),
            notice: None,
            previews: screens.clone(),
            statuses: statuses.clone(),
        }));
        let worker_sessions = sessions.clone();
        let removal = Arc::new(Mutex::new(None));
        let worker_removal = removal.clone();
        let (queue, receive) = mpsc::sync_channel(256);
        let stop = Arc::new(AtomicBool::new(false));
        let input_epoch = Arc::new(AtomicU64::new(0));
        let worker_epoch = input_epoch.clone();
        let shared = inbox.clone();
        let finished = Arc::new(AtomicBool::new(false));
        let completed = finished.clone();
        let ended = Arc::new(OnceLock::new());
        let ended_with = ended.clone();
        let stopped = stop.clone();
        let mailbox = statuses.clone();
        let connection = liveness::Connection::default();
        let dialed_connection = connection.clone();
        let retire_host = host.clone();
        let sizes = column.clone();
        std::thread::Builder::new()
            .name("yebisu-core".into())
            .spawn(move || {
                // Retires the key copy this thread's dial bound, on a panic too.
                let authority =
                    crate::host_settings::authority::RetireOnDrop::new(retire_host, generation);
                let mut dialed = false;
                let result = (|| {
                    crate::diagnostics::record("herdr2_connecting");
                    let backend = connect()?;
                    dialed = true;
                    // Hello may finish after this connection was retired. Never spawn,
                    // attach or persist a terminal for that obsolete completion.
                    if stopped.load(Ordering::Acquire) {
                        backend.core().disconnect();
                        return Ok(());
                    }
                    if target
                        .expected_core_id
                        .as_ref()
                        .is_some_and(|id| id != &backend.core().hello().core.id)
                    {
                        backend.core().disconnect();
                        return Err(crate::Error::CoreChanged);
                    }
                    let writes_ready =
                        Arc::new(AtomicBool::new(target.initial_doc_selection.is_none()));
                    crate::diagnostics::record("herdr2_connected");
                    let _ = dialed_connection.set(backend.clone());
                    // Its own thread, never the worker loop below. Dropped
                    // (stopped, joined within status::JOIN_BOUND) when the
                    // worker returns.
                    let period = poll.period;
                    let listed = mailbox.clone();
                    let _statuses = poll.listing(&backend, &mailbox).and_then(|list| {
                        status::StatusPoll::start(
                            list,
                            mailbox,
                            shared.clone(),
                            stopped.clone(),
                            period,
                        )
                        // The sidebar loses its statuses, not the session.
                        .inspect_err(|error| tracing::warn!(%error, "Herdr 2 status poll"))
                        .ok()
                    });
                    let _previews = preview::PreviewThread::start(
                        &backend,
                        screens.clone(),
                        shared.clone(),
                        stopped.clone(),
                    )
                    .inspect_err(|error| tracing::warn!(%error, "Herdr 2 previews"))
                    .ok();
                    // The official app's document is the `default` core's
                    // (#144 Design A); its reader is dropped with the worker.
                    let use_doc = target.name == "default";
                    #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
                    let use_doc = use_doc && crate::history_device::active().is_none();
                    let doc_mailbox = use_doc.then(herdr_doc_sync::DocMailbox::default);
                    let reader = match &doc_mailbox {
                        Some(mailbox) => herdr_doc_sync::DocSync::start(
                            doc,
                            (&backend, &target.host),
                            mailbox.clone(),
                            shared.clone(),
                            (stopped.clone(), writes_ready.clone()),
                        )
                        .inspect_err(|error| tracing::warn!(%error, "Herdr 2 document reader"))
                        .ok()
                        .flatten(),
                        None => None,
                    };
                    // Without a reader nothing is ever published to wait for.
                    let (_doc, doc) = match reader {
                        Some((reader, writer)) => (Some(reader), doc_mailbox.zip(Some(writer))),
                        None => (None, None),
                    };
                    #[cfg(all(target_os = "ios", not(test)))]
                    let skip_discovery = cfg!(target_abi = "sim")
                        && std::env::var_os("YEBISU_CORE_QA").is_some();
                    #[cfg(all(target_os = "ios", not(test), not(target_abi = "sim")))]
                    let skip_discovery = skip_discovery || crate::history_device::active().is_some();
                    #[cfg(all(target_os = "ios", not(test)))]
                    let _discovery = if skip_discovery || crate::shell::demo::is(&target.host) {
                        None
                    } else {
                        start_discovery(
                            (target.host.clone(), target.name.clone()),
                            root.clone(),
                            worker_sessions.clone(),
                            shared.clone(),
                            stopped.clone(),
                        )
                        .inspect_err(|error| tracing::warn!(%error, "Herdr 2 discovery poll"))
                        .ok()
                    };
                    // Only a running poll can say that an ended pane's
                    // terminal is live (`worker/viewer.rs`).
                    let statuses = _statuses.is_some().then_some(listed);
                    worker::run(
                        backend,
                        target,
                        generation,
                        (&shared, &worker_sessions, &worker_removal),
                        (&stopped, &worker_epoch, &column, &writes_ready),
                        (receive, doc, statuses),
                        root,
                    )
                })();
                stopped.store(true, Ordering::Release);
                drop(authority);
                if let Err(error) = &result {
                    let code = ended_code(dialed, error);
                    crate::diagnostics::record(code);
                    let _ = ended_with.set(code);
                    #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
                    if let Some(qa) = crate::history_device::active() {
                        let reason = match error {
                            crate::Error::HistoryObservation(reason) | crate::Error::HistoryConfig(reason) => *reason,
                            _ => "worker stopped or connection lost",
                        };
                        let _ = qa.record(serde_json::json!({"kind":"worker-failed", "connection_id":generation, "reason":reason}));
                    }
                }
                if let Err(error) = result {
                    tracing::warn!(%error, "Herdr 2 connection stopped");
                    if let Ok(mut live) = shared.lock() {
                        live.connected = false;
                        live.status = error.to_string();
                        live.dirty = true;
                    }
                }
                completed.store(true, Ordering::Release);
            })?;
        Ok(Self {
            queue,
            input_epoch,
            stop,
            statuses,
            host,
            name,
            sessions,
            removal,
            finished,
            ended,
            column: sizes,
            connection,
        })
    }
    /// The worker has stopped: dial failure, a lost session or a retirement.
    pub fn finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
    /// Why the worker ended, once it has: the `ended_code` of its failure,
    /// or `None` while it runs or when it stopped without a failure.
    pub(crate) fn ended(&self) -> Option<&'static str> {
        self.finished().then(|| self.ended.get().copied()).flatten()
    }
    // Cancels queued consumer commands. Already-published SDK transport writes
    // require an SDK writer fence and are not claimed cancelled by this epoch.
    pub fn invalidate_input(&self) {
        self.input_epoch.fetch_add(1, Ordering::AcqRel);
    }
    #[cfg(test)]
    pub(crate) fn probe_input_epoch(&self) -> u64 {
        self.input_epoch.load(Ordering::Acquire)
    }
    /// The statuses the poll listed last; `None` before the first list.
    pub(crate) fn statuses(&self) -> Option<Vec<crate::shell::herdr2_frame::CoreStatus>> {
        self.statuses.latest()
    }
    /// The listed `space-<ms>` space `name` as the discovery poll last saw
    /// it, when its server answered (#249 B).
    pub(crate) fn listed(&self, name: &str) -> Option<Listed> {
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .discovery
            .listed
            .get(name)
            .cloned()
    }
    /// The live terminals the poll found running a program or an agent;
    /// `None` before the first list (Close Space asks from it, #249).
    pub(crate) fn busy(&self) -> Option<Vec<String>> {
        self.statuses.busy()
    }
    /// The live terminals of the last list, and the ended ones.
    pub(crate) fn lives(&self) -> status::Lives {
        self.statuses.lives()
    }
    /// The process of each terminal the poll listed last.
    pub(crate) fn pids(&self) -> std::collections::BTreeMap<String, i32> {
        self.statuses.pids()
    }
    /// The terminal each viewer (`hc attach`) of the same list shows.
    pub(crate) fn views(&self) -> std::collections::BTreeMap<String, String> {
        self.statuses.views()
    }
    /// The name each terminal of the same list was given.
    pub(crate) fn names(&self) -> std::collections::BTreeMap<String, String> {
        self.statuses.names()
    }
    pub(crate) fn statuses_mailbox(&self) -> status::StatusMailbox {
        self.statuses.clone()
    }
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// The removal of this session's own space, once the worker did it: its
    /// last tab closed, no terminal ran in it, and its server was stopped.
    pub(crate) fn removal(&self) -> Option<vacate::Removal> {
        self.removal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Keep a snapshot for the next named session without sharing its mailbox.
    pub(crate) fn retire_for_switch(self, target: &SessionTarget) -> Discovery {
        self.stop.store(true, Ordering::Release);
        if self.host != target.host || self.name == target.name {
            return Discovery::default();
        }
        let lists = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut discovery = lists.discovery.clone();
        // The poll is up to 5 s older than what this session showed last.
        if let Some(statuses) = self.statuses.latest()
            && let Some(rows) = &mut discovery.rows
            && let Some(row) = rows.iter_mut().find(|row| row.name == self.name)
        {
            row.statuses = statuses;
        }
        // The old current session may have been saved after the last poll.
        if let Some(rows) = &mut discovery.rows
            && !rows.iter().any(|row| row.name == self.name)
            && let Some(current) = lists.latest()
            && let Some(row) = current.iter().find(|row| row.name == self.name)
        {
            let mut row = row.clone();
            row.mark_unconfirmed();
            rows.push(row);
        }
        discovery
    }

    /// Match the catalog to the input epoch of the Live view the caller drew,
    /// even after the worker has published newer ones: never a newer
    /// catalog's rows with an older surface.
    pub(crate) fn sessions(&self, viewed_epoch: u64) -> Vec<SessionInfo> {
        let mut lists = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(rows) = lists.viewed(viewed_epoch).map(<[SessionInfo]>::to_vec) else {
            return Vec::new();
        };
        if lists.discovery.rows.is_some() {
            return merged_sessions(&lists, &self.name, &rows);
        }
        rows
    }

    /// A test's catalog for `epoch`, as the worker publishes its own.
    #[cfg(test)]
    pub(crate) fn publish_sessions(&self, epoch: u64, rows: Vec<SessionInfo>) {
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .publish(epoch, rows);
    }

    #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
    pub(crate) fn publish_discovery(
        &self,
        root: Option<&std::path::Path>,
        host: &str,
        output: &[u8],
    ) -> crate::Result<()> {
        record_discovery(&self.sessions, root, host, Some(output))?;
        Ok(())
    }

    /// The size to attach with, when no frame showed the panes yet.
    pub(crate) fn note_size(&self, size: Size) {
        self.column.note_size(size);
    }

    pub fn send(&self, command: Command) -> crate::Result<()> {
        let size = match &command {
            Command::Resize(size) => Some(*size),
            _ => None,
        };
        self.queue
            .try_send(Queued {
                command,
                input_epoch: self.input_epoch.load(Ordering::Acquire),
            })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => crate::Error::InputQueueFull,
                mpsc::TrySendError::Disconnected(_) => crate::Error::CoreQueue,
            })?;
        if let Some(size) = size {
            self.column.note_size(size);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn listed_spaces(output: &[u8]) -> std::collections::BTreeSet<String> {
    poll::listed_spaces(output)
}

#[cfg(test)]
pub(crate) fn running_spaces(output: &[u8]) -> std::collections::BTreeSet<String> {
    poll::running_spaces(output)
}

/// The scripts of this module that a host runs, for `remote_sh_tests.rs`.
#[cfg(test)]
pub(crate) fn remote_scripts() -> Vec<(&'static str, String)> {
    let expect = vacate::Expect::seen("c0ffee".into(), None);
    let elsewhere = escape::Elsewhere {
        session: "space-1".into(),
        core_id: "c0ffee".into(),
        address: "t1".into(),
    };
    vec![
        ("discovery", DISCOVER.to_owned()),
        ("Herdr 2 check", remote_core::installed_script()),
        ("Herdr 1 check", HERDR1_CHECK.to_owned()),
        (
            "space stop",
            vacate::stop_command("space-1", &expect).unwrap_or_else(|e| panic!("stop: {e}")),
        ),
        (
            "connect",
            remote_core::connect_script("default").unwrap_or_else(|e| panic!("{e}")),
        ),
        (
            "Esc elsewhere",
            escape::command(&elsewhere).unwrap_or_else(|e| panic!("{e}")),
        ),
    ]
}

/// Removes every Herdr 2 layout this iPad saved for `host` under `root`
/// (`workspace_root`), for a deleted saved host (#250).
pub(crate) fn forget_host_layouts(root: Option<&std::path::Path>, host: &str) -> crate::Result<()> {
    store::forget_host(root, host)
}

#[cfg(target_os = "ios")]
pub(crate) fn workspace_root() -> Option<std::path::PathBuf> {
    let root = sheprd_client::local_path::state_dir()?.join("herdr2");
    #[cfg(target_abi = "sim")]
    if std::env::var_os("YEBISU_CORE_QA").is_some() {
        // Keep a mock namespace across reconnects in the same process.
        return Some(root.join(format!("qa-{}", std::process::id())));
    }
    Some(root)
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
fn connect_history_stream<S: std::io::Read + std::io::Write + Send + 'static>(
    stream: S,
    enabled: bool,
) -> crate::Result<sheprd_core_client::CoreBackend> {
    if enabled {
        let (stream, accounting, lost) = history_transport::Observed::new(stream);
        history_transport::register(accounting, lost)?;
        return clipboard::over(stream);
    }
    clipboard::over(stream)
}

type Observations = std::collections::BTreeMap<String, Option<ExternalObservation>>;

struct ExternalObservation {
    core_id: String,
    terminals: Vec<sheprd_core_client::wire::Terminal>,
    /// The server's pid, to tell a restarted server from the one seen.
    pid: Option<u64>,
}

#[cfg(test)]
use poll::record_discovery_at;
#[cfg(any(target_os = "ios", test))]
use poll::{due_vacancies, record_discovery, retire_vacant};

/// The end code of a dial that found another core than expected.
pub(crate) const CORE_CHANGED: &str = "herdr2_core_changed";

/// The diagnostics code of a Herdr 2 link that ended with `error`.
fn ended_code(dialed: bool, error: &crate::Error) -> &'static str {
    match error {
        crate::Error::Core(sheprd_core_client::Error::Compat(_)) => "herdr2_incompatible",
        crate::Error::CoreStart(_) => "herdr2_start_failed",
        _ if !dialed => "herdr2_dial_failed",
        crate::Error::CoreChanged => CORE_CHANGED,
        crate::Error::Core(sheprd_core_client::Error::Lost) => "herdr2_ended_lost",
        _ => "herdr2_ended_error",
    }
}
