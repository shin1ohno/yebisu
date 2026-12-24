//! The ledger's file, in the app's own settings folder. It is read and
//! written on background threads, one write at a time.
use super::ledger::{Entry, Ledger, News, Sight};
use crate::{
    Error, Result,
    app::Smoke,
    shell::{HerdrKind, sidebar::AgentIdentity, sidebar_status::SidebarStatus},
};
use gpui::Context;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "yebisu-seen.json";
const PENDING: &str = "yebisu-seen.pending";
const MAX_FILE: u64 = 1024 * 1024;
/// More agents than this are not remembered; far above any fleet.
const MAX_AGENTS: usize = 2000;
const VERSION: u64 = 1;

/// Every status with the word the file holds.
const STATUSES: [(SidebarStatus, &str); 6] = [
    (SidebarStatus::NeedsYou, "waits"),
    (SidebarStatus::Error, "error"),
    (SidebarStatus::Working, "working"),
    (SidebarStatus::Done, "done"),
    (SidebarStatus::Idle, "idle"),
    (SidebarStatus::Unknown, "unknown"),
];
const NEWS: [(News, &str); 3] = [
    (News::Waits, "waits"),
    (News::Failed, "failed"),
    (News::Finished, "finished"),
];

fn invalid() -> Error {
    Error::Settings("Invalid record of seen agents".into())
}

const fn herdr(kind: HerdrKind) -> u64 {
    match kind {
        HerdrKind::Herdr1 => 1,
        HerdrKind::Herdr2 => 2,
    }
}

fn kind(value: &Value) -> Option<HerdrKind> {
    match value["herdr"].as_u64()? {
        1 => Some(HerdrKind::Herdr1),
        2 => Some(HerdrKind::Herdr2),
        _ => None,
    }
}

fn word<T: PartialEq + Copy>(table: &[(T, &'static str)], of: T) -> Option<&'static str> {
    table
        .iter()
        .find(|(value, _)| *value == of)
        .map(|(_, w)| *w)
}

fn meaning<T: Copy>(table: &[(T, &str)], word: &str) -> Option<T> {
    table
        .iter()
        .find(|(_, w)| *w == word)
        .map(|(value, _)| *value)
}

fn agent(id: &AgentIdentity, entry: &Entry) -> Option<Value> {
    let sight = &entry.sight;
    Some(json!({
        "host": id.host, "herdr": herdr(id.kind), "pane": id.pane,
        "name": sight.name, "space": sight.space, "app": sight.app,
        "status": word(&STATUSES, sight.status)?, "boot": sight.boot, "seq": sight.seq,
        // JSON numbers are exact only up to 2^53.
        "said": format!("{:016x}", sight.said),
        "news": entry.news.and_then(|news| word(&NEWS, news)),
        "seen": entry.seen, "since": entry.since,
    }))
}

fn entry(value: &Value) -> Option<(AgentIdentity, Entry)> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    let filled = |key: &str| text(key).filter(|text| !text.is_empty());
    let pane = filled("pane")?;
    let id = AgentIdentity {
        host: filled("host")?,
        kind: kind(value)?,
        pane: pane.clone(),
    };
    let sight = Sight {
        pane,
        name: text("name")?,
        space: text("space"),
        app: text("app")?,
        status: meaning(&STATUSES, value["status"].as_str()?)?,
        boot: text("boot")?,
        seq: value["seq"].as_u64()?,
        said: u64::from_str_radix(value["said"].as_str()?, 16).ok()?,
    };
    let news = match value["news"].as_str() {
        Some(word) => Some(meaning(&NEWS, word)?),
        None => None,
    };
    let entry = Entry::restored(
        sight,
        news,
        value["seen"].as_bool()?,
        value["since"].as_u64(),
    );
    Some((id, entry))
}

impl Ledger {
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let file = match File::open(root.join(FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if value["version"].as_u64() != Some(VERSION) {
            return Err(invalid());
        }
        let list = |key: &str| value[key].as_array().ok_or_else(invalid);
        let live = list("hosts")?.iter().map(|host| {
            let name = host["host"].as_str()?.to_owned();
            Some(((name, kind(host)?), host["live"].as_u64()?))
        });
        Ok(Self {
            looked: value["looked"].as_u64(),
            live: live.collect::<Option<_>>().ok_or_else(invalid)?,
            entries: list("agents")?
                .iter()
                .map(entry)
                .collect::<Option<_>>()
                .ok_or_else(invalid)?,
            revision: 0,
        })
    }

    pub(crate) fn save(&self, root: &Path) -> Result<()> {
        let agents = self.entries.iter().take(MAX_AGENTS);
        let record = json!({
            "version": VERSION,
            "looked": self.looked,
            "hosts": self.live.iter().map(|((host, kind), at)| {
                json!({"host": host, "herdr": herdr(*kind), "live": at})
            }).collect::<Vec<_>>(),
            "agents": agents.filter_map(|(id, entry)| agent(id, entry)).collect::<Vec<_>>(),
        });
        let bytes = serde_json::to_vec(&record).map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(invalid());
        }
        fs::create_dir_all(root)?;
        let pending = root.join(PENDING);
        let written = (|| -> Result<()> {
            let mut file = File::create(&pending)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&pending, root.join(FILE))?;
            File::open(root)?.sync_all()?;
            Ok(())
        })();
        if written.is_err() {
            let _ = fs::remove_file(pending);
        }
        written
    }
}

/// Where the ledger's file stands.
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
    /// The ledger is kept in memory only.
    Unavailable,
}

