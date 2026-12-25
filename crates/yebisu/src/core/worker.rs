use super::{
    Command, Observations, Queued, SessionInfo, SessionList, SessionTarget,
    doc_tabs::{self, DocTabs},
    herdr_doc,
    herdr_doc_sync::{DocMailbox, DocWriter},
    screen, sort_sessions,
    store::{self, Saved, Tab, Workspace},
    vacate::{self, Removal},
};
use crate::{
    input_target::{Refusals, Target},
    live::Live,
    shell::single_pane::Mailbox,
    terminal::InputTarget,
};
use sheprd_backend::Size;
use sheprd_core_client::{
    CoreBackend,
    wire::{Run, Terminal as ListedTerminal},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};

pub(super) mod active;
mod answers;
mod panes;
#[cfg(test)]
pub(super) mod pass_timing;
mod poll;
mod tab_commands;
pub(super) mod typed;
mod vacated;
pub(super) use tab_commands::catalog_sessions;
use tab_commands::session_info;

pub(super) use active::Active;
use answers::{Answers, Shows};
use panes::{Done, Panes};
use typed::Typed;
use vacated::{Vacated, forget_space, vacate_space};

pub(super) fn run(
    backend: CoreBackend,
    target: SessionTarget,
    generation: u64,
    outputs: (&Arc<Mutex<Live>>, &SessionList, &Mutex<Option<Removal>>),
    controls: (&AtomicBool, &Arc<Refusals>, &Mailbox, &AtomicBool),
    (commands, doc_io): (Receiver<Queued>, Option<(DocMailbox, DocWriter)>),
    root: Option<PathBuf>,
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
    let (stop, refused, column, writes_ready) = controls;
    let _disconnect = super::paste::Disconnect(backend.clone());
    // Dropped before the connection: what it still has is counted then.
    let mut typed = Typed::new(generation, commands, refused);
    let mut answers = Answers::default();
    let mut uploads = super::paste::Uploads::default();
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
    let available = backend.core().list(false)?.terminals;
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
        .and_then(|mailbox| mailbox.first(&mut doc_seen, stop));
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
    let mut pass = 0_usize;
    let stopper = vacate::stopper(&host);
    let mut watch = vacate::Watch::default();
    'session: while !stop.load(Ordering::Acquire) {
        #[cfg(test)]
        pass_timing::pass_begins();
        // With every pane ended nothing reads a stream, yet a lost link is
        // still the session's end and must reach the view.
        if backend.core().is_lost() {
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
                    typed.before_switch();
                    let next = Active::attach(&backend, &mut workspace, size, column.latest())?;
                    let ids = before.map(|(_, ids)| ids).unwrap_or_default();
                    typed.switch((&mut active, &ids), next, active_layout(&workspace))?;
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
        for _ in 0..256 {
            if stop.load(Ordering::Acquire) {
                break 'session;
            }
            let Some(command) = typed.next() else {
                break;
            };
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
            let serial = command.serial;
            answers.take(serial, &workspace);
            // The user acts: a failed stop's notice has been seen.
            if !matches!(command.command, Command::Resize(_)) {
                clear_notice(session_list);
            }
            match command.command {
                Command::Input(target, event) => {
                    let drawn = (&mut active, active_layout(&workspace));
                    if !typed.input(drawn, (target, event), serial)? {
                        break;
                    }
                }
                Command::Wheel {
                    destination,
                    pane,
                    event,
                } => {
                    let target = Target {
                        target: InputTarget::Pane(pane),
                        ..destination
                    };
                    let drawn = (&mut active, active_layout(&workspace));
                    if !typed.input(drawn, (target, event), serial)? {
                        break;
                    }
                }
                #[cfg(test)]
                Command::PauseInput(gate) => gate.wait()?,
                Command::PutImage {
                    destination,
                    ticket,
                    bytes,
                    reply,
                } => {
                    let drawn = (&mut active, active_layout(&workspace));
                    match &destination.target {
                        InputTarget::Pane(id) if typed.terminal(drawn, &destination).is_some() => {
                            let address = id.clone();
                            uploads.start(&backend, destination, address, bytes, ticket, reply);
                        }
                        _ => super::paste::reject(ticket, reply, "Paste cancelled: target changed"),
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
                    match doc.new_tab(&backend, doc_writer.as_ref(), &mut workspace) {
                        Ok(tab) => answers.wait(serial, Shows::Tab(tab)),
                        Err(error) => {
                            answers.refuse(serial);
                            command_error = Some(error.to_string());
                        }
                    }
                }
                Command::NewDocSpace => {
                    match doc.new_space(&backend, doc_writer.as_ref(), &mut workspace) {
                        Ok(tab) => answers.wait(serial, Shows::Tab(tab)),
                        Err(error) => {
                            answers.refuse(serial);
                            command_error = Some(error.to_string());
                        }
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
                        answers.refuse(serial);
                        command_error = Some(error.to_string());
                    } else {
                        // Answered now unless it is the space drawn.
                        answers.wait(serial, Shows::NotSpace(id));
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
                    typed.before_switch();
                    let ids = drawn_ids(&workspace);
                    let next =
                        tab_commands::create(&backend, &mut workspace, size, column.latest())?;
                    typed.switch((&mut active, &ids), next, active_layout(&workspace))?;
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
                    match workspace.tabs.iter().position(|tab| tab.id == id) {
                        None => answers.refuse(serial),
                        Some(index) if index != workspace.active => typed.before_switch(),
                        Some(_) => {}
                    }
                    let ids = drawn_ids(&workspace);
                    if let Some(next) = tab_commands::select(
                        &backend,
                        &mut workspace,
                        &mut doc,
                        &id,
                        size,
                        column.latest(),
                    )? {
                        typed.switch((&mut active, &ids), next, active_layout(&workspace))?;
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
                        typed.before_switch();
                        let next = Active::attach(&backend, &mut workspace, size, column.latest())?;
                        let ids = before.map(|(_, ids)| ids).unwrap_or_default();
                        typed.switch((&mut active, &ids), next, active_layout(&workspace))?;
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
                    } else {
                        answers.refuse(serial);
                    }
                }
                Command::FocusAddress(address) => {
                    if !tab_commands::focus_address(
                        &backend,
                        (&mut workspace, &mut doc),
                        (&mut active, &mut typed),
                        &address,
                        (size, column.latest()),
                    )? {
                        answers.refuse(serial);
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
                    if matches!(done, Done::Nothing | Done::Refused(_)) {
                        answers.refuse(serial);
                    }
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
                // `Focus` of a pane the tab does not have.
                _ => answers.refuse(serial),
            }
        }
        let saving = (root.as_deref(), host.as_str(), name.as_str());
        if persist {
            if !save(stop, saving, (&workspace, &doc), &mut sessions)? {
                break;
            }
            changed = true;
        }
        if let Some(saved) = active_layout(&workspace) {
            if changed {
                active.resize(saved, size, column.latest())?;
            }
            #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
            let qa_drained = if let (Some(qa), Some(gate)) = (&qa, &mut gate)
                && !gate.progress.finished()
            {
                #[cfg(test)]
                let timing = pass_timing::gate_begins(active.census_index());
                changed |= gate.poll(&mut active, qa, generation, epoch, qa_rows)?;
                #[cfg(test)]
                pass_timing::gate_ends(timing);
                true
            } else {
                false
            };
            #[cfg(not(any(test, all(target_os = "ios", not(target_abi = "sim")))))]
            let qa_drained = false;
            if !qa_drained {
                changed |= poll::drain(&mut active, &mut pass, &mut epoch)?;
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
                break;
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
        uploads.drain(
            &mut typed,
            (&mut active, active_layout(&workspace)),
            stop.load(Ordering::Acquire),
        );
        // The tab left last is let go in time; what is attached is published.
        changed |= typed.release(Instant::now(), |id| uploads.wants(id))?;
        let news = answers.news(&workspace);
        if active.screens.iter().all(|screen| screen.ended) {
            std::thread::sleep(Duration::from_millis(16));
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
                    screen::publish(
                        &active.screens,
                        saved,
                        size,
                        generation,
                        revision,
                        epoch,
                        column.latest(),
                    )
                },
            );
            live.core = typed.live(&active, active_layout(&workspace), answers.of(&workspace));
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
                *inbox = live;
            }
        } else if (command_error.is_some() || news.is_some())
            && let Ok(mut inbox) = inbox.lock()
        {
            if let Some(error) = command_error {
                inbox.status = error;
            }
            if let Some(news) = news {
                inbox.core.answered = news.answered;
                inbox.core.led = news.led;
            }
            inbox.dirty = true;
        }
        // New rows for the epoch already published (see `rows_changed`).
        if rows_changed
            && published_epoch == Some(epoch)
            && let Ok(mut inbox) = inbox.lock()
        {
            publish_sessions(session_list, epoch, &sessions);
            inbox.dirty = true;
        }
    }
    typed.last(&backend, (&mut active, active_layout(&workspace)));
    Ok(())
}

fn notice(lists: &SessionList) -> Option<String> {
    lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .notice
        .clone()
}

fn set_notice(lists: &SessionList, message: &str) {
    lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .notice = Some(message.to_owned());
}

fn clear_notice(lists: &SessionList) {
    lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .notice = None;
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

/// The panes of the drawn tab, as `Active` holds their terminals.
fn drawn_ids(workspace: &Workspace) -> Vec<String> {
    doc_tabs::drawn(workspace).map_or_else(Vec::new, |(_, ids)| ids)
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

fn spawn_tab(backend: &CoreBackend) -> crate::Result<Tab> {
    let terminal = backend.core().run(&Run {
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
