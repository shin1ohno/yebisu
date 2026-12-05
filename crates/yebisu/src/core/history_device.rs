//! Bounded page-by-page census of the same terminal emulator the user sees.
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use sheprd_backend::{FrameData, ScrollPosition};

pub(super) struct Census {
    terminal: String,
    columns: u16,
    live_rows: u16,
    history_rows: usize,
    first_ordinal: usize,
    emitted: usize,
    next_position: usize,
    expected_offset: usize,
    seen: Vec<bool>,
    digest: Sha256,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CensusResult {
    pub(super) first: String,
    pub(super) last: String,
    pub(super) history_rows: usize,
    pub(super) columns: u16,
    pub(super) live_rows: u16,
    pub(super) digest: String,
}

impl Census {
    pub(super) fn new(
        terminal: &str,
        columns: u16,
        live_rows: u16,
        history_rows: usize,
        emitted: usize,
    ) -> Result<Self> {
        let retained = history_rows
            .checked_add(usize::from(live_rows))
            .ok_or(Error::HistoryObservation("row count overflow"))?;
        if terminal.is_empty()
            || terminal.len() + 8 > usize::from(columns.saturating_sub(1))
            || !terminal.bytes().all(|byte| byte.is_ascii_graphic())
            || !(16..=200).contains(&columns)
            || live_rows == 0
            || history_rows > 50_000
            || emitted > 60_000
            || emitted < retained
        {
            return Err(Error::HistoryObservation("invalid census bounds"));
        }
        Ok(Self {
            terminal: terminal.to_owned(),
            columns,
            live_rows,
            history_rows,
            first_ordinal: emitted - retained,
            emitted,
            next_position: 0,
            expected_offset: history_rows,
            seen: vec![false; emitted],
            digest: Sha256::new(),
        })
    }

    /// Consumes only rows whose absolute physical position has not been seen.
    /// Returns the next page size, or `None` after reaching the live bottom.
    pub(super) fn page(
        &mut self,
        frame: &FrameData,
        scroll: ScrollPosition,
    ) -> Result<Option<u16>> {
        if frame.width != self.columns
            || frame.height != self.live_rows
            || frame.cells.len() != usize::from(self.columns) * usize::from(self.live_rows)
            || scroll.history != self.history_rows
            || scroll.rows != self.live_rows
            || scroll.offset != self.expected_offset
            || !frame.hyperlinks.is_empty()
            || !frame.graphics.is_empty()
        {
            return Err(Error::HistoryObservation(
                "census geometry or offset changed",
            ));
        }
        let top = self.history_rows - scroll.offset;
        if top > self.next_position {
            return Err(Error::HistoryObservation("missing physical page"));
        }
        for (index, cells) in frame.cells.chunks(usize::from(self.columns)).enumerate() {
            let position = top + index;
            if position < self.next_position {
                continue;
            }
            if position != self.next_position {
                return Err(Error::HistoryObservation("missing physical row"));
            }
            if cells.iter().any(|cell| {
                cell.skip
                    || cell.modifier != 0
                    || cell.hyperlink.is_some()
                    || cell.symbol.len() != 1
                    || !cell.symbol.as_bytes()[0].is_ascii_graphic()
                        && cell.symbol.as_bytes()[0] != b' '
            }) {
                return Err(Error::HistoryObservation("non-fixture cell"));
            }
            let text = cells
                .iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>();
            let marker = text.trim_end_matches(' ');
            let Some(number) = marker.strip_prefix(&format!("{}:", self.terminal)) else {
                return Err(Error::HistoryObservation("non-fixture row"));
            };
            if number.len() != 7 || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(Error::HistoryObservation("invalid marker ordinal"));
            }
            let ordinal = number
                .parse::<usize>()
                .map_err(|_| Error::HistoryObservation("invalid marker ordinal"))?;
            if ordinal >= self.seen.len() || self.seen[ordinal] {
                return Err(Error::HistoryObservation(
                    "duplicate or out-of-range marker",
                ));
            }
            if ordinal != self.first_ordinal + position {
                return Err(Error::HistoryObservation("missing or reordered marker"));
            }
            self.seen[ordinal] = true;
            self.digest.update(marker.as_bytes());
            self.digest.update(b"\n");
            self.next_position += 1;
        }
        if scroll.offset == 0 {
            if self.next_position != self.history_rows + usize::from(self.live_rows) {
                return Err(Error::HistoryObservation("incomplete census"));
            }
            return Ok(None);
        }
        let step = scroll.offset.min(usize::from(self.live_rows));
        self.expected_offset = scroll.offset - step;
        Ok(Some(step as u16))
    }

