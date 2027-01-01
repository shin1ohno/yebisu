//! Stands for the iPad's pasteboard in tests: items with their types in the
//! order of the app that wrote them. What a paste takes of them is decided by
//! the code that the iPad runs; only the pasteboard itself is not there.
use crate::clipboard_file::{Refused, Source};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Clone, Default)]
pub(crate) struct Item {
    pub types: Vec<(&'static str, Vec<u8>)>,
    /// The file that iPadOS brings when a paste asks for this item as one.
    pub file: Option<PathBuf>,
    /// Or why it never comes, and what `Source::Missing` tells of its worker.
    pub missing: Option<(Refused, Arc<AtomicBool>)>,
}

thread_local! { static BOARD: RefCell<Option<Vec<Item>>> = const { RefCell::new(None) }; }

thread_local! { static ASKED: Cell<usize> = const { Cell::new(0) }; }

/// How many files were asked for: iPadOS copies or downloads one then.
pub(crate) fn asked() -> usize {
    ASKED.with(Cell::get)
}

/// The clipboard holds these items for as long as this value lives.
pub(crate) struct Held;

impl Held {
    pub fn new(items: Vec<Item>) -> Self {
        BOARD.with(|board| *board.borrow_mut() = Some(items));
        ASKED.with(|asked| asked.set(0));
        Self
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        BOARD.with(|board| *board.borrow_mut() = None);
    }
}

fn with<T>(read: impl FnOnce(&[Item]) -> T) -> Option<T> {
    BOARD.with(|board| board.borrow().as_deref().map(read))
}

pub(crate) fn types() -> Option<Vec<Vec<String>>> {
    let types = |item: &Item| item.types.iter().map(|(kind, _)| (*kind).into()).collect();
    with(|items| items.iter().map(types).collect())
}

/// UIKit looks at the first item for this and for `data`.
pub(crate) fn holds(kinds: &[&str]) -> Option<bool> {
    with(|items| {
        let mut types = items.first().into_iter().flat_map(|item| &item.types);
        types.any(|(kind, _)| kinds.contains(kind))
    })
}

pub(crate) fn data(kind: &str, limit: usize) -> Option<crate::Result<Vec<u8>>> {
    let bytes = with(|items| {
        let mut types = items.first()?.types.iter();
        types
            .find(|(held, _)| *held == kind)
            .map(|(_, b)| b.clone())
    })??;
    Some(super::admit(0, bytes.len(), limit).map(|()| bytes))
}

pub(crate) fn name(index: usize) -> Option<String> {
    let name = |path: &PathBuf| Some(path.file_name()?.to_string_lossy().into_owned());
    with(|items| items.get(index)?.file.as_ref().and_then(name))?
}

pub(crate) fn source(index: usize) -> Source {
    ASKED.with(|asked| asked.set(asked.get() + 1));
    let item = with(|items| items.get(index).cloned()).flatten();
    let item = item.unwrap_or_default();
    match item.missing {
        Some((why, stopped)) => Source::Missing(why, stopped),
        // A file that a paste should not have asked for is not there.
        None => Source::Path(item.file.unwrap_or_default()),
    }
}
