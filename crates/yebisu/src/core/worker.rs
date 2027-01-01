use super::{
    Command, Observations, Queued, SessionList, SessionTarget,
    doc_tabs::{self, DocTabs},
    find,
    herdr_doc_sync::{DocMailbox, DocWriter},
    keep::{self, Keep},
    screen,
    shift_return::for_agent,
    sort_sessions,
    start::Start,
    status::StatusMailbox,
    store::{self, Saved, Workspace},
    vacate::{self, Removal},
};
use crate::{live::Live, shell::single_pane::Mailbox};
use sheprd_backend::Size;
use sheprd_core_client::{CoreBackend, wire::Terminal as ListedTerminal};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};

pub(super) mod active;
mod aim;
mod failure;
mod focus;
mod moves;
mod panes;
#[cfg(test)]
pub(super) mod pass_timing;
mod poll;
mod removal;
mod rows;
mod tab_commands;
mod tab_names;
mod view;
mod viewer;
pub(super) use tab_commands::catalog_sessions;
pub(super) use tab_names::label;
use tab_names::{new_tab, spawn_tab};

pub(super) use active::Active;
pub(crate) use aim::aimed;
use panes::{Done, Panes};
pub(crate) use panes::{ONE_SHOWN, PROTECTED};
use removal::{Vacated, clear_notice, forget_space, notice, set_notice, vacate_space};
use rows::{current_info, publish_sessions, refresh, save};
use view::Look;

/// Why a terminal is not opened: it ended.
const TERMINAL_GONE: &str = "Herdr 2 terminal no longer exists";

/// Said until the person acts, when a terminal attached again shows the text
/// of before without its pictures: the host does not keep them.
const PICTURES_MISSING: &str = "Pictures printed earlier are not shown again";

