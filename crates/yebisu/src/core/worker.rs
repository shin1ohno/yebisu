use super::{
    Backend, Command, Observations, Queued, SessionInfo, SessionList, SessionTarget,
    doc_tabs::{self, DocTabs},
    herdr_doc,
    herdr_doc_sync::{DocMailbox, DocWriter},
    receipt::{ReceiptPlan, Receipts},
    screen,
    signal::Signal,
    sort_sessions,
    status::StatusMailbox,
    store::{self, Saved, Tab, Workspace},
    vacate::{self, Removal},
};
use crate::{live::Live, shell::single_pane::Mailbox};
use sheprd_backend::{Size, Terminal as _};
use sheprd_core_client::wire::{Run, Terminal as ListedTerminal};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};

pub(super) mod active;
mod panes;
#[cfg(test)]
pub(super) mod pass_timing;
mod poll;
mod tab_commands;
mod vacating;
pub(super) use tab_commands::catalog_sessions;
use tab_commands::session_info;
use vacating::{Vacated, clear_notice, forget_space, notice, set_notice, vacate_space};

pub(super) use active::Active;
use panes::{Done, Panes};

/// How a worker runs; the application's is the default.
pub(super) struct WorkerPlan {
    pub(super) receipts: ReceiptPlan,
    /// The longest wait though nothing concerns the worker. Nothing relies
    /// on it: tests make it a minute.
    pub(super) idle: Duration,
}

impl Default for WorkerPlan {
    fn default() -> Self {
        Self {
            receipts: ReceiptPlan::default(),
            idle: Duration::from_secs(5),
        }
    }
}

/// What wakes the worker, and what it reads beside its panes.
#[derive(Default)]
pub(super) struct Hooks {
    /// Raised for every command, for the connection's bytes and its end, and
    /// for each mailbox the loop reads.
    pub(super) signal: Signal,
    /// The program each terminal runs, for the typing hint.
    pub(super) programs: StatusMailbox,
    pub(super) plan: WorkerPlan,
}

