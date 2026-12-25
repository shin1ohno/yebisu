//! Cold-launch restore (owner decision 2026-11-25): a new process reopens the
//! connections the last one had open, the shown one and the hidden ones, the
//! same scope as a background return (`reconnect.rs`). `Return: Automatic`
//! dials each once; `Return: Tap reconnect` only shows the saved terminal,
//! which waits for Reconnect. A failure shows its reason and waits for
//! Reconnect; a saved Herdr 2 space that is gone opens `default` with a
//! notice. Saved hosts are the only destinations: an entry for a host that is
//! no longer saved is dropped.
//!
//! The record is written off the UI thread whenever what is open changes
//! while the app is active (`store::Writer`), so a process that is suspended
//! and killed has already left it. A launch with no record, or one that
//! cannot be read, opens Herdr 2 `default` instead (`no_record.rs`).
//! A launch after one that did not finish only shows the saved terminal, as
//! under `Return: Tap reconnect` (`guard.rs`).
mod auto_connect;
mod guard;
mod no_record;
mod store;

use crate::{
    actions::KeyStatus,
    app::Smoke,
    shell::{HerdrKind, herdr2_frame::HERDR2_SESSION},
};
use gpui::{AppLifecyclePhase, Context, Subscription};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    time::{Duration, Instant},
};

/// The status of a restored terminal that waits for Reconnect.
pub(crate) const TAP_RECONNECT: &str = "Not connected · tap Reconnect";
/// The same after a launch that crashed, froze or was killed (`guard.rs`).
pub(crate) const UNFINISHED: &str = "The last launch did not finish · tap Reconnect";

/// The most a quit waits for the disk; GPUI ends the wait after 200 ms.
const QUIT_WAIT: Duration = Duration::from_millis(150);

/// What was open: the shown terminal, then the hidden ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) selected: Option<Entry>,
    pub(crate) others: Vec<Entry>,
}

/// One connection: a saved host, its Herdr and, for Herdr 2, the space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) host: String,
    pub(crate) kind: HerdrKind,
    pub(crate) space: Option<String>,
}

#[derive(Default)]
enum Phase {
    /// Not started: host tests and QA fixtures neither restore nor write.
    #[default]
    Idle,
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    Loading,
    Loaded(Option<Record>),
    Done,
}

/// Where a restored Herdr 2 space goes once its host has listed its spaces.
#[derive(Clone, Copy)]
enum Place {
    /// The shown terminal, while the user has not moved on (`board.selection`).
    Selected(u64),
    Hidden,
}

#[cfg(test)]
type SpaceProbe = dyn Fn(&str) -> crate::Result<BTreeSet<String>> + Send + Sync;

#[derive(Default)]
pub(crate) struct LaunchRestore {
    phase: Phase,
    /// The record last handed to the writer.
    written: Option<Record>,
    writer: Option<store::Writer>,
    pub(crate) guard: guard::Guard,
    /// The app is not in front: its last phase but Foreground is not Active.
    pub(crate) away: bool,
    /// Keeps an app that was left running until its record is read.
    loading: Option<store::Hold>,
    /// `launch_quit`; ends with the view.
    _quit: Option<Subscription>,
    /// Space checks still running: the record is not rewritten meanwhile.
    pending: usize,
    /// Hosts asked which servers answer (`auto_connect.rs`), one at a time.
    probing: BTreeSet<String>,
    #[cfg(test)]
    background: Option<fn() -> Option<store::Hold>>,
    #[cfg(test)]
    pub(crate) probe: Option<std::sync::Arc<SpaceProbe>>,
    #[cfg(test)]
    pub(crate) running_probe: Option<std::sync::Arc<SpaceProbe>>,
}

