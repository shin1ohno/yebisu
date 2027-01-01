//! What the sheet over the host's files knows: the folder on the screen, what is
//! marked in it, and what has to be asked next. All that comes from the host is
//! untrusted: a name that is no name is left out, and a path is made here, of the
//! folder that was asked for and the name that the person saw.
use super::names;
use std::collections::BTreeSet;
use yebisu_scene_wire::{ClientControl, FolderPage, Pick};

/// Rows of one folder. More are not asked for, and the sheet says so.
pub(super) const MAX_ROWS: usize = 20_000;
/// Files and folders of one answer. The host takes as many.
pub(super) const MAX_MARKED: usize = 1_000;
/// Bytes of a path and of a name.
const MAX_PATH: usize = 4_096;
const MAX_NAME: usize = 255;
/// Places of earlier choices.
const MAX_PLACES: usize = 8;

/// What the sheet is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::remote_scene) enum Purpose {
    /// Answers a `pick`.
    Choose(Pick),
    /// Shows a folder that the host named, with this name in it marked.
    Look { marked: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    /// As the host has it. For paths only.
    pub(super) name: String,
    /// As it may be shown.
    pub(super) shown: String,
    pub(super) is_folder: bool,
    pub(super) bytes: u64,
    /// For the search, in small letters.
    folded: String,
}

/// A folder that is being read or has been.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Folder {
    /// Empty until the host has said where it begins.
    pub(super) path: String,
    pub(super) rows: Vec<Row>,
    /// How many entries the host has sent, those left out with them.
    read: u32,
    pub(super) total: u32,
    pub(super) error: Option<String>,
}

impl Folder {
    /// Whether every row is there that will be.
    pub(super) fn is_whole(&self) -> bool {
        self.error.is_some() || self.read >= self.total || self.rows.len() >= MAX_ROWS
    }

    pub(super) fn is_cut(&self) -> bool {
        self.rows.len() >= MAX_ROWS && self.read < self.total
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    path: String,
    offset: u32,
}

/// What a press on a row did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Pressed {
    Marked,
    /// Another folder is on its way.
    Entered,
    /// The person wants to see this file.
    Opened(String),
    Nothing,
}

#[derive(Debug)]
pub(in crate::remote_scene) struct Files {
    pub(super) id: u32,
    pub(super) purpose: Purpose,
    pub(super) folder: Folder,
    /// What the host is asked for.
    asked: Option<Asked>,
    /// It was sent.
    is_sent: bool,
    marked: BTreeSet<String>,
    words: String,
    /// Of a new file.
    name: String,
}

/// Where the person chose something before, the last place first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Places(Vec<String>);

