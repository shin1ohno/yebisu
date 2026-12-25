//! The list: what the person looks for, and the rows of it that the host has
//! sent. Only the pages on the screen are asked for, one at a time, so a fling
//! through thousands of rows asks for few.
use super::words;
use std::{collections::BTreeMap, ops::Range};
use yebisu_scene_wire::{GalleryAsk, GalleryItem, GalleryKind};

/// Rows of one question.
pub(super) const PAGE: usize = 50;
/// A list is never longer, whatever the host says.
pub(super) const MAX_ROWS: usize = 50_000;
/// Pages kept; the ones far from the screen go first.
const MAX_PAGES: usize = 40;
/// Letters of a search.
pub(super) const MAX_WORDS: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Layouts,
    Mods,
    Installed,
}

impl Filter {
    pub(super) const EVERY: [Self; 4] = [Self::All, Self::Layouts, Self::Mods, Self::Installed];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Layouts => "Layouts",
            Self::Mods => "Mods",
            Self::Installed => "Installed",
        }
    }

    const fn kind(self) -> Option<GalleryKind> {
        match self {
            Self::Layouts => Some(GalleryKind::Layout),
            Self::Mods => Some(GalleryKind::Mod),
            Self::All | Self::Installed => None,
        }
    }
}

/// What the person looks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) filter: Filter,
    pub(super) words: String,
}

#[derive(Debug)]
struct Page {
    items: Vec<GalleryItem>,
    /// It may tell something old: it is asked for again when it is seen.
    old: bool,
}

/// A question that was not answered yet.
#[derive(Debug)]
struct Asked {
    id: u32,
    page: usize,
    wanted: Wanted,
    /// Something changed since, so the answer may tell what was before.
    old: bool,
}

/// A page as the host sent it.
#[derive(Debug)]
pub(super) struct Sent {
    pub(super) total: u32,
    pub(super) offset: u32,
    pub(super) items: Vec<GalleryItem>,
    pub(super) stopped: bool,
    pub(super) stale: String,
}

#[derive(Debug, Default)]
pub(super) struct Shelf {
    wanted: Wanted,
    /// What the rows answer. They stay until the first answer to another
    /// question is there.
    of: Option<Wanted>,
    rows: usize,
    pages: BTreeMap<usize, Page>,
    asked: Option<Asked>,
    /// Rows on the screen.
    seen: Range<usize>,
    /// Why the last question brought nothing.
    failed: Option<String>,
    /// Everything of the gallery is stopped on the host.
    pub(super) stopped: bool,
    /// When the host's list was made, if it could not get a newer one.
    pub(super) stale: String,
}

impl Shelf {
    pub(super) fn wanted(&self) -> &Wanted {
        &self.wanted
    }

    /// Looks for something else. True if it is something else.
    pub(super) fn want(&mut self, wanted: Wanted) -> bool {
        if self.wanted == wanted {
            return false;
        }
        self.wanted = wanted;
        self.failed = None;
        true
    }

    /// How many rows there are; `None` before the first answer.
    pub(super) fn rows(&self) -> Option<usize> {
        self.of.as_ref().map(|_| self.rows)
    }

    /// The rows answer what is looked for now.
    pub(super) fn is_current(&self) -> bool {
        self.of.as_ref() == Some(&self.wanted)
    }

    /// A row that the host has sent.
    pub(super) fn row(&self, row: usize) -> Option<&GalleryItem> {
        self.pages.get(&(row / PAGE))?.items.get(row % PAGE)
    }

    pub(super) fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// These rows are on the screen now. True if others may have to be asked for.
    pub(super) fn see(&mut self, seen: Range<usize>) -> bool {
        let changed = self.seen != seen;
        self.seen = seen;
        changed
    }

    /// The next question, if there is one and none waits for its answer.
    pub(super) fn next(&mut self, id: u32) -> Option<GalleryAsk> {
        if self.asked.is_some() || self.failed.is_some() {
            return None;
        }
        let page = if self.is_current() {
            self.missing()?
        } else {
            0
        };
        self.asked = Some(Asked {
            id,
            page,
            wanted: self.wanted.clone(),
            old: false,
        });
        Some(GalleryAsk::List {
            kind: self.wanted.filter.kind(),
            query: self.wanted.words.clone(),
            installed: self.wanted.filter == Filter::Installed,
            offset: u32::try_from(page * PAGE).unwrap_or(u32::MAX),
            limit: PAGE as u16,
        })
    }