impl LaunchRestore {
    #[cfg(test)]
    pub(crate) fn loaded(record: Option<Record>) -> Self {
        Self {
            phase: Phase::Loaded(record),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn written(&self) -> Option<&Record> {
        self.written.as_ref()
    }
}

/// A Simulator QA launch drives its own fixture; a record left by an earlier
/// QA run in the same container must not reopen anything under it.
pub(crate) fn qa_launch() -> bool {
    cfg!(all(target_os = "ios", target_abi = "sim"))
        && qa_environment(std::env::vars_os().map(|(key, _)| key))
}

/// Every XCTest launch sets a `YEBISU_` key, and not every set has a
/// `_QA` one (EditMenuQA: `YEBISU_QA_AX`, `YEBISU_SMOKE_OBSERVE`,
/// `YEBISU_SH1_152_CASE`). `scripts/ios/sim.sh` sets none, so a manual
/// Simulator launch still restores.
fn qa_environment(keys: impl IntoIterator<Item = std::ffi::OsString>) -> bool {
    keys.into_iter()
        .any(|key| key.to_str().is_some_and(|key| key.starts_with("YEBISU_")))
}

/// A record that cannot be read counts as no record: the launch opens
/// `default` (`no_record.rs`) rather than nothing.
fn usable(result: crate::Result<Option<Record>>) -> Option<Record> {
    result
        .inspect_err(|error| tracing::warn!(%error, "launch record unreadable"))
        .ok()
        .flatten()
}

#[cfg(target_os = "ios")]
fn hold() -> Option<store::Hold> {
    herdr_uikit::BackgroundTask::begin("Ending the launch watch")
        .map(|task| Box::new(task) as store::Hold)
}

#[cfg(not(target_os = "ios"))]
fn hold() -> Option<store::Hold> {
    None
}

fn probe_spaces(
    host: &str,
    #[cfg_attr(not(target_os = "ios"), allow(unused_variables))] wanted: Option<&str>,
) -> crate::Result<BTreeSet<String>> {
    #[cfg(target_os = "ios")]
    {
        crate::core::probe_spaces(host, wanted)
    }
    #[cfg(not(target_os = "ios"))]
    {
        Err(crate::Error::Ssh(format!(
            "SSH unavailable in host test: {host}"
        )))
    }
}

impl Smoke {
    /// Launch: read the record off the UI thread (`app.rs`, with `Job::Load`).
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn start_launch_restore(&mut self, cx: &mut Context<Self>) {
        if qa_launch() {
            return;
        }
        let Some(root) = sheprd_client::local_path::state_dir() else {
            return;
        };
        self.launch_from(root, cx);
    }

    fn launch_from(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.launch.phase = Phase::Loading;
        self.launch._quit = Some(cx.on_app_quit(Self::launch_quit));
        match store::Writer::start(root.clone()) {
            Ok(writer) => self.launch.writer = Some(writer),
            Err(error) => tracing::warn!(%error, "launch record writer"),
        }
        let read = cx
            .background_executor()
            .spawn(async move { (store::begin(&root), store::load(&root)) });
        cx.spawn(async move |weak, cx| {
            let (unfinished, result) = read.await;
            let _ = weak.update(cx, |this, _| {
                this.launch.guard = guard::Guard::started(unfinished);
                this.launch.phase = Phase::Loaded(usable(result));
                // Left while the record was read: no phase follows until Active.
                let loading = this.launch.loading.take();
                if this.launch.away {
                    this.launch_lifecycle(AppLifecyclePhase::Background);
                }
                drop(loading);
            });
        })
        .detach();
    }

    /// Every poll (`poll_terminal`): restore once both the saved hosts and the
    /// Return setting are known, then keep the record current.
    pub(crate) fn poll_launch_restore(&mut self, cx: &mut Context<Self>) {
        self.note_before_demo();
        self.poll_launch_restore_at(Instant::now(), cx);
    }

    fn poll_launch_restore_at(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.terminal.reconnect.suspended {
            return;
        }
        if matches!(self.launch.phase, Phase::Done) {
            let shown = guard::Shown {
                connected: self.saved_host_live(),
                hidden: self
                    .board
                    .hidden
                    .values()
                    .chain(self.board.hidden_core.values())
                    .filter(|view| view.live.connected)
                    .count(),
            };
            let LaunchRestore { guard, writer, .. } = &mut self.launch;
            guard.poll(now, shown, writer.as_ref());
        }
        match &self.launch.phase {
            Phase::Loaded(_) if self.launch_inputs_ready() => {
                let Phase::Loaded(record) = std::mem::replace(&mut self.launch.phase, Phase::Done)
                else {
                    return;
                };
                match record {
                    Some(record) => {
                        // A space the record reopens is the user's, never the pick.
                        let restored = record
                            .selected
                            .iter()
                            .chain(&record.others)
                            .filter(|entry| entry.kind == HerdrKind::Herdr2)
                            .map(|entry| entry.host.clone())
                            .collect();
                        self.restore_launch(record, cx);
                        self.auto_connect_hosts(&restored, cx);
                    }
                    None => self.open_default_spaces(cx),
                }
            }
            Phase::Done if self.launch.pending == 0 => self.save_launch_snapshot(),
            _ => {}
        }
    }

    /// Whether the shown terminal works and says that the saved ones may be
    /// opened again: the demo runs in the app and says nothing about them.
    fn saved_host_live(&self) -> bool {
        self.terminal.live.connected && !crate::shell::demo::is(&self.terminal.reconnect.target)
    }

    /// Every scene phase (`reconnect.rs`): leaving the app is no crash.
    pub(crate) fn launch_lifecycle(&mut self, phase: AppLifecyclePhase) {
        let connected = self.saved_host_live();
        #[cfg(test)]
        let hold = self.launch.background.unwrap_or(hold);
        match phase {
            AppLifecyclePhase::Active => {
                self.launch.away = false;
                self.launch.loading = None;
                let LaunchRestore { guard, writer, .. } = &mut self.launch;
                guard.back(writer.as_ref());
            }
            AppLifecyclePhase::Foreground => {}
            AppLifecyclePhase::Inactive
            | AppLifecyclePhase::Background
            | AppLifecyclePhase::Disconnected => {
                self.launch.away = true;
                if matches!(self.launch.phase, Phase::Loading) && self.launch.loading.is_none() {
                    self.launch.loading = hold();
                }
                let LaunchRestore { guard, writer, .. } = &mut self.launch;
                guard.leave(connected, writer.as_ref(), hold);
            }
        }
    }

    /// The process ends when this is done: a quit from the front has no phase
    /// before it. The mark goes first, with a bounded wait.
    fn launch_quit(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        let (gone, wait) = std::sync::mpsc::channel::<()>();
        let hold = move || Some(Box::new(gone) as store::Hold);
        let LaunchRestore {
            phase,
            guard,
            writer,
            ..
        } = &mut self.launch;
        if let (Phase::Loading, Some(writer)) = (phase, writer.as_ref()) {
            writer.mark(false, hold());
        } else {
            guard.leave(false, writer.as_ref(), hold);
        }
        // Ends when the writer lets `gone` go.
        cx.background_executor().spawn(async move {
            let _ = wait.recv_timeout(QUIT_WAIT);
        })
    }

    /// `Return: Automatic`, unless the last launch did not finish.
    fn launch_dials(&self) -> bool {
        self.terminal.reconnect.automatic && !self.launch.guard.holds()
    }

    /// The launch is over and may ask hosts nobody tapped.
    pub(crate) fn launch_may_ask(&self) -> bool {
        matches!(self.launch.phase, Phase::Done) && self.launch_dials()
    }

    /// Hosts that could not be read are not "no hosts": a restore, and the
    /// record written after it, would lose everything that was open.
    fn launch_inputs_ready(&self) -> bool {
        self.setup.loaded
            && !self.setup.load_failed
            && !self.setup.busy
            && self
                .settings
                .as_ref()
                .is_none_or(crate::settings::SettingsHost::loaded)
    }

    fn save_launch_snapshot(&mut self) {
        let record = self.launch_snapshot();
        if self.launch.written.as_ref() == Some(&record) {
            return;
        }
        if let Some(writer) = &self.launch.writer {
            writer.send(record.clone());
        }
        self.launch.written = Some(record);
    }

    /// The terminal on screen, when its host is saved.
    pub(crate) fn shown_entry(&self) -> Option<Entry> {
        let target = self.terminal.reconnect.target.as_str();
        let saved = self.setup.hosts.iter().any(|saved| saved == target);
        (self.terminal.open && saved).then(|| {
            let kind = self.terminal.herdr_kind();
            Entry {
                host: target.to_owned(),
                kind,
                space: (kind == HerdrKind::Herdr2).then(|| {
                    self.terminal.core.as_ref().map_or_else(
                        || self.shell.herdr2.selected_session(target).to_owned(),
                        |core| core.name().to_owned(),
                    )
                }),
            }
        })
    }

    /// What is open now, limited to saved hosts.
    pub(crate) fn launch_snapshot(&self) -> Record {
        let saved = |host: &str| self.setup.hosts.iter().any(|saved| saved == host);
        let selected = if crate::shell::demo::is(&self.terminal.reconnect.target) {
            // The demo is no part of the record: the host under it stays.
            self.shell.demo.before().filter(|entry| saved(&entry.host))
        } else {
            self.shown_entry()
        };
        let herdr1 = self.board.hidden.keys().map(|host| Entry {
            host: host.clone(),
            kind: HerdrKind::Herdr1,
            space: None,
        });
        let herdr2 = self.board.hidden_core.iter().filter_map(|(host, view)| {
            // Asked again at the next launch, not reopened blindly.
            if view.auto_connected {
                return None;
            }
            let space = view.core.as_ref().map_or_else(
                || view.reconnect.core_session_on_return.clone(),
                |core| Some(core.name().to_owned()),
            )?;
            Some(Entry {
                host: host.clone(),
                kind: HerdrKind::Herdr2,
                space: Some(space),
            })
        });
        let others = herdr1
            .chain(herdr2)
            .filter(|entry| saved(&entry.host))
            .filter(|entry| {
                selected.as_ref().is_none_or(|shown| {
                    (shown.host.as_str(), shown.kind) != (&entry.host, entry.kind)
                })
            })
            .collect();
        Record { selected, others }
    }

    fn restore_launch(&mut self, record: Record, cx: &mut Context<Self>) {
        // The user opened or is adding a host before the record was usable.
        if self.terminal.open || self.shell.hosts_sheet.add.is_some() {
            return;
        }
        let saved = |entry: &Entry| self.setup.hosts.contains(&entry.host);
        let selected = record.selected.filter(saved);
        let others = record.others.into_iter().filter(saved).collect::<Vec<_>>();
        let automatic = self.launch_dials();
        self.observation.record(serde_json::json!({
            "kind": "launch-restore", "automatic": automatic,
            "selected": selected.as_ref().map(|entry| entry.host.clone()),
            "others": others.len(),
        }));
        if let Some(entry) = selected {
            self.shell.hosts_sheet.close();
            self.restore_selected(entry, automatic, cx);
        }
        if !automatic {
            return;
        }
        for entry in others {
            match entry.kind {
                HerdrKind::Herdr1 => self.start_herdr1_connection(entry.host, cx),
                HerdrKind::Herdr2 => {
                    let space = entry.space.unwrap_or_else(|| HERDR2_SESSION.to_owned());
                    self.restore_space(entry.host, space, Place::Hidden, cx);
                }
            }
        }
        cx.notify();
    }

    fn restore_selected(&mut self, entry: Entry, automatic: bool, cx: &mut Context<Self>) {
        let Entry { host, kind, space } = entry;
        if kind == HerdrKind::Herdr2 {
            let space = space.unwrap_or_else(|| HERDR2_SESSION.to_owned());
            // Reconnect (`connect_core`) reopens this space, not `default`.
            self.shell.herdr2.confirm_session(&host, &space);
            self.select_host_kind(&host, kind);
            if automatic {
                self.terminal.live.status = format!("Opening space {space}…");
                self.restore_space(host, space, Place::Selected(self.board.selection), cx);
            } else {
                self.terminal.live.status = self.waiting_status().into();
            }
            return;
        }
        self.select_host_kind(&host, kind);
        if automatic {
            self.start_herdr1_connection(host, cx);
        } else {
            self.terminal.live.status = self.waiting_status().into();
        }
    }

    fn waiting_status(&self) -> &'static str {
        if self.terminal.reconnect.automatic && self.launch.guard.holds() {
            UNFINISHED
        } else {
            TAP_RECONNECT
        }
    }

    /// `default` always opens; another space first has its host list its
    /// spaces, because connecting to a name that is gone would make a new,
    /// empty space under it.
    fn restore_space(&mut self, host: String, space: String, place: Place, cx: &mut Context<Self>) {
        if space == HERDR2_SESSION {
            self.open_restored_space(&host, space, None, place, cx);
            return;
        }
        let listed = self.list_spaces(&host, Some(&space), cx);
        cx.spawn(async move |weak, cx| {
            let listed = listed.await;
            let _ = weak.update(cx, |this, cx| {
                this.launch.pending = this.launch.pending.saturating_sub(1);
                match listed {
                    Ok(spaces) if spaces.contains(&space) => {
                        this.open_restored_space(&host, space, None, place, cx);
                    }
                    Ok(_) => {
                        this.shell.herdr2.forget_session(&host, &space);
                        this.shell.herdr2.confirm_session(&host, HERDR2_SESSION);
                        let notice = format!("Space {space} is gone · opened {HERDR2_SESSION}");
                        this.open_restored_space(
                            &host,
                            HERDR2_SESSION.to_owned(),
                            Some(notice),
                            place,
                            cx,
                        );
                    }
                    Err(error) => this.fail_restored_space(&host, &space, &error, place),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The spaces `host` lists, read off the UI thread; `wanted` as in
    /// `core::probe_spaces`. The record is not
    /// rewritten until the caller handles the answer and lowers `pending`.
    fn list_spaces(
        &mut self,
        host: &str,
        wanted: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::Task<crate::Result<BTreeSet<String>>> {
        #[cfg(test)]
        let probe = self.launch.probe.clone();
        let host = host.to_owned();
        let wanted = wanted.map(str::to_owned);
        self.launch.pending += 1;
        cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(probe) = probe {
                return probe(&host);
            }
            probe_spaces(&host, wanted.as_deref())
        })
    }

    fn still_waiting(&self, host: &str, place: Place) -> bool {
        match place {
            Place::Selected(selection) => {
                self.board.selection == selection
                    && self.terminal.reconnect.target == host
                    && self.terminal.core_mode
                    && self.terminal.core.is_none()
            }
            Place::Hidden => {
                !(self.terminal.reconnect.target == host && self.terminal.core_mode)
                    && self
                        .board
                        .hidden_core
                        .get(host)
                        .is_none_or(|view| view.core.is_none())
            }
        }
    }

    fn open_restored_space(
        &mut self,
        host: &str,
        space: String,
        notice: Option<String>,
        place: Place,
        cx: &mut Context<Self>,
    ) {
        if !self.still_waiting(host, place) {
            return;
        }
        match place {
            Place::Selected(_) => {
                if self
                    .connect_named_core(host.to_owned(), space, None, cx)
                    .is_ok()
                    && let Some(text) = notice
                {
                    self.actions.key_status =
                        Some(KeyStatus::new(text, &self.terminal, self.board.selection));
                }
            }
            Place::Hidden => {
                self.board.hidden_core.entry(host.to_owned()).or_default();
                self.resume_hidden_core(host.to_owned(), space, cx);
                if let (Some(text), Some(view)) = (notice, self.board.hidden_core.get_mut(host)) {
                    view.live.status = text;
                }
            }
        }
    }

    fn fail_restored_space(&mut self, host: &str, space: &str, error: &crate::Error, place: Place) {
        if !self.still_waiting(host, place) {
            return;
        }
        let reason = format!("Space {space} not restored: {error}");
        match place {
            Place::Selected(_) => self.terminal.live.status = reason,
            Place::Hidden => {
                let view = self.board.hidden_core.entry(host.to_owned()).or_default();
                view.core_mode = true;
                view.reconnect.target = host.to_owned();
                // Kept in the record while the app stays active.
                view.reconnect.core_session_on_return = Some(space.to_owned());
                view.live.status = reason;
            }
        }
    }
}

#[cfg(test)]
#[path = "launch_restore_tests.rs"]
mod tests;
