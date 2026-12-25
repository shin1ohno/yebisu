//! A folder's names without those git ignores. A folder is read when it is
//! opened and at Refresh, never by itself.
use super::{Error, script::END, text};
use std::{cmp::Ordering, collections::HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Folder,
    File,
    /// A socket, a device, a link that leads nowhere.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) kind: Kind,
    /// The name as it is drawn.
    pub(crate) shown: String,
    /// The name to ask for; `None` for one that is not UTF-8.
    pub(crate) name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) entries: Vec<Entry>,
    /// How many names were left out as ignored.
    pub(crate) ignored: usize,
    /// The folder has more names than are listed.
    pub(crate) cut: bool,
}

impl Listing {
    /// What `script::list` printed.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let body = bytes.strip_suffix(END).ok_or(Error::Host)?;
        let (rest, more) = body.split_at(body.len().saturating_sub(1));
        let mut parts = rest.split(|byte| *byte == 0);
        let names: Vec<_> = parts.by_ref().take_while(|part| !part.is_empty()).collect();
        let ignored: HashSet<_> = parts.filter_map(|part| part.strip_prefix(b"./")).collect();
        let mut entries = Vec::new();
        for part in &names {
            let Some((kind, name)) = part.split_first() else {
                continue;
            };
            if ignored.contains(name) {
                continue;
            }
            entries.push(Entry {
                kind: match kind {
                    b'd' => Kind::Folder,
                    b'f' => Kind::File,
                    _ => Kind::Other,
                },
                shown: text::name(&String::from_utf8_lossy(name)),
                name: std::str::from_utf8(name).ok().map(str::to_owned),
            });
        }
        entries.sort_by(order);
        Ok(Self {
            ignored: names.len() - entries.len(),
            entries,
            cut: more == b"1",
        })
    }
}

/// Folders first, then by name without regard to case.
fn order(a: &Entry, b: &Entry) -> Ordering {
    let folder = |entry: &Entry| entry.kind != Kind::Folder;
    folder(a)
        .cmp(&folder(b))
        .then_with(|| a.shown.to_lowercase().cmp(&b.shown.to_lowercase()))
        .then_with(|| a.shown.cmp(&b.shown))
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
