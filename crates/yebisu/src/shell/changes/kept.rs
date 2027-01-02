//! What the Changes view remembers of each space (issue 1464): its last
//! listing, the file chosen in it, that file's difference and how far both
//! were scrolled. Coming back to a space draws this at once; an answer from
//! the host replaces it only when it says something else.
use super::{diff::Diff, host::Wanted, listing::Listing};
use gpui::UniformListScrollHandle;
use std::sync::Arc;

/// Spaces remembered at once; the one not opened for longest goes first.
pub(super) const MAX_SPACES: usize = 8;

/// A space's folder on one host. It holds no boot ID: files outlive a
/// connection. Answers are held to the boot they were asked under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceKey {
    pub(crate) host: String,
    pub(crate) herdr2: bool,
    pub(crate) space: String,
    pub(crate) folder: String,
}

/// A file of a listing, by its checkout and path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileId {
    pub(crate) top: Vec<u8>,
    pub(crate) path: Vec<u8>,
}

pub(crate) struct Kept {
    pub(crate) key: SpaceKey,
    pub(crate) listing: Option<Arc<Listing>>,
    pub(crate) selected: Option<FileId>,
    /// The selected file's difference.
    pub(crate) diff: Option<Arc<Diff>>,
    pub(crate) list_scroll: UniformListScrollHandle,
    pub(crate) diff_scroll: UniformListScrollHandle,
}

impl Kept {
    fn new(key: SpaceKey) -> Self {
        Self {
            key,
            listing: None,
            selected: None,
            diff: None,
            list_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
        }
    }

    /// Chooses `file`; false when it is chosen already or not listed.
    pub(crate) fn select(&mut self, file: FileId) -> bool {
        let listed = self
            .listing
            .as_ref()
            .is_some_and(|listing| listing.file(&file.top, &file.path).is_some());
        if !listed || self.selected.as_ref() == Some(&file) {
            return false;
        }
        self.selected = Some(file);
        self.diff = None;
        self.diff_scroll = UniformListScrollHandle::new();
        true
    }

    pub(crate) fn deselect(&mut self) {
        self.selected = None;
        self.diff = None;
    }

    /// A new listing. The chosen file stays chosen, with its difference on
    /// screen, for as long as it still has changes.
    pub(crate) fn list(&mut self, listing: Listing) {
        if self.listing.as_deref() != Some(&listing) {
            self.listing = Some(Arc::new(listing));
        }
        if self.wanted().is_none() {
            self.deselect();
        }
    }

    pub(crate) fn show(&mut self, diff: Diff) {
        if self.selected.is_some() && self.diff.as_deref() != Some(&diff) {
            self.diff = Some(Arc::new(diff));
        }
    }

    /// The chosen file as the listing names it now, to ask the host for it.
    pub(crate) fn wanted(&self) -> Option<Wanted> {
        let chosen = self.selected.as_ref()?;
        let file = self.listing.as_ref()?.file(&chosen.top, &chosen.path)?;
        Some(Wanted {
            top: chosen.top.clone(),
            path: chosen.path.clone(),
            old: file.old.clone(),
            untracked: file.status == super::listing::Status::Untracked,
        })
    }
}

/// The remembered spaces, the last opened one at the end.
#[derive(Default)]
pub(crate) struct Spaces(Vec<Kept>);

impl Spaces {
    pub(crate) fn open(&mut self, key: &SpaceKey) {
        let kept = match self.0.iter().position(|kept| &kept.key == key) {
            Some(at) => self.0.remove(at),
            None => Kept::new(key.clone()),
        };
        if self.0.len() >= MAX_SPACES {
            self.0.remove(0);
        }
        self.0.push(kept);
    }

    pub(crate) fn get(&self, key: &SpaceKey) -> Option<&Kept> {
        self.0.iter().find(|kept| &kept.key == key)
    }

    pub(crate) fn get_mut(&mut self, key: &SpaceKey) -> Option<&mut Kept> {
        self.0.iter_mut().find(|kept| &kept.key == key)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// Forgets the spaces of hosts that are no longer saved.
    pub(crate) fn retain_hosts(&mut self, keep: impl Fn(&str) -> bool) {
        self.0.retain(|kept| keep(&kept.key.host));
    }
}
