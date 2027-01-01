//! Changes: a read-only view of what git sees changed in a space's folder,
//! by repository, and one file's difference at a time (issues 61, 1600 and
//! 1464), whose lines can be copied (`select.rs`, issue 62). The Space menu and a space row's menu open it.
//!
//! Nothing runs before that tap, and nothing repeats on its own: opening the
//! view, Refresh and choosing a file each ask the host once, on a worker over
//! a connection of its own (`worker.rs`, `host.rs`). The terminal gets no
//! input and no new size while the view is open. An answer counts only while
//! the space it was asked for is still there under the same boot ID.
mod colors;
mod diff;
mod host;
mod kept;
mod listing;
mod select;
mod select_view;
mod syntax;
mod text;
mod view;
mod worker;

use super::{host_menus::MenuScope, rename::RenameObject};
use crate::{app::Smoke, board::snapshot};
use gpui::{Context, FocusHandle, Window};
use host::Run;
use kept::{FileId, Kept, SpaceKey, Spaces};
use select::Selection;
use worker::{Answer, Ask, Found, Request, Worker};

/// The script that lists the changes, for the login shell wrapper's test.
#[cfg(test)]
pub(crate) fn list_script(folder: &str) -> Result<String, Error> {
    host::list_command(folder)
}

/// Why a space row's Changes is off.
pub(crate) const NO_SPACE_FOLDER: &str = "This space's folder is not known";
const MAX_FOLDER: usize = 4_096;

/// Shown to the person, so each says what is wrong on which side.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum Error {
    #[error("The host's answer could not be read. Refresh to try again.")]
    Answer,
    #[error("The space's folder is not there any more.")]
    NoFolder,
    #[error("git is not installed on this host.")]
    NoGit,
    #[error("Python 3 is not installed on this host. Changes needs it to run git safely.")]
    NoPython,
    #[error("The path is too long to send.")]
    PathTooLong,
    #[error("The host did not answer: {0}")]
    Ssh(String),
    #[error("The connection or the space changed meanwhile. Refresh to read again.")]
    Stale,
    #[error("Changes is not available here.")]
    Unavailable,
    #[error("git could not read this file.")]
    Unreadable,
    #[error("Changes could not start. Close it and try again.")]
    Worker,
}

/// The space the view shows, as it was when the host was last asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) key: SpaceKey,
    boot: String,
}

#[derive(Default)]
pub(crate) struct ChangesState {
    /// Set exactly while the view is open.
    pub(crate) open: Option<Target>,
    spaces: Spaces,
    worker: Option<Worker>,
    /// What asks the host instead of SSH; tests set their own.
    pub(crate) run: Option<Run>,
    last_id: u64,
    /// The requests whose answers are still wanted.
    list_id: Option<u64>,
    file_id: Option<u64>,
    list_error: Option<Error>,
    file_error: Option<Error>,
    focus: Option<FocusHandle>,
    /// The lines chosen to be copied.
    lines: Selection,
}

impl std::fmt::Debug for ChangesState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangesState")
            .field("open", &self.open)
            .field("spaces", &self.spaces.len())
            .field("list_id", &self.list_id)
            .field("file_id", &self.file_id)
            .finish_non_exhaustive()
    }
}

impl ChangesState {
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether an answer is still awaited.
    fn busy(&self) -> bool {
        self.list_id.is_some() || self.file_id.is_some()
    }

    fn shown(&self) -> Option<&Kept> {
        self.spaces.get(&self.open.as_ref()?.key)
    }

    fn shown_mut(&mut self) -> Option<&mut Kept> {
        self.spaces.get_mut(&self.open.as_ref()?.key)
    }

    fn ask(&mut self, ask: Ask) -> Result<u64, Error> {
        let host = self.open.as_ref().ok_or(Error::Stale)?.key.host.clone();
        let worker = match self.worker.take() {
            Some(worker) => worker,
            None => {
                let run = self.run.clone().or_else(host::ssh);
                Worker::start(run.ok_or(Error::Unavailable)?)?
            }
        };
        self.last_id += 1;
        let id = self.last_id;
        self.worker.insert(worker).ask(Request { id, host, ask });
        Ok(id)
    }