    /// The first page on the screen, or just below it, that is old or not here.
    fn missing(&self) -> Option<usize> {
        let pages = self.rows.div_ceil(PAGE).max(1);
        let first = self.seen.start / PAGE;
        let last = self.seen.end.saturating_sub(1) / PAGE;
        let is_missing = |page: &usize| self.pages.get(page).is_none_or(|page| page.old);
        (first..=last.saturating_add(1))
            .take_while(|page| *page < pages)
            .find(is_missing)
    }

    pub(super) fn is_asked(&self, id: u32) -> bool {
        self.asked.as_ref().is_some_and(|asked| asked.id == id)
    }

    /// Whether an answer is on its way.
    #[cfg(test)]
    pub(super) fn waits(&self) -> bool {
        self.asked.is_some()
    }

    /// The host's answer. True when the rows are others than before, so the list
    /// starts at its top.
    pub(super) fn put(&mut self, sent: Sent) -> bool {
        let Some(asked) = self.asked.take() else {
            return false;
        };
        (self.stopped, self.stale) = (sent.stopped, words::line(&sent.stale));
        if asked.wanted != self.wanted {
            // The person looks for something else already.
            return false;
        }
        if usize::try_from(sent.offset) != Ok(asked.page * PAGE) {
            self.failed = Some("The host sent other rows than yebisu asked for.".into());
            return false;
        }
        let rows = usize::try_from(sent.total).map_or(MAX_ROWS, |rows| rows.min(MAX_ROWS));
        let is_new = self.of.as_ref() != Some(&asked.wanted);
        if is_new {
            self.pages.clear();
        } else if rows != self.rows {
            // Something was added or taken away, so every row may have moved.
            self.make_old();
        }
        self.pages.retain(|page, _| page * PAGE < rows);
        self.rows = rows;
        self.of = Some(asked.wanted);
        let items = sent.items.into_iter().take(PAGE).map(words::item).collect();
        let old = asked.old;
        self.pages.insert(asked.page, Page { items, old });
        while self.pages.len() > MAX_PAGES {
            let far = |page: &usize| page.abs_diff(asked.page);
            let Some(farthest) = self.pages.keys().copied().max_by_key(far) else {
                break;
            };
            self.pages.remove(&farthest);
        }
        is_new
    }

    /// The host has no list; the rows that are here stay.
    pub(super) fn fail(&mut self, why: String) {
        if self
            .asked
            .take()
            .is_some_and(|asked| asked.wanted == self.wanted)
        {
            self.failed = Some(why);
        }
    }

    /// Asks again after a failure.
    pub(super) fn retry(&mut self) {
        self.failed = None;
        self.make_old();
    }

    fn make_old(&mut self) {
        for page in self.pages.values_mut() {
            page.old = true;
        }
    }

    /// Something changed on the host. The rows stay until they are answered anew.
    pub(super) fn changed(&mut self) {
        self.make_old();
        if let Some(asked) = &mut self.asked {
            asked.old = true;
        }
    }

    /// The connection is gone, and with it the answer.
    pub(super) fn lost(&mut self) {
        self.asked = None;
        self.failed = None;
        self.make_old();
    }

    /// Takes over what the host said about one entry elsewhere.
    pub(super) fn update(&mut self, item: &GalleryItem) {
        let rows = self.pages.values_mut().flat_map(|page| &mut page.items);
        for row in rows.filter(|row| row.key == item.key) {
            row.clone_from(item);
        }
    }

    /// The item with this key, if its row is here.
    pub(super) fn find(&self, key: &str) -> Option<&GalleryItem> {
        let mut rows = self.pages.values().flat_map(|page| &page.items);
        rows.find(|row| row.key == key)
    }
}

#[cfg(test)]
#[path = "shelf_tests.rs"]
mod tests;