/// The app's own settings folder. Tests write none; the lab uses the folder
/// a job names, so that runs never share one.
fn folder() -> Option<PathBuf> {
    #[cfg(all(test, not(target_os = "ios")))]
    {
        std::env::var_os("YEBISU_UX_STATE")
            .filter(|folder| !folder.is_empty())
            .map(PathBuf::from)
    }
    #[cfg(not(all(test, not(target_os = "ios"))))]
    {
        sheprd_client::local_path::state_dir()
    }
}

impl Smoke {
    /// Whether the ledger may be used: its file was read, or there is none.
    pub(super) fn ledger_ready(&mut self, cx: &mut Context<Self>) -> bool {
        let store = &mut self.shell.digest.store;
        match store {
            Store::Loading => return false,
            Store::Ready { .. } | Store::Unavailable => return true,
            Store::Initial => {}
        }
        let Some(root) = folder() else {
            *store = Store::Unavailable;
            return true;
        };
        *store = Store::Loading;
        let path = root.clone();
        let load = cx
            .background_executor()
            .spawn(async move { Ledger::load(&path) });
        cx.spawn(async move |weak, cx| {
            let loaded = load.await;
            let _ = weak.update(cx, |this, cx| {
                let state = &mut this.shell.digest;
                match loaded {
                    Ok(ledger) => state.ledger = ledger,
                    // Starts over: everything unseen is shown once more.
                    Err(error) => tracing::warn!(%error, "record of seen agents"),
                }
                state.store = Store::Ready {
                    root,
                    saved: state.ledger.revision,
                    writing: false,
                };
                cx.notify();
            });
        })
        .detach();
        false
    }

    /// Writes the ledger when it moved and no write is under way.
    pub(super) fn save_ledger(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.digest;
        let Store::Ready {
            root,
            saved,
            writing,
        } = &mut state.store
        else {
            return;
        };
        let revision = state.ledger.revision;
        if *writing || *saved == revision {
            return;
        }
        *writing = true;
        let (root, ledger) = (root.clone(), state.ledger.clone());
        let save = cx
            .background_executor()
            .spawn(async move { ledger.save(&root) });
        cx.spawn(async move |weak, cx| {
            let result = save.await;
            let _ = weak.update(cx, |this, cx| {
                if let Err(error) = result {
                    tracing::warn!(%error, "record of seen agents");
                }
                if let Store::Ready { saved, writing, .. } = &mut this.shell.digest.store {
                    *writing = false;
                    // A failed write is tried again with the next change.
                    *saved = revision;
                }
                this.save_ledger(cx);
            });
        })
        .detach();
    }
}