    pub(super) fn finish(self) -> Result<CensusResult> {
        if self.expected_offset != 0
            || self.next_position != self.history_rows + usize::from(self.live_rows)
        {
            return Err(Error::HistoryObservation("census not complete"));
        }
        Ok(CensusResult {
            first: format!("{}:{:07}", self.terminal, self.first_ordinal),
            last: format!("{}:{:07}", self.terminal, self.emitted - 1),
            history_rows: self.history_rows,
            columns: self.columns,
            live_rows: self.live_rows,
            digest: self
                .digest
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        })
    }
}

#[cfg(test)]
#[path = "history_device_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "history_device_scroll_tests.rs"]
mod scroll_tests;

#[cfg(test)]
#[path = "history_device_stall_tests.rs"]
mod stall_tests;

/// Commands for programs owned by this QA run; terminal IDs come from spawn.
pub(super) fn fixture_spawns(
    manifest: &crate::history_device::Manifest,
) -> Result<Vec<sheprd_backend::Spawn>> {
    use sheprd_backend::Spawn;
    let directory = std::path::Path::new(&manifest.fixture_script)
        .parent()
        .ok_or(Error::HistoryConfig("fixture script has no parent"))?;
    let mut result = Vec::with_capacity(usize::from(manifest.panes) + 1);
    for index in 0..=usize::from(manifest.panes) {
        let receipt = directory.join(format!("fixture-{}-{index}.json", manifest.run_id));
        let receipt = receipt
            .to_str()
            .ok_or(Error::HistoryConfig("fixture receipt path is not UTF-8"))?;
        let mut labels = std::collections::BTreeMap::new();
        labels.insert("yebisu.history.run".to_owned(), manifest.run_id.clone());
        labels.insert(
            "yebisu.history.role".to_owned(),
            if index == usize::from(manifest.panes) {
                "parking"
            } else {
                "target"
            }
            .to_owned(),
        );
        let mut argv = vec![
            "python3".to_owned(),
            "-I".to_owned(),
            "-B".to_owned(),
            manifest.fixture_script.clone(),
            "run".to_owned(),
            "--receipt".to_owned(),
            receipt.to_owned(),
            "--run-id".to_owned(),
            manifest.run_id.clone(),
            "--columns".to_owned(),
            manifest.columns.to_string(),
            "--rows".to_owned(),
            manifest.emitted_rows.to_string(),
            "--timeout".to_owned(),
            manifest.fixture_timeout.to_string(),
        ];
        if index == usize::from(manifest.panes) {
            argv.push("--parking".to_owned());
        }
        result.push(Spawn {
            argv,
            labels,
            name: Some(format!("history-{}-{index}", manifest.run_id)),
            ..Spawn::default()
        });
    }
    Ok(result)
}

/// Owns only terminals returned by this run's spawn calls.
pub(super) struct FixtureLease {
    pub(in crate::core) backend: sheprd_core_client::CoreBackend,
    ids: Vec<sheprd_backend::TerminalId>,
}

impl Drop for FixtureLease {
    fn drop(&mut self) {
        use sheprd_backend::Backend as _;
        for id in &self.ids {
            if let Err(error) = self.backend.kill(id) {
                tracing::warn!(terminal = %id.as_str(), %error, "history fixture cleanup failed");
            }
        }
    }
}

