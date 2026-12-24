//! The attached terminals and screens of the tab in use, moved unchanged
//! out of `worker.rs` to keep it under the 1,000-line rule (#144 D2).
use super::{
    active_layout, failure,
    viewer::{Viewer, rejoin},
};
use crate::core::{
    ended, other_machine,
    screen::{self, Screen},
    status::StatusMailbox,
    store::{Saved, Workspace},
};
use sheprd_backend::{Backend as _, Role, Size, Terminal as _};
use sheprd_core_client::{CoreBackend, CoreTerminal};
use std::time::Instant;

#[derive(Default)]
pub(in crate::core) struct Active {
    pub(in crate::core) terminals: Vec<Viewer>,
    pub(in crate::core) screens: Vec<Screen>,
    fixed_columns: Option<u16>,
    qa_ids: Vec<String>,
    qa_announced: Vec<bool>,
    qa_offsets: Vec<Option<usize>>,
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    census: Option<(usize, crate::core::history_device::PagedCensus)>,
}

impl Active {
    /// Attaches the tab in use. A terminal whose program already finished
    /// cannot be attached (herdr-core refuses with `finished`): its pane
    /// leaves the layout, and a tab left empty closes (`ended`). The caller
    /// saves the layout. A terminal refused for another reason keeps its pane,
    /// which says so (`failure`). Any other failure is the connection's.
    pub(super) fn attach(
        backend: &CoreBackend,
        workspace: &mut Workspace,
        size: Size,
        column: Option<crate::shell::single_pane::ColumnMetrics>,
    ) -> crate::Result<Self> {
        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
        let fixed_columns = crate::history_device::current().map(|qa| qa.manifest.columns);
        #[cfg(not(any(test, all(target_os = "ios", not(target_abi = "sim")))))]
        let fixed_columns = None;
        Self::attach_fixed(backend, workspace, size, column, fixed_columns)
    }

