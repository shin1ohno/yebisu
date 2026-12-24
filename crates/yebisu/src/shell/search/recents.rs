//! The terminals opened last on this iPad, which search lists first, and the
//! agents whose helpers are folded away, and the hosts whose tabs always fit:
//! one small file, read and written on
//! a background thread like the agent pins (`sidebar/pins.rs`).
use crate::{
    Error, Result,
    app::Smoke,
    board::snapshot,
    core::size_rule,
    shell::{HerdrKind, sidebar::AgentIdentity},
};
use gpui::Context;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{SystemTime, UNIX_EPOCH},
};
use yebisu_parity::jump::Recents;

const FILE: &str = "yebisu-terminals.json";
const PENDING: &str = "yebisu-terminals.pending";
const MAX_FILE: u64 = 256 * 1024;
/// How many folded agents are kept; a longer set keeps its first ones.
const FOLDED: usize = 256;
/// How many hosts can be set to fit.
const FITTED: usize = 256;
/// The longest host or pane name read back, in bytes.
const NAME_BYTES: usize = 512;

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) recents: Recents,
    pub(crate) folded: BTreeSet<AgentIdentity>,
    /// The hosts whose tabs always take this iPad's size (`core/keep.rs`).
    pub(crate) fitted: BTreeSet<String>,
}

fn invalid() -> Error {
    Error::Settings("Invalid list of recent terminals".into())
}

impl Kept {
    fn to_json(&self) -> Value {
        let folded: Vec<Value> = self
            .folded
            .iter()
            .take(FOLDED)
            .map(|id| {
                let kind = match id.kind {
                    HerdrKind::Herdr1 => 1,
                    HerdrKind::Herdr2 => 2,
                };
                json!({"host": id.host, "herdr": kind, "pane": id.pane})
            })
            .collect();
        let fitted: Vec<&String> = self.fitted.iter().take(FITTED).collect();
        json!({"recent": self.recents.to_json(), "folded": folded, "fitted": fitted})
    }

    fn from_json(value: &Value) -> Result<Self> {
        let recents = value.get("recent").ok_or_else(invalid)?;
        let recents = Recents::from_json(recents).map_err(|_| invalid())?;
        let folded = value.get("folded").and_then(Value::as_array);
        let folded = folded
            .into_iter()
            .flatten()
            .take(FOLDED)
            .filter_map(|entry| {
                let text = |key: &str| {
                    let text = entry.get(key)?.as_str()?;
                    (!text.is_empty() && text.len() <= NAME_BYTES).then(|| text.to_owned())
                };
                let kind = match entry.get("herdr")?.as_u64()? {
                    1 => HerdrKind::Herdr1,
                    2 => HerdrKind::Herdr2,
                    _ => return None,
                };
                Some(AgentIdentity {
                    host: text("host")?,
                    kind,
                    pane: text("pane")?,
                })
            })
            .collect();
        let fitted = value.get("fitted").and_then(Value::as_array);
        let fitted = fitted
            .into_iter()
            .flatten()
            .take(FITTED)
            .filter_map(Value::as_str)
            .filter(|host| !host.is_empty() && host.len() <= NAME_BYTES)
            .map(str::to_owned)
            .collect();
        Ok(Self {
            recents,
            folded,
            fitted,
        })
    }

    pub(super) fn load(root: &Path) -> Result<Self> {
        let mut file = match File::open(root.join(FILE)) {
            Ok(file) => file.take(MAX_FILE + 1),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        let value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        Self::from_json(&value)
    }

    pub(super) fn save(&self, root: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(&self.to_json()).map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        fs::create_dir_all(root)?;
        let pending = root.join(PENDING);
        let result = (|| -> Result<()> {
            let mut file = File::create(&pending)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&pending, root.join(FILE))?;
            File::open(root)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(pending);
        }
        result
    }
}

/// Where the file is in its life.
#[derive(Debug, Default)]
enum Store {
    #[default]
    Initial,
    Loading,
    Ready {
        root: PathBuf,
        saved: Kept,
        writing: bool,
    },
    /// Not readable: the list lives until the app ends.
    Unavailable,
}

/// The terminals opened last, and the one noted last.
#[derive(Debug, Default)]
pub(crate) struct RecentState {
    pub(crate) recents: Recents,
    /// The hosts whose tabs always take this iPad's size.
    fitted: BTreeSet<String>,
    /// Host, session or boot, and terminal of the last note.
    noted: Option<(String, String, String)>,
    store: Store,
}

/// The time since 1970 in milliseconds.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

impl Smoke {
    /// Notes the terminal the person works in, however it was opened. Runs on
    /// the app timer and does nothing while the terminal stays the same.
    pub(crate) fn note_recent(&mut self, cx: &mut Context<Self>) {
        self.load_recents(cx);
        if !self.terminal.live.connected || !self.terminal.open {
            return;
        }
        let Some(shown) = snapshot(&self.terminal.live) else {
            return;
        };
        let Some(pane) = shown.focused_pane_id.as_deref() else {
            return;
        };
        let host = self.terminal.reconnect.target.as_str();
        // A Herdr 1 pane id does not outlive its daemon's boot.
        let session = match &self.terminal.core {
            Some(core) => core.name(),
            None => shown.boot_id.as_str(),
        };
        let state = &mut self.shell.search.recent;
        if state
            .noted
            .as_ref()
            .is_some_and(|(h, s, p)| h == host && s == session && p == pane)
        {
            return;
        }
        state.noted = Some((host.to_owned(), session.to_owned(), pane.to_owned()));
        if state.recents.note(host, session, pane, now_ms()).is_ok() {
            self.save_recents(cx);
        }
    }