pub(super) fn fixture_workspace(
    backend: &sheprd_core_client::CoreBackend,
    manifest: &crate::history_device::Manifest,
) -> Result<(super::store::Workspace, FixtureLease)> {
    use sheprd_backend::Backend as _;
    let existing = backend
        .core()
        .list(true)?
        .terminals
        .into_iter()
        .map(|terminal| terminal.address)
        .collect::<std::collections::HashSet<_>>();
    let mut lease = FixtureLease {
        backend: backend.clone(),
        ids: Vec::new(),
    };
    for spawn in fixture_spawns(manifest)? {
        let terminal = backend.spawn(&spawn)?;
        if existing.contains(terminal.id.as_str()) || lease.ids.contains(&terminal.id) {
            return Err(Error::HistoryObservation(
                "fixture spawn returned a reused terminal ID",
            ));
        }
        lease.ids.push(terminal.id);
    }
    let target_count = usize::from(manifest.panes);
    let target_ids = lease.ids[..target_count].to_vec();
    let parking = lease.ids[target_count].clone();
    let workspace = super::store::Workspace {
        tabs: vec![
            super::store::Tab {
                id: format!("history-{}-target", manifest.run_id),
                label: "History target".to_owned(),
                layout: super::store::Saved {
                    ids: target_ids,
                    active: 0,
                    vertical: false,
                    ..super::store::Saved::default()
                },
            },
            super::store::Tab {
                id: format!("history-{}-parking", manifest.run_id),
                label: "Parking".to_owned(),
                layout: super::store::Saved {
                    ids: vec![parking],
                    active: 0,
                    vertical: false,
                    ..super::store::Saved::default()
                },
            },
        ],
        ..super::store::Workspace::default()
    };
    Ok((workspace, lease))
}

pub(super) fn verify_fixture_list(
    workspace: &super::store::Workspace,
    available: &[sheprd_core_client::wire::Terminal],
) -> Result<()> {
    if workspace
        .tabs
        .iter()
        .flat_map(|tab| &tab.layout.ids)
        .any(|id| {
            !available
                .iter()
                .any(|terminal| terminal.address == id.as_str())
        })
    {
        return Err(Error::HistoryObservation(
            "fixture terminal missing from core list",
        ));
    }
    Ok(())
}

/// Longest wait for the next accepted page before a census counts as stalled.
/// The deadline restarts whenever a page is accepted: a 50,000-row pane on a
/// loaded runner advances every 0.2 s yet needs over 300 s in total, while a
/// census that stops advancing still fails this long after its last page.
const CENSUS_STALL: std::time::Duration = std::time::Duration::from_secs(300);

/// A single-pane scan driven by the worker's normal drain loop. The published
/// screen remains untouched while this private view follows local scrolls.
pub(super) struct PagedCensus {
    screen: super::screen::Screen,
    census: Option<Census>,
    expected_offset: usize,
    original_offset: usize,
    restore_needs_damage: bool,
    phase: ScanPhase,
    deadline: std::time::Instant,
    stall: std::time::Duration,
}

enum ScanPhase {
    Pages,
    Restore(std::result::Result<CensusResult, &'static str>),
}

impl PagedCensus {
    pub(super) fn start(
        terminal: &mut sheprd_core_client::CoreTerminal,
        visible: &super::screen::Screen,
        id: &str,
        emitted: usize,
        expected_history: usize,
    ) -> Result<Self> {
        Self::start_within(
            terminal,
            visible,
            id,
            emitted,
            expected_history,
            CENSUS_STALL,
        )
    }