    pub(in crate::core) fn attach_fixed(
        backend: &CoreBackend,
        workspace: &mut Workspace,
        size: Size,
        column: Option<crate::shell::single_pane::ColumnMetrics>,
        fixed_columns: Option<u16>,
    ) -> crate::Result<Self> {
        loop {
            let Some(saved) = active_layout(workspace) else {
                return Ok(Self::default());
            };
            let (sizes, drawn) = if let Some(columns) = fixed_columns {
                let fixed = Size::new(columns, size.rows())?;
                (vec![Some(fixed); saved.ids.len()], fixed)
            } else {
                // Each pane starts at its own rect; a pane hidden by the
                // one-pane rule starts at the drawn pane's size.
                let sizes = screen::sizes(size, saved, column)?;
                let drawn = sizes.get(saved.active).copied().flatten().unwrap_or(size);
                (sizes, drawn)
            };
            let mut terminals = Vec::with_capacity(saved.ids.len());
            let mut screens = Vec::with_capacity(saved.ids.len());
            let mut gone = None;
            for (id, initial) in saved.ids.iter().zip(&sizes) {
                let initial = initial.unwrap_or(drawn);
                match backend.attach(id, initial, Role::Active) {
                    Ok(terminal) => {
                        terminals.push(Viewer::new(terminal));
                        screens.push(Screen::default());
                    }
                    Err(error) if ended::finished(&error) => {
                        gone = Some(id.clone());
                        break;
                    }
                    Err(error)
                        if fixed_columns.is_none() && failure::one_pane(id.as_str(), &error) =>
                    {
                        tracing::warn!(%error, "Herdr 2 terminal did not attach");
                        terminals.push(Viewer::absent());
                        screens.push(Screen::absent(id.as_str(), initial));
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            let Some(id) = gone else {
                let qa_ids = if fixed_columns.is_some() {
                    saved
                        .ids
                        .iter()
                        .map(|id| id.as_str().to_owned())
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                let qa_announced = vec![false; qa_ids.len()];
                let qa_offsets = vec![None; qa_ids.len()];
                return Ok(Self {
                    terminals,
                    screens,
                    fixed_columns,
                    qa_ids,
                    qa_announced,
                    qa_offsets,
                    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
                    census: None,
                });
            };
            tracing::info!(terminal = %id.as_str(), "Herdr 2 terminal finished; its pane closes");
            // Each pass removes one pane, so this ends.
            drop(terminals);
            ended::remove_terminal(workspace, &id);
        }
    }

    /// Attaches again the ended panes whose terminal runs (`viewer.rs`).
    pub(super) fn rejoin(
        &mut self,
        saved: Option<&Saved>,
        backend: &CoreBackend,
        statuses: Option<&StatusMailbox>,
        place: (Size, Option<crate::shell::single_pane::ColumnMetrics>),
    ) -> crate::Result<bool> {
        match (saved, statuses) {
            (Some(saved), Some(statuses)) => {
                rejoin(self, saved, (backend, statuses), place, Instant::now())
            }
            _ => Ok(false),
        }
    }

    /// Closes the panes whose program ended while another pane of the tab
    /// remains; the last pane keeps its final screen, and a pane whose
    /// terminal may still run waits for `rejoin`. True when one closed.
    pub(super) fn close_ended(
        &mut self,
        saved: &mut Saved,
        statuses: Option<&StatusMailbox>,
    ) -> crate::Result<bool> {
        let now = Instant::now();
        let before = saved.ids.get(saved.active).cloned();
        let mut closed = false;
        while self.screens.len() > 1 {
            let panes = self.screens.iter().zip(&mut self.terminals);
            let closing = panes.zip(&saved.ids).position(|((screen, viewer), id)| {
                screen.ended
                    && !screen.absent
                    && viewer.may_close(id.as_str(), screen.exit_code, statuses, now)
            });
            let Some(index) = closing else {
                break;
            };
            self.terminals.remove(index);
            self.screens.remove(index);
            if !self.qa_ids.is_empty() {
                self.qa_ids.remove(index);
                self.qa_announced.remove(index);
                self.qa_offsets.remove(index);
            }
            ended::remove_pane(saved, index);
            closed = true;
        }
        // The pane that takes over tells its program it has the focus.
        if closed
            && saved.ids.get(saved.active) != before.as_ref()
            && !self.screens[saved.active].ended
        {
            self.terminals[saved.active].focus(true)?;
        }
        Ok(closed)
    }

    /// Whether every pane of the tab has lost its program for good. One of
    /// another machine whose end nobody confirmed may still run there: the
    /// machine is away, and its space is not removed for that.
    pub(super) fn over(&self, saved: &Saved) -> bool {
        !self.screens.is_empty()
            && self.screens.iter().zip(&saved.ids).all(|(screen, id)| {
                let confirmed = other_machine(id.as_str()).is_none() || screen.exit_code.is_some();
                screen.ended && !screen.absent && confirmed
            })
    }

    /// Sends each drawn pane its size; an ended or hidden pane keeps its own.
    pub(super) fn resize(
        &mut self,
        saved: &Saved,
        size: Size,
        column: Option<crate::shell::single_pane::ColumnMetrics>,
    ) -> crate::Result<()> {
        let sizes = if let Some(columns) = self.fixed_columns {
            vec![Some(Size::new(columns, size.rows())?); self.terminals.len()]
        } else {
            screen::sizes(size, saved, column)?
        };
        for ((terminal, screen), sent) in self.terminals.iter_mut().zip(&self.screens).zip(sizes) {
            if let (false, Some(sent)) = (screen.ended, sent) {
                terminal.resize(sent)?;
            }
        }
        Ok(())
    }

    /// Pane `index`'s attachment, or another pane's when it has none.
    pub(super) fn attached_or_any(&mut self, index: usize) -> Option<&mut CoreTerminal> {
        let any = self
            .terminals
            .iter_mut()
            .position(|viewer| viewer.attached().is_some())?;
        let own = self.terminals.get_mut(index)?.attached().is_some();
        let found = if own { index } else { any };
        self.terminals.get_mut(found)?.attached()
    }

    pub(super) fn focus(&mut self, saved: &mut Saved, next: usize) -> crate::Result<()> {
        if !self.screens[saved.active].ended {
            self.terminals[saved.active].focus(false)?;
        }
        saved.active = next;
        if !self.screens[next].ended {
            self.terminals[next].focus(true)?;
        }
        Ok(())
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn census_index(&self) -> Option<usize> {
        self.census.as_ref().map(|(index, _)| *index)
    }

    /// The running census's awaited offset: it moves when a page is taken.
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn census_offset(&self) -> Option<usize> {
        self.census
            .as_ref()
            .map(|(_, scanner)| scanner.expected_offset())
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn census_ids(&self) -> &[String] {
        &self.qa_ids
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn census_blank(&self, panes: usize, columns: u16, rows: u16) -> bool {
        self.qa_ids.len() == panes
            && self.screens.len() == panes
            && self.screens.iter().all(|screen| {
                let (Some(frame), Some(scroll)) = (&screen.frame, screen.scroll) else {
                    return false;
                };
                !screen.ended
                    && frame.width == columns
                    && frame.height == rows
                    && scroll.rows == rows
                    && scroll.history == 0
                    && scroll.offset == 0
                    && frame.cells.len() == usize::from(columns) * usize::from(rows)
                    && frame
                        .cells
                        .iter()
                        .all(|cell| cell.symbol == " " && !cell.skip)
            })
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn census_ready(
        &self,
        panes: usize,
        history: usize,
        emitted: usize,
    ) -> bool {
        if self.qa_ids.len() != panes || self.screens.len() != panes || emitted == 0 {
            return false;
        }
        self.screens.iter().zip(&self.qa_ids).all(|(screen, id)| {
            let (Some(frame), Some(scroll)) = (&screen.frame, screen.scroll) else {
                return false;
            };
            if screen.ended
                || frame.width == 0
                || scroll.history != history
                || scroll.offset != 0
                || scroll.rows != frame.height
                || frame.cells.len() != usize::from(frame.width) * usize::from(frame.height)
            {
                return false;
            }
            let last = frame
                .cells
                .chunks(usize::from(frame.width))
                .rev()
                .map(|row| {
                    row.iter()
                        .map(|cell| cell.symbol.as_str())
                        .collect::<String>()
                })
                .find(|row| !row.trim_end_matches(' ').is_empty());
            last.is_some_and(|line| {
                line.trim_end_matches(' ') == format!("{id}:{:07}", emitted - 1)
            })
        })
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn start_census(
        &mut self,
        index: usize,
        emitted: usize,
        history: usize,
    ) -> crate::Result<()> {
        if self.census.is_some() {
            return Err(crate::Error::HistoryObservation("census already active"));
        }
        let terminal = self
            .terminals
            .get_mut(index)
            .and_then(Viewer::attached)
            .ok_or(crate::Error::HistoryObservation("census terminal missing"))?;
        let screen = self
            .screens
            .get(index)
            .ok_or(crate::Error::HistoryObservation("census screen missing"))?;
        let id = self
            .qa_ids
            .get(index)
            .ok_or(crate::Error::HistoryObservation("census identity missing"))?;
        let scanner = crate::core::history_device::PagedCensus::start(
            terminal, screen, id, emitted, history,
        )?;
        self.census = Some((index, scanner));
        Ok(())
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn cancel_census(&mut self) -> crate::Result<()> {
        let (index, scanner) = self
            .census
            .as_mut()
            .ok_or(crate::Error::HistoryObservation("census not active"))?;
        scanner.cancel(
            self.terminals
                .get_mut(*index)
                .and_then(Viewer::attached)
                .ok_or(crate::Error::HistoryObservation("census terminal missing"))?,
        )
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn drain_census(
        &mut self,
        index: usize,
        updates: Vec<sheprd_backend::SurfaceUpdate>,
    ) -> crate::Result<Option<crate::core::history_device::CensusResult>> {
        let Some((active, scanner)) = self.census.as_mut() else {
            return Err(crate::Error::HistoryObservation("census not active"));
        };
        if *active != index {
            return Err(crate::Error::HistoryObservation("census pane mismatch"));
        }
        #[cfg(test)]
        super::pass_timing::census_read();
        let terminal = self
            .terminals
            .get_mut(index)
            .and_then(Viewer::attached)
            .ok_or(crate::Error::HistoryObservation("census terminal missing"))?;
        if let Some((screen, result)) = scanner.advance(terminal, updates)? {
            *self
                .screens
                .get_mut(index)
                .ok_or(crate::Error::HistoryObservation("census screen missing"))? = screen;
            self.census = None;
            return Ok(Some(result));
        }
        Ok(None)
    }

    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    pub(in crate::core) fn observe_history(
        &mut self,
        qa: &crate::history_device::HistoryQa,
        tab_id: &str,
        connection_id: u64,
        epoch: u64,
        ui_rows: Option<u16>,
        post_gate: bool,
    ) -> crate::Result<()> {
        let Some(ui_rows) = ui_rows else {
            return Ok(());
        };
        for (((screen, terminal_id), announced), previous_offset) in self
            .screens
            .iter()
            .zip(&self.qa_ids)
            .zip(&mut self.qa_announced)
            .zip(&mut self.qa_offsets)
        {
            if *announced {
                if post_gate
                    && let Some(scroll) = screen.scroll
                    && *previous_offset != Some(scroll.offset)
                {
                    qa.record(
                        serde_json::json!({"kind":"post-gate-scroll", "host":qa.manifest.host,
                        "connection_id":connection_id, "epoch":epoch, "tab_id":tab_id,
                        "terminal_id":terminal_id, "history_rows":scroll.history,
                        "live_rows":scroll.rows, "offset":scroll.offset}),
                    )?;
                    *previous_offset = Some(scroll.offset);
                }
                continue;
            }
            let (Some(frame), Some(scroll), Some(columns)) =
                (&screen.frame, screen.scroll, self.fixed_columns)
            else {
                continue;
            };
            if frame.height != ui_rows {
                continue;
            }
            if frame.width != columns
                || frame.height != scroll.rows
                || frame.cells.len() != usize::from(frame.width) * usize::from(frame.height)
            {
                return Err(crate::Error::HistoryObservation(
                    "fixture frame geometry mismatch",
                ));
            }
            let blank = scroll.history == 0
                && scroll.offset == 0
                && frame
                    .cells
                    .iter()
                    .all(|cell| cell.symbol == " " && !cell.skip);
            if scroll.history == 0 && !blank && !post_gate {
                return Err(crate::Error::HistoryObservation(
                    "fixture was not blank at attachment",
                ));
            }
            qa.record(serde_json::json!({
                "kind": if post_gate { "post-gate-visible" } else if blank { "attachment-ready" } else { "replay-visible" },
                "host": qa.manifest.host, "connection_id": connection_id, "epoch": epoch,
                "tab_id": tab_id, "terminal_id": terminal_id,
                "attachment_id": format!("{connection_id}:{epoch}:{terminal_id}"),
                "columns": frame.width, "request_columns": columns, "live_rows": scroll.rows,
                "history_rows": scroll.history, "offset": scroll.offset, "blank": blank,
            }))?;
            *announced = true;
            if post_gate {
                *previous_offset = Some(scroll.offset);
            }
        }
        Ok(())
    }
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
struct RetainedFixture {
    workspace: Workspace,
    lease: super::super::history_device::FixtureLease,
    connection_id: u64,
    size: Size,
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(in crate::core) fn retain_fixture(
    qa: &crate::history_device::HistoryQa,
    backend: &CoreBackend,
    host: &str,
    workspace: &Workspace,
    lease: super::super::history_device::FixtureLease,
    connection_id: u64,
    size: Size,
) -> crate::Result<()> {
    let identity = crate::history_device::ReconnectIdentity {
        run_id: qa.manifest.run_id.clone(),
        host: host.to_owned(),
        core_id: backend.core().hello().core.id.clone(),
        terminals: workspace
            .tabs
            .iter()
            .flat_map(|tab| &tab.layout.ids)
            .map(|id| id.as_str().to_owned())
            .collect(),
    };
    let workspace = Workspace {
        created: workspace.created,
        tabs: workspace.tabs.clone(),
        active: workspace.active,
        doc_view: workspace.doc_view.clone(),
        migrated: workspace.migrated,
    };
    crate::history_device::retain_reconnect(
        &qa.launch_id,
        identity,
        Box::new(RetainedFixture {
            workspace,
            lease,
            connection_id,
            size,
        }),
    )
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(in crate::core) fn restore_fixture(
    qa: &crate::history_device::HistoryQa,
    backend: &CoreBackend,
    host: &str,
    connection_id: u64,
) -> crate::Result<Option<(Workspace, super::super::history_device::FixtureLease, Size)>> {
    let Some(mut identity) = crate::history_device::reconnect_identity(&qa.launch_id)? else {
        return Ok(None);
    };
    identity.run_id = qa.manifest.run_id.clone();
    identity.host = host.to_owned();
    identity.core_id = backend.core().hello().core.id.clone();
    let payload = crate::history_device::take_reconnect(&qa.launch_id, &identity)?.ok_or(
        crate::Error::HistoryObservation("reconnect fixture missing"),
    )?;
    let mut retained = payload
        .downcast::<RetainedFixture>()
        .map_err(|_| crate::Error::HistoryObservation("reconnect fixture type mismatch"))?;
    if retained.connection_id == connection_id {
        return Err(crate::Error::HistoryObservation(
            "reconnect connection did not change",
        ));
    }
    super::super::history_device::verify_fixture_list(
        &retained.workspace,
        &backend.core().list(true)?.terminals,
    )?;
    retained.lease.backend = backend.clone();
    let RetainedFixture {
        workspace,
        lease,
        size,
        ..
    } = *retained;
    Ok(Some((workspace, lease, size)))
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(in crate::core) struct FixtureRunGuard(pub String);
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
impl Drop for FixtureRunGuard {
    fn drop(&mut self) {
        crate::history_device::invalidate_unarmed_reconnect(&self.0);
    }
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(super) fn prepare_fixture(
    qa: &crate::history_device::HistoryQa,
    backend: &CoreBackend,
    host: &str,
    generation: u64,
) -> crate::Result<(
    Workspace,
    Option<super::super::history_device::FixtureLease>,
    bool,
    Option<Size>,
)> {
    if let Some((workspace, lease, size)) = restore_fixture(qa, backend, host, generation)? {
        qa.record(serde_json::json!({"kind":"reconnect-start", "host":host,
            "core_id":backend.core().hello().core.id, "connection_id":generation}))?;
        Ok((workspace, Some(lease), true, Some(size)))
    } else {
        let (workspace, lease) =
            super::super::history_device::fixture_workspace(backend, &qa.manifest)?;
        qa.record(serde_json::json!({
            "kind": "fixture-spawned", "host": host, "core_id": backend.core().hello().core.id,
            "connection_id": generation,
            "terminal_ids": workspace.tabs.iter().flat_map(|tab| &tab.layout.ids).map(|id| id.as_str()).collect::<Vec<_>>(),
            "tab_ids": workspace.tabs.iter().map(|tab| &tab.id).collect::<Vec<_>>()
        }))?;
        Ok((workspace, Some(lease), false, None))
    }
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(super) fn run_guard(
    qa: &Option<std::sync::Arc<crate::history_device::HistoryQa>>,
) -> Option<FixtureRunGuard> {
    qa.as_ref().map(|qa| FixtureRunGuard(qa.launch_id.clone()))
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(super) fn make_gate(
    workspace: &Workspace,
    qa: &Option<std::sync::Arc<crate::history_device::HistoryQa>>,
    resumed: bool,
) -> crate::Result<Option<super::super::history_device::GateDriver>> {
    let Some(qa) = qa else { return Ok(None) };
    let target = workspace
        .tabs
        .first()
        .ok_or(crate::Error::HistoryObservation("target tab missing"))?
        .id
        .clone();
    let parking = workspace
        .tabs
        .get(1)
        .ok_or(crate::Error::HistoryObservation("parking tab missing"))?
        .id
        .clone();
    let panes = usize::from(qa.manifest.panes);
    let progress = if resumed {
        super::super::history_device::GateProgress::for_reconnect(target, parking, panes)?
    } else {
        super::super::history_device::GateProgress::for_case(
            target,
            parking,
            panes,
            &qa.manifest.case,
        )?
    };
    Ok(Some(if resumed {
        super::super::history_device::GateDriver::reconnect(progress)
    } else {
        super::super::history_device::GateDriver::new(progress)
    }))
}
