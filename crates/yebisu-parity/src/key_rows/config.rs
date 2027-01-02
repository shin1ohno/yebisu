//! The state of the key bar: what is on each surface, and the custom keys.

use super::{
    catalog::{self, Slot},
    custom::CustomKey,
};
use crate::{Error, Result};
use serde_json::{Map, Value};
use std::{borrow::Cow, collections::BTreeSet, fmt};

/// The first custom key's id; built-in ids are all below it.
pub(super) const CUSTOM_FIRST: u32 = 1000;
/// The end of the custom ids, far below the ids of ⋯ and Edit keys.
pub(super) const CUSTOM_END: u32 = 1 << 31;
/// The most custom keys, hidden ones included.
pub(super) const CUSTOM_KEYS: usize = 64;
/// What an error calls the custom keys.
pub(super) const CUSTOM_LIST: &str = "the list of custom keys";
/// The most entries in one list of a surface, hidden ones included.
pub(super) const LIST: usize = 128;
/// The most names of keys that a surface remembers.
pub(super) const OFFERED: usize = 1024;

/// One of the three places that draw the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The scrolling row of a compact window.
    Compact,
    /// The software keyboard's accessory row.
    Row,
    /// The software keyboard's shortcuts bar.
    Bar,
}

impl Surface {
    /// Every surface.
    pub const ALL: [Self; 3] = [Self::Compact, Self::Row, Self::Bar];

    /// What an error calls the surface.
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Compact => "the compact row",
            Self::Row => "the key row",
            Self::Bar => "the shortcuts bar",
        }
    }
}

/// One of the two lists of a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// The keys on the surface; the compact row's first group.
    Keys,
    /// The ⋯ menu; the compact row has no menu and draws a second group.
    Menu,
}

/// One key on a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entry {
    /// The catalog's key with this id.
    Builtin(u32),
    /// The custom key with this id.
    Custom(u32),
    /// The flick arrow key.
    Arrows,
    /// The ⋯ menu's button.
    More,
}

impl Entry {
    /// Whether the entry can be in `zone` of `surface`.
    pub(super) fn fits(self, surface: Surface, zone: Zone) -> bool {
        match self {
            Self::Builtin(_) | Self::Custom(_) => true,
            Self::Arrows | Self::More => zone == Zone::Keys && surface != Surface::Compact,
        }
    }
}

/// The fields of a later build, written back as they are.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Extra(pub(super) Map<String, Value>);

impl fmt::Debug for Extra {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Extra({} fields)", self.0.len())
    }
}

/// One stored entry of a surface.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Stored {
    Known(Entry),
    /// An entry of a later build: hidden and written back.
    Kept(Value),
}

impl fmt::Debug for Stored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Known(entry) => entry.fmt(f),
            Self::Kept(_) => f.write_str("Kept"),
        }
    }
}

/// The two lists of one surface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SurfaceRows {
    pub(super) keys: Vec<Stored>,
    pub(super) menu: Vec<Stored>,
    /// The names of the built-in keys that there were when a person last
    /// changed the surface, a later build's included. `None` if that is not
    /// known: a file can lack it.
    pub(super) offered: Option<Vec<String>>,
    pub(super) extra: Extra,
}

impl SurfaceRows {
    /// Today's keys on `surface`.
    pub(super) fn default_of(surface: Surface) -> Self {
        let key = |index: usize| Stored::Known(Entry::Builtin(catalog::id(index)));
        let slot = |slot: &Slot| match *slot {
            Slot::Key(index) => key(index),
            Slot::Arrows => Stored::Known(Entry::Arrows),
            Slot::More => Stored::Known(Entry::More),
        };
        let (keys, menu) = match surface {
            Surface::Compact => (
                (0..catalog::MENU_START).map(key).collect(),
                (catalog::MENU_START..catalog::ALL.len()).map(key).collect(),
            ),
            Surface::Row => (
                catalog::ROW.iter().map(slot).collect(),
                catalog::ROW_MENU.into_iter().map(key).collect(),
            ),
            Surface::Bar => (
                catalog::BAR_LEADING
                    .iter()
                    .chain(&catalog::BAR_TRAILING)
                    .copied()
                    .flatten()
                    .map(slot)
                    .collect(),
                catalog::BAR_MENU.into_iter().map(key).collect(),
            ),
        };
        Self {
            keys,
            menu,
            offered: None,
            extra: Extra::default(),
        }
    }

