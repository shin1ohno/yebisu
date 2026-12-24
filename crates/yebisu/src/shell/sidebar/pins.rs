//! Agent pins are scoped to a host, Herdr kind, daemon and pane. The daemon is
//! Herdr 1's boot, or the id of the Herdr 2 core that runs the session: that
//! one stays the same over a reconnect, a drawn row's boot does not.
//!
//! Herdr's clients share a Herdr 2 pin as the terminal's `herdr.pinned` label.
//! yebisu reads it; the pinned client has no call to write it, so a pin or an
//! unpin made here is kept on this iPad and wins over the label.
use super::{AgentIdentity, HerdrKind};
use crate::{
    Error, Result,
    app::Smoke,
    shell::{herdr2_frame::session::split_pane_identity, inbox::actions::AgentTarget},
};
use gpui::Context;
use serde_json::Value;
use sheprd_client::protocol::ClientShellSnapshot;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

/// The two marks an agent can have, each with a file and rules of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shelf {
    Pins,
    /// Agents whose alerts are silent (herdr-app #1601).
    Mutes,
}

impl Shelf {
    fn file(self) -> &'static str {
        match self {
            Self::Pins => "yebisu-agent-pins",
            Self::Mutes => "yebisu-agent-mutes",
        }
    }
}
const MAX_FILE: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pin {
    id: AgentIdentity,
    boot: String,
    /// Unpinned here although the shared label pins it.
    off: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Pins {
    newest_first: Vec<Pin>,
    revision: u64,
    /// The connected Herdr 2 sessions; not kept in the file.
    cores: BTreeMap<(String, String), CorePins>,
}

/// What one Herdr 2 session said last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CorePins {
    pub(crate) core_id: String,
    /// Every listed terminal, and whether its shared label pins it.
    pub(crate) terminals: BTreeMap<String, bool>,
}

impl Pins {
    /// An agent's place: the pins made here, newest first, then the shared
    /// ones by address.
    pub(crate) fn index(&self, id: &AgentIdentity, boot: &str) -> Option<usize> {
        let (scope, shared) = match id.kind {
            HerdrKind::Herdr1 => (boot, None),
            HerdrKind::Herdr2 => {
                let (session, address) = split_pane_identity(&id.pane);
                let core = self.cores.get(&(id.host.clone(), session.to_owned()))?;
                let label = core.terminals.get(address).is_some_and(|pinned| *pinned);
                let before = core.terminals.keys().take_while(|at| *at != address);
                let place = self.newest_first.len() + before.count();
                (core.core_id.as_str(), label.then_some(place))
            }
        };
        match self.own(id, scope) {
            Some(index) => (!self.newest_first[index].off).then_some(index),
            None => shared,
        }
    }

    /// The entry this iPad keeps for an agent, a pin or an unpin.
    fn own(&self, id: &AgentIdentity, scope: &str) -> Option<usize> {
        self.newest_first
            .iter()
            .position(|p| p.id == *id && p.boot == scope)
    }

    /// Pins or unpins; false for a Herdr 2 agent whose core is not known.
    pub(crate) fn toggle(&mut self, id: AgentIdentity, boot: String) -> bool {
        let pinned = self.index(&id, &boot).is_some();
        let (scope, label) = match id.kind {
            HerdrKind::Herdr1 => (boot, false),
            HerdrKind::Herdr2 => {
                let (session, address) = split_pane_identity(&id.pane);
                let key = (id.host.clone(), session.to_owned());
                let Some(core) = self.cores.get(&key).filter(|c| !c.core_id.is_empty()) else {
                    return false;
                };
                let label = core.terminals.get(address).copied().unwrap_or(false);
                (core.core_id.clone(), label)
            }
        };
        if let Some(index) = self.own(&id, &scope) {
            self.newest_first.remove(index);
        }
        // The label alone gives the wanted answer when the two agree.
        if pinned == label {
            let entry = Pin {
                id,
                boot: scope,
                off: pinned,
            };
            self.newest_first.insert(0, entry);
        }
        self.revision += 1;
        true
    }