    /// Starts a census that fails when no page is accepted within `stall`.
    fn start_within(
        terminal: &mut sheprd_core_client::CoreTerminal,
        visible: &super::screen::Screen,
        id: &str,
        emitted: usize,
        expected_history: usize,
        stall: std::time::Duration,
    ) -> Result<Self> {
        let frame = visible
            .frame
            .as_ref()
            .ok_or(Error::HistoryObservation("census frame missing"))?;
        let position = visible
            .scroll
            .ok_or(Error::HistoryObservation("census scroll missing"))?;
        if visible.ended || position.history != expected_history || frame.height != position.rows {
            return Err(Error::HistoryObservation("census start mismatch"));
        }
        let census = Census::new(id, frame.width, frame.height, expected_history, emitted)?;
        let screen = super::screen::Screen {
            frame: visible.frame.clone(),
            keys: visible.keys,
            ended: visible.ended,
            title: visible.title.clone(),
            scroll: visible.scroll,
            mouse_reporting: visible.mouse_reporting,
        };
        scroll_terminal(terminal, true, u16::MAX)?;
        Ok(Self {
            screen,
            census: Some(census),
            expected_offset: expected_history,
            original_offset: position.offset,
            restore_needs_damage: false,
            phase: ScanPhase::Pages,
            deadline: std::time::Instant::now() + stall,
            stall,
        })
    }

    pub(super) fn advance(
        &mut self,
        terminal: &mut sheprd_core_client::CoreTerminal,
        updates: Vec<sheprd_backend::SurfaceUpdate>,
    ) -> Result<Option<(super::screen::Screen, CensusResult)>> {
        use sheprd_backend::SurfaceUpdate;
        let mut damaged = false;
        for update in updates {
            if matches!(update, SurfaceUpdate::Ended(_)) {
                return Err(Error::HistoryObservation("terminal ended during census"));
            }
            damaged |= matches!(update, SurfaceUpdate::Frame(_) | SurfaceUpdate::Rows { .. });
            self.screen.apply(update);
        }
        if std::time::Instant::now() >= self.deadline {
            if matches!(self.phase, ScanPhase::Pages) {
                self.restore(terminal, Err("census timeout"))?;
                self.deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            } else {
                return Err(Error::HistoryObservation("census restoration timed out"));
            }
        }
        let Some(position) = self.screen.scroll else {
            return Ok(None);
        };
        if position.offset != self.expected_offset
            || (!damaged && (matches!(self.phase, ScanPhase::Pages) || self.restore_needs_damage))
        {
            return Ok(None);
        }
        if matches!(self.phase, ScanPhase::Pages) {
            let Some(frame) = self.screen.frame.as_ref() else {
                return Ok(None);
            };
            let Some(census) = self.census.as_mut() else {
                return Err(Error::HistoryObservation("census state missing"));
            };
            match census.page(frame, position) {
                Ok(Some(step)) => {
                    self.expected_offset = position.offset - usize::from(step);
                    scroll_terminal(terminal, false, step)?;
                    self.deadline = std::time::Instant::now() + self.stall;
                }
                Ok(None) => {
                    let Some(census) = self.census.take() else {
                        return Err(Error::HistoryObservation("census state missing"));
                    };
                    let result = census.finish().map_err(|_| "census incomplete");
                    self.restore(terminal, result)?;
                }
                Err(_) => self.restore(terminal, Err("census invalid"))?,
            }
        }
        if self.expected_offset == position.offset && matches!(self.phase, ScanPhase::Restore(_)) {
            let phase = std::mem::replace(&mut self.phase, ScanPhase::Pages);
            if let ScanPhase::Restore(result) = phase {
                let result = result.map_err(Error::HistoryObservation)?;
                return Ok(Some((std::mem::take(&mut self.screen), result)));
            }
        }
        Ok(None)
    }

    pub(super) fn cancel(&mut self, terminal: &mut sheprd_core_client::CoreTerminal) -> Result<()> {
        self.restore(terminal, Err("census cancelled"))?;
        self.deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        Ok(())
    }