    /// Remembers that a person can know `names`, up to what `decode` takes.
    pub(super) fn offer(&mut self, names: impl Iterator<Item = &'static str>) {
        let offered = self.offered.get_or_insert_default();
        for name in names {
            if offered.len() < OFFERED && !offered.iter().any(|known| known == name) {
                offered.push(name.to_owned());
            }
        }
    }

    pub(super) fn list(&self, zone: Zone) -> &[Stored] {
        match zone {
            Zone::Keys => &self.keys,
            Zone::Menu => &self.menu,
        }
    }

    pub(super) fn list_mut(&mut self, zone: Zone) -> &mut Vec<Stored> {
        match zone {
            Zone::Keys => &mut self.keys,
            Zone::Menu => &mut self.menu,
        }
    }

    /// The entries of both lists that this build knows.
    pub(super) fn known(&self) -> impl Iterator<Item = Entry> {
        self.keys
            .iter()
            .chain(&self.menu)
            .filter_map(|stored| match stored {
                Stored::Known(entry) => Some(*entry),
                Stored::Kept(_) => None,
            })
    }
}

/// Which keys are on each surface, and the custom keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRows {
    /// `None` on a surface means the default, also a later build's.
    pub(super) compact: Option<SurfaceRows>,
    pub(super) row: Option<SurfaceRows>,
    pub(super) bar: Option<SurfaceRows>,
    pub(super) custom: Vec<CustomKey>,
    /// The next custom key's id. It only grows: a press waits in a queue,
    /// so a used id could reach another key.
    pub(super) next_id: u32,
    pub(super) extra: Extra,
}

impl Default for KeyRows {
    fn default() -> Self {
        Self {
            compact: None,
            row: None,
            bar: None,
            custom: Vec::new(),
            next_id: CUSTOM_FIRST,
            extra: Extra::default(),
        }
    }
}

impl KeyRows {
    /// The entries that `surface` shows in `zone`, in order.
    pub fn entries(&self, surface: Surface, zone: Zone) -> Vec<Entry> {
        self.rows(surface)
            .list(zone)
            .iter()
            .filter_map(|stored| self.shown(stored))
            .collect()
    }

    /// The keys that a person can add to `surface`: those not on it.
    pub fn available(&self, surface: Surface) -> Vec<Entry> {
        let rows = self.rows(surface);
        let on: BTreeSet<Entry> = rows.known().collect();
        let (all, extra): (Vec<u32>, Vec<u32>) =
            catalog::ids().partition(|&id| id < catalog::EXTRA_FIRST);
        all.into_iter()
            .map(Entry::Builtin)
            .chain([Entry::Arrows, Entry::More])
            .chain(extra.into_iter().map(Entry::Builtin))
            .chain(self.custom_keys().map(|key| Entry::Custom(key.id())))
            .filter(|entry| entry.fits(surface, Zone::Keys) && !on.contains(entry))
            .collect()
    }

    /// The built-in keys that came after a person changed `surface`, which is
    /// a copy since then and does not follow the default. Each is named until
    /// it is added or `Edit::SeenNewKeys`.
    pub fn new_keys(&self, surface: Surface) -> Vec<Entry> {
        let Some(rows) = self.stored(surface) else {
            return Vec::new();
        };
        let Some(offered) = &rows.offered else {
            return Vec::new();
        };
        catalog::ids()
            .filter(|&id| {
                catalog::by_id(id).is_some_and(|key| !offered.iter().any(|name| name == key.name))
            })
            .map(Entry::Builtin)
            .filter(|entry| !rows.known().any(|on| on == *entry))
            .collect()
    }

    /// The custom keys that this build can use, in the order they were added.
    pub fn custom_keys(&self) -> impl Iterator<Item = &CustomKey> {
        self.custom.iter().filter(|key| key.is_usable())
    }

    /// The custom key with `id`, if this build can use it.
    pub fn custom(&self, id: u32) -> Option<&CustomKey> {
        self.custom_keys().find(|key| key.id() == id)
    }

    /// Whether `surface` has today's keys.
    pub fn is_default(&self, surface: Surface) -> bool {
        self.stored(surface).is_none()
    }

    /// The most keys that `zone` of `surface` can show.
    pub fn limit(&self, surface: Surface, zone: Zone) -> usize {
        match (surface, zone) {
            // All keys have one width: 15 are 44 pt wide on an iPad mini.
            (Surface::Row, Zone::Keys) => 15,
            // UIKit narrows the items of a longer shortcuts bar.
            (Surface::Bar, Zone::Keys) => 7,
            _ => 40,
        }
    }

