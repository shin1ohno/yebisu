//! "Hide on this iPad" for the space rows of a Herdr 2 host that cannot be
//! reached (herdr-app#497). Closing a space needs its core; putting its row
//! away does not. The choice is this iPad's: nothing is sent to the host, no
//! document is written, and a reconnect does not bring the row back. The
//! host row's menu shows the hidden spaces again.
//!
//! An agent in a hidden space stays in AGENTS while its host is connected: it
//! may need the user.
use super::session::{offline_target, split_space_identity};
use crate::{
    Error, Result,
    app::Smoke,
    core::UNPLACED,
    shell::{
        HerdrKind,
        host_menus::{HostMenuItem, MenuEntry, MenuItemId, SpaceMenuItem},
        sidebar::long_press::PressedRow,
    },
};
use gpui::Context;
use std::{
    fs,
    io::{ErrorKind, Read as _},
    path::{Path, PathBuf},
};

const FILE: &str = "yebisu-hidden-spaces.json";
const PENDING: &str = "yebisu-hidden-spaces.pending";
const MAX_FILE: u64 = 256 * 1024;
/// The oldest hidden row comes back when more are hidden.
const MAX_SPACES: usize = 128;
/// A host and a space id; longer ones are not kept.
const MAX_BYTES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Hidden {
    host: String,
    space: String,
}

impl Hidden {
    fn new(host: &str, space: &str) -> Option<Self> {
        let valid = |text: &str| !text.is_empty() && text.len() <= MAX_BYTES;
        (valid(host) && valid(space)).then(|| Self {
            host: host.to_owned(),
            space: space.to_owned(),
        })
    }
}

#[derive(Debug, Default)]
pub(crate) struct HiddenSpaces {
    /// Oldest first.
    spaces: Vec<Hidden>,
    /// Where they are kept; none in host tests until one is opened.
    root: Option<PathBuf>,
    /// A write runs; `changed` asks for another after it.
    writing: bool,
    changed: bool,
}

impl HiddenSpaces {
    pub(crate) fn hides(&self, host: &str, space: &str) -> bool {
        self.spaces
            .iter()
            .any(|hidden| hidden.host == host && hidden.space == space)
    }

    fn any_of(&self, host: &str) -> bool {
        self.spaces.iter().any(|hidden| hidden.host == host)
    }

    fn hide(&mut self, hidden: Hidden) {
        self.spaces.retain(|other| *other != hidden);
        self.spaces.push(hidden);
        let extra = self.spaces.len().saturating_sub(MAX_SPACES);
        self.spaces.drain(..extra);
        self.changed = true;
    }

    fn show(&mut self, host: &str) {
        let count = self.spaces.len();
        self.spaces.retain(|hidden| hidden.host != host);
        self.changed |= self.spaces.len() != count;
    }
}

fn invalid() -> Error {
    Error::Settings("Invalid hidden space data".into())
}

