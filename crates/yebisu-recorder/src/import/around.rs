//! What reading one file needs to know of the others: a tool's output does not
//! say in which directory the tool ran, but the session it belongs to does.

use super::{
    Agent, Mask,
    carry::shown_name,
    cursor::{Cursor, State},
    find::{Root, key},
    json::{Raw, field, small},
    lines::{Lines, Next},
    proof::Position,
    reader::decoded,
    work::Work,
};
use std::{borrow::Cow, collections::HashMap};

/// Bytes at the start of a record in which its directory must be.
pub(super) const PREAMBLE: u64 = 4 << 20;

pub(super) struct Around<'a> {
    /// `None` where nothing is remembered.
    pub state: Option<&'a State>,
    /// Cursors of this pass that are not in the state yet.
    pub moved: &'a [(u64, Cursor)],
    pub root: &'a Root,
    /// Directories of records that have no cursor, for this pass.
    pub first: &'a mut HashMap<u64, Option<String>>,
}

impl Around<'_> {
    /// The directories in which the record `id` worked, each `None` when there
    /// was one and nobody knows which.
    pub(super) fn directories(
        &mut self,
        id: &str,
        mask: &dyn Mask,
        work: &mut Work,
    ) -> Vec<Option<String>> {
        let key = key(Agent::Claude, id);
        let moved = self.moved.iter().rev().find(|(moved, _)| *moved == key);
        let cursor = moved
            .map(|(_, cursor)| cursor)
            .or_else(|| self.state?.get(key));
        if let Some(places) = cursor.map(|cursor| &cursor.carry.places)
            && !places.all.is_empty()
        {
            let all = places.all.iter().cloned().map(Some);
            return all.chain(places.more.then_some(None)).collect();
        }
        // Not wanted, forgotten, or it could not be read.
        let first = self
            .first
            .entry(key)
            .or_insert_with(|| work.aside(|work| first_directory(self.root, id, mask, work)));
        vec![first.clone()]
    }
}

fn first_directory(root: &Root, id: &str, mask: &dyn Mask, work: &mut Work) -> Option<String> {
    let (file, mark) = root.open_file(id).ok()??;
    let start = Position::default();
    let mut lines = Lines::open(file, mark, false, &start, false, work).ok()??;
    while lines.offset() < PREAMBLE {
        let (Next::Line { bytes, .. } | Next::End { rest: bytes, .. }) = lines.next(work).ok()?
        else {
            continue;
        };
        if bytes.is_empty() {
            break;
        }
        if let Some(directory) =
            with_row(bytes, |row| directory(row).map(Cow::into_owned)).flatten()
        {
            return Some(shown_name(&directory, mask));
        }
    }
    None
}

/// The directory a line of a record names, whichever agent wrote it.
pub(super) fn directory(row: &Raw) -> Option<Cow<'_, str>> {
    let from = field(row, "payload").unwrap_or(row);
    small(field(from, "cwd")).filter(|directory| !directory.is_empty())
}

/// Calls `read` with a line that is whole JSON.
pub(super) fn with_row<T>(bytes: &mut [u8], read: impl FnOnce(&Raw) -> T) -> Option<T> {
    let row = decoded(bytes);
    serde_json::from_str::<&Raw>(&row).ok().map(read)
}