    /// Whether `surface` has keys in its ⋯ menu but no ⋯ key to open it.
    pub fn menu_is_unreachable(&self, surface: Surface) -> bool {
        surface != Surface::Compact
            && !self.entries(surface, Zone::Menu).is_empty()
            && !self.entries(surface, Zone::Keys).contains(&Entry::More)
    }

    pub(super) fn stored(&self, surface: Surface) -> Option<&SurfaceRows> {
        match surface {
            Surface::Compact => self.compact.as_ref(),
            Surface::Row => self.row.as_ref(),
            Surface::Bar => self.bar.as_ref(),
        }
    }

    pub(super) fn stored_mut(&mut self, surface: Surface) -> &mut Option<SurfaceRows> {
        match surface {
            Surface::Compact => &mut self.compact,
            Surface::Row => &mut self.row,
            Surface::Bar => &mut self.bar,
        }
    }

    pub(super) fn rows(&self, surface: Surface) -> Cow<'_, SurfaceRows> {
        match self.stored(surface) {
            Some(rows) => Cow::Borrowed(rows),
            None => Cow::Owned(SurfaceRows::default_of(surface)),
        }
    }

    /// Whether `entry` names a key that this build can show.
    pub(super) fn exists(&self, entry: Entry) -> bool {
        match entry {
            Entry::Builtin(id) => catalog::by_id(id).is_some(),
            Entry::Custom(id) => self.custom(id).is_some(),
            Entry::Arrows | Entry::More => true,
        }
    }

    /// The entry in `stored`, if this build can show it.
    pub(super) fn shown(&self, stored: &Stored) -> Option<Entry> {
        match stored {
            Stored::Known(entry) if self.exists(*entry) => Some(*entry),
            _ => None,
        }
    }

    /// Stores no surface that is today's, so that it follows a later default.
    pub(super) fn forget_defaults(&mut self) {
        for surface in Surface::ALL {
            let rows = self.stored_mut(surface);
            let today = rows.as_ref().map(|rows| SurfaceRows {
                offered: rows.offered.clone(),
                ..SurfaceRows::default_of(surface)
            });
            if *rows == today {
                *rows = None;
            }
        }
    }

    /// Moves the last keys that do not fit on `surface` to the start of its
    /// menu, as a file of a build with more room or more keys can have them.
    pub(super) fn move_surplus_to_menu(&mut self, surface: Surface) {
        let surplus = self
            .entries(surface, Zone::Keys)
            .len()
            .saturating_sub(self.limit(surface, Zone::Keys));
        let last: Vec<Stored> = self
            .entries(surface, Zone::Keys)
            .into_iter()
            .rev()
            .filter(|entry| entry.fits(surface, Zone::Menu))
            .take(surplus)
            .map(Stored::Known)
            .collect();
        if let Some(rows) = self.stored_mut(surface) {
            rows.keys.retain(|stored| !last.contains(stored));
            rows.menu.splice(..0, last.into_iter().rev());
        }
    }

    /// Refuses lists without a bound and keys that are on a surface twice.
    pub(super) fn check_lists(&self) -> Result<()> {
        if self.custom.len() > CUSTOM_KEYS {
            return Err(Error::TooLarge {
                what: CUSTOM_LIST,
                limit: CUSTOM_KEYS,
            });
        }
        for surface in Surface::ALL {
            let Some(rows) = self.stored(surface) else {
                continue;
            };
            for zone in [Zone::Keys, Zone::Menu] {
                at_most(LIST, rows.list(zone).len(), surface, zone)?;
            }
            let mut seen = BTreeSet::new();
            if !rows.known().all(|entry| seen.insert(entry)) {
                return Err(Error::Invalid(surface.title()));
            }
        }
        Ok(())
    }

    /// Refuses what `check_lists` does, and more keys than a surface can show.
    pub(super) fn check(&self) -> Result<()> {
        self.check_lists()?;
        for surface in Surface::ALL {
            for zone in [Zone::Keys, Zone::Menu] {
                let shown = self.entries(surface, zone).len();
                at_most(self.limit(surface, zone), shown, surface, zone)?;
            }
        }
        Ok(())
    }
}

fn at_most(limit: usize, count: usize, surface: Surface, zone: Zone) -> Result<()> {
    if count > limit {
        let what = zone_title(surface, zone);
        return Err(Error::TooLarge { what, limit });
    }
    Ok(())
}

/// What an error calls `zone` of `surface`.
pub(super) fn zone_title(surface: Surface, zone: Zone) -> &'static str {
    match (surface, zone) {
        (Surface::Compact, _) | (_, Zone::Keys) => surface.title(),
        (_, Zone::Menu) => "the ⋯ menu",
    }
}