    fn restore(
        &mut self,
        terminal: &mut sheprd_core_client::CoreTerminal,
        result: std::result::Result<CensusResult, &'static str>,
    ) -> Result<()> {
        // Input changes the emulator synchronously; its next damage update can
        // still be in flight when a user cancels the scan.
        let offset = self.expected_offset;
        let delta = self.original_offset.abs_diff(offset);
        self.restore_needs_damage = delta > 0;
        if delta > 0 {
            scroll_terminal(
                terminal,
                self.original_offset > offset,
                u16::try_from(delta)
                    .map_err(|_| Error::HistoryObservation("restore offset too large"))?,
            )?;
        }
        self.expected_offset = self.original_offset;
        self.phase = ScanPhase::Restore(result);
        Ok(())
    }
}

fn scroll_terminal(
    terminal: &mut sheprd_core_client::CoreTerminal,
    up: bool,
    lines: u16,
) -> Result<()> {
    use sheprd_backend::{
        ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, Terminal as _,
    };
    terminal.input(&ClientPaneInputEvent::Mouse {
        kind: if up {
            ClientMouseKind::ScrollUp
        } else {
            ClientMouseKind::ScrollDown
        },
        position: ClientMousePosition::Cell { column: 0, row: 0 },
        geometry: None,
        modifiers: 0,
        lines,
    })?;
    Ok(())
}

/// Tracks observed tab transitions and census intervals; planned selections do
/// not advance the count. The worker supplies its monotonic clock.
pub(super) struct GateProgress {
    phase: GatePhase,
    target: String,
    parking: String,
    panes: usize,
    completed: u8,
    returns_required: u8,
}

#[derive(Debug, PartialEq, Eq)]
enum GatePhase {
    Fill,
    Scan {
        returning: bool,
        next: usize,
    },
    Interval {
        returning: bool,
        until: std::time::Instant,
    },
    AwaitAway,
    AwaitReturn,
    Replay,
    Finished,
}

impl GateProgress {
    pub(super) fn new(target: String, parking: String, panes: usize) -> Result<Self> {
        if target.is_empty()
            || parking.is_empty()
            || target == parking
            || ![1, 2, 4].contains(&panes)
        {
            return Err(Error::HistoryObservation("invalid gate layout"));
        }
        Ok(Self {
            phase: GatePhase::Fill,
            target,
            parking,
            panes,
            completed: 0,
            returns_required: 20,
        })
    }

    pub(super) fn for_case(
        target: String,
        parking: String,
        panes: usize,
        case: &str,
    ) -> Result<Self> {
        let mut progress = Self::new(target, parking, panes)?;
        progress.returns_required = match case {
            "primary" => 20,
            "matrix" => 0,
            _ => return Err(Error::HistoryConfig("invalid history case")),
        };
        Ok(progress)
    }

    pub(super) fn for_reconnect(target: String, parking: String, panes: usize) -> Result<Self> {
        let mut progress = Self::new(target, parking, panes)?;
        progress.phase = GatePhase::Replay;
        progress.returns_required = 1;
        Ok(progress)
    }

    pub(super) fn start_scan(&mut self) -> Result<usize> {
        let returning = match self.phase {
            GatePhase::Fill => false,
            GatePhase::Replay => true,
            _ => return Err(Error::HistoryObservation("census started out of order")),
        };
        self.phase = GatePhase::Scan { returning, next: 0 };
        Ok(0)
    }

    /// Returns the next pane to scan or None after the last pane.
    pub(super) fn pane_complete(
        &mut self,
        pane: usize,
        now: std::time::Instant,
    ) -> Result<Option<usize>> {
        let GatePhase::Scan { returning, next } = self.phase else {
            return Err(Error::HistoryObservation("unexpected census result"));
        };
        if pane != next {
            return Err(Error::HistoryObservation("census pane out of order"));
        }
        if next + 1 < self.panes {
            self.phase = GatePhase::Scan {
                returning,
                next: next + 1,
            };
            Ok(Some(next + 1))
        } else {
            self.phase = GatePhase::Interval {
                returning,
                until: now + std::time::Duration::from_secs(3),
            };
            Ok(None)
        }
    }

    pub(super) fn tick(&mut self, now: std::time::Instant) -> Result<bool> {
        let GatePhase::Interval { returning, until } = self.phase else {
            return Ok(false);
        };
        if now < until {
            return Ok(false);
        }
        if returning {
            self.completed = self
                .completed
                .checked_add(1)
                .ok_or(Error::HistoryObservation("return count overflow"))?;
        }
        self.phase = if self.completed == self.returns_required {
            GatePhase::Finished
        } else {
            GatePhase::AwaitAway
        };
        Ok(true)
    }

