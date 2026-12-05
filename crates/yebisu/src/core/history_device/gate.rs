//! The history QA gate's driver: one call per worker pass drains every pane,
//! advances the running census, and checks the transport against the
//! baseline the census started from.
use super::{GateProgress, target_bytes, wire_summary};
use crate::{Error, Result};

/// Most census pages one pass takes, counted across every pane, before the
/// other panes and the worker's loop run again: a census that finishes inside
/// a pass leaves the next pane's census only what is left of the 16, and none
/// when they are spent. Each page past a pane's first in the pass is taken only
/// while the transport still shows the baseline, the check a new pass would
/// make first (SH1-499).
const CENSUS_PAGES_PER_PASS: usize = 16;

/// Drives a scan without stopping the normal drain of the other panes.
pub(in crate::core) struct GateDriver {
    pub(in crate::core) progress: GateProgress,
    pub(super) baseline: Option<Vec<(u64, u64)>>,
    unavailable_since: Option<std::time::Instant>,
    pub(super) initial_recorded: bool,
    cancelled: bool,
    reconnect: bool,
}

impl GateDriver {
    pub(in crate::core) fn new(progress: GateProgress) -> Self {
        Self {
            progress,
            baseline: None,
            unavailable_since: None,
            initial_recorded: false,
            cancelled: false,
            reconnect: false,
        }
    }

    pub(in crate::core) fn reconnect(progress: GateProgress) -> Self {
        let mut driver = Self::new(progress);
        driver.reconnect = true;
        driver
    }

    pub(in crate::core) fn started(&self) -> bool {
        self.initial_recorded
    }

    pub(in crate::core) fn cancel(
        &mut self,
        active: &mut crate::core::worker::Active,
    ) -> Result<bool> {
        if active.census_index().is_some() {
            active.cancel_census()?;
            self.cancelled = true;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn missing_snapshot(&mut self, active: &mut crate::core::worker::Active) -> Result<()> {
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

    /// Whether a snapshot is readable now and still shows the baseline bytes.
    /// Anything else ends the batch; the check after the pass then decides.
    fn baseline_holds(&self, ids: &[String], columns: u16) -> Result<bool> {
        let Some(baseline) = &self.baseline else {
            return Ok(false);
        };
        let Some(snapshot) = crate::core::history_transport::current_snapshot()? else {
            return Ok(false);
        };
        Ok(target_bytes(&snapshot, ids, columns)?.as_ref() == Some(baseline))
    }

    pub(in crate::core) fn poll(
        &mut self,
        active: &mut crate::core::worker::Active,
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
        // Census pages read in this pass, across every pane.
        let mut pages = 0;
        #[cfg(test)]
        let mut lap = crate::core::worker::pass_timing::Lap::start();
        for index in 0..active.terminals.len() {
            if active.screens[index].ended {
                return Err(Error::HistoryObservation("fixture ended"));
            }
            if active.census_index() == Some(index) && pages >= CENSUS_PAGES_PER_PASS {
                // A census this pass started after the previous pane's: its
                // first page waits in the terminal for the next pass.
                continue;
            }
            let mut updates = active.terminals[index].next(wait)?;
            quiet &= updates.is_empty();
            if active.census_index() == Some(index) {
                let ids = active.census_ids().to_vec();
                pages = 0;
                loop {
                    let before = active.census_offset();
                    pages += 1;
                    match active.drain_census(index, std::mem::take(&mut updates)) {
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
                            break;
                        }
                        Ok(None) => (),
                        Err(_error) if self.cancelled => {
                            return Err(Error::HistoryObservation("census invalidated"));
                        }
                        Err(error) => return Err(error),
                    }
                    // The page just taken scrolled this pane's own emulator, so
                    // the next one is already damaged: take it in this pass
                    // while the transport still shows the baseline.
                    if pages >= CENSUS_PAGES_PER_PASS
                        || active.census_offset() == before
                        || !self.baseline_holds(&ids, qa.manifest.columns)?
                    {
                        break;
                    }
                    updates = active.terminals[index].next(Duration::ZERO)?;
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
        let Some(snapshot) = crate::core::history_transport::current_snapshot()? else {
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