pub(super) fn run(
    backend: Backend,
    target: SessionTarget,
    generation: u64,
    outputs: (&Arc<Mutex<Live>>, &SessionList, &Mutex<Option<Removal>>),
    controls: (&AtomicBool, &AtomicU64, &Mailbox, &AtomicBool),
    (commands, doc_io): (Receiver<Queued>, Option<(DocMailbox, DocWriter)>),
    (root, hooks): (Option<PathBuf>, Hooks),
) -> crate::Result<()> {
    let SessionTarget {
        host,
        name,
        focus,
        expected_core_id,
        initial_doc_selection,
    } = target;
    let (inbox, session_list, removal) = outputs;
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let qa = crate::history_device::current();
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let qa_active = qa.is_some();
    #[cfg(not(any(test, all(target_os = "ios", not(target_abi = "sim")))))]
    let qa_active = false;
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    if let Some(qa) = &qa
        && (qa.manifest.host != host || qa.manifest.core_session != name)
    {
        return Err(crate::Error::HistoryConfig(
            "worker target does not match allocation",
        ));
    }
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let root = if qa_active { None } else { root };
    let (doc_mailbox, doc_writer) = doc_io.unzip();
    // The server has run at least this long when this connection is made.
    let connected_at = Instant::now();
    let (stop, input_epoch, column, writes_ready) = controls;
    let _disconnect = super::paste::Disconnect(backend.clone());
    let Hooks {
        signal,
        programs,
        plan,
    } = hooks;
    // Before the first read of a pane: what arrives from here on is heard.
    backend.listen(signal.clone());
    let receipts = Receipts::start(plan.receipts, &backend, inbox);
    let mut inputs = 0;
    let mut uploads = super::paste::Uploads::new(signal.clone());
    let storage = store::LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let _fixture_guard = active::run_guard(&qa);
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let (mut workspace, mut fixture_lease, resumed, resume_size) = if let Some(qa) = &qa {
        active::prepare_fixture(qa, &backend, &host, generation)?
    } else {
        (
            store::load_workspace(root.as_deref(), &host, &name)?,
            None,
            false,
            None,
        )
    };
    #[cfg(not(any(test, all(target_os = "ios", not(target_abi = "sim")))))]
    let mut workspace = store::load_workspace(root.as_deref(), &host, &name)?;
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let mut gate = active::make_gate(&workspace, &qa, resumed)?;
    if workspace.created == 0 {
        workspace.created = store::milliseconds(std::time::SystemTime::now());
    }
    let available = backend.list(false)?.terminals;
    if qa_active {
        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
        super::history_device::verify_fixture_list(&workspace, &available)?;
    } else if expected_core_id.is_some() {
        tab_commands::reconcile_live(&mut workspace, &available);
    } else {
        tab_commands::reconcile(&mut workspace, &available);
    }
    // #144 D2: the document decides what is drawn before anything attaches.
    let mut doc = DocTabs::default();
    let mut doc_seen = 0;
    let first = doc_mailbox
        .as_ref()
        .and_then(|mailbox| mailbox.first(&mut doc_seen, stop, &signal));
    #[cfg(test)]
    crate::core_mock::doc::startup_probe::pause(&host, "after-read");
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    if let Some(snapshot) = first {
        doc.take(snapshot, &mut workspace);
    }
    if !qa_active {
        super::start_selection::apply(
            initial_doc_selection,
            &name,
            focus.as_deref(),
            &mut doc,
            &mut workspace,
        )?;
    }
    #[cfg(test)]
    crate::core_mock::doc::startup_probe::pause(&host, "before-attach");
    if let Some(address) = &focus
        && !qa_active
    {
        doc.focus(address, &mut workspace);
    }
    if let Some(address) = focus
        && !qa_active
        && !tab_commands::focus_existing_or_create(&mut workspace, &address, &available)
    {
        return Err(crate::Error::Ssh(
            "Herdr 2 terminal no longer exists".into(),
        ));
    }
    let size = Size::new(80, 24)?;
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let size = {
        let mut initial = size;
        if let Some(saved) = resume_size {
            initial = saved;
        }
        initial
    };
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    writes_ready.store(true, Ordering::Release);
    if let Some(writer) = &doc_writer {
        writer.ready();
    }
    // Attaching first drops what finished while no client was attached.
    let mut active = Active::attach(&backend, &mut workspace, size, column.latest())?;
    if workspace.tabs.is_empty() && !doc.drawing_space() {
        workspace.tabs.push(spawn_tab(&backend)?);
        active = Active::attach(&backend, &mut workspace, size, column.latest())?;
    }
    let mut size = size;
    let mut epoch = 0;
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let mut qa_rows = None;
    let mut revision = 0;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    // #144 D5: the file as it was, before its tabs ever move into the document.
    if doc_mailbox.is_some() && workspace.migrated.is_none() {
        let _ = store::backup_once(root.as_deref(), &host)
            .inspect_err(|error| tracing::warn!(%error, "Herdr 2 layout backup"));
    }
    store::save_workspace(root.as_deref(), &host, &name, &doc.saved(&workspace))?;
    let mut sessions = catalog_sessions(root.as_deref(), &host, Observations::new())?;
    sessions.retain(|row| row.name != name);
    sessions.push(current_info(name.clone(), &workspace, &doc));
    sort_sessions(&mut sessions);
    drop(storage);
    let mut published_epoch = None;
    let stopper = vacate::stopper(&host);
    let mut watch = vacate::Watch::default();
    // The focused pane's program as last published.
    let mut program = None;
    #[cfg(test)]
    let mut publication_probe: Option<Box<super::publication_probe::AfterCompare>> = None;
    while !stop.load(Ordering::Acquire) {
        #[cfg(test)]
        pass_timing::pass_begins();
        // With every pane ended nothing reads a stream, yet a lost link is
        // still the session's end and must reach the view.
        if backend.is_lost() {
            return Err(sheprd_core_client::Error::Lost.into());
        }
        let mut changed = false;
        let mut persist = false;
        let mut command_error = None;
        // A new document read: the rows always change, the panes may. Only
        // a change of the drawn panes is a new epoch; input aimed at the
        // surface drawn now must not become stale for a change elsewhere.
        let mut rows_changed = false;
        if let Some(snapshot) = doc_mailbox
            .as_ref()
            .and_then(|mailbox| mailbox.since(&mut doc_seen))
        {
            let (before, view) = (doc_tabs::drawn(&workspace), workspace.doc_view.clone());
            let migrated = workspace.migrated;
            if doc.take(snapshot, &mut workspace) {
                if before != doc_tabs::drawn(&workspace) {
                    active = Active::attach(&backend, &mut workspace, size, column.latest())?;
                    epoch += 1;
                    changed = true;
                }
                persist = view != workspace.doc_view || migrated != workspace.migrated;
                refresh(&mut sessions, &name, &workspace, &doc);
                rows_changed = true;
                command_error = doc.notice();
            }
        }
        // #144 D5: the iPad's saved `default` tabs move in once.
        if doc.migration_due(&workspace) {
            let backup = || store::backup_once(root.as_deref(), &host);
            if let Err(error) = doc.migrate(doc_writer.as_ref(), &workspace, backup) {
                command_error = Some(error.to_string());
            }
        }
        for command in commands.try_iter().take(256) {
            if stop.load(Ordering::Acquire) {
                return Ok(());
            }
            if qa_active
                && !matches!(
                    &command.command,
                    Command::Input(..)
                        | Command::Wheel { .. }
                        | Command::Resize(_)
                        | Command::SelectTab(_)
                        | Command::Focus(_)
                )
            {
                return Err(crate::Error::HistoryObservation(
                    "unsupported action in history QA",
                ));
            }
            #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
            if let Some(gate) = &mut gate
                && !gate.progress.finished()
                && (matches!(&command.command, Command::Input(..) | Command::Wheel { .. })
                    || (gate.started() && matches!(&command.command, Command::Focus(_)))
                    || matches!(&command.command, Command::Resize(next) if gate.started() && *next != size))
            {
                if gate.cancel(&mut active)? {
                    continue;
                }
                return Err(crate::Error::HistoryObservation(
                    "input or geometry changed during gate",
                ));
            }
            let queued_epoch = command.input_epoch;
            // The user acts: a failed stop's notice has been seen.
            if !matches!(command.command, Command::Resize(_)) {
                clear_notice(session_list);
            }
            match command.command {
                Command::Input(destination, event) => {
                    // Counted whether it is written or refused below.
                    inputs += 1;
                    let Some(saved) = active_layout(&workspace) else {
                        continue;
                    };
                    if queued_epoch == input_epoch.load(Ordering::Acquire)
                        && !active.screens[saved.active].ended
                        && screen::destination(&active.screens, saved, generation, epoch).as_ref()
                            == Some(&destination)
                    {
                        #[cfg(test)]
                        if let Some(probe) = publication_probe.take() {
                            // Intentionally AFTER the successful comparison. This only
                            // observes the existing race; it adds no cancellation check.
                            probe.hold(&destination, &event, queued_epoch)?;
                        }
                        active.terminals[saved.active].input(&event)?;
                    }
                }
                Command::Wheel {
                    destination,
                    pane,
                    event,
                } => {
                    let Some(saved) = active_layout(&workspace) else {
                        continue;
                    };
                    if queued_epoch == input_epoch.load(Ordering::Acquire)
                        && screen::destination(&active.screens, saved, generation, epoch).as_ref()
                            == Some(&destination)
                        && let Some(index) = saved.ids.iter().position(|id| id.as_str() == pane)
                        && active
                            .screens
                            .get(index)
                            .is_some_and(|screen| !screen.ended)
                        && let Some(terminal) = active.terminals.get_mut(index)
                    {
                        terminal.input(&event)?;
                    }
                }
                #[cfg(test)]
                Command::PauseInput(gate) => gate.wait()?,
                #[cfg(test)]
                Command::ArmPublicationProbe(probe) => {
                    if publication_probe.replace(probe).is_some() {
                        return Err(crate::Error::CoreState);
                    }
                }
                #[cfg(test)]
                Command::FinishPublicationProbe(key, ack) => {
                    if publication_probe.is_some() {
                        return Err(crate::Error::CoreState);
                    }
                    // Fixture-only ordered RPC, followed by producer return. The
                    // receiver still requires transport Drop + full EOF transcript.
                    // A list reply alone is neither a writer fence nor a PTY drain.
                    backend.list(true)?;
                    ack.send(key).map_err(|_| crate::Error::CoreState)?;
                    return Ok(());
                }
                Command::PutImage {
                    destination,
                    ticket,
                    bytes,
                    reply,
                } => {
                    let Some(saved) = active_layout(&workspace) else {
                        super::paste::reject(ticket, reply, "Paste cancelled: tab closed");
                        continue;
                    };
                    if queued_epoch == input_epoch.load(Ordering::Acquire)
                        && !active.screens[saved.active].ended
                        && screen::destination(&active.screens, saved, generation, epoch).as_ref()
                            == Some(&destination)
                    {
                        uploads.start(
                            &backend,
                            destination,
                            saved.ids[saved.active].as_str().to_owned(),
                            bytes,
                            ticket,
                            reply,
                        );
                    } else {
                        super::paste::reject(ticket, reply, "Paste cancelled: target changed");
                    }
                }
                Command::Resize(next) => {
                    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
                    if let Some(qa) = &qa {
                        qa_rows = Some(next.rows());
                        qa.record(
                            serde_json::json!({"kind":"viewport-resize", "connection_id":generation,
                            "epoch":epoch, "view_columns":next.cols(), "live_rows":next.rows()}),
                        )?;
                    }
                    size = next;
                    changed = true;
                }
                // #144 D4: a terminal with the official labels, then the
                // intent; the tab is drawn once the document has it.
                Command::NewTab if doc.drawing_space() => {
                    if let Err(error) = doc.new_tab(&backend, doc_writer.as_ref(), &mut workspace) {
                        command_error = Some(error.to_string());
                    }
                }
                Command::NewDocSpace => {
                    if let Err(error) = doc.new_space(&backend, doc_writer.as_ref(), &mut workspace)
                    {
                        command_error = Some(error.to_string());
                    }
                }
                Command::RenameSpace { id, name } => {
                    let intent = herdr_doc::Intent::RenameSpace { id, name };
                    if let Err(error) = doc.rename(doc_writer.as_ref(), intent) {
                        command_error = Some(error.to_string());
                    }
                }
                Command::CloseDocSpace(id) => {
                    if let Err(error) = doc.close_space(&backend, doc_writer.as_ref(), &id) {
                        command_error = Some(error.to_string());
                    }
                }
                // Its terminals end here; the vacancy check below stops the
                // server once the last tab is gone (#249).
                Command::CloseNamedSpace { asked } => {
                    if let Err(error) = super::named_close::end_terminals(&backend, &name, &asked) {
                        command_error = Some(error.to_string());
                    }
                }
                Command::CloseListedSpace {
                    name: space,
                    expect,
                } => {
                    let outputs = (Arc::clone(session_list), Arc::clone(inbox));
                    let place = (root.clone(), host.clone());
                    let stop = Arc::clone(&stopper);
                    let spawned = super::named_close::spawn_close_listed(
                        outputs,
                        place,
                        (space, expect),
                        stop,
                    );
                    if let Err(error) = spawned {
                        command_error = Some(error.to_string());
                    }
                }
                Command::RenameTab { id, name } => {
                    let intent = herdr_doc::Intent::RenameTab { id, name };
                    if let Err(error) = doc.rename(doc_writer.as_ref(), intent) {
                        command_error = Some(error.to_string());
                    }
                }
                Command::NewTab => {
                    active = tab_commands::create(&backend, &mut workspace, size, column.latest())?;
                    persist = true;
                    changed = true;
                    epoch += 1;
                }
                Command::SelectTab(id) => {
                    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
                    let previous = workspace
                        .tabs
                        .get(workspace.active)
                        .map(|tab| tab.id.clone());
                    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
                    if let Some(gate) = &mut gate {
                        let from = previous
                            .as_deref()
                            .ok_or(crate::Error::HistoryObservation("current tab missing"))?;
                        if let Err(error) = gate.progress.transition(from, &id) {
                            if gate.cancel(&mut active)? {
                                continue;
                            }
                            return Err(error);
                        }
                    }
                    if let Some(next) = tab_commands::select(
                        &backend,
                        &mut workspace,
                        &mut doc,
                        &id,
                        size,
                        column.latest(),
                    )? {
                        active = next;
                        persist = true;
                        changed = true;
                        epoch += 1;
                        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
                        if let Some(qa) = &qa {
                            qa.record(
                                serde_json::json!({"kind":"tab-transition", "from":previous,
                                "to":id, "connection_id":generation, "epoch":epoch}),
                            )?;
                        }
                    } else if qa_active {
                        return Err(crate::Error::HistoryObservation(
                            "duplicate or unknown tab selection",
                        ));
                    }
                }
                Command::SelectDocSpace(space) => {
                    let before = doc_tabs::drawn(&workspace);
                    doc.select(space, &mut workspace);
                    if before != doc_tabs::drawn(&workspace) {
                        active = Active::attach(&backend, &mut workspace, size, column.latest())?;
                    }
                    persist = true;
                    changed = true;
                    epoch += 1;
                }
                Command::CloseTab(id) => {
                    let place = (id.as_str(), size, column.latest());
                    if panes::close_tab(
                        &backend,
                        &mut workspace,
                        &mut active,
                        place,
                        &mut command_error,
                    )? {
                        epoch += 1;
                        persist = true;
                    }
                }
                Command::FocusAddress(address) => {
                    if !tab_commands::focus_address(
                        &backend,
                        &mut workspace,
                        &mut doc,
                        &mut active,
                        &address,
                        size,
                        column.latest(),
                    )? {
                        continue;
                    }
                    persist = true;
                    changed = true;
                    epoch += 1;
                }
                Command::Split
                | Command::SplitInDirection(_)
                | Command::ToggleZoom
                | Command::Orientation
                | Command::ResizePane(_)
                | Command::MoveDivider { .. }
                | Command::ClosePane(_) => {
                    let panes = Panes {
                        backend: &backend,
                        doc: &doc,
                        writer: doc_writer.as_ref(),
                        size,
                        column: column.latest(),
                        place: (&host, &name),
                    };
                    let done = match command.command {
                        Command::SplitInDirection(vertical) => {
                            panes.split(&mut workspace, &mut active, Some(vertical))?
                        }
                        Command::Split => panes.split(&mut workspace, &mut active, None)?,
                        Command::ToggleZoom => panes.zoom(&mut workspace),
                        Command::Orientation => panes.turn(&mut workspace)?,
                        Command::ResizePane(direction) => panes.resize(&mut workspace, direction),
                        Command::MoveDivider { path, index, at } => {
                            panes.drag(&mut workspace, (&path, index, at))
                        }
                        Command::ClosePane(address) => {
                            match panes.close(&mut workspace, &mut active, &address)? {
                                Some(done) => done,
                                // The last pane: Close Tab.
                                None => {
                                    let Some(tab) = workspace.tabs.get(workspace.active) else {
                                        continue;
                                    };
                                    let place = (tab.id.clone(), size, column.latest());
                                    let closed = panes::close_tab(
                                        &backend,
                                        &mut workspace,
                                        &mut active,
                                        (&place.0, place.1, place.2),
                                        &mut command_error,
                                    )?;
                                    if closed { Done::Changed } else { Done::Nothing }
                                }
                            }
                        }
                        _ => Done::Nothing,
                    };
                    match done {
                        Done::Nothing => {}
                        Done::Changed => {
                            persist = true;
                            epoch += 1;
                            changed = true;
                        }
                        Done::Refused(error) => command_error = Some(error),
                        // A split whose intent failed still drew its pane.
                        Done::Partly(error) => {
                            persist = true;
                            epoch += 1;
                            changed = true;
                            command_error = Some(error);
                        }
                    }
                }
                Command::Focus(index) if index < active.terminals.len() => {
                    let saved = active_layout_mut(&mut workspace).ok_or(crate::Error::CoreState)?;
                    active.focus(saved, index)?;
                    persist = true;
                    epoch += 1;
                    changed = true;
                }
                _ => {}
            }
        }
        if let Some(saved) = active_layout(&workspace)
            && let Some(id) = saved.ids.get(saved.active)
        {
            receipts.sent(inputs, id.as_str());
        }
        let saving = (root.as_deref(), host.as_str(), name.as_str());
        if persist {
            if !save(stop, saving, (&workspace, &doc), &mut sessions)? {
                return Ok(());
            }
            changed = true;
        }
        // Whether the history gate read the panes, at its own pace.
        #[cfg_attr(all(not(test), target_abi = "sim"), allow(unused_mut))]
        let mut gated = false;
        if let Some(saved) = active_layout(&workspace) {
            if changed {
                active.resize(saved, size, column.latest())?;
            }
            #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
            if let (Some(qa), Some(gate)) = (&qa, &mut gate)
                && !gate.progress.finished()
            {
                #[cfg(test)]
                let timing = pass_timing::gate_begins(active.census_index());
                changed |= gate.poll(&mut active, qa, generation, epoch, qa_rows)?;
                #[cfg(test)]
                pass_timing::gate_ends(timing);
                gated = true;
            }
            if !gated {
                changed |= poll::drain(&mut active, &mut epoch)?;
            }
        }
        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
        if let Some(qa) = &qa
            && let Some(tab) = workspace.tabs.get(workspace.active)
        {
            let post_gate = gate.as_ref().is_some_and(|gate| gate.progress.finished());
            active.observe_history(qa, &tab.id, generation, epoch, qa_rows, post_gate)?;
        }
        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
        if let (Some(qa), Some(gate)) = (&qa, &gate)
            && gate.progress.finished()
            && (resumed || qa.manifest.case == "primary")
            && let Some(lease) = fixture_lease.take()
        {
            if resumed {
                drop(lease);
                return Ok(());
            } else {
                active::retain_fixture(qa, &backend, &host, &workspace, lease, generation, size)?;
            }
        }
        // A pane whose program ended closes at once; the session goes on.
        if let Some(saved) = active_layout_mut(&mut workspace)
            && active.close_ended(saved)?
        {
            active.resize(saved, size, column.latest())?;
            epoch += 1;
            changed = true;
            if !save(stop, saving, (&workspace, &doc), &mut sessions)? {
                return Ok(());
            }
        }
        // The last tab of a named space is gone, closed or its program
        // ended: the space goes with it unless a terminal still runs there.
        let gone = workspace.tabs.is_empty()
            || (workspace.tabs.len() == 1
                && !active.screens.is_empty()
                && active.screens.iter().all(|screen| screen.ended));
        if !qa_active && !vacate::protected(&name) && watch.due(gone, Instant::now()) {
            match vacate_space(&backend, &stopper, &name, connected_at)? {
                Vacated::Busy => watch.busy(Instant::now()),
                Vacated::Failed(message) => {
                    // Kept over every screen until the user acts.
                    set_notice(session_list, &message);
                    command_error = Some(message);
                }
                Vacated::Removed => {
                    forget_space(
                        (root.as_deref(), &host, &name),
                        (inbox, session_list, removal),
                        &mut sessions,
                        epoch + 1,
                    );
                    return Ok(());
                }
            }
        }
        if let Some(saved) = active_layout(&workspace) {
            let destination = (!active.screens[saved.active].ended)
                .then(|| screen::destination(&active.screens, saved, generation, epoch))
                .flatten();
            uploads.drain(
                destination.as_ref(),
                saved.ids[saved.active].as_str(),
                &mut active.terminals[saved.active],
                stop.load(Ordering::Acquire),
            );
        }
        let runs = active_layout(&workspace)
            .and_then(|saved| programs.program(saved.ids.get(saved.active)?.as_str()));
        if runs != program {
            program = runs;
            changed = true;
        }
        if changed {
            revision += 1;
            let mut live = active_layout(&workspace).map_or_else(
                || {
                    let mut live = Live::default();
                    live.connected = true;
                    live.dirty = true;
                    live.status = "Herdr 2 · No tabs".into();
                    live.input_epoch = epoch;
                    live
                },
                |saved| {
                    let mut live = screen::publish(
                        &active.screens,
                        saved,
                        size,
                        generation,
                        revision,
                        epoch,
                        column.latest(),
                    );
                    live.typing.program.clone_from(&program);
                    live
                },
            );
            if let Some(error) = command_error {
                live.status = error;
            }
            if let Some(notice) = notice(session_list) {
                live.status = notice;
            }
            if let Ok(mut inbox) = inbox.lock() {
                if published_epoch != Some(epoch) {
                    publish_sessions(session_list, epoch, &sessions);
                    published_epoch = Some(epoch);
                }
                live.received = receipts.received();
                *inbox = live;
            }
            crate::wake::raise();
        } else if let Some(error) = command_error
            && let Ok(mut inbox) = inbox.lock()
        {
            inbox.status = error;
            inbox.dirty = true;
            drop(inbox);
            crate::wake::raise();
        }
        // New rows for the epoch already published (see `rows_changed`).
        if rows_changed
            && published_epoch == Some(epoch)
            && let Ok(mut inbox) = inbox.lock()
        {
            publish_sessions(session_list, epoch, &sessions);
            inbox.dirty = true;
            drop(inbox);
            crate::wake::raise();
        }
        // Everything the next pass reads raises the signal; what a terminal
        // or the vacancy does by the clock alone names its time.
        if !gated {
            let now = Instant::now();
            let idle = if qa_active { poll::QA_PACE } else { plan.idle };
            let clocks = active.deadline().into_iter().chain(watch.retry());
            signal.wait_until(clocks.fold(now + idle, Instant::min));
        }
    }
    Ok(())
}