    /// Takes what the Herdr 2 sessions of every host say now, and drops what
    /// this iPad kept for terminals that are gone. A session that is not
    /// connected keeps its entries.
    pub(crate) fn take_cores(&mut self, cores: BTreeMap<(String, String), CorePins>) {
        if self.cores == cores {
            return;
        }
        let len = self.newest_first.len();
        self.newest_first.retain(|pin| {
            let (session, address) = split_pane_identity(&pin.id.pane);
            let key = (pin.id.host.clone(), session.to_owned());
            let core = cores.get(&key).filter(|core| !core.core_id.is_empty());
            pin.id.kind != HerdrKind::Herdr2
                || core.is_none_or(|core| {
                    let label = core.terminals.get(address);
                    core.core_id == pin.boot && label.is_some_and(|label| *label || !pin.off)
                })
        });
        self.revision += u64::from(self.newest_first.len() != len);
        self.cores = cores;
    }

    /// Drops every pin of a deleted saved host (#250).
    pub(super) fn forget_host(&mut self, host: &str) {
        let len = self.newest_first.len();
        self.newest_first.retain(|pin| pin.id.host != host);
        self.revision += u64::from(self.newest_first.len() != len);
    }

    pub(super) fn reconcile(&mut self, host: &str, snapshot: &ClientShellSnapshot) {
        let len = self.newest_first.len();
        self.newest_first.retain(|pin| {
            pin.id.host != host
                || pin.id.kind != HerdrKind::Herdr1
                || (pin.boot == snapshot.boot_id
                    && snapshot
                        .panes
                        .iter()
                        .any(|pane| pane.pane_id == pin.id.pane))
        });
        self.revision += u64::from(self.newest_first.len() != len);
    }

    fn load(root: &Path, shelf: Shelf) -> Result<Self> {
        let path = root.join(format!("{}.json", shelf.file()));
        let mut file = match File::open(path) {
            Ok(file) => file.take(MAX_FILE + 1),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        let pins: Vec<Value> = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        let mut newest_first = Vec::with_capacity(pins.len());
        for pin in pins {
            let string = |key| {
                pin[key]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .ok_or_else(invalid)
            };
            let kind = match pin["herdr"].as_u64() {
                Some(1) => HerdrKind::Herdr1,
                Some(2) => HerdrKind::Herdr2,
                _ => return Err(invalid()),
            };
            let id = AgentIdentity {
                host: string("host")?,
                kind,
                pane: string("pane")?,
            };
            newest_first.push(Pin {
                id,
                boot: string("boot")?,
                off: pin["off"].as_bool().unwrap_or(false),
            });
        }
        Ok(Self {
            newest_first,
            ..Self::default()
        })
    }

    fn save(&self, root: &Path, shelf: Shelf) -> Result<()> {
        let records = self
            .newest_first
            .iter()
            .map(|pin| {
                let kind = match pin.id.kind {
                    HerdrKind::Herdr1 => 1,
                    HerdrKind::Herdr2 => 2,
                };
                let mut record = serde_json::json!({
                    "host": pin.id.host, "herdr": kind, "pane": pin.id.pane, "boot": pin.boot,
                });
                if pin.off {
                    record["off"] = true.into();
                }
                record
            })
            .collect::<Vec<_>>();
        let bytes = serde_json::to_vec(&records).map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        let file = format!("{}.json", shelf.file());
        let pending = format!("{}.pending", shelf.file());
        Ok(crate::persist::write_atomic(root, &file, &pending, &bytes)?)
    }
}

fn invalid() -> Error {
    Error::Settings("Invalid sidebar pin data".into())
}

#[derive(Debug, Default)]
pub(super) enum Store {
    #[default]
    Initial,
    Loading,
    Ready {
        root: PathBuf,
        saved: u64,
        writing: bool,
    },
    Unavailable,
}

impl Smoke {
    /// Keeps pins loaded and reconciled even while the sidebar header is hidden.
    pub(crate) fn load_sidebar_agent_pins(&mut self, cx: &mut Context<Self>) {
        self.flush_sidebar_pins(cx);
    }

    pub(crate) fn toggle_sidebar_agent_pin(
        &mut self,
        id: AgentIdentity,
        boot: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.toggle_agent_mark(Shelf::Pins, id, boot, generation, cx)
    }

