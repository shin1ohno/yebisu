//! Changes to the key bar. A refused change leaves everything as it was.

use super::{
    catalog,
    codec::encode,
    config::{
        CUSTOM_END, CUSTOM_KEYS, CUSTOM_LIST, Entry, Extra, KeyRows, LIST, Stored, Surface,
        SurfaceRows, Zone, zone_title,
    },
    custom::{CustomKey, Draft},
};
use crate::{Error, Result};

/// What an error calls a key that is not there.
const KEY: &str = "the key";

/// One change; places count only the keys that show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Moves a key of `surface` to stand at `index` of `zone`.
    Move {
        /// The surface.
        surface: Surface,
        /// The key to move.
        entry: Entry,
        /// The list it goes to.
        zone: Zone,
        /// Its place there afterwards; past the end is the end.
        index: usize,
    },
    /// Puts a key that is not on `surface` at `index` of `zone`.
    Insert {
        /// The surface.
        surface: Surface,
        /// The key to add.
        entry: Entry,
        /// The list it goes to.
        zone: Zone,
        /// Its place there; past the end is the end.
        index: usize,
    },
    /// Takes a key off `surface`; it stays available.
    Remove {
        /// The surface.
        surface: Surface,
        /// The key to take off.
        entry: Entry,
    },
    /// Makes a custom key, which is on no surface yet.
    AddCustom(Draft),
    /// Changes a custom key and keeps its places. A label or a name that the
    /// key made itself is made again, unless the draft has another.
    UpdateCustom {
        /// The custom key's id.
        id: u32,
        /// The key's new content.
        draft: Draft,
    },
    /// Deletes a custom key and takes it off every surface.
    DeleteCustom(u32),
    /// The person has seen `KeyRows::new_keys` of the surface and wants none.
    SeenNewKeys(Surface),
    /// Puts today's keys back on one surface.
    ResetSurface(Surface),
    /// Puts today's keys back on every surface; custom keys stay available.
    ResetAll,
}

/// What a change did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    /// Nothing changed, so there is nothing to save.
    Nothing,
    /// The key bar changed.
    Changed,
    /// A custom key with this id was added.
    Added(u32),
}

impl Applied {
    /// The id of the added custom key.
    pub fn added(self) -> Option<u32> {
        match self {
            Self::Added(id) => Some(id),
            Self::Nothing | Self::Changed => None,
        }
    }
}

impl KeyRows {
    /// Makes one change, or refuses it and changes nothing.
    pub fn apply(&mut self, edit: Edit) -> Result<Applied> {
        let mut next = self.clone();
        let added = next.change(edit)?;
        next.forget_defaults();
        next.check()?;
        // Refuse here what the file could not hold, not when it is written.
        encode(&next)?;
        let applied = match added {
            Some(id) => Applied::Added(id),
            None if next == *self => Applied::Nothing,
            None => Applied::Changed,
        };
        *self = next;
        Ok(applied)
    }

    fn change(&mut self, edit: Edit) -> Result<Option<u32>> {
        match edit {
            Edit::Move {
                surface,
                entry,
                zone,
                index,
            } => {
                // The key leaves its list first, so a move in a full list has room.
                self.take(surface, entry)?;
                self.place(surface, entry, zone, index)?;
            }
            Edit::Insert {
                surface,
                entry,
                zone,
                index,
            } => {
                if !self.exists(entry) {
                    return Err(Error::Missing(KEY));
                }
                if self.rows(surface).known().any(|on| on == entry) {
                    return Err(Error::Invalid("a second copy of a key"));
                }
                self.place(surface, entry, zone, index)?;
            }
            Edit::Remove { surface, entry } => self.take(surface, entry)?,
            Edit::AddCustom(draft) => {
                let id = self.next_id;
                let key = CustomKey::new(id, &draft, Extra::default())?;
                if self.custom.len() >= CUSTOM_KEYS {
                    return Err(Error::Full(CUSTOM_LIST));
                }
                if id >= CUSTOM_END {
                    return Err(Error::Full("the list of custom key ids"));
                }
                self.next_id = id + 1;
                self.custom.push(key);
                return Ok(Some(id));
            }
            Edit::UpdateCustom { id, draft } => {
                let key = self
                    .custom
                    .iter_mut()
                    .find(|key| key.id() == id && key.is_usable())
                    .ok_or(Error::Missing(KEY))?;
                *key = key.updated(&draft)?;
            }
            Edit::DeleteCustom(id) => {
                let index = self.custom.iter().position(|key| key.id() == id);
                self.custom.remove(index.ok_or(Error::Missing(KEY))?);
                let gone = Stored::Known(Entry::Custom(id));
                for surface in Surface::ALL {
                    if let Some(rows) = self.stored_mut(surface) {
                        rows.keys.retain(|stored| *stored != gone);
                        rows.menu.retain(|stored| *stored != gone);
                    }
                }
            }
            Edit::SeenNewKeys(surface) => {
                if let Some(rows) = self.stored_mut(surface) {
                    rows.offer(catalog::names());
                }
            }
            Edit::ResetSurface(surface) => *self.stored_mut(surface) = None,
            Edit::ResetAll => {
                for surface in Surface::ALL {
                    *self.stored_mut(surface) = None;
                }
            }
        }
        Ok(None)
    }

    /// The lists of `surface` to change, today's if it has none of its own. A
    /// new copy has every key of today to choose from.
    fn own(&mut self, surface: Surface) -> &mut SurfaceRows {
        let rows = self
            .stored_mut(surface)
            .get_or_insert_with(|| SurfaceRows::default_of(surface));
        if rows.offered.is_none() {
            rows.offer(catalog::names());
        }
        rows
    }

    /// Takes a key that shows off `surface`.
    fn take(&mut self, surface: Surface, entry: Entry) -> Result<()> {
        if !self.exists(entry) {
            return Err(Error::Missing(KEY));
        }
        let rows = self.own(surface);
        for zone in [Zone::Keys, Zone::Menu] {
            let list = rows.list_mut(zone);
            let known = Stored::Known(entry);
            if let Some(index) = list.iter().position(|stored| *stored == known) {
                list.remove(index);
                return Ok(());
            }
        }
        Err(Error::Missing(KEY))
    }

    fn place(&mut self, surface: Surface, entry: Entry, zone: Zone, index: usize) -> Result<()> {
        if !entry.fits(surface, zone) {
            return Err(Error::Invalid("this place for the key"));
        }
        let rows = self.rows(surface);
        let list = rows.list(zone);
        let shown: Vec<usize> = (0..)
            .zip(list)
            .filter_map(|(at, stored)| self.shown(stored).map(|_| at))
            .collect();
        if shown.len() >= self.limit(surface, zone) || list.len() >= LIST {
            return Err(Error::Full(zone_title(surface, zone)));
        }
        let at = shown.get(index).copied().unwrap_or(list.len());
        let rows = self.own(surface);
        rows.list_mut(zone).insert(at, Stored::Known(entry));
        if let Entry::Builtin(id) = entry {
            rows.offer(catalog::by_id(id).map(|key| key.name).into_iter());
        }
        Ok(())
    }
}
