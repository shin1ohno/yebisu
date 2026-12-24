use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
type Site = (&'static str, u32);
thread_local! {
    static SILENT: Cell<Option<Site>> = const { Cell::new(None) };
    static SEEN: RefCell<BTreeSet<Site>> = const { RefCell::new(BTreeSet::new()) };
}
pub(crate) fn works(file: &'static str, line: u32) -> bool {
    SEEN.with_borrow_mut(|seen| seen.insert((file, line)));
    SILENT.get() != Some((file, line))
}