pub(super) fn run(
    backend: CoreBackend,
    target: SessionTarget,
    generation: u64,
    outputs: (&Arc<Mutex<Live>>, &SessionList, &Mutex<Option<Removal>>),
    controls: (&AtomicBool, &AtomicU64, &Mailbox, &AtomicBool, &AtomicBool),
    (commands, doc_io, statuses): (
        Receiver<Queued>,
        Option<(DocMailbox, DocWriter)>,
        Option<StatusMailbox>,
    ),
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
    let previews = super::preview::mailbox(session_list);
    let listing = keep::statuses(session_list);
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
    let statuses = statuses.filter(|_| !qa_active);
    // The server has run at least this long when this connection is made.
    let connected_at = Instant::now();
    let (stop, input_epoch, column, writes_ready, shown) = controls;
    let _disconnect = super::paste::Disconnect(backend.clone());
    let mut uploads = super::paste::Uploads::default();
    let copies = super::clipboard::of(&backend);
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
            store::open_workspace(root.as_deref(), &host, &name)?,
            None,
            false,
            None,
        )
    };
    #[cfg(not(any(test, all(target_os = "ios", not(target_abi = "sim")))))]
    let mut workspace = store::open_workspace(root.as_deref(), &host, &name)?;
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let mut gate = active::make_gate(&workspace, &qa, resumed)?;
    if workspace.created == 0 {
        workspace.created = store::milliseconds(std::time::SystemTime::now());
    }
    let available = backend.core().list(false)?.terminals;
    if qa_active {
        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
        super::history_device::verify_fixture_list(&workspace, &available)?;
    } else {
        tab_commands::reconcile(&mut workspace, &available);
    }
    // #144 D2: the document decides what is drawn before anything attaches.
    let mut doc = DocTabs::default();
    (doc.host, doc.session) = (host.clone(), name.clone());
    super::closed::serve((&host, &name), &backend.core().hello().core.id);
    let mut doc_seen = 0;
    let first = doc_mailbox
        .as_ref()
        .and_then(|mailbox| mailbox.first(&mut doc_seen, stop));
    #[cfg(test)]
    crate::core_mock::doc::startup_probe::pause(&host, "after-read");
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    // A terminal in no space may be parked there: only where no document
    // says so does each live one get a tab of its own.
    if !qa_active && expected_core_id.is_some() && !first.as_ref().is_some_and(|f| f.has_spaces()) {
        let unread = doc_mailbox.is_some() && !first.as_ref().is_some_and(|f| f.answered());
        tab_commands::reconcile_first(&mut workspace, &mut doc, &available, unread);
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
    if let Some(address) = focus
        && !qa_active
    {
        let doc = (&mut doc, doc_writer.as_ref());
        tab_commands::focus_first(&mut workspace, doc, &address, &available)?;
    }
    let size = screen::wide(view::first_size(&workspace, Size::new(80, 24)?, column))?;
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
    workspace.keep = Keep::new(&host, &available);
    workspace.pictures = column.pictures.clone();
    let mut view = view::View::new(column);
    if column.first_size().is_some() || !view.drives() {
        // The view knows its size: a first attach at the old one would reflow
        // the terminal twice (herdr-app #1276).
        workspace.keep.attached();
    }
    let mut active = view.open(&backend, &mut workspace, size, column.latest())?;
    workspace.keep.attached();
    // A host that cannot start a shell keeps the connection, with no tab.
    let mut unstarted = false;
    if workspace.tabs.is_empty() && !doc.drawing_space() {
        let place = (size, column.latest());
        match view.first_tab(&backend, &mut workspace, &mut doc, place)? {
            Ok(opened) => active = opened,
            Err(said) => {
                set_notice(session_list, &said);
                unstarted = true;
            }
        }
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
    let mut finder = find::Finder::default();
    let mut aim = aim::Aim::default();
    #[cfg(test)]
    let mut publication_probe: Option<Box<super::publication_probe::AfterCompare>> = None;
    while !stop.load(Ordering::Acquire) {
        #[cfg(test)]
        pass_timing::pass_begins();
        // With every pane ended nothing reads a stream, yet a lost link is
        // still the session's end and must reach the view.
        if backend.core().is_lost() {
            return Err(sheprd_core_client::Error::Lost.into());
        }
        // A space at rest prints nothing that would publish its rows.
        let mut changed = pass == 0 && unstarted || revision == 0 && active.terminals.is_empty();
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
            let (before, doc_view) = (doc_tabs::drawn(&workspace), workspace.doc_view.clone());
            let arranged = doc_tabs::arranged(&workspace);
            let migrated = workspace.migrated;
            if doc.take(snapshot, &mut workspace) {
                if before != doc_tabs::drawn(&workspace) {
                    active = view.open(&backend, &mut workspace, size, column.latest())?;
                    epoch += 1;
                    changed = true;
                }
                // The same panes in another tree (a divider moved in the
                // desktop app): `changed` sends each its new size.
                changed |= arranged != doc_tabs::arranged(&workspace);
                persist = doc_view != workspace.doc_view || migrated != workspace.migrated;
                if let Some(mailbox) = doc_mailbox.as_ref().filter(|_| doc.outdated()) {
                    mailbox.again();
                }
                refresh(&mut sessions, &name, &workspace, &doc);
                rows_changed = true;
                command_error = doc.notice(&listing);
            }
        }
        // A tab without a name follows the program running in it.
        if !qa_active && doc.label(&listing, &mut workspace) {
            refresh(&mut sessions, &name, &workspace, &doc);
            rows_changed = true;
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
            let command = focus::resolved(command, &workspace);
            if qa_active
                && !matches!(
                    &command.command,
                    Command::Input(..)
                        | Command::Wheel { .. }
                        | Command::Resize(_)
                        | Command::Returned
                        | Command::Refit(_)
                        | Command::Show
                        | Command::SelectTab(_)
                        | Command::Focus(_)
                        | Command::FocusAddress(_)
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
                    || (gate.started()
                        && matches!(
                            &command.command,
                            Command::Focus(_) | Command::FocusAddress(_)
                        ))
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
            let command = match aim.take(command.command, focused(&workspace)) {
                Ok(command) => command,
                Err(changed) => {
                    command_error = Some(changed.into());
                    continue;
                }
            };
            let command = match command {
                Command::NewTab => Command::Open(Start::default()),
                Command::RunTab(program) => Command::Open(program.into()),
                command => command,
            };
            // The user acts: a failed stop's notice has been seen.
            if !matches!(
                command,
                Command::Resize(_) | Command::Returned | Command::Refit(_) | Command::Show
            ) {
                clear_notice(session_list);
            }
            match view.sees(
                &command,
                &backend,
                (&mut workspace, &mut active),
                (&mut size, column),
            )? {
                Look::Same => {}
                Look::First => {
                    epoch += 1;
                    changed = true;
                }
                Look::Again => {
                    let room = (size, column.latest());
                    changed |= keep::returned(&backend, &mut workspace, &mut active, room)?;
                }
            }
            match command {
                Command::Input(destination, event) => {
                    let Some(saved) = active_layout(&workspace) else {
                        continue;
                    };
                    let current = screen::publish(
                        &active.screens,
                        saved,
                        size,
                        generation,
                        revision,
                        epoch,
                        column.latest(),
                    );
                    if queued_epoch == input_epoch.load(Ordering::Acquire)
                        && !active.screens[saved.active].ended
                        && crate::terminal_input::destination(&current, generation).as_ref()
                            == Some(&destination)
                    {
                        #[cfg(test)]
                        if let Some(probe) = publication_probe.take() {
                            // Intentionally AFTER the successful comparison. This only
                            // observes the existing race; it adds no cancellation check.
                            probe.hold(&destination, &event, queued_epoch)?;
                        }
                        let index = saved.active;
                        let agent = saved.ids.get(index);
                        let agent = agent.is_some_and(|id| listing.runs_agent(id.as_str()));
                        let event = if agent { for_agent(event) } else { event };
                        let room = (size, column.latest());
                        let target = (index, &event);
                        changed |=
                            keep::input(&backend, &mut workspace, &mut active, target, room)?;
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
                    let current = screen::publish(
                        &active.screens,
                        saved,
                        size,
                        generation,
                        revision,
                        epoch,
                        column.latest(),
                    );
                    if queued_epoch == input_epoch.load(Ordering::Acquire)
                        && crate::terminal_input::destination(&current, generation).as_ref()
                            == Some(&destination)
                        && let Some(index) = saved.ids.iter().position(|id| id.as_str() == pane)
                        && active
                            .screens
                            .get(index)
                            .is_some_and(|screen| !screen.ended)
                    {
                        let room = (size, column.latest());
                        let target = (index, &event);
                        changed |=
                            keep::input(&backend, &mut workspace, &mut active, target, room)?;
                    }
                }
                Command::SendEscape { address, reply } => {
                    active.escape(&backend, active_layout(&workspace), address, reply);
                }
                Command::Find(ask) => finder.ask(&backend, ask),
                Command::FindAll(ask) => super::find_all::start(&backend, ask),
                Command::ReadAll(ask) => super::read_all::start(&backend, ask),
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
                    backend.core().list(true)?;
                    ack.send(key).map_err(|_| crate::Error::CoreState)?;
                    return Ok(());
                }
                Command::PutImage {
                    destination,
                    ticket,
                    upload,
                    reply,
                } => {
                    let Some(saved) = active_layout(&workspace) else {
                        super::paste::reject(ticket, reply, "Paste cancelled: tab closed");
                        continue;
                    };
                    let current = screen::publish(
                        &active.screens,
                        saved,
                        size,
                        generation,
                        revision,
                        epoch,
                        column.latest(),
                    );
                    if queued_epoch == input_epoch.load(Ordering::Acquire)
                        && !active.screens[saved.active].ended
                        && crate::terminal_input::destination(&current, generation).as_ref()
                            == Some(&destination)
                    {
                        let address = saved.ids[saved.active].as_str().to_owned();
                        // Its path is typed there: that takes the size too.
                        let room = (size, column.latest());
                        changed |= keep::take(&backend, &mut workspace, &mut active, room)?;
                        uploads.start(&backend, destination, address, upload, ticket, reply);
                    } else {
                        super::paste::reject(ticket, reply, "Paste cancelled: target changed");
                    }
                }
                Command::TakeSize => {
                    let room = (size, column.latest());
                    changed |= keep::take(&backend, &mut workspace, &mut active, room)?;
                }
                // Not behind another host: the look that shows it is one.
                Command::Returned if view.drives() => {
                    let room = (size, column.latest());
                    changed |= keep::returned(&backend, &mut workspace, &mut active, room)?;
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
                    size = screen::wide(next)?;
                    changed = true;
                }
                // #144 D4: a terminal with the official labels, then the
                // intent; the tab is drawn once the document has it.
                Command::Open(start)
                    if start.space.is_some()
                        || (doc.drawing_space() && !doc.drawing_unplaced(&workspace)) =>
                {
                    let writer = doc_writer.as_ref();
                    if let Err(error) = doc.new_tab(&backend, writer, &mut workspace, &start) {
                        command_error = Some(error.to_string());
                    }
                }
                Command::NewDocSpace(_)
                | Command::NewDocSpaceIn(..)
                | Command::RenameSpace { .. }
                | Command::CloseDocSpace(_)
                | Command::RenameTab { .. } => {
                    let doc = (&mut doc, doc_writer.as_ref());
                    let done =
                        tab_commands::in_document(command, &backend, doc, &listing, &mut workspace);
                    if let Err(error) = done {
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
                Command::Open(start) => {
                    let place = (size, column.latest());
                    match tab_commands::create(&backend, &mut workspace, &mut doc, place, &start)? {
                        Ok(next) => {
                            active = next;
                            persist = true;
                            changed = true;
                            epoch += 1;
                        }
                        // Over every screen until the user acts: a busy pane
                        // would otherwise paint it away at once.
                        Err(said) => {
                            set_notice(session_list, &said);
                            command_error = Some(said);
                        }
                    }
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
                Command::CloseTab(_) | Command::CloseTabHiding { .. } => {
                    let (id, asked) = match command {
                        Command::CloseTab(id) => (id, Vec::new()),
                        Command::CloseTabHiding { id, hidden } => (id, hidden),
                        _ => continue,
                    };
                    let place = ((id.as_str(), asked.as_slice()), size, column.latest());
                    if panes::close_tab(
                        &backend,
                        &mut workspace,
                        &mut doc,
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
                        (&mut doc, doc_writer.as_ref()),
                        &mut active,
                        &address,
                        size,
                        column.latest(),
                    )? {
                        command_error = Some(TERMINAL_GONE.into());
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
                | Command::Move { .. }
                | Command::MoveTab(..)
                | Command::Reopen
                | Command::ClosePane(_)
                | Command::CloseTerminal(_) => {
                    let panes = Panes {
                        backend: &backend,
                        doc: &mut doc,
                        writer: doc_writer.as_ref(),
                        size,
                        column: column.latest(),
                        place: (&host, &name),
                    };
                    let done = panes.carry_out(
                        command,
                        &mut workspace,
                        &mut active,
                        &mut command_error,
                    )?;
                    match done {
                        Done::Nothing => {}
                        Done::Changed => {
                            persist = true;
                            epoch += 1;
                            changed = true;
                        }
                        Done::Refused(error) => {
                            set_notice(session_list, &error);
                            command_error = Some(error);
                        }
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
        let room = (size, column.latest());
        let ended = !qa_active && view.pass(&backend, &mut workspace, &mut active, size, room.1)?;
        persist |= ended;
        epoch += u64::from(ended);
        // Not while a paste waits for its files: it is typed at this size.
        if !qa_active
            && !uploads.waiting()
            && view.attached()
            && keep::follow(
                &backend,
                &mut workspace,
                &mut active,
                (&listing, view.drives()),
                room,
            )?
        {
            changed = true;
        }
        aim.settle(focused(&workspace));
        if let Some(unread) = doc.unread_variables() {
            // Over every screen until the user acts: the new tab draws next.
            set_notice(session_list, &unread);
            changed = true;
        }
        let saving = (root.as_deref(), host.as_str(), name.as_str());
        if persist {
            if !save(stop, saving, (&workspace, &doc), &mut sessions)? {
                return Ok(());
            }
            changed = true;
        }
        let place = (size, column.latest());
        // A pane that ended behind another host comes back when it is shown.
        let looked = statuses.as_ref().filter(|_| view.drives());
        if active.rejoin(active_layout(&workspace), &backend, looked, place)? {
            epoch += 1;
            changed = true;
        }
        if let Some(saved) = active_layout(&workspace) {
            if changed && view.drives() {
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
            active.set_cell(column.latest())?;
            active.set_answering(shown.load(Ordering::Acquire));
            if !qa_drained {
                changed |= poll::drain(&mut active, (saved, size), &mut pass, &mut epoch)?;
            }
            if active.lacks_pictures() {
                set_notice(session_list, PICTURES_MISSING);
                changed = true;
            }
            // Before a pane whose program just ended leaves the tab.
            copies.deliver(&saved.ids, inbox);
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
        if let Some(saved) = active_layout_mut(&mut workspace) {
            changed |= active.note_sizes(saved);
        }
        // A pane whose program ended closes at once; the session goes on.
        if let Some(saved) = active_layout_mut(&mut workspace)
            && let closed = active.close_ended(saved, statuses.as_ref())?
            && !closed.is_empty()
        {
            closed.iter().for_each(|id| doc.left(id.as_str()));
            if view.drives() {
                active.resize(saved, size, column.latest())?;
            }
            epoch += 1;
            changed = true;
            if !save(stop, saving, (&workspace, &doc), &mut sessions)? {
                return Ok(());
            }
        }
        // The last tab of a named space is gone, closed or its program
        // ended: the space goes with it unless a terminal still runs there.
        unstarted &= workspace.tabs.is_empty();
        let gone = (workspace.tabs.is_empty() && !unstarted)
            || (workspace.tabs.len() == 1
                && active_layout(&workspace).is_some_and(|saved| active.over(saved)));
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
        if let Some(saved) = active_layout(&workspace).filter(|_| !active.terminals.is_empty()) {
            let current = screen::publish(
                &active.screens,
                saved,
                size,
                generation,
                revision,
                epoch,
                column.latest(),
            );
            let destination = (!active.screens[saved.active].ended)
                .then(|| crate::terminal_input::destination(&current, generation))
                .flatten();
            uploads.drain(
                destination.as_ref(),
                saved.ids[saved.active].as_str(),
                active.terminals[saved.active].own(),
                stop.load(Ordering::Acquire),
            );
        }
        if active.terminals.is_empty() || active.screens.iter().all(|screen| screen.ended) {
            std::thread::sleep(Duration::from_millis(16));
        }
        let command_error = command_error.map(|error| failure::said(&error));
        if changed {
            revision += 1;
            let mut live = active_layout(&workspace).map_or_else(
                || screen::no_tabs(epoch, workspace.tabs.is_empty()),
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
            view.publish(&mut live);
            if let Some(error) = command_error {
                live.status = error;
            }
            if let Some(notice) = notice(session_list) {
                live.status = notice;
            }
            crate::output_wake::publish(inbox, live, || {
                if published_epoch != Some(epoch) {
                    publish_sessions(session_list, epoch, &sessions);
                    published_epoch = Some(epoch);
                }
            });
        } else if let Some(error) = command_error
            && let Ok(mut inbox) = inbox.lock()
        {
            inbox.status = error;
            inbox.dirty = true;
        }
        if let Some(saved) = active_layout(&workspace)
            && previews.offer(&saved.ids, &active.screens)
            && let Ok(mut inbox) = inbox.lock()
        {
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
    Ok(())
}

/// The tab in use, when it has a terminal: a document tab may have none.
fn active_layout(workspace: &Workspace) -> Option<&Saved> {
    let tab = workspace.tabs.get(workspace.active)?;
    Some(&tab.layout).filter(|layout| !layout.ids.is_empty())
}

/// The terminal of the pane in use.
fn focused(workspace: &Workspace) -> Option<&str> {
    let saved = active_layout(workspace)?;
    saved.ids.get(saved.active).map(|id| id.as_str())
}

fn active_layout_mut(workspace: &mut Workspace) -> Option<&mut Saved> {
    workspace
        .tabs
        .get_mut(workspace.active)
        .map(|tab| &mut tab.layout)
        .filter(|layout| !layout.ids.is_empty())
}