    fn ask_list(&mut self) {
        let Some(folder) = self.open.as_ref().map(|open| open.key.folder.clone()) else {
            return;
        };
        self.drop_file_request();
        match self.ask(Ask::List { folder }) {
            Ok(id) => (self.list_id, self.list_error) = (Some(id), None),
            Err(error) => (self.list_id, self.list_error) = (None, Some(error)),
        }
    }

    /// Asks for the chosen file, or for nothing when none is chosen.
    fn ask_file(&mut self) {
        self.drop_file_request();
        self.file_error = None;
        let Some(file) = self.shown().and_then(Kept::wanted) else {
            return;
        };
        match self.ask(Ask::File(file)) {
            Ok(id) => self.file_id = Some(id),
            Err(error) => self.file_error = Some(error),
        }
    }

    fn drop_file_request(&mut self) {
        self.file_id = None;
        if let Some(worker) = &self.worker {
            worker.drop_file();
        }
    }

    /// Stops what runs; what is on screen stays.
    fn stop(&mut self) {
        (self.list_id, self.file_id) = (None, None);
        if let Some(worker) = &self.worker {
            worker.stop();
        }
    }

    /// Takes one answer; `current` says the space is still the one asked
    /// about. False for an answer nobody waits for.
    fn receive(&mut self, answer: Answer, current: bool) -> bool {
        let id = Some(answer.id);
        match answer.found {
            Found::List(found) if self.list_id == id => {
                self.list_id = None;
                match found.and_then(|listing| current.then_some(listing).ok_or(Error::Stale)) {
                    Ok(listing) => {
                        if let Some(kept) = self.shown_mut() {
                            kept.list(listing);
                        }
                        self.ask_file();
                    }
                    Err(error) => self.list_error = Some(error),
                }
                true
            }
            Found::File(found) if self.file_id == id => {
                self.file_id = None;
                match found.and_then(|diff| current.then_some(diff).ok_or(Error::Stale)) {
                    Ok(diff) => {
                        if let Some(kept) = self.shown_mut() {
                            kept.show(diff);
                        }
                    }
                    Err(error) => self.file_error = Some(error),
                }
                true
            }
            Found::List(_) | Found::File(_) => false,
        }
    }
}

/// A folder a host names for a space; anything else is no folder.
fn usable(folder: &str) -> Option<String> {
    let absolute = folder.starts_with('/') || folder == "~" || folder.starts_with("~/");
    (absolute && folder.len() <= MAX_FOLDER && !folder.contains('\0')).then(|| folder.to_owned())
}

impl Smoke {
    pub(crate) fn changes_open(&self) -> bool {
        self.shell.changes.is_open()
    }

    /// The space `shown` names on the selected host, with its folder as the
    /// host last reported it; `None` when it is gone or names no folder.
    pub(crate) fn changes_target(&self, shown: &MenuScope) -> Option<Target> {
        let space = shown.space.as_ref()?;
        if shown.host.is_empty() || shown.host != self.terminal.reconnect.target {
            return None;
        }
        let snapshot = snapshot(&self.terminal.live)?;
        let herdr2 = self.terminal.core_mode;
        let (space, folder) = if herdr2 {
            let object = self.herdr2_object(RenameObject::Space(space.clone()));
            let folder = self.doc_names()?.space_folder(&object)?;
            let RenameObject::Space(space) = object else {
                return None;
            };
            (space, usable(&folder)?)
        } else {
            let held = snapshot
                .workspaces
                .iter()
                .find(|held| &held.workspace_id == space)?;
            let folder = usable(&held.new_workspace_cwd).or_else(|| {
                snapshot
                    .panes
                    .iter()
                    .filter(|pane| &pane.workspace_id == space)
                    .find_map(|pane| usable(pane.cwd.as_deref()?))
            })?;
            (space.clone(), folder)
        };
        Some(Target {
            key: SpaceKey {
                host: shown.host.clone(),
                herdr2,
                space,
                folder,
            },
            boot: snapshot.boot_id.clone(),
        })
    }