    /// Nothing of a deleted saved host (#250) stays in the list.
    pub(crate) fn forget_recent_host(&mut self, host: &str, cx: &mut Context<Self>) {
        self.shell.search.recent.recents.forget_host(host);
        if self.shell.search.recent.fitted.remove(host) {
            size_rule(host).store(true, Ordering::Release);
        }
        self.save_recents(cx);
    }

    /// Whether the tabs of the host on the screen keep the size they have on
    /// the computer until this iPad types there.
    pub(crate) fn keeps_computer_size(&self) -> bool {
        size_rule(&self.terminal.reconnect.target).load(Ordering::Acquire)
    }

    /// The setting of the host on the screen. Its open tab follows at once.
    pub(crate) fn set_keeps_computer_size(&mut self, keep: bool, cx: &mut Context<Self>) {
        let host = self.terminal.reconnect.target.clone();
        size_rule(&host).store(keep, Ordering::Release);
        let fitted = &mut self.shell.search.recent.fitted;
        if keep {
            fitted.remove(&host);
        } else {
            fitted.insert(host);
        }
        self.save_recents(cx);
        cx.notify();
    }

    fn load_recents(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.search.recent;
        if !matches!(state.store, Store::Initial) {
            return;
        }
        let root = (!cfg!(all(test, not(target_os = "ios"))))
            .then(sheprd_client::local_path::state_dir)
            .flatten();
        let Some(root) = root else {
            state.store = Store::Unavailable;
            return;
        };
        state.store = Store::Loading;
        let path = root.clone();
        let load = cx
            .background_executor()
            .spawn(async move { Kept::load(&path) });
        cx.spawn(async move |weak, cx| {
            let loaded = load.await;
            let _ = weak.update(cx, |this, cx| {
                match loaded {
                    Ok(kept) => this.adopt_recents(kept, root),
                    Err(error) => {
                        tracing::warn!(%error, "Recent terminals not read");
                        this.shell.search.recent.store = Store::Unavailable;
                    }
                }
                this.save_recents(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes the saved list; what was opened or folded before it was read
    /// stays, newest first.
    fn adopt_recents(&mut self, kept: Kept, root: PathBuf) {
        let state = &mut self.shell.search.recent;
        let mut recents = kept.recents.clone();
        let mut early: Vec<_> = state.recents.iter().cloned().collect();
        early.reverse();
        for item in early {
            let _ = recents.note(&item.host, &item.session, &item.address, item.at_ms);
        }
        state.recents = recents;
        for host in &kept.fitted {
            size_rule(host).store(false, Ordering::Release);
            state.fitted.insert(host.clone());
        }
        self.shell
            .sidebar
            .folded
            .extend(kept.folded.iter().cloned());
        state.store = Store::Ready {
            root,
            saved: kept,
            writing: false,
        };
    }

    /// Writes the list when it changed; one write at a time, and a change
    /// during a write is written after it.
    pub(crate) fn save_recents(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.search.recent;
        let Store::Ready {
            root,
            saved,
            writing,
        } = &mut state.store
        else {
            return;
        };
        let next = Kept {
            recents: state.recents.clone(),
            folded: self.shell.sidebar.folded.clone(),
            fitted: state.fitted.clone(),
        };
        if *writing || *saved == next {
            return;
        }
        *writing = true;
        let root = root.clone();
        let pending = next.clone();
        let save = cx
            .background_executor()
            .spawn(async move { pending.save(&root) });
        cx.spawn(async move |weak, cx| {
            let result = save.await;
            let _ = weak.update(cx, |this, cx| {
                if let Err(error) = &result {
                    tracing::warn!(%error, "Recent terminals not saved");
                }
                if let Store::Ready { saved, writing, .. } = &mut this.shell.search.recent.store {
                    *writing = false;
                    // Also after a failure: the next change writes it all.
                    *saved = next;
                }
                this.save_recents(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "recents_tests.rs"]
mod tests;