/// Saves the layout and refreshes the session's catalog row. False when the
/// connection was retired meanwhile: nothing may be saved for it then.
fn save(
    stop: &AtomicBool,
    (root, host, name): (Option<&Path>, &str, &str),
    (workspace, doc): (&Workspace, &DocTabs),
    sessions: &mut [SessionInfo],
) -> crate::Result<bool> {
    let _storage = store::LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if stop.load(Ordering::Acquire) {
        return Ok(false);
    }
    store::save_workspace(root, host, name, &doc.saved(workspace))?;
    refresh(sessions, name, workspace, doc);
    Ok(true)
}

/// The session's own catalog row, with the document's spaces (#144 D2).
fn current_info(name: String, workspace: &Workspace, doc: &DocTabs) -> SessionInfo {
    let mut info = session_info(name, workspace, true, Vec::new());
    doc.fill(&mut info, workspace);
    info
}

fn refresh(sessions: &mut [SessionInfo], name: &str, workspace: &Workspace, doc: &DocTabs) {
    if let Some(entry) = sessions.iter_mut().find(|session| session.name == name) {
        *entry = current_info(name.to_owned(), workspace, doc);
    }
}

fn active_layout(workspace: &Workspace) -> Option<&Saved> {
    workspace.tabs.get(workspace.active).map(|tab| &tab.layout)
}

fn active_layout_mut(workspace: &mut Workspace) -> Option<&mut Saved> {
    workspace
        .tabs
        .get_mut(workspace.active)
        .map(|tab| &mut tab.layout)
}

fn spawn_tab(backend: &Backend) -> crate::Result<Tab> {
    let terminal = backend.run(&Run {
        keep: true,
        ..Run::default()
    })?;
    new_tab(&terminal)
}

fn new_tab(info: &ListedTerminal) -> crate::Result<Tab> {
    let id = sheprd_backend::TerminalId::new(info.address.clone())?;
    Ok(Tab {
        id: info.address.clone(),
        label: label(info),
        layout: Saved {
            ids: vec![id],
            ..Saved::default()
        },
    })
}

fn label(info: &ListedTerminal) -> String {
    let program = info.argv.first().and_then(|arg| arg.rsplit('/').next());
    [info.name.as_deref(), info.title.as_deref(), program]
        .into_iter()
        .flatten()
        .map(crate::shell::herdr2_frame::session::one_line)
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| "Shell".to_owned())
}

fn publish_sessions(list: &SessionList, epoch: u64, sessions: &[SessionInfo]) {
    list.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .publish(epoch, sessions.to_vec());
}