impl Places {
    pub(super) fn add(&mut self, folder: &str) {
        self.0.retain(|place| place != folder);
        self.0.insert(0, folder.to_owned());
        self.0.truncate(MAX_PLACES);
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

impl Files {
    /// `start` is empty for where the host's picker begins.
    pub(in crate::remote_scene) fn new(id: u32, purpose: Purpose, start: &str) -> Self {
        let name = match &purpose {
            Purpose::Choose(Pick {
                new_name: Some(name),
                ..
            }) => names::as_name(name),
            _ => String::new(),
        };
        Self {
            id,
            purpose,
            folder: Folder::default(),
            asked: Some(Asked {
                path: start.to_owned(),
                offset: 0,
            }),
            is_sent: false,
            marked: BTreeSet::new(),
            words: String::new(),
            name,
        }
    }

    fn pick(&self) -> Option<&Pick> {
        match &self.purpose {
            Purpose::Choose(pick) => Some(pick),
            Purpose::Look { .. } => None,
        }
    }

    /// Whether the sheet asks for the place of a new file.
    pub(super) fn is_new_file(&self) -> bool {
        self.pick().is_some_and(|pick| pick.new_name.is_some())
    }

    /// Whether rows of this kind can be marked.
    pub(super) fn takes(&self, is_folder: bool) -> bool {
        let pick = self.pick().filter(|pick| pick.new_name.is_none());
        pick.is_some_and(|pick| if is_folder { pick.folders } else { pick.files })
    }

    /// The next question for the host.
    pub(in crate::remote_scene) fn next(&mut self) -> Option<ClientControl> {
        let asked = self.asked.as_ref().filter(|_| !self.is_sent)?;
        self.is_sent = true;
        Some(ClientControl::Browse {
            id: self.id,
            path: asked.path.clone(),
            offset: asked.offset,
        })
    }

    /// Nobody answers what was asked: the connection is another one.
    pub(in crate::remote_scene) fn ask_again(&mut self) {
        self.is_sent = false;
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.asked.is_some()
    }

    /// An answer. Of a folder that the person has left since, or of none that was
    /// asked for, nothing is taken.
    pub(in crate::remote_scene) fn hear(&mut self, page: FolderPage) {
        let Some(asked) = self.asked.as_ref().filter(|_| self.is_sent) else {
            return;
        };
        let is_it = page.offset == asked.offset
            && (page.path == asked.path || asked.path.is_empty())
            && is_path(&page.path);
        if !is_it {
            return;
        }
        if page.offset == 0 {
            self.folder = Folder {
                path: page.path,
                ..Folder::default()
            };
            self.words.clear();
        }
        self.asked = None;
        let folder = &mut self.folder;
        folder.total = page.total;
        folder.error = Some(page.error).filter(|error| !error.is_empty());
        let count = u32::try_from(page.entries.len()).unwrap_or(u32::MAX);
        folder.read = folder.read.saturating_add(count);
        for entry in page.entries {
            if folder.rows.len() >= MAX_ROWS {
                break;
            }
            if is_name(&entry.name) {
                let shown = names::shown(&entry.name);
                folder.rows.push(Row {
                    folded: shown.to_lowercase(),
                    shown,
                    name: entry.name,
                    is_folder: entry.folder,
                    bytes: entry.bytes,
                });
            }
        }
        if count == 0 {
            // It says that there are more and sends none.
            folder.read = folder.total;
        }
        if !folder.is_whole() {
            self.ask(Asked {
                path: self.folder.path.clone(),
                offset: self.folder.read,
            });
        }
    }

    fn ask(&mut self, asked: Asked) {
        self.asked = Some(asked);
        self.is_sent = false;
    }

    /// Goes to another folder. The one on the screen stays until its rows are
    /// there.
    pub(super) fn enter(&mut self, path: &str) {
        self.ask(Asked {
            path: path.to_owned(),
            offset: 0,
        });
    }

    /// The folder around this one.
    pub(super) fn above(&self) -> Option<&str> {
        let (above, name) = self.folder.path.trim_end_matches('/').rsplit_once('/')?;
        (!name.is_empty()).then_some(if above.is_empty() { "/" } else { above })
    }

    pub(super) fn path_of(&self, row: &Row) -> String {
        joined(&self.folder.path, &row.name)
    }

    /// A press on the name of a row.
    pub(super) fn press(&mut self, row: usize) -> Pressed {
        let Some(row) = self.folder.rows.get(row) else {
            return Pressed::Nothing;
        };
        let (path, is_folder) = (self.path_of(row), row.is_folder);
        if is_folder {
            self.enter(&path);
            return Pressed::Entered;
        }
        if matches!(self.purpose, Purpose::Look { .. }) {
            return Pressed::Opened(path);
        }
        if self.is_new_file() {
            // Its name for the new one.
            self.name = row.name.clone();
            return Pressed::Marked;
        }
        self.mark_path(path, is_folder)
    }

    /// A press on the mark before the name.
    pub(super) fn mark(&mut self, row: usize) -> Pressed {
        let Some(row) = self.folder.rows.get(row) else {
            return Pressed::Nothing;
        };
        self.mark_path(self.path_of(row), row.is_folder)
    }

    fn mark_path(&mut self, path: String, is_folder: bool) -> Pressed {
        if !self.takes(is_folder) {
            return Pressed::Nothing;
        }
        if self.marked.remove(&path) {
            return Pressed::Marked;
        }
        if !self.pick().is_some_and(|pick| pick.multiple) {
            self.marked.clear();
        }
        if self.marked.len() >= MAX_MARKED {
            return Pressed::Nothing;
        }
        self.marked.insert(path);
        Pressed::Marked
    }

    pub(super) fn is_marked(&self, row: &Row) -> bool {
        match &self.purpose {
            Purpose::Look { marked } => marked.as_deref() == Some(row.name.as_str()),
            Purpose::Choose(_) => {
                !self.marked.is_empty() && self.marked.contains(&self.path_of(row))
            }
        }
    }

    pub(super) const fn marked(&self) -> &BTreeSet<String> {
        &self.marked
    }

    pub(super) fn unmark_all(&mut self) {
        self.marked.clear();
    }

    pub(super) fn search(&mut self, words: &str) {
        self.words = words.to_lowercase();
    }

    /// The rows on the screen, by their places in the folder.
    pub(super) fn found(&self) -> Vec<usize> {
        let words: Vec<&str> = self.words.split_whitespace().collect();
        let rows = self.folder.rows.iter().enumerate();
        rows.filter(|(_, row)| words.iter().all(|word| row.folded.contains(word)))
            .map(|(at, _)| at)
            .collect()
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn set_name(&mut self, name: &str) {
        self.name = name.to_owned();
    }

    /// Why no file can have this name here.
    pub(super) fn wrong_name(&self) -> Option<&'static str> {
        if self.name.is_empty() {
            Some("Give the file a name.")
        } else if !is_name(&self.name) || names::shown(&self.name) != self.name {
            Some("No file can have this name.")
        } else if self.same().is_some_and(|row| row.is_folder) {
            Some("There is a folder with this name.")
        } else {
            None
        }
    }

    fn same(&self) -> Option<&Row> {
        self.folder.rows.iter().find(|row| row.name == self.name)
    }

    /// The new file would take the place of one that is there.
    pub(super) fn replaces(&self) -> bool {
        self.same().is_some_and(|row| !row.is_folder)
    }

    /// The paths that a press on the button would choose, if it can.
    pub(super) fn choice(&self) -> Option<Vec<String>> {
        let pick = self.pick()?;
        // Somebody who has pressed a folder means what is in it.
        let is_going = self.asked.as_ref().is_some_and(|asked| asked.offset == 0);
        if is_going || self.folder.path.is_empty() {
            return None;
        }
        if pick.new_name.is_some() {
            let is_good = self.wrong_name().is_none() && self.folder.error.is_none();
            return is_good.then(|| vec![joined(&self.folder.path, &self.name)]);
        }
        if !self.marked.is_empty() {
            return Some(self.marked.iter().cloned().collect());
        }
        // The folder that is open, where folders are asked for.
        (pick.folders && self.folder.error.is_none()).then(|| vec![self.folder.path.clone()])
    }
}

/// The place of `name` in `folder`.
pub(super) fn joined(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

/// A name of one thing in a folder, and nothing that leads elsewhere.
pub(super) fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name != "."
        && name != ".."
        && !name.contains(['/', '\0'])
}

/// A whole path, without a step back in it.
pub(in crate::remote_scene) fn is_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= MAX_PATH
        && !path.contains('\0')
        && !path.split('/').any(|name| name == "..")
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
