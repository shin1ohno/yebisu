//! Two files of one Codex thread. Codex moves a file when it archives a thread,
//! but a copy or a restored directory leaves both. Read under one identity they
//! would replace each other in every pass.

use super::{
    find::{Found, Mark, Root},
    lines::{Lines, MAX_FILE},
    proof::Position,
    work::Work,
};
use std::{cmp::Reverse, collections::HashMap, io};

/// Files that were compared, so that this is done once.
#[derive(Default)]
pub(super) struct Twins {
    /// By the twin's key: the twin, the first file's inode, and the answer.
    known: HashMap<u64, (Mark, u64, bool)>,
}

impl Twins {
    /// Leaves the thread's identity to one file, by a rule that does not depend
    /// on what is in them. Another one is either a copy, of which nothing is
    /// missing, or it becomes a record of its own.
    pub(super) fn part(
        &mut self,
        root: &Root,
        mut files: Vec<Found>,
        work: &mut Work,
    ) -> Vec<Found> {
        files.sort_by_cached_key(|found| {
            let is_archived = !found.path.starts_with("sessions/");
            (found.id.clone(), is_archived, Reverse(found.path.clone()))
        });
        let mut parted: Vec<Found> = Vec::with_capacity(files.len());
        let mut first = 0;
        for mut found in files {
            let of = parted.get(first).filter(|of| of.id == found.id);
            let Some(of) = of else {
                first = parted.len();
                parted.push(found);
                continue;
            };
            // Without the ending, because Codex compresses its files.
            let path = found.path.strip_suffix(".zst").unwrap_or(&found.path);
            found.id = path.to_owned();
            if !self.is_copy(root, of, &found, work) {
                parted.push(found);
            }
        }
        parted
    }

    fn is_copy(&mut self, root: &Root, of: &Found, twin: &Found, work: &mut Work) -> bool {
        let (key, inode) = (twin.key(), of.mark.inode);
        if let Some((mark, first, is_copy)) = self.known.get(&key)
            && (*mark, *first) == (twin.mark, inode)
        {
            return *is_copy;
        }
        // One that cannot be read is told of as a record of its own.
        let is_copy = work
            .aside(|work| begins_with(root, of, twin, work))
            .is_ok_and(|is_copy| is_copy);
        self.known.insert(key, (twin.mark, inode, is_copy));
        is_copy
    }
}

/// Whether everything in `twin` is at the start of `of`.
fn begins_with(root: &Root, of: &Found, twin: &Found, work: &mut Work) -> io::Result<bool> {
    let open = |found: &Found, from: &Position, work: &mut Work| -> io::Result<Option<Lines>> {
        match root.open_file(&found.path)? {
            Some((file, mark)) => Lines::open(file, mark, found.packed, from, true, work),
            None => Ok(None),
        }
    };
    let Some(mut lines) = open(twin, &Position::default(), work)? else {
        return Ok(false);
    };
    lines.skip_to(MAX_FILE, work)?;
    Ok(open(of, &lines.position(), work)?.is_some())
}

#[cfg(test)]
#[path = "twins_tests.rs"]
mod tests;