    /// Pins or unpins, mutes or unmutes an agent.
    pub(crate) fn toggle_agent_mark(
        &mut self,
        shelf: Shelf,
        id: AgentIdentity,
        boot: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let target = AgentTarget {
            epoch: self.agent_epoch(&id),
            id,
            boot: boot.to_owned(),
            generation,
        };
        if !self.agent_target_current(&target) {
            return Err(Error::NativeMenu("Agent pane changed; reopen the menu"));
        }
        let (marks, store) = self.shell.sidebar.shelf(shelf);
        if !cfg!(all(test, not(target_os = "ios"))) && !matches!(store, Store::Ready { .. }) {
            return Err(Error::NativeMenu("Sidebar pins are unavailable"));
        }
        if !marks.borrow_mut().toggle(target.id, target.boot) {
            return Err(Error::NativeMenu("Herdr 2 session not listed yet"));
        }
        self.flush_sidebar_pins(cx);
        self.redraw_inbox(cx);
        cx.notify();
        Ok(())
    }

    /// A deleted saved host (#250): the sidebar forgets it and the pin file
    /// is rewritten without its pins.
    pub(crate) fn forget_sidebar_host(&mut self, host: &str, cx: &mut Context<Self>) {
        self.shell.sidebar.forget_host(host);
        self.forget_recent_host(host, cx);
        self.forget_inbox_host(host, cx);
        self.flush_sidebar_pins(cx);
    }

    /// A file that could not be read is never written over.
    fn sidebar_marks_loaded(&mut self, shelf: Shelf, root: PathBuf, result: Result<Pins>) {
        let (marks, store) = self.shell.sidebar.shelf(shelf);
        match result {
            Ok(mut loaded) => {
                let cores = std::mem::take(&mut marks.borrow_mut().cores);
                loaded.take_cores(cores);
                marks.replace(loaded);
                *store = Store::Ready {
                    root,
                    saved: 0,
                    writing: false,
                };
            }
            Err(error) => {
                *store = Store::Unavailable;
                self.terminal.live.status = error.to_string();
            }
        }
    }

    pub(super) fn flush_sidebar_pins(&mut self, cx: &mut Context<Self>) {
        self.flush_shelf(Shelf::Pins, cx);
        self.flush_shelf(Shelf::Mutes, cx);
    }

    fn flush_shelf(&mut self, shelf: Shelf, cx: &mut Context<Self>) {
        let (marks, store) = self.shell.sidebar.shelf(shelf);
        match store {
            Store::Initial => {
                if cfg!(all(test, not(target_os = "ios"))) {
                    *store = Store::Unavailable;
                    return;
                }
                let Some(root) = sheprd_client::local_path::state_dir() else {
                    *store = Store::Unavailable;
                    return;
                };
                *store = Store::Loading;
                let path = root.clone();
                let load = cx
                    .background_executor()
                    .spawn(async move { Pins::load(&path, shelf) });
                cx.spawn(async move |weak, cx| {
                    let result = load.await;
                    let _ = weak.update(cx, |this, cx| {
                        this.sidebar_marks_loaded(shelf, root, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            Store::Ready {
                root,
                saved,
                writing,
            } => {
                let pins = marks.borrow();
                if *writing || *saved == pins.revision {
                    return;
                }
                *writing = true;
                let root = root.clone();
                let revision = pins.revision;
                let pending = pins.clone();
                let save = cx
                    .background_executor()
                    .spawn(async move { pending.save(&root, shelf) });
                cx.spawn(async move |weak, cx| {
                    let result = save.await;
                    let _ = weak.update(cx, |this, cx| {
                        if let Store::Ready { saved, writing, .. } =
                            this.shell.sidebar.shelf(shelf).1
                        {
                            *writing = false;
                            // A further edit schedules another write even if this one failed.
                            *saved = revision;
                        }
                        if let Err(error) = result {
                            this.terminal.live.status = error.to_string();
                        }
                        this.flush_shelf(shelf, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            Store::Loading | Store::Unavailable => {}
        }
    }
}

#[cfg(test)]
#[path = "pins_tests.rs"]
mod tests;