    /// Opens the view for the space `shown` names. What was last read there
    /// is on screen at once, while the host is asked again.
    pub(crate) fn open_changes(
        &mut self,
        shown: &MenuScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        if self.input_modal() || self.new_space_open() {
            return Err(crate::Error::NativeMenu("menu item unavailable"));
        }
        let target = self
            .changes_target(shown)
            .ok_or(crate::Error::NativeMenu(NO_SPACE_FOLDER))?;
        self.retire_palette_in_window(cx);
        self.shell.sidebar.long_press = None;
        let focus = cx.focus_handle();
        let setup = &self.setup;
        let state = &mut self.shell.changes;
        state
            .spaces
            .retain_hosts(|host| host == target.key.host || setup.hosts.iter().any(|h| h == host));
        state.spaces.open(&target.key);
        state.open = Some(target);
        state.focus = Some(focus.clone());
        (state.list_error, state.file_error) = (None, None);
        state.ask_list();
        self.hand_keys_to_changes(&focus, window, cx);
        cx.notify();
        Ok(())
    }

    /// Closes the view; what still runs for it stops.
    pub(crate) fn close_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.shell.changes;
        state.stop();
        state.lines.clear();
        state.open = None;
        state.focus = None;
        self.return_keys_to_terminal(window, cx);
        cx.notify();
    }

    /// The same space as it is now, or `None` when it is gone.
    fn changes_now(&self) -> Option<Target> {
        let key = &self.shell.changes.open.as_ref()?.key;
        if key.herdr2 != self.terminal.core_mode {
            return None;
        }
        self.changes_target(&MenuScope {
            host: key.host.clone(),
            space: Some(key.space.clone()),
        })
    }

    /// Refresh: reads the list and the chosen file again; Stop while a
    /// request runs.
    pub(crate) fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.shell.changes.busy() {
            self.shell.changes.stop();
            return;
        }
        let Some(target) = self.changes_now() else {
            self.shell.changes.list_error = Some(Error::Stale);
            return;
        };
        let state = &mut self.shell.changes;
        // The folder may have moved since: what is on screen is another's.
        if state
            .open
            .as_ref()
            .is_some_and(|open| open.key != target.key)
        {
            state.spaces.open(&target.key);
        }
        state.open = Some(target);
        state.ask_list();
    }

    /// A file's row: its difference, read now.
    pub(crate) fn select_change(&mut self, file: FileId, cx: &mut Context<Self>) {
        let state = &mut self.shell.changes;
        let retry = state.file_error.is_some();
        if state.shown_mut().is_some_and(|kept| kept.select(file)) || retry {
            state.ask_file();
            cx.notify();
        }
    }

    /// Back to the files, where the view is too narrow for both.
    pub(crate) fn deselect_change(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.changes;
        state.drop_file_request();
        state.file_error = None;
        if let Some(kept) = state.shown_mut() {
            kept.deselect();
        }
        cx.notify();
    }

    /// The 33 ms poll's share: the worker's answers, if any.
    pub(crate) fn poll_changes(&mut self, cx: &mut Context<Self>) {
        let answers = match (&self.shell.changes.worker, self.changes_open()) {
            (Some(worker), true) => worker.take(),
            _ => Vec::new(),
        };
        if !answers.is_empty() {
            // The folder may move under an answer; the host, the space and
            // the boot it was asked under may not.
            let current =
                self.changes_now().is_some_and(|now| {
                    self.shell.changes.open.as_ref().is_some_and(|open| {
                        now.boot == open.boot && now.key.space == open.key.space
                    })
                });
            let state = &mut self.shell.changes;
            let mut changed = false;
            for answer in answers {
                changed |= state.receive(answer, current);
            }
            if changed {
                cx.notify();
            }
        }
        self.poll_changes_selection(cx);
        crate::qa_ax::report("changes", || self.changes_qa());
    }

    /// `qa.state`'s `changes`: null while closed. Counts only, no host text.
    fn changes_qa(&self) -> serde_json::Value {
        let state = &self.shell.changes;
        let Some(kept) = state.shown() else {
            return serde_json::Value::Null;
        };
        serde_json::json!({
            "busy": state.busy(),
            "repositories": kept.listing.as_ref().map(|listing| listing.repos.len()),
            "selected": kept.selected.is_some(),
            "lines": kept.diff.as_ref().map(|diff| diff.lines.len()),
            "chosen": self.changes_copied().map(|copied| copied.lines),
            "error": state.list_error.is_some() || state.file_error.is_some(),
        })
    }
}

#[cfg(test)]
#[path = "changes_tests.rs"]
mod tests;