fn load(root: &Path) -> Result<Vec<Hidden>> {
    let mut bytes = Vec::new();
    match fs::File::open(root.join(FILE)) {
        Ok(file) => file.take(MAX_FILE + 1).read_to_end(&mut bytes)?,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    if bytes.len() as u64 > MAX_FILE {
        return Err(invalid());
    }
    let rows: Vec<(String, String)> = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if rows.len() > MAX_SPACES {
        return Err(invalid());
    }
    rows.iter()
        .map(|(host, space)| Hidden::new(host, space).ok_or_else(invalid))
        .collect()
}

fn save(root: &Path, spaces: &[Hidden]) -> Result<()> {
    let rows: Vec<_> = spaces
        .iter()
        .map(|hidden| (&hidden.host, &hidden.space))
        .collect();
    let bytes = serde_json::to_vec(&rows).map_err(|_| invalid())?;
    crate::persist::write_atomic(root, FILE, PENDING, &bytes)?;
    Ok(())
}

impl Smoke {
    /// Launch: read the hidden spaces off the UI thread (`app.rs`).
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn read_hidden_spaces(&mut self, cx: &mut Context<Self>) {
        if crate::launch_restore::qa_launch() {
            return;
        }
        if let Some(root) = sheprd_client::local_path::state_dir() {
            self.open_hidden_spaces(root, cx);
        }
    }

    pub(super) fn open_hidden_spaces(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let path = root.clone();
        let read = cx.background_executor().spawn(async move { load(&path) });
        cx.spawn(async move |weak, cx| {
            let read = read.await;
            let _ = weak.update(cx, |this, cx| {
                let hidden = &mut this.shell.hidden_spaces;
                match read {
                    Ok(spaces) => {
                        let newer = std::mem::replace(&mut hidden.spaces, spaces);
                        for space in newer {
                            hidden.hide(space);
                        }
                    }
                    // The rows are shown, and the next change replaces it.
                    Err(error) => tracing::warn!(%error, "hidden spaces unreadable"),
                }
                hidden.root = Some(root);
                this.save_hidden_spaces(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// One write at a time, so the file ends as the last change.
    fn save_hidden_spaces(&mut self, cx: &mut Context<Self>) {
        let hidden = &mut self.shell.hidden_spaces;
        if !hidden.changed || hidden.writing {
            return;
        }
        let Some(root) = hidden.root.clone() else {
            return;
        };
        hidden.changed = false;
        hidden.writing = true;
        let spaces = hidden.spaces.clone();
        let write = cx
            .background_executor()
            .spawn(async move { save(&root, &spaces) });
        cx.spawn(async move |weak, cx| {
            let result = write.await;
            let _ = weak.update(cx, |this, cx| {
                this.shell.hidden_spaces.writing = false;
                if let Err(error) = result {
                    tracing::warn!(%error, "hidden spaces not saved");
                }
                this.save_hidden_spaces(cx);
            });
        })
        .detach();
    }

    /// A deleted saved host (#250).
    pub(crate) fn forget_hidden_spaces(&mut self, host: &str, cx: &mut Context<Self>) {
        self.shell.hidden_spaces.show(host);
        self.save_hidden_spaces(cx);
    }

    /// `space` is a row kept from a Herdr 2 link that is gone. Not the demo's:
    /// nothing of it is saved, and it is always in reach. Nor "Not in a
    /// space": hidden, it would hide every terminal that ever has none.
    fn space_hideable(&self, host: &str, space: &str) -> bool {
        if crate::shell::demo::is(host) || split_space_identity(space).1 == Some(UNPLACED) {
            return false;
        }
        self.terminal_for(host, HerdrKind::Herdr2)
            .is_some_and(|view| {
                !view.live.connected && offline_target(space, &view.listed.rows).is_some()
            })
    }

    /// What the long-press menu of `row` lists after its own items. They run
    /// on the row, whichever host is selected.
    pub(crate) fn hidden_space_entries(&self, row: &PressedRow) -> Option<MenuEntry> {
        if self.menu_chrome_state().sheet_open {
            return None;
        }
        let item = match row {
            PressedRow::Host(host) if self.shell.hidden_spaces.any_of(host) => {
                MenuItemId::Host(HostMenuItem::ShowHidden)
            }
            PressedRow::Space { host, id, .. } if self.space_hideable(host, id) => {
                MenuItemId::Space(SpaceMenuItem::Hide)
            }
            _ => return None,
        };
        Some(MenuEntry {
            item,
            enabled: true,
            reason: None,
        })
    }

    /// Runs `item` for `row`; `None` when it is not one of these.
    pub(crate) fn pick_hidden_space(
        &mut self,
        item: MenuItemId,
        row: &PressedRow,
        cx: &mut Context<Self>,
    ) -> Option<Result<()>> {
        match (item, row) {
            (MenuItemId::Host(HostMenuItem::ShowHidden), PressedRow::Host(host)) => {
                self.shell.hidden_spaces.show(host);
            }
            (MenuItemId::Space(SpaceMenuItem::Hide), PressedRow::Space { host, id, .. }) => {
                // The host may have connected since the press: Close works now.
                let hidden = Hidden::new(host, id).filter(|_| self.space_hideable(host, id));
                let Some(hidden) = hidden else {
                    return Some(Err(Error::NativeMenu("menu target changed")));
                };
                self.shell.hidden_spaces.hide(hidden);
            }
            _ => return None,
        }
        self.save_hidden_spaces(cx);
        cx.notify();
        Some(Ok(()))
    }
}