    pub(super) fn transition(&mut self, from: &str, to: &str) -> Result<()> {
        if self.finished() {
            return Ok(());
        }
        self.phase = match (&self.phase, from, to) {
            (GatePhase::AwaitAway, from, to) if from == self.target && to == self.parking => {
                GatePhase::AwaitReturn
            }
            (GatePhase::AwaitReturn, from, to) if from == self.parking && to == self.target => {
                GatePhase::Replay
            }
            _ => {
                return Err(Error::HistoryObservation(
                    "unexpected or premature tab transition",
                ));
            }
        };
        Ok(())
    }

    pub(super) fn expected_history(&self) -> Option<usize> {
        match self.phase {
            GatePhase::Fill => Some(50_000),
            GatePhase::Replay => Some(10_000),
            _ => None,
        }
    }

    fn scan_returning(&self) -> Result<bool> {
        match self.phase {
            GatePhase::Scan { returning, .. } => Ok(returning),
            _ => Err(Error::HistoryObservation("census not active")),
        }
    }

    pub(super) fn in_interval(&self) -> bool {
        matches!(self.phase, GatePhase::Interval { .. })
    }

    pub(super) fn completed(&self) -> u8 {
        self.completed
    }
    pub(super) fn finished(&self) -> bool {
        self.phase == GatePhase::Finished
    }
}

/// A snapshot establishes a unique live channel for each measured pane.
fn target_bytes(
    snapshot: &super::history_transport::Snapshot,
    ids: &[String],
    columns: u16,
) -> Result<Option<Vec<(u64, u64)>>> {
    if snapshot.incomplete {
        return Ok(None);
    }
    let mut counts = Vec::with_capacity(ids.len());
    for id in ids {
        let attempts = snapshot
            .attachments
            .iter()
            .filter(|item| &item.terminal == id)
            .collect::<Vec<_>>();
        if attempts.iter().any(|item| {
            item.refused || item.history != 10_000 || item.columns != u64::from(columns)
        }) {
            return Err(Error::HistoryObservation(
                "fallback or mismatched attachment",
            ));
        }
        let current = attempts
            .into_iter()
            .filter(|item| !item.closed && item.channel.is_some())
            .collect::<Vec<_>>();
        if current.len() != 1 {
            return Ok(None);
        }
        counts.push((current[0].request_id, current[0].inbound_payload));
    }
    Ok(Some(counts))
}

fn wire_summary(snapshot: &super::history_transport::Snapshot) -> serde_json::Value {
    let attempts = snapshot
        .attachments
        .iter()
        .map(|item| {
            serde_json::json!({
                "terminal_id":item.terminal, "request_id":item.request_id, "channel":item.channel,
                "history":item.history, "columns":item.columns, "rows":item.rows,
                "inbound_payload":item.inbound_payload, "inbound_wire":item.inbound_wire,
                "outbound_wire":item.outbound_wire, "closed":item.closed, "refused":item.refused
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({"inbound_wire":snapshot.inbound_wire, "outbound_wire":snapshot.outbound_wire,
        "other_wire":snapshot.other_wire, "incomplete":snapshot.incomplete, "attempts":attempts})
}

/// Drives a scan without stopping the normal drain of the other panes.
pub(super) struct GateDriver {
    pub(super) progress: GateProgress,
    baseline: Option<Vec<(u64, u64)>>,
    unavailable_since: Option<std::time::Instant>,
    initial_recorded: bool,
    cancelled: bool,
    reconnect: bool,
}

impl GateDriver {
    pub(super) fn new(progress: GateProgress) -> Self {
        Self {
            progress,
            baseline: None,
            unavailable_since: None,
            initial_recorded: false,
            cancelled: false,
            reconnect: false,
        }
    }

    pub(super) fn reconnect(progress: GateProgress) -> Self {
        let mut driver = Self::new(progress);
        driver.reconnect = true;
        driver
    }

    pub(super) fn started(&self) -> bool {
        self.initial_recorded
    }

    pub(super) fn cancel(&mut self, active: &mut super::worker::Active) -> Result<bool> {
        if active.census_index().is_some() {
            active.cancel_census()?;
            self.cancelled = true;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn missing_snapshot(&mut self, active: &mut super::worker::Active) -> Result<()> {
        if self.baseline.is_some() {
            let start = *self
                .unavailable_since
                .get_or_insert_with(std::time::Instant::now);
            if start.elapsed() >= std::time::Duration::from_secs(10)
                && !self.cancelled
                && !self.cancel(active)?
            {
                return Err(Error::HistoryObservation("transport snapshot unavailable"));
            }
        }
        Ok(())
    }

    pub(super) fn poll(
        &mut self,
        active: &mut super::worker::Active,
        qa: &crate::history_device::HistoryQa,
        connection_id: u64,
        epoch: u64,
        ui_rows: Option<u16>,
    ) -> Result<bool> {
        use sheprd_backend::{SurfaceUpdate, Terminal as _};
        use std::time::{Duration, Instant};
        if self.progress.finished() {
            return Ok(false);
        }
        let mut changed = false;
        // A census scrolls the pane's own emulator, so its next page is
        // already damaged when the read starts and no bytes follow it. An
        // 8 ms read on every pane per page made the scan wait on the clock
        // instead of the screen; while a census runs, a pass reads without
        // waiting and sleeps only when no pane had anything.
        let scanning = active.census_index().is_some();
        let wait = if scanning {
            Duration::ZERO
        } else {
            Duration::from_millis(8)
        };
        let mut quiet = true;
        #[cfg(test)]
        let mut lap = super::worker::pass_timing::Lap::start();
        for index in 0..active.terminals.len() {
            if active.screens[index].ended {
                return Err(Error::HistoryObservation("fixture ended"));
            }
            let updates = active.terminals[index].next(wait)?;
            quiet &= updates.is_empty();
            if active.census_index() == Some(index) {
                match active.drain_census(index, updates) {
                    Ok(Some(result)) => {
                        let returning = self.progress.scan_returning()?;
                        qa.record(serde_json::json!({"kind":if self.reconnect { "reconnect-pane-census" } else { "pane-census" }, "connection_id":connection_id,
                            "epoch":epoch, "terminal_id":active.census_ids()[index], "pane_index":index,
                            "return_index": if returning { self.progress.completed() + 1 } else { 0 },
                            "history_rows":result.history_rows, "columns":result.columns, "live_rows":result.live_rows,
                            "oldest_seen":result.first, "newest_seen":result.last,
                            "contiguous":true, "duplicates":0, "digest":result.digest}))?;
                        let next = self.progress.pane_complete(index, Instant::now())?;
                        if let Some(next) = next {
                            let history = result.history_rows;
                            active.start_census(
                                next,
                                qa.manifest.emitted_rows as usize,
                                history,
                            )?;
                        } else {
                            qa.record(serde_json::json!({"kind":if self.reconnect { "reconnect-interval-start" } else { "interval-start" }, "connection_id":connection_id,
                                "epoch":epoch, "return_index":if returning { self.progress.completed() + 1 } else { 0 }}))?;
                        }
                        changed = true;
                    }
                    Ok(None) => (),
                    Err(_error) if self.cancelled => {
                        return Err(Error::HistoryObservation("census invalidated"));
                    }
                    Err(error) => return Err(error),
                }
                #[cfg(test)]
                lap.census();
            } else {
                for update in updates {
                    if matches!(update, SurfaceUpdate::Ended(_)) {
                        return Err(Error::HistoryObservation("fixture ended"));
                    }
                    active.screens[index].apply(update);
                    changed = true;
                }
                #[cfg(test)]
                lap.other();
            }
        }
        if scanning && quiet {
            std::thread::sleep(Duration::from_millis(8));
        }
        #[cfg(test)]
        lap.sleep();
        let ready_history = self.progress.expected_history().filter(|history| {
            self.initial_recorded
                && ui_rows.is_some_and(|rows| {
                    active
                        .screens
                        .iter()
                        .all(|screen| screen.scroll.is_some_and(|scroll| scroll.rows == rows))
                })
                && active.census_ready(
                    usize::from(qa.manifest.panes),
                    *history,
                    qa.manifest.emitted_rows as usize,
                )
        });
        let blank_ready = !self.initial_recorded
            && ui_rows.is_some_and(|rows| {
                if self.reconnect {
                    active
                        .screens
                        .iter()
                        .all(|screen| screen.scroll.is_some_and(|scroll| scroll.rows == rows))
                        && active.census_ready(
                            usize::from(qa.manifest.panes),
                            10_000,
                            qa.manifest.emitted_rows as usize,
                        )
                } else {
                    active.census_blank(usize::from(qa.manifest.panes), qa.manifest.columns, rows)
                }
            });
        if self.baseline.is_none() && ready_history.is_none() && !blank_ready {
            return Ok(changed);
        }
        let Some(snapshot) = super::history_transport::current_snapshot()? else {
            self.missing_snapshot(active)?;
            return Ok(changed);
        };
        let ids = active.census_ids().to_vec();
        if blank_ready && let Some(bytes) = target_bytes(&snapshot, &ids, qa.manifest.columns)? {
            let panes = ids.iter().zip(bytes).map(|(id, (request_id, payload_bytes))| {
                serde_json::json!({"terminal_id":id, "request_id":request_id, "payload_bytes":payload_bytes})
            }).collect::<Vec<_>>();
            qa.record(
                serde_json::json!({"kind":if self.reconnect { "reconnect-initial-replay" } else { "initial-replay" }, "connection_id":connection_id,
                "epoch":epoch, "panes":panes, "wire":wire_summary(&snapshot)}),
            )?;
            self.initial_recorded = true;
        }
        if let Some(baseline) = &self.baseline {
            let Some(now) = target_bytes(&snapshot, &ids, qa.manifest.columns)? else {
                self.missing_snapshot(active)?;
                return Ok(changed);
            };
            self.unavailable_since = None;
            if &now != baseline && !self.cancelled && !self.cancel(active)? {
                return Err(Error::HistoryObservation(
                    "fixture changed during measurement",
                ));
            }
        }
        if self.progress.in_interval() && self.progress.tick(Instant::now())? {
            let baseline = self
                .baseline
                .as_ref()
                .ok_or(Error::HistoryObservation("transfer baseline missing"))?;
            let panes = ids.iter().zip(baseline).map(|(id, (request_id, payload_bytes))| {
                serde_json::json!({"terminal_id":id, "request_id":request_id, "payload_bytes":payload_bytes})
            }).collect::<Vec<_>>();
            qa.record(serde_json::json!({"kind":if self.reconnect { "reconnect-interval-complete" } else { "interval-complete" }, "connection_id":connection_id,
                "epoch":epoch, "return_index":self.progress.completed(), "finished":self.progress.finished(),
                "panes":panes, "wire":wire_summary(&snapshot)}))?;
            self.baseline = None;
            if self.progress.finished() {
                qa.record(
                    serde_json::json!({"kind":if self.reconnect { "reconnect-end" } else { "run-end" }, "connection_id":connection_id,
                    "epoch":epoch, "completed_returns":self.progress.completed()}),
                )?;
                qa.observation
                    .flush(Duration::from_secs(3))
                    .map_err(|_| Error::HistoryObservation("run-end was not flushed"))?;
            }
        }
        if let Some(history) = ready_history
            && let Some(bytes) = target_bytes(&snapshot, &ids, qa.manifest.columns)?
        {
            self.baseline = Some(bytes);
            self.progress.start_scan()?;
            active.start_census(0, qa.manifest.emitted_rows as usize, history)?;
        }
        Ok(changed)
    }
}
